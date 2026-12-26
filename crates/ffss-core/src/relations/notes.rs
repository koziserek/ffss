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
//! - **What it says** is kept for a search (`search.rs`): its text
//!   without the front matter and without the blocks of code.
//! - **A note can stand for a person**: one whose front matter says
//!   `type: person` (or `contact`), that has the tag `person`, or that
//!   lies in a folder named People, Persons or Contacts. Its name, and
//!   each of its `aliases`, is then a name of the vault's list of
//!   people, which the note itself carries and every note that links to
//!   it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::cache::{Piece, Said};
use super::{EdgeKind, Graph, Id, Node, NodeKind, Store, changed, day_of};

/// What one note says of itself.
#[derive(Debug, Default, PartialEq)]
pub struct Says {
    pub title: Option<String>,
    pub tags: Vec<String>,
    /// What it links to, as written: a name, or a path.
    pub links: Vec<String>,
    pub date: Option<i64>,
    /// The other names it goes by (`aliases`).
    pub aliases: Vec<String>,
    /// Whether it says that it stands for a person (`type: person`, or
    /// the tag `person`).
    pub person: bool,
    /// Its text, without the front matter, the blocks of code and the
    /// heading that is its title.
    pub text: String,
}

/// The folders of a vault whose notes each stand for a person.
const PEOPLE_FOLDERS: [&str; 6] = ["people", "persons", "person", "contacts", "osoby", "ludzie"];

/// What says of a note, as its `type` or as a tag, that it stands for a
/// person.
fn is_person_word(word: &str) -> bool {
    ["person", "contact"].contains(&word.trim().trim_start_matches('#').to_lowercase().as_str())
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
pub fn says(text: &str) -> Says {
    let mut said = Says::default();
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
        // One empty line at most between two that are not.
        let blank = line.trim().is_empty();
        if !(blank && (said.text.is_empty() || said.text.ends_with("\n\n"))) {
            said.text.push_str(line.trim_end());
            said.text.push('\n');
        }
        hashtags(line, &mut said.tags);
        links(line, &mut said.links);
    }
    said.tags = crate::tags::cleaned(said.tags.iter().map(String::as_str));
    said.person |= said.tags.iter().any(|tag| is_person_word(tag));
    said
}

fn front(text: &str, said: &mut Says) {
    // The list being read, one entry a line: the tags, or the aliases.
    let mut in_list: Option<bool> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(tags) = in_list {
            if let Some(item) = trimmed.strip_prefix("- ") {
                let item = unquote(item).trim_start_matches('#').to_owned();
                match tags {
                    true => said.tags.push(item),
                    false => said.aliases.push(item),
                }
                continue;
            }
            in_list = None;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_lowercase().as_str() {
            "tags" | "tag" | "keywords" => {
                if value.is_empty() {
                    in_list = Some(true);
                }
                let value = value.trim_start_matches('[').trim_end_matches(']');
                for tag in value.split(',').map(unquote) {
                    if !tag.is_empty() {
                        said.tags.push(tag.trim_start_matches('#').to_owned());
                    }
                }
            }
            "aliases" | "alias" => {
                if value.is_empty() {
                    in_list = Some(false);
                }
                let value = value.trim_start_matches('[').trim_end_matches(']');
                (said.aliases).extend(
                    (value.split(',').map(unquote))
                        .filter(|alias| !alias.is_empty())
                        .map(str::to_owned),
                );
            }
            "type" | "kind" | "category" => said.person |= is_person_word(unquote(value)),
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

/// What the note at `path`, in the vault `dir`, says.
pub fn note(path: &Path, dir: &Path) -> Said {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Said::problem(format!("{} could not be read as text", path.display()));
    };
    let says = says(&text);
    let stem = (path.file_stem()).map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let mut piece = Piece::new(
        NodeKind::Note,
        path.to_string_lossy().into_owned(),
        says.title.clone().unwrap_or_else(|| stem.clone()),
    );
    let daily = stem.len() == 10 && day_of(&stem).is_some();
    piece.at = match daily {
        true => day_of(&stem),
        false => says.date.or_else(|| changed(path)),
    };
    piece.detail = (path.strip_prefix(dir).ok())
        .and_then(Path::parent)
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    piece.tags = says.tags;
    piece.links = says.links;
    piece.text = super::search::kept(&says.text);
    // A note that stands for a person: by what it says, or by the
    // folder of the vault it is in.
    let in_people = (path.strip_prefix(dir).ok())
        .and_then(Path::parent)
        .is_some_and(|folders| {
            folders.components().any(|folder| {
                let name = folder.as_os_str().to_string_lossy().to_lowercase();
                PEOPLE_FOLDERS.contains(&name.as_str())
            })
        });
    if (says.person || in_people) && !daily && !stem.is_empty() {
        piece.stands = std::iter::once(stem).chain(says.aliases).collect();
    }
    Said {
        pieces: vec![piece],
        problem: None,
    }
}

/// The name of the note a link as written is to, in lower case. None
/// for a link to a file that is no note.
pub fn linked_name(target: &str) -> Option<String> {
    let named = Path::new(target);
    let note = named.extension().is_none() || target.to_lowercase().ends_with(".md");
    let stem = named.file_stem().filter(|_| note)?;
    Some(stem.to_string_lossy().trim().to_lowercase())
}

/// Ties each note of `notes` to what it links to: a note by its name,
/// whatever its case and folder, a file beside it by its path, or any
/// photo or PDF file of the graph by its name.
pub fn tie_links(graph: &mut Graph, notes: &[(Id, PathBuf, Vec<String>)]) {
    let mut by_name: HashMap<String, Id> = HashMap::new();
    for (id, path, _) in notes {
        if let Some(stem) = path.file_stem() {
            by_name
                .entry(stem.to_string_lossy().to_lowercase())
                .or_insert(*id);
        }
    }
    let mut files_by_name: HashMap<String, Id> = HashMap::new();
    for (id, node) in graph.nodes.iter().enumerate() {
        if matches!(node.kind, NodeKind::Photo | NodeKind::Pdf)
            && let Some(name) = node.path.as_deref().and_then(Path::file_name)
        {
            files_by_name
                .entry(name.to_string_lossy().to_lowercase())
                .or_insert(id as Id);
        }
    }
    for (id, path, targets) in notes {
        for target in targets {
            let named = Path::new(target);
            let note = named.extension().is_none() || target.to_lowercase().ends_with(".md");
            let to = match note {
                true => (named.file_stem())
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .and_then(|stem| by_name.get(&stem).copied()),
                false => {
                    // A path beside the note, else a file of that name.
                    let beside = path.parent().map(|p| p.join(named));
                    let near = (beside.as_ref())
                        .and_then(|p| p.canonicalize().ok())
                        .and_then(|p| graph.find(&p.to_string_lossy()))
                        .or_else(|| {
                            (beside.as_ref()).and_then(|p| graph.find(&p.to_string_lossy()))
                        });
                    near.or_else(|| {
                        let name = named.file_name()?.to_string_lossy().to_lowercase();
                        files_by_name.get(&name).copied()
                    })
                }
            };
            if let Some(to) = to {
                graph.tie(*id, to, EdgeKind::Links);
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
        let said = says(text);
        assert_eq!(said.title.as_deref(), Some("Trip"));
        assert_eq!(said.tags, vec!["sea", "family", "camera", "places/hel"]);
        assert_eq!(
            said.links,
            vec!["Hel lighthouse", "IMG_2041.jpg", "../maps/hel spit.png"]
        );
        assert_eq!(said.date, day_of("2026-06-10"));
        // What it says is kept without the front matter and the block
        // of code. The heading stays: the title is another.
        assert!(said.text.starts_with("# Packing\nTake the #camera"));
        assert!(said.text.contains("the tower"));
        assert!(!said.text.contains("not-a-tag"));
        assert_eq!(says("# Only\n\n\nthis\n").text, "this\n");
        assert!(!said.text.contains("2026-06-10"));
    }

    #[test]
    fn tags_in_one_line_of_front_matter() {
        let said = says("---\ntags: [Hel, \"sea\"]\n---\nNo heading here\n");
        assert_eq!(said.tags, vec!["Hel", "sea"]);
        assert_eq!(said.title, None);
    }
}
