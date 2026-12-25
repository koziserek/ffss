//! A Markdown file as the page it describes: headings, paragraphs,
//! lists, tables, blocks of code, links and pictures.
//!
//! `pulldown-cmark` reads the text and says what it finds, one piece
//! after the other; [`page`] builds a [`Page`] from that, which is all a
//! preview needs to draw it. Only this module names that library.
//!
//! A link of a page leads to a place on the web, to another file, or
//! to a heading: [`target`] says which, and where.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use pulldown_cmark::{BlockQuoteKind, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use super::code::{self, Code};

/// A Markdown file as a page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub blocks: Vec<Block>,
}

/// One part of a page, below the one before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        /// From 1, the largest, to 6.
        level: u8,
        text: Vec<Inline>,
        /// What a link names the heading by: `#getting-started`,
        /// without the `#`.
        anchor: String,
    },
    Paragraph(Vec<Inline>),
    /// Code, kept as it was typed.
    Code {
        text: String,
        /// How its language reads it, when the block names one.
        code: Option<Code>,
    },
    /// Words of somebody else, set in from the rest.
    Quote(Vec<Block>),
    List {
        /// The number of its first item, when the items are numbered.
        first: Option<u64>,
        items: Vec<Item>,
    },
    Table {
        align: Vec<Align>,
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    /// A line across the page.
    Rule,
}

/// One item of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Whether it is ticked, for an item with a box: `- [x] done`.
    pub done: Option<bool>,
    pub blocks: Vec<Block>,
}

/// To which side a column of a table is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A piece of the text of a paragraph, a heading or a cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text {
        text: String,
        style: Style,
        /// Where a click on it leads, as the file wrote it.
        link: Option<Arc<str>>,
    },
    Image {
        /// Where the picture is, as the file wrote it.
        source: String,
        /// The words that stand for it where it cannot be shown.
        words: String,
        link: Option<Arc<str>>,
    },
    /// The line ends here.
    Break,
}

/// How a piece of text is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    /// A piece of code inside a line.
    pub code: bool,
}

/// The page that the Markdown `text` describes.
pub fn page(text: &str) -> Page {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut builder = Builder::default();
    for event in Parser::new_ext(text, options) {
        builder.take(event);
    }
    builder.flush();
    Page {
        blocks: builder.open.pop().unwrap_or_default(),
    }
}

/// The cells of one row of a table.
type Row = Vec<Vec<Inline>>;

/// How many quotes and items of lists can be open in one another. A
/// page is gone through from each into those in it, when it is drawn and
/// when it is let go, and a file of nothing but `>` would take more of
/// the stack than there is, which ends the program. What is deeper is
/// shown as part of the last one.
const DEEPEST: usize = 32;

/// A page while it is built.
struct Builder {
    /// The blocks of the page, and above them those of each quote and
    /// item that is still open.
    open: Vec<Vec<Block>>,
    /// How many quotes, lists and items are open below the deepest that
    /// are kept.
    deeper: usize,
    /// The text that came since the last block.
    line: Vec<Inline>,
    strong: u32,
    emphasis: u32,
    strike: u32,
    link: Option<Arc<str>>,
    /// The picture that is open: where it is, and its words so far.
    image: Option<(String, String)>,
    /// The block of code that is open: its language and its text.
    code: Option<(String, String)>,
    /// The lists that are open, and whether the open item of each is
    /// ticked.
    lists: Vec<(Option<u64>, Vec<Item>)>,
    done: Vec<Option<bool>>,
    /// The table that is open, and its row so far.
    table: Option<(Vec<Align>, Row, Vec<Row>)>,
    row: Row,
    /// The anchors given so far: a second heading of the same words
    /// gets a number.
    anchors: Vec<String>,
}

impl Default for Builder {
    fn default() -> Self {
        Builder {
            open: vec![Vec::new()],
            deeper: 0,
            line: Vec::new(),
            strong: 0,
            emphasis: 0,
            strike: 0,
            link: None,
            image: None,
            code: None,
            lists: Vec::new(),
            done: Vec::new(),
            table: None,
            row: Vec::new(),
            anchors: Vec::new(),
        }
    }
}

impl Builder {
    fn push(&mut self, block: Block) {
        if let Some(blocks) = self.open.last_mut() {
            blocks.push(block);
        }
    }

    /// Ends the paragraph that the text so far is. The text of an item
    /// of a short list comes without one around it.
    fn flush(&mut self) {
        let line = trimmed(std::mem::take(&mut self.line));
        if !line.is_empty() {
            self.push(Block::Paragraph(line));
        }
    }

    fn style(&self) -> Style {
        Style {
            strong: self.strong > 0,
            emphasis: self.emphasis > 0,
            strike: self.strike > 0,
            code: false,
        }
    }

    /// Adds `text` to the line, set as `style`.
    fn text(&mut self, text: &str, style: Style) {
        if let Some((_, words)) = &mut self.image {
            return words.push_str(text);
        }
        if text.is_empty() {
            return;
        }
        // One piece for what is set the same way.
        if let Some(Inline::Text {
            text: last,
            style: was,
            link,
        }) = self.line.last_mut()
            && *was == style
            && *link == self.link
        {
            return last.push_str(text);
        }
        self.line.push(Inline::Text {
            text: text.to_owned(),
            style,
            link: self.link.clone(),
        });
    }

    fn take(&mut self, event: Event<'_>) {
        // Inside a block of code everything is its text.
        if let Some((_, text)) = &mut self.code {
            match event {
                Event::Text(more) => text.push_str(&more),
                Event::End(TagEnd::CodeBlock | TagEnd::MetadataBlock(_)) => {
                    let (language, mut text) = self.code.take().expect("it is open");
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    let code = code::of_language(&language, &text);
                    self.push(Block::Code { text, code });
                }
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text, self.style()),
            Event::Code(text) | Event::InlineMath(text) | Event::DisplayMath(text) => {
                let style = Style {
                    code: true,
                    ..self.style()
                };
                self.text(&text, style);
            }
            Event::Html(text) | Event::InlineHtml(text) => self.html(&text),
            Event::FootnoteReference(name) => self.text(&format!("[{name}]"), self.style()),
            Event::SoftBreak => self.text(" ", self.style()),
            Event::HardBreak => self.line.push(Inline::Break),
            Event::Rule => {
                self.flush();
                self.push(Block::Rule);
            }
            Event::TaskListMarker(ticked) => {
                if self.deeper == 0
                    && let Some(done) = self.done.last_mut()
                {
                    *done = Some(ticked);
                }
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::BlockQuote(_) | Tag::List(_) | Tag::Item
                if self.deeper > 0 || (self.open.len() > DEEPEST && !matches!(tag, Tag::Item)) =>
            {
                self.flush();
                self.deeper += 1;
            }
            Tag::Paragraph | Tag::Heading { .. } | Tag::HtmlBlock => self.flush(),
            Tag::BlockQuote(kind) => {
                self.flush();
                self.open.push(Vec::new());
                // A quote that says what it is: `> [!NOTE]`.
                if let Some(kind) = kind {
                    let word = match kind {
                        BlockQuoteKind::Note => "Note",
                        BlockQuoteKind::Tip => "Tip",
                        BlockQuoteKind::Important => "Important",
                        BlockQuoteKind::Warning => "Warning",
                        BlockQuoteKind::Caution => "Caution",
                    };
                    let style = Style {
                        strong: true,
                        ..Style::default()
                    };
                    self.text(word, style);
                    self.flush();
                }
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(language) => language.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            // What a file says about itself before its text starts.
            Tag::MetadataBlock(_) => {
                self.flush();
                self.code = Some(("yaml".to_owned(), String::new()));
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push((first, Vec::new()));
            }
            Tag::Item => {
                self.flush();
                self.open.push(Vec::new());
                self.done.push(None);
            }
            Tag::Table(align) => {
                self.flush();
                let align = (align.iter())
                    .map(|side| match side {
                        pulldown_cmark::Alignment::Center => Align::Center,
                        pulldown_cmark::Alignment::Right => Align::Right,
                        _ => Align::Left,
                    })
                    .collect();
                self.table = Some((align, Vec::new(), Vec::new()));
            }
            Tag::TableHead | Tag::TableRow => self.row.clear(),
            Tag::TableCell => self.line.clear(),
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => self.link = Some(dest_url.as_ref().into()),
            Tag::Image { dest_url, .. } => self.image = Some((dest_url.to_string(), String::new())),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item if self.deeper > 0 => {
                self.flush();
                self.deeper -= 1;
            }
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(level) => {
                let text = trimmed(std::mem::take(&mut self.line));
                let anchor = self.anchor(&text);
                self.push(Block::Heading {
                    level: level as u8,
                    text,
                    anchor,
                });
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                if let Some(blocks) = self.open.pop() {
                    self.push(Block::Quote(blocks));
                }
            }
            TagEnd::Item => {
                self.flush();
                let item = Item {
                    done: self.done.pop().flatten(),
                    blocks: self.open.pop().unwrap_or_default(),
                };
                if let Some((_, items)) = self.lists.last_mut() {
                    items.push(item);
                }
            }
            TagEnd::List(_) => {
                if let Some((first, items)) = self.lists.pop() {
                    self.push(Block::List { first, items });
                }
            }
            TagEnd::TableCell => {
                let cell = trimmed(std::mem::take(&mut self.line));
                self.row.push(cell);
            }
            TagEnd::TableHead => {
                if let Some((_, head, _)) = &mut self.table {
                    *head = std::mem::take(&mut self.row);
                }
            }
            TagEnd::TableRow => {
                if let Some((_, _, rows)) = &mut self.table {
                    rows.push(std::mem::take(&mut self.row));
                }
            }
            TagEnd::Table => {
                if let Some((align, head, rows)) = self.table.take() {
                    self.push(Block::Table { align, head, rows });
                }
            }
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => self.link = None,
            TagEnd::Image => {
                if let Some((source, words)) = self.image.take() {
                    self.line.push(Inline::Image {
                        source,
                        words,
                        link: self.link.clone(),
                    });
                }
            }
            _ => {}
        }
    }

    /// The anchor of a heading with the words of `text`, as the web
    /// pages of code forges make it: small letters, a `-` for each
    /// space, and a number after the second of the same.
    fn anchor(&mut self, text: &[Inline]) -> String {
        let words: String = (text.iter())
            .filter_map(|piece| match piece {
                Inline::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let plain = slug(&words);
        let mut anchor = plain.clone();
        let mut n = 0;
        while self.anchors.contains(&anchor) {
            n += 1;
            anchor = format!("{plain}-{n}");
        }
        self.anchors.push(anchor.clone());
        anchor
    }

    /// HTML written into the file. Its text is shown, a picture it names
    /// is one, a link is one, `<br>` ends a line, and the rest of its
    /// tags and its comments are left out.
    fn html(&mut self, html: &str) {
        let mut rest = html;
        while !rest.is_empty() {
            let Some(at) = rest.find('<') else {
                self.html_text(rest);
                break;
            };
            self.html_text(&rest[..at]);
            rest = &rest[at..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = comment.split_once("-->").map_or("", |(_, after)| after);
                continue;
            }
            let Some((tag, after)) = rest[1..].split_once('>') else {
                break;
            };
            rest = after;
            let name = tag
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let closes = tag.starts_with('/');
            match name.as_str() {
                "br" => self.line.push(Inline::Break),
                "img" => {
                    if let Some(source) = attribute(tag, "src") {
                        self.line.push(Inline::Image {
                            source,
                            words: attribute(tag, "alt").unwrap_or_default(),
                            link: self.link.clone(),
                        });
                    }
                }
                "a" if closes => self.link = None,
                "a" => self.link = attribute(tag, "href").map(Into::into),
                "b" | "strong" if closes => self.strong = self.strong.saturating_sub(1),
                "b" | "strong" => self.strong += 1,
                "i" | "em" if closes => self.emphasis = self.emphasis.saturating_sub(1),
                "i" | "em" => self.emphasis += 1,
                _ => {}
            }
        }
    }

    /// Text between the tags of HTML: its runs of spaces and line ends
    /// are one space each.
    fn html_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut out = String::new();
        let mut space = false;
        for c in entities(text).chars() {
            match c.is_whitespace() {
                true => space = true,
                false => {
                    if std::mem::take(&mut space) {
                        out.push(' ');
                    }
                    out.push(c);
                }
            }
        }
        if space {
            out.push(' ');
        }
        // One space where two pieces each bring one.
        let spaced =
            matches!(self.line.last(), Some(Inline::Text { text, .. }) if text.ends_with(' '));
        let out = match spaced {
            true => out.trim_start(),
            false => &out,
        };
        self.text(out, self.style());
    }
}

/// A line without the spaces it starts and ends with.
fn trimmed(mut line: Vec<Inline>) -> Vec<Inline> {
    if let Some(Inline::Text { text, .. }) = line.first_mut() {
        *text = text.trim_start().to_owned();
    }
    if let Some(Inline::Text { text, .. }) = line.last_mut() {
        *text = text.trim_end().to_owned();
    }
    line.retain(|piece| !matches!(piece, Inline::Text { text, .. } if text.is_empty()));
    line
}

/// What the tag `tag` of HTML says after `name=`.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let at = rest.to_ascii_lowercase().find(name)?;
        let before = rest[..at].chars().next_back();
        let after = rest[at + name.len()..].trim_start();
        rest = &rest[at + name.len()..];
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let Some(value) = after.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let value = match value.chars().next()? {
            quote @ ('"' | '\'') => value[1..].split(quote).next()?,
            _ => value.split_whitespace().next()?,
        };
        return Some(entities(value));
    }
}

/// `text` with the few signs that HTML writes as names put back.
fn entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = text.to_owned();
    for (name, sign) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&apos;", "'"),
        ("&nbsp;", "\u{a0}"),
        ("&amp;", "&"),
    ] {
        out = out.replace(name, sign);
    }
    out
}

/// The words of a heading as a link names them.
fn slug(words: &str) -> String {
    let mut slug = String::new();
    for c in words.trim().chars() {
        match c {
            ' ' => slug.push('-'),
            '-' | '_' => slug.push(c),
            c if c.is_alphanumeric() => slug.extend(c.to_lowercase()),
            _ => {}
        }
    }
    slug
}

/// Where a link of a page leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A place that another program shows: a page on the web, an
    /// address for mail.
    Web(String),
    /// Another file, or a folder, and the heading in it when the link
    /// names one.
    File {
        path: PathBuf,
        anchor: Option<String>,
    },
    /// A heading of the same page.
    Anchor(String),
}

/// Where the link `link` leads, written in the file at `of`. A path is
/// taken from the folder the file is in, and nothing is asked of the
/// disk: the file it names may not be there.
pub fn target(of: &Path, link: &str) -> Target {
    let link = link.trim();
    if let Some(anchor) = link.strip_prefix('#') {
        return Target::Anchor(unescaped(anchor).to_lowercase());
    }
    // `https:`, `mailto:`. One letter and a colon starts a path on
    // Windows.
    let scheme = link.split_once(':').map(|(scheme, _)| scheme).filter(|s| {
        s.len() > 1
            && s.starts_with(|c: char| c.is_ascii_alphabetic())
            && (s.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    let link = match scheme {
        Some(scheme) if scheme.eq_ignore_ascii_case("file") => {
            link[scheme.len() + 1..].trim_start_matches("//")
        }
        Some(_) => return Target::Web(link.to_owned()),
        None => link,
    };
    let (link, anchor) = match link.split_once('#') {
        Some((link, anchor)) => (link, Some(unescaped(anchor).to_lowercase())),
        None => (link, None),
    };
    let link = link.split_once('?').map_or(link, |(link, _)| link);
    let named = unescaped(link);
    let named = Path::new(&named);
    let path = match (named.has_root(), crate::places::parent(of)) {
        (false, Some(folder)) => folder.join(named),
        _ => named.to_owned(),
    };
    Target::File {
        path: tidy(&path),
        anchor: anchor.filter(|anchor| !anchor.is_empty()),
    }
}

/// The file of the picture `source` of a page, written in the file at
/// `of`. None for one that is not shown: one on the web, and one on
/// another machine that the page itself is not on. Windows signs in to
/// the machine a path such as `//server/share` names as soon as it is
/// asked for, so a look at a page would tell a stranger who looks.
pub fn picture(of: &Path, source: &str) -> Option<PathBuf> {
    let elsewhere = |path: &Path| match path.components().next() {
        Some(Component::Prefix(prefix)) => !matches!(prefix.kind(), std::path::Prefix::Disk(_)),
        _ => false,
    };
    match target(of, source) {
        Target::File { path, .. }
            if elsewhere(&path) && path.components().next() != of.components().next() =>
        {
            None
        }
        Target::File { path, .. } => Some(path),
        _ => None,
    }
}

/// `path` without its `.` and `..`, by its text alone: a path into an
/// archive or on a server is not one the system can tidy.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                // Above the root there is nothing.
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            part => out.push(part),
        }
    }
    out
}

/// `text` with each `%20` as the byte it stands for.
fn unescaped(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match byte {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_of_quotes_in_quotes_is_kept_shallow() {
        fn depth(blocks: &[Block]) -> usize {
            (blocks.iter())
                .map(|block| match block {
                    Block::Quote(blocks) => 1 + depth(blocks),
                    Block::List { items, .. } => {
                        1 + items.iter().map(|i| depth(&i.blocks)).max().unwrap_or(0)
                    }
                    _ => 0,
                })
                .max()
                .unwrap_or(0)
        }
        let deep = page(&format!("{} words\n\nafter", ">".repeat(200_000)));
        assert_eq!(depth(&deep.blocks), DEEPEST);
        assert_eq!(deep.blocks.len(), 2, "what comes after is not in the quote");
        let list: String = (0..60)
            .map(|n| format!("{}- [x] item {n}\n", "  ".repeat(n)))
            .collect();
        let list = page(&list);
        assert_eq!(depth(&list.blocks), DEEPEST);
        assert!(format!("{list:?}").contains("item 59"));
        // What people write is as it was.
        assert_eq!(depth(&page("> > > a\n").blocks), 3);
    }

    #[test]
    fn a_picture_is_a_file_and_never_on_a_strange_machine() {
        let of = Path::new("/docs/page.md");
        assert_eq!(picture(of, "a.png"), Some("/docs/a.png".into()));
        assert_eq!(picture(of, "https://example.com/a.png"), None);
        #[cfg(windows)]
        {
            let of = Path::new(r"C:\docs\page.md");
            for source in ["//server/share/a.png", r"\\server\share\a.png"] {
                assert_eq!(picture(of, source), None, "{source}");
            }
            assert_eq!(picture(of, "a.png"), Some(r"C:\docs\a.png".into()));
            let shared = Path::new(r"\\nas\docs\page.md");
            assert_eq!(picture(shared, "a.png"), Some(r"\\nas\docs\a.png".into()));
        }
    }

    fn plain(text: &str) -> Inline {
        styled(text, Style::default())
    }

    fn styled(text: &str, style: Style) -> Inline {
        Inline::Text {
            text: text.into(),
            style,
            link: None,
        }
    }

    fn linked(text: &str, to: &str) -> Inline {
        Inline::Text {
            text: text.into(),
            style: Style::default(),
            link: Some(to.into()),
        }
    }

    #[test]
    fn headings_and_paragraphs_are_read() {
        let page = page("# Hello *there*\n\nOne line\nand the next.  \nA new one.\n\n---\n");
        let strong = Style {
            emphasis: true,
            ..Style::default()
        };
        assert_eq!(
            page.blocks,
            [
                Block::Heading {
                    level: 1,
                    text: vec![plain("Hello "), styled("there", strong)],
                    anchor: "hello-there".into(),
                },
                Block::Paragraph(vec![
                    plain("One line and the next."),
                    Inline::Break,
                    plain("A new one."),
                ]),
                Block::Rule,
            ]
        );
    }

    #[test]
    fn text_is_set_strong_struck_and_as_code() {
        let page = page("**bold** ~~gone~~ `code` [a link](other.md)");
        let Block::Paragraph(line) = &page.blocks[0] else {
            panic!("a paragraph")
        };
        let set = |change: fn(&mut Style)| {
            let mut style = Style::default();
            change(&mut style);
            style
        };
        assert_eq!(
            line,
            &[
                styled("bold", set(|s| s.strong = true)),
                plain(" "),
                styled("gone", set(|s| s.strike = true)),
                plain(" "),
                styled("code", set(|s| s.code = true)),
                plain(" "),
                linked("a link", "other.md"),
            ]
        );
    }

    #[test]
    fn lists_hold_items_and_lists() {
        let page = page("1. one\n2. two\n   - [x] done\n   - [ ] not yet\n");
        let Block::List { first, items } = &page.blocks[0] else {
            panic!("a list")
        };
        assert_eq!(*first, Some(1));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].blocks, [Block::Paragraph(vec![plain("one")])]);
        let Block::List { first, items } = &items[1].blocks[1] else {
            panic!("a list in the second item")
        };
        assert_eq!(*first, None);
        assert_eq!(items[0].done, Some(true));
        assert_eq!(items[1].done, Some(false));
        assert_eq!(items[1].blocks, [Block::Paragraph(vec![plain("not yet")])]);
    }

    #[test]
    fn code_is_kept_as_typed_and_read_in_its_language() {
        let page = page("```rust\nfn main() {}\n\n  // done\n```\n\n    plain\n");
        let Block::Code { text, code } = &page.blocks[0] else {
            panic!("code")
        };
        assert_eq!(text, "fn main() {}\n\n  // done");
        assert_eq!(code.as_ref().map(|code| code.language), Some("Rust"));
        assert_eq!(
            page.blocks[1],
            Block::Code {
                text: "plain".into(),
                code: None
            }
        );
    }

    #[test]
    fn a_table_has_a_head_and_rows() {
        let page = page("| name | size |\n|:--|--:|\n| a.txt | 1 |\n| b.txt | 2 |\n");
        assert_eq!(
            page.blocks,
            [Block::Table {
                align: vec![Align::Left, Align::Right],
                head: vec![vec![plain("name")], vec![plain("size")]],
                rows: vec![
                    vec![vec![plain("a.txt")], vec![plain("1")]],
                    vec![vec![plain("b.txt")], vec![plain("2")]],
                ],
            }]
        );
    }

    #[test]
    fn quotes_and_pictures_are_read() {
        let page =
            page("> [!NOTE]\n> Mind this.\n\n[![logo](img/logo.png)](https://example.org)\n");
        let strong = Style {
            strong: true,
            ..Style::default()
        };
        assert_eq!(
            page.blocks,
            [
                Block::Quote(vec![
                    Block::Paragraph(vec![styled("Note", strong)]),
                    Block::Paragraph(vec![plain("Mind this.")]),
                ]),
                Block::Paragraph(vec![Inline::Image {
                    source: "img/logo.png".into(),
                    words: "logo".into(),
                    link: Some("https://example.org".into()),
                }]),
            ]
        );
    }

    #[test]
    fn html_in_a_file_is_shown_as_its_text_and_pictures() {
        let page = page(
            "<p align=\"center\">\n  <img src=\"a.png\" alt=\"A &amp; B\" width=\"40\">\n  <!-- hidden -->\n  <a href=\"docs/x.md\">the docs</a><br>\n  plain &lt;words&gt;\n</p>\n",
        );
        assert_eq!(
            page.blocks,
            [Block::Paragraph(vec![
                Inline::Image {
                    source: "a.png".into(),
                    words: "A & B".into(),
                    link: None,
                },
                plain(" "),
                linked("the docs", "docs/x.md"),
                Inline::Break,
                plain(" plain <words>"),
            ])]
        );
    }

    #[test]
    fn two_headings_of_the_same_words_have_two_anchors() {
        let page = page("## Set up!\n\n## Set up!\n\n## Größe & more_things\n");
        let anchors: Vec<_> = (page.blocks.iter())
            .map(|block| match block {
                Block::Heading { anchor, .. } => anchor.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(anchors, ["set-up", "set-up-1", "größe--more_things"]);
    }

    #[test]
    fn what_a_file_says_about_itself_is_a_block_of_code() {
        let page = page("---\ntitle: Notes\n---\n\nText.\n");
        let Block::Code { text, code } = &page.blocks[0] else {
            panic!("code: {page:?}")
        };
        assert_eq!(text, "title: Notes");
        assert_eq!(code.as_ref().map(|code| code.language), Some("YAML"));
    }

    #[test]
    fn a_link_leads_to_the_web_a_file_or_a_heading() {
        let of = Path::new("/home/anna/notes/index.md");
        let file = |path: &str, anchor: Option<&str>| Target::File {
            path: path.into(),
            anchor: anchor.map(str::to_owned),
        };
        assert_eq!(
            target(of, "https://example.org/a#b"),
            Target::Web("https://example.org/a#b".into())
        );
        assert_eq!(
            target(of, "mailto:anna@example.org"),
            Target::Web("mailto:anna@example.org".into())
        );
        assert_eq!(target(of, "#Set-up"), Target::Anchor("set-up".into()));
        assert_eq!(
            target(of, "other.md"),
            file("/home/anna/notes/other.md", None)
        );
        assert_eq!(
            target(of, "./sub/My%20file.md#the-end"),
            file("/home/anna/notes/sub/My file.md", Some("the-end"))
        );
        assert_eq!(
            target(of, "../../ben/x.md?raw=1"),
            file("/home/ben/x.md", None)
        );
        assert_eq!(target(of, "../../../../x.md"), file("/x.md", None));
        assert_eq!(target(of, "/etc/hosts"), file("/etc/hosts", None));
        assert_eq!(target(of, "file:///etc/hosts"), file("/etc/hosts", None));
        // A file in an archive, and one on a server.
        assert_eq!(
            target(Path::new("/home/anna/box.zip/docs/a.md"), "../b.md"),
            file("/home/anna/box.zip/b.md", None)
        );
        assert_eq!(
            target(Path::new("sftp://anna@nas/srv/docs/a.md"), "b.md"),
            file("sftp://anna@nas/srv/docs/b.md", None)
        );
    }
}
