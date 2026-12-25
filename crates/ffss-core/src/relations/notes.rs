//! A vault of notes in Markdown, as Obsidian and Logseq keep one: a
//! folder of `.md` files.
//!
//! - **A note's tags** are those of its front matter (`tags: [a, b]`,
//!   `tags: a, b`, or a list of `- a` lines under `tags:`) and the words
//!   with `#` before them in its text, as `#hel` or `#places/hel`. What
//!   is in a block of code is not read, and a `#` before a number alone
//!   (`#1`) is no tag.
//! - **Its links** are `[[Note]]`, `[[Note|what it says]]`,
//!   `![[photo.jpg]]`, and Markdown links to files beside it
//!   (`[a](../photos/a.jpg)`). A name without an ending is a note of
//!   that name anywhere in the vault; a name with one is any file of
//!   the graph with that name, as a photo of a source read before.
//! - **Its date** is the day in its name for a daily note
//!   (`2026-06-14.md`), else `date:` or `created:` of its front
//!   matter, else when the file was last changed.
//! - **Its title** is its first heading, else its name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{EdgeKind, Graph, Node, NodeKind, Progress, Store, changed, day_of, files_under};

/// What one note says of itself.
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    pub title: Option<String>,
    pub tags: Vec<String>,
    /// What it links to, as written: a name, or a path.
    pub links: Vec<String>,
    pub date: Option<i64>,
}

/// Whether a note is a daily note: its name is a day.
pub fn is_daily(node: &Node) -> bool {
    let stem = (node.path.as_deref())
        .and_then(Path::file_stem)
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    stem.len() == 10 && day_of(&stem).is_some()
}

/// Reads what the text of a note says.
pub fn said(text: &str) -> Said {
    let mut said = Said::default();
    let mut body = text;
    if let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
        && let Some(end) = rest.find("\n---")
    {
        front(&rest[..end], &mut said);
        body = &rest[end + 4..];
    }
    let mut fenced = false;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if said.title.is_none()
            && let Some(heading) = trimmed.strip_prefix("# ")
        {
            said.title = Some(heading.trim().to_owned()).filter(|t| !t.is_empty());
            continue;
        }
        hashtags(line, &mut said.tags);
        links(line, &mut said.links);
    }
    said.tags = crate::tags::cleaned(said.tags.iter().map(String::as_str));
    said
}

fn front(text: &str, said: &mut Said) {
    let mut in_tags = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if in_tags {
            if let Some(item) = trimmed.strip_prefix("- ") {
                said.tags
                    .push(unquote(item).trim_start_matches('#').to_owned());
                continue;
            }
            in_tags = false;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_lowercase().as_str() {
            "tags" | "tag" | "keywords" => {
                if value.is_empty() {
                    in_tags = true;
                }
                let value = value.trim_start_matches('[').trim_end_matches(']');
                for tag in value.split(',').map(unquote) {
                    if !tag.is_empty() {
                        said.tags.push(tag.trim_start_matches('#').to_owned());
                    }
                }
            }
            "date" | "created" | "day" if said.date.is_none() => said.date = day_of(unquote(value)),
            "title" if said.title.is_none() => {
                said.title = Some(unquote(value).to_owned()).filter(|t| !t.is_empty())
            }
            _ => {}
        }
    }
}

fn unquote(text: &str) -> &str {
    text.trim().trim_matches(['"', '\''])
}

/// The words of `line` with `#` before them.
fn hashtags(line: &str, tags: &mut Vec<String>) {
    let mut before = ' ';
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '#' && (before.is_whitespace() || before == '(') {
            let rest = &line[at + 1..];
            let word: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
                .collect();
            let word = word.trim_end_matches(['/', '-']);
            if !word.is_empty() && !word.chars().all(|c| c.is_ascii_digit()) {
                tags.push(word.to_owned());
            }
        }
        // Text in backticks is code: no tags in it.
        if c == '`' {
            for (_, c) in chars.by_ref() {
                if c == '`' {
                    break;
                }
            }
        }
        before = c;
    }
}

/// What `line` links to.
fn links(line: &str, found: &mut Vec<String>) {
    let mut rest = line;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let inside = &after[..end];
        let target = inside.split('|').next().unwrap_or_default();
        let target = target.split('#').next().unwrap_or_default().trim();
        if !target.is_empty() {
            found.push(target.to_owned());
        }
        rest = &after[end + 2..];
    }
    let mut rest = line;
    while let Some(start) = rest.find("](") {
        let after = &rest[start + 2..];
        let Some(end) = after.find(')') else { break };
        let target = after[..end].split_whitespace().next().unwrap_or_default();
        if !target.is_empty()
            && !target.contains("://")
            && !target.starts_with('#')
            && !target.starts_with("mailto:")
        {
            found.push(target.replace("%20", " "));
        }
        rest = &after[end + 1..];
    }
}

pub fn read(graph: &mut Graph, source: usize, dir: &Path, progress: &Progress) {
    let files = files_under(dir, &["md", "markdown"], progress);
    // A note is found by its name, whatever its case and folder.
    let mut by_name: HashMap<String, PathBuf> = HashMap::new();
    for path in &files {
        if let Some(stem) = path.file_stem() {
            by_name
                .entry(stem.to_string_lossy().to_lowercase())
                .or_insert_with(|| path.clone());
        }
    }
    // Any file already in the graph is found by its name too.
    let mut files_by_name: HashMap<String, super::Id> = HashMap::new();
    for id in 0..graph.nodes.len() {
        let node = &graph.nodes[id];
        if matches!(node.kind, NodeKind::Photo | NodeKind::Pdf)
            && let Some(name) = node.path.as_deref().and_then(Path::file_name)
        {
            files_by_name
                .entry(name.to_string_lossy().to_lowercase())
                .or_insert(id as super::Id);
        }
    }
    let mut pending: Vec<(super::Id, PathBuf, Vec<String>)> = Vec::new();
    for path in &files {
        if progress.stopped() {
            return;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            graph
                .problems
                .push(format!("{} could not be read as text", path.display()));
            continue;
        };
        let said = said(&text);
        let stem =
            (path.file_stem()).map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let mut node = Node::thing(
            NodeKind::Note,
            path.to_string_lossy().into_owned(),
            said.title.clone().unwrap_or_else(|| stem.clone()),
            path,
            source,
        );
        let daily = stem.len() == 10 && day_of(&stem).is_some();
        node.at = match daily {
            true => day_of(&stem),
            false => said.date.or_else(|| changed(path)),
        };
        node.detail = (path.strip_prefix(dir).ok())
            .and_then(Path::parent)
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let id = graph.add(node);
        graph.tag_all(id, &said.tags);
        pending.push((id, path.clone(), said.links));
    }
    for (id, path, targets) in pending {
        for target in targets {
            let named = Path::new(&target);
            let note = named.extension().is_none() || target.to_lowercase().ends_with(".md");
            let to = match note {
                true => {
                    let stem = named
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_lowercase());
                    stem.and_then(|stem| by_name.get(&stem))
                        .and_then(|found| graph.find(&found.to_string_lossy()))
                }
                false => {
                    // A path beside the note, else a file of that name.
                    let beside = path.parent().map(|p| p.join(named));
                    let near = beside
                        .as_ref()
                        .and_then(|p| p.canonicalize().ok())
                        .and_then(|p| graph.find(&p.to_string_lossy()))
                        .or_else(|| {
                            beside
                                .as_ref()
                                .and_then(|p| graph.find(&p.to_string_lossy()))
                        });
                    near.or_else(|| {
                        let name = named.file_name()?.to_string_lossy().to_lowercase();
                        files_by_name.get(&name).copied()
                    })
                }
            };
            if let Some(to) = to {
                graph.tie(id, to, EdgeKind::Links);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_says_its_tags_links_title_and_date() {
        let text = "---\ntitle: \"Trip\"\ntags:\n  - sea\n  - '#family'\ndate: 2026-06-10\n---\n\
                    # Packing\nTake the #camera and the #places/hel map, not #1.\n\
                    ```\n#not-a-tag [[NotALink]]\n```\n\
                    See [[Hel lighthouse|the tower]] and ![[IMG_2041.jpg]], \
                    [map](../maps/hel%20spit.png) and [web](https://example.org). `#code`\n";
        let said = said(text);
        assert_eq!(said.title.as_deref(), Some("Trip"));
        assert_eq!(said.tags, vec!["sea", "family", "camera", "places/hel"]);
        assert_eq!(
            said.links,
            vec!["Hel lighthouse", "IMG_2041.jpg", "../maps/hel spit.png"]
        );
        assert_eq!(said.date, day_of("2026-06-10"));
    }

    #[test]
    fn tags_in_one_line_of_front_matter() {
        let said = said("---\ntags: [Hel, \"sea\"]\n---\nNo heading here\n");
        assert_eq!(said.tags, vec!["Hel", "sea"]);
        assert_eq!(said.title, None);
    }
}
