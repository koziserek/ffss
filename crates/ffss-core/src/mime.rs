//! The type of a file as the desktops of Linux name it: `image/png`,
//! `text/x-python`, `inode/directory`.
//!
//! A desktop keeps what it knows of types in the folders `mime` of its
//! data folders (`/usr/share/mime`, `~/.local/share/mime`), as files of
//! text that every program may read. Four of them are read here:
//! `globs2` (the names a type has, such as `*.png`, each with a weight),
//! `magic` (the bytes a file of a type starts with), `subclasses` (a type
//! that is also another: a Python file is a text file) and `aliases`
//! (another name for a type). The actions and the programs a desktop has
//! for a file are listed by type, which is what this is for: see
//! [`crate::offers`].
//!
//! A file's type is asked of its name first, and of its first bytes only
//! when no name says it: reading a file costs more than looking at its
//! name. A file that nothing knows is `text/plain` when its start reads
//! as text and `application/octet-stream` otherwise.
//!
//! Written from the shared MIME-info specification of freedesktop.org.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The type of a folder.
pub const FOLDER: &str = "inode/directory";
/// The type of a file that nothing is known about.
pub const UNKNOWN: &str = "application/octet-stream";
pub const TEXT: &str = "text/plain";

/// The most of a file that is read to tell its type.
const HEAD: usize = 64 * 1024;

/// A name that a type has.
#[derive(Debug, Clone)]
struct Glob {
    weight: u32,
    mime: String,
    /// The pattern as it is written.
    pattern: String,
    /// The case of letters counts.
    exact: bool,
}

impl Glob {
    /// How long the pattern is: of two that match, the longer one wins.
    fn len(&self) -> usize {
        self.pattern.len()
    }
}

/// One line of `magic`: bytes that are looked for at a place in a file,
/// and the lines of which one more has to be found there too.
#[derive(Debug, Clone, Default)]
struct Rule {
    start: usize,
    value: Vec<u8>,
    mask: Option<Vec<u8>>,
    /// How many places after `start` the bytes may be at.
    range: usize,
    more: Vec<Rule>,
}

/// What the desktop knows of types. See the module.
#[derive(Debug, Default)]
pub struct Types {
    /// Whole names (`makefile`), in lower case.
    names: HashMap<String, Vec<Glob>>,
    /// The ends of names (`.png` of `*.png`), in lower case.
    ends: HashMap<String, Vec<Glob>>,
    /// Patterns that are neither, as they are written.
    shapes: Vec<Glob>,
    /// The types whose bytes are known, the ones to try first at the
    /// front.
    magic: Vec<(u32, String, Vec<Rule>)>,
    parents: HashMap<String, Vec<String>>,
    aliases: HashMap<String, String>,
}

impl Types {
    /// Reads the types of the folders `dirs`, each the `mime` folder of
    /// a data folder. A folder or a file that is not there is passed
    /// over: a machine without a desktop has none, and every file is
    /// then text or unknown.
    pub fn read(dirs: &[PathBuf]) -> Types {
        let mut types = Types::default();
        for dir in dirs {
            if let Ok(text) = fs::read_to_string(dir.join("globs2")) {
                text.lines().for_each(|line| types.glob(line));
            }
            if let Ok(bytes) = fs::read(dir.join("magic")) {
                types.magic.extend(magic(&bytes));
            }
            for (file, parents) in [("subclasses", true), ("aliases", false)] {
                let Ok(text) = fs::read_to_string(dir.join(file)) else {
                    continue;
                };
                for line in text.lines() {
                    let mut words = line.split_whitespace();
                    let (Some(a), Some(b)) = (words.next(), words.next()) else {
                        continue;
                    };
                    match parents {
                        true => {
                            let of = types.parents.entry(a.to_owned()).or_default();
                            if !of.iter().any(|p| p == b) {
                                of.push(b.to_owned());
                            }
                        }
                        false => {
                            types.aliases.insert(a.to_owned(), b.to_owned());
                        }
                    }
                }
            }
        }
        types.magic.sort_by_key(|m| std::cmp::Reverse(m.0));
        types
    }

    /// Takes in one line of `globs2`: `weight:type:pattern`, and `:cs`
    /// after it when the case of letters counts.
    fn glob(&mut self, line: &str) {
        if line.starts_with('#') {
            return;
        }
        let mut parts = line.splitn(3, ':');
        let (Some(weight), Some(mime), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            return;
        };
        let Ok(weight) = weight.parse() else { return };
        // What follows the pattern is a list of flags, of which only
        // `cs` is known. A pattern may hold a colon of its own.
        let (pattern, exact) = match rest.strip_suffix(":cs") {
            Some(pattern) => (pattern, true),
            None => (rest, false),
        };
        if pattern.is_empty() || pattern == "__NOGLOBS__" {
            return;
        }
        let glob = Glob {
            weight,
            mime: mime.to_owned(),
            pattern: pattern.to_owned(),
            exact,
        };
        let special = |text: &str| text.contains(['*', '?', '[']);
        if !special(pattern) {
            let of = self.names.entry(pattern.to_lowercase()).or_default();
            of.push(glob);
        } else if let Some(end) = pattern.strip_prefix('*')
            && !special(end)
        {
            self.ends.entry(end.to_lowercase()).or_default().push(glob);
        } else {
            self.shapes.push(glob);
        }
    }

    /// The type that the name `name` says, if a pattern knows it. Of
    /// several patterns the one with the most weight says it, and of
    /// those the longest: `notes.tar.gz` is a packed archive, not only a
    /// packed file.
    pub fn of_name(&self, name: &str) -> Option<&str> {
        let lower = name.to_lowercase();
        let mut best: Option<&Glob> = None;
        let mut matching = Vec::new();
        // The patterns are found in lower case. One whose case counts
        // is held against the name once more, as both were written.
        for glob in self.names.get(&lower).into_iter().flatten() {
            if !glob.exact || glob.pattern == name {
                matching.push(glob);
            }
        }
        // Every end of the name, but not the whole of it.
        for (at, _) in lower.char_indices().skip(1) {
            for glob in self.ends.get(&lower[at..]).into_iter().flatten() {
                if !glob.exact || name.ends_with(&glob.pattern[1..]) {
                    matching.push(glob);
                }
            }
        }
        for glob in &self.shapes {
            let found = match glob.exact {
                true => has_shape(name, &glob.pattern),
                false => has_shape(&lower, &glob.pattern.to_lowercase()),
            };
            if found {
                matching.push(glob);
            }
        }
        for glob in matching {
            if best.is_none_or(|b| (glob.weight, glob.len()) > (b.weight, b.len())) {
                best = Some(glob);
            }
        }
        best.map(|glob| glob.mime.as_str())
    }

    /// The type of the file at `path`: of a folder [`FOLDER`], of a file
    /// what its name says, or else what its first bytes say. A link is
    /// what it leads to. This asks the disk.
    pub fn of(&self, path: &Path) -> String {
        let Ok(meta) = fs::metadata(path) else {
            // A link that leads nowhere, or a file that went.
            let name = path.file_name().map(|n| n.to_string_lossy());
            let named = name.and_then(|n| self.of_name(&n).map(str::to_owned));
            return named.unwrap_or_else(|| UNKNOWN.to_owned());
        };
        if meta.is_dir() {
            return FOLDER.to_owned();
        }
        if !meta.is_file() {
            // A pipe or a device: reading it could wait for ever.
            return special(&meta).to_owned();
        }
        if let Some(name) = path.file_name()
            && let Some(mime) = self.of_name(&name.to_string_lossy())
        {
            return mime.to_owned();
        }
        if meta.len() == 0 {
            return "application/x-zerosize".to_owned();
        }
        let mut head = Vec::new();
        let read = fs::File::open(path).and_then(|f| f.take(HEAD as u64).read_to_end(&mut head));
        match read {
            Ok(_) => self.of_bytes(&head).to_owned(),
            Err(_) => UNKNOWN.to_owned(),
        }
    }

    /// The type of a file that starts with `head`, by its bytes alone.
    pub fn of_bytes(&self, head: &[u8]) -> &str {
        let known = (self.magic.iter())
            .find(|(_, _, rules)| rules.iter().any(|rule| rule.found(head)))
            .map(|(_, mime, _)| mime.as_str());
        known.unwrap_or(match is_text(head) {
            true => TEXT,
            false => UNKNOWN,
        })
    }

    /// The name a type is listed under: `mime` itself, unless it is
    /// another name for a type.
    pub fn listed<'a>(&'a self, mime: &'a str) -> &'a str {
        self.aliases.get(mime).map_or(mime, String::as_str)
    }

    /// `mime` and every type it also is, the nearest first: a Python
    /// file is `text/x-python`, then `text/plain`, then
    /// `application/octet-stream`. Every text type is plain text, and
    /// everything but a folder or a device is a run of bytes, also where
    /// no file says so.
    pub fn line(&self, mime: &str) -> Vec<String> {
        let first = self.listed(mime).to_owned();
        let mut seen: HashSet<String> = HashSet::from([first.clone()]);
        let mut line = vec![first];
        let mut at = 0;
        while at < line.len() {
            let mime = line[at].clone();
            at += 1;
            let mut parents: Vec<String> = (self.parents.get(&mime))
                .map(|p| p.iter().map(|p| self.listed(p).to_owned()).collect())
                .unwrap_or_default();
            if mime.starts_with("text/") && mime != TEXT {
                parents.push(TEXT.to_owned());
            }
            for parent in parents {
                if seen.insert(parent.clone()) {
                    line.push(parent);
                }
            }
        }
        if !line[0].starts_with("inode/") && seen.insert(UNKNOWN.to_owned()) {
            line.push(UNKNOWN.to_owned());
        }
        line
    }
}

/// The type that the end of `name` is known for everywhere, for a
/// machine whose desktop has no tables of types, and for none at all
/// (macOS, Windows): the common kinds of file only, by what follows the
/// last dot. The names of the types are the ones the desktops of Linux
/// use.
pub fn usual(name: &str) -> Option<&'static str> {
    let (_, end) = name.rsplit_once('.')?;
    let end = end.to_lowercase();
    USUAL
        .binary_search_by(|(known, _)| (*known).cmp(end.as_str()))
        .ok()
        .map(|at| USUAL[at].1)
}

/// The ends of names [`usual`] knows, in the order of the alphabet.
const USUAL: &[(&str, &str)] = &[
    ("7z", "application/x-7z-compressed"),
    ("aac", "audio/aac"),
    ("avi", "video/x-msvideo"),
    ("avif", "image/avif"),
    ("bat", "application/x-bat"),
    ("bmp", "image/bmp"),
    ("bz2", "application/x-bzip2"),
    ("c", "text/x-csrc"),
    ("cc", "text/x-c++src"),
    ("conf", "text/plain"),
    ("cpp", "text/x-c++src"),
    ("cs", "text/x-csharp"),
    ("css", "text/css"),
    ("csv", "text/csv"),
    ("deb", "application/vnd.debian.binary-package"),
    ("dmg", "application/x-apple-diskimage"),
    ("doc", "application/msword"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    ("epub", "application/epub+zip"),
    ("exe", "application/x-ms-dos-executable"),
    ("flac", "audio/flac"),
    ("gif", "image/gif"),
    ("go", "text/x-go"),
    ("gz", "application/gzip"),
    ("h", "text/x-chdr"),
    ("heic", "image/heic"),
    ("hpp", "text/x-c++hdr"),
    ("htm", "text/html"),
    ("html", "text/html"),
    ("ico", "image/vnd.microsoft.icon"),
    ("ini", "text/plain"),
    ("iso", "application/x-cd-image"),
    ("java", "text/x-java"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("js", "text/javascript"),
    ("json", "application/json"),
    ("jxl", "image/jxl"),
    ("kt", "text/x-kotlin"),
    ("log", "text/x-log"),
    ("lua", "text/x-lua"),
    ("m4a", "audio/mp4"),
    ("m4v", "video/mp4"),
    ("md", "text/markdown"),
    ("mkv", "video/x-matroska"),
    ("mov", "video/quicktime"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("mpeg", "video/mpeg"),
    ("mpg", "video/mpeg"),
    ("msi", "application/x-msi"),
    ("odp", "application/vnd.oasis.opendocument.presentation"),
    ("ods", "application/vnd.oasis.opendocument.spreadsheet"),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("oga", "audio/ogg"),
    ("ogg", "audio/ogg"),
    ("ogv", "video/ogg"),
    ("opus", "audio/ogg"),
    ("otf", "font/otf"),
    ("pdf", "application/pdf"),
    ("php", "application/x-php"),
    ("pl", "application/x-perl"),
    ("png", "image/png"),
    ("ppt", "application/vnd.ms-powerpoint"),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("ps1", "application/x-powershell"),
    ("py", "text/x-python"),
    ("rar", "application/vnd.rar"),
    ("rb", "application/x-ruby"),
    ("rpm", "application/x-rpm"),
    ("rs", "text/rust"),
    ("rtf", "application/rtf"),
    ("sh", "application/x-shellscript"),
    ("sql", "application/sql"),
    ("svg", "image/svg+xml"),
    ("swift", "text/x-swift"),
    ("tar", "application/x-tar"),
    ("tgz", "application/x-compressed-tar"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("toml", "application/toml"),
    ("ts", "text/x-typescript"),
    ("tsv", "text/tab-separated-values"),
    ("ttf", "font/ttf"),
    ("txt", "text/plain"),
    ("wav", "audio/x-wav"),
    ("webm", "video/webm"),
    ("webp", "image/webp"),
    ("wma", "audio/x-ms-wma"),
    ("wmv", "video/x-ms-wmv"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("xls", "application/vnd.ms-excel"),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("xml", "application/xml"),
    ("xz", "application/x-xz"),
    ("yaml", "application/yaml"),
    ("yml", "application/yaml"),
    ("zip", "application/zip"),
    ("zst", "application/zstd"),
];

/// The type of something that is neither a file nor a folder.
fn special(meta: &fs::Metadata) -> &'static str {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let kind = meta.file_type();
        if kind.is_fifo() {
            return "inode/fifo";
        } else if kind.is_socket() {
            return "inode/socket";
        } else if kind.is_char_device() {
            return "inode/chardevice";
        } else if kind.is_block_device() {
            return "inode/blockdevice";
        }
    }
    let _ = meta;
    UNKNOWN
}

/// Whether the start of a file reads as text: it has none of the bytes
/// that only a program writes. A file with nothing in it does.
fn is_text(head: &[u8]) -> bool {
    // As the specification has it, the first bytes are looked at only.
    let head = &head[..head.len().min(128)];
    !(head.iter()).any(|b| *b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b))
}

/// Whether all of `name` has the `shape`, in which `*` is any run of
/// characters, `?` one character and `[a-z]` one of those between the
/// brackets (`[!a-z]`: one that is not).
fn has_shape(name: &str, shape: &str) -> bool {
    let (name, shape): (Vec<char>, Vec<char>) = (name.chars().collect(), shape.chars().collect());
    shaped(&name, &shape)
}

fn shaped(name: &[char], shape: &[char]) -> bool {
    let Some(first) = shape.first() else {
        return name.is_empty();
    };
    match first {
        '*' => (0..=name.len()).any(|skip| shaped(&name[skip..], &shape[1..])),
        '?' => !name.is_empty() && shaped(&name[1..], &shape[1..]),
        '[' => {
            // Without its closing bracket it is a character like any.
            let Some(close) = shape[2.min(shape.len())..].iter().position(|c| *c == ']') else {
                return name.first() == Some(&'[') && shaped(&name[1..], &shape[1..]);
            };
            let Some(c) = name.first() else { return false };
            let set = &shape[1..close + 2];
            let (not, set) = match set.first() {
                Some('!' | '^') => (true, &set[1..]),
                _ => (false, set),
            };
            let mut among = false;
            let mut i = 0;
            while i < set.len() {
                if i + 2 < set.len() && set[i + 1] == '-' {
                    among |= (set[i]..=set[i + 2]).contains(c);
                    i += 3;
                } else {
                    among |= set[i] == *c;
                    i += 1;
                }
            }
            among != not && shaped(&name[1..], &shape[close + 3..])
        }
        c => name.first() == Some(c) && shaped(&name[1..], &shape[1..]),
    }
}

impl Rule {
    /// Whether a file that starts with `head` has the bytes of this
    /// line, and those of one of the lines under it if it has any.
    fn found(&self, head: &[u8]) -> bool {
        let here = (self.start..=self.start + self.range).any(|at| {
            let Some(held) = head.get(at..at + self.value.len()) else {
                return false;
            };
            match &self.mask {
                None => held == self.value,
                Some(mask) => (held.iter().zip(&self.value).zip(mask))
                    .all(|((held, value), mask)| held & mask == value & mask),
            }
        });
        here && (self.more.is_empty() || self.more.iter().any(|rule| rule.found(head)))
    }
}

/// Reads a `magic` file: for each type the weight it is tried with and
/// its lines. A file that is cut short or not such a file gives what was
/// read up to there.
///
/// After the heading `MIME-Magic\0\n`, a type starts with
/// `[weight:type]\n`, and each of its lines is
/// `[indent]>start=` then two bytes that say how long the value is, the
/// value, and after it `&mask`, `~word-size` and `+range`, each only
/// when it is needed, up to `\n`. A line with a deeper indent belongs to
/// the last one above it that is one less deep.
fn magic(bytes: &[u8]) -> Vec<(u32, String, Vec<Rule>)> {
    let mut types = Vec::new();
    let Some(mut rest) = bytes.strip_prefix(b"MIME-Magic\0\n") else {
        return types;
    };
    // Reads a number written in digits from the front of `rest`.
    fn number(rest: &mut &[u8]) -> usize {
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        let text = std::str::from_utf8(&rest[..digits]).unwrap_or_default();
        *rest = &rest[digits..];
        text.parse().unwrap_or(0)
    }
    while let Some(line) = rest.strip_prefix(b"[") {
        let Some(end) = line.iter().position(|b| *b == b'\n') else {
            break;
        };
        let heading = String::from_utf8_lossy(&line[..end]);
        rest = &line[end + 1..];
        let (weight, mime) = (heading.trim_end_matches(']').split_once(':')).unwrap_or(("0", ""));
        let (weight, mime) = (weight.parse().unwrap_or(0), mime.to_owned());
        // The lines of the type as they come, each with how deep it is.
        let mut lines: Vec<(usize, Rule)> = Vec::new();
        let mut whole = true;
        while !rest.is_empty() && rest[0] != b'[' {
            let indent = number(&mut rest);
            let Some(after) = rest.strip_prefix(b">") else {
                whole = false;
                break;
            };
            rest = after;
            let start = number(&mut rest);
            let Some(after) = rest.strip_prefix(b"=") else {
                whole = false;
                break;
            };
            let Some(len) = after.get(..2) else {
                whole = false;
                break;
            };
            let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
            let Some(value) = after.get(2..2 + len) else {
                whole = false;
                break;
            };
            rest = &after[2 + len..];
            let mut rule = Rule {
                start,
                value: value.to_vec(),
                ..Rule::default()
            };
            if let Some(after) = rest.strip_prefix(b"&") {
                let Some(mask) = after.get(..len) else {
                    whole = false;
                    break;
                };
                rule.mask = Some(mask.to_vec());
                rest = &after[len..];
            }
            let mut word = 1;
            if let Some(after) = rest.strip_prefix(b"~") {
                rest = after;
                word = number(&mut rest);
            }
            if let Some(after) = rest.strip_prefix(b"+") {
                rest = after;
                // A range of 1 is the one place `start`.
                rule.range = number(&mut rest).saturating_sub(1);
            }
            // The value is written with the high byte of a word first.
            // Where the machine has the low byte first, so has the file.
            if word > 1 && cfg!(target_endian = "little") && len.is_multiple_of(word) {
                rule.value.chunks_mut(word).for_each(<[u8]>::reverse);
                if let Some(mask) = &mut rule.mask {
                    mask.chunks_mut(word).for_each(<[u8]>::reverse);
                }
            }
            // What a later version adds to a line is passed over.
            match rest.iter().position(|b| *b == b'\n') {
                Some(end) => rest = &rest[end + 1..],
                None => rest = &[],
            }
            // A place past what is read of a file can never be looked at.
            if rule.start + rule.value.len() <= HEAD {
                rule.range = rule.range.min(HEAD - rule.start - rule.value.len());
            }
            lines.push((indent, rule));
        }
        types.push((weight, mime, tree(lines)));
        if !whole {
            break;
        }
    }
    types
}

/// The lines of a type as a tree: each under the last line before it
/// that is one less deep.
fn tree(lines: Vec<(usize, Rule)>) -> Vec<Rule> {
    // The lines that still take lines under them, the deepest last.
    let mut open: Vec<(usize, Rule)> = Vec::new();
    let mut roots = Vec::new();
    // Closes the lines that are as deep as `indent` or deeper: each goes
    // under the one before it.
    fn close(open: &mut Vec<(usize, Rule)>, roots: &mut Vec<Rule>, indent: usize) {
        while open.last().is_some_and(|(depth, _)| *depth >= indent) {
            let (_, rule) = open.pop().expect("there is a last one");
            match open.last_mut() {
                Some((_, above)) => above.more.push(rule),
                None => roots.push(rule),
            }
        }
    }
    for (indent, rule) in lines {
        close(&mut open, &mut roots, indent);
        open.push((indent, rule));
    }
    close(&mut open, &mut roots, 0);
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `mime` folder with a few types in it.
    fn sample() -> (tempfile::TempDir, Types) {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        fs::write(
            at.join("globs2"),
            "# made for a test\n\
             50:image/png:*.png\n\
             50:text/x-python:*.py\n\
             50:application/gzip:*.gz\n\
             50:application/x-compressed-tar:*.tar.gz\n\
             50:text/x-makefile:makefile\n\
             50:text/x-csrc:*.c:cs\n\
             50:text/x-c++src:*.C:cs\n\
             50:application/x-troff-man:*.[1-9]\n\
             40:text/x-low:*.both\n\
             60:text/x-high:*.both\n\
             50:text/x-readme:README*\n",
        )
        .unwrap();
        fs::write(
            at.join("subclasses"),
            "application/x-compressed-tar application/gzip\n\
             image/svg+xml application/xml\n\
             application/xml text/plain\n",
        )
        .unwrap();
        fs::write(at.join("aliases"), "application/x-gzip application/gzip\n").unwrap();
        let mut magic: Vec<u8> = b"MIME-Magic\0\n".to_vec();
        // A PNG file starts with these eight bytes.
        magic.extend(b"[50:image/png]\n>0=\0\x08\x89PNG\r\n\x1a\n\n");
        // A script: `#!` and, a little after it, `sh` within a range.
        magic.extend(b"[50:application/x-shellscript]\n>0=\0\x02#!\n1>2=\0\x02sh+16\n");
        // The mask leaves the case of the letters out.
        magic.extend(b"[40:text/x-shout]\n>0=\0\x02HI&\xdf\xdf\n");
        fs::write(at.join("magic"), magic).unwrap();
        let types = Types::read(&[at.to_owned()]);
        (dir, types)
    }

    #[test]
    fn a_name_says_the_type() {
        let (_dir, types) = sample();
        assert_eq!(types.of_name("beach.png"), Some("image/png"));
        assert_eq!(types.of_name("BEACH.PNG"), Some("image/png"));
        assert_eq!(types.of_name("Makefile"), Some("text/x-makefile"));
        assert_eq!(types.of_name("ls.1"), Some("application/x-troff-man"));
        assert_eq!(types.of_name("README.first"), Some("text/x-readme"));
        assert_eq!(types.of_name("beach"), None);
        assert_eq!(types.of_name(".png"), None);
    }

    #[test]
    fn the_longest_pattern_and_the_most_weight_win() {
        let (_dir, types) = sample();
        assert_eq!(types.of_name("a.gz"), Some("application/gzip"));
        let packed = Some("application/x-compressed-tar");
        assert_eq!(types.of_name("a.tar.gz"), packed);
        assert_eq!(types.of_name("a.both"), Some("text/x-high"));
    }

    #[test]
    fn the_case_counts_where_a_pattern_says_so() {
        let (_dir, types) = sample();
        assert_eq!(types.of_name("main.c"), Some("text/x-csrc"));
        assert_eq!(types.of_name("main.C"), Some("text/x-c++src"));
    }

    #[test]
    fn the_first_bytes_say_the_type_of_a_file_no_name_knows() {
        let (dir, types) = sample();
        let at = dir.path();
        fs::write(at.join("picture"), b"\x89PNG\r\n\x1a\n and more").unwrap();
        fs::write(at.join("script"), "#!/usr/bin/env sh\necho hi\n").unwrap();
        fs::write(at.join("perl"), "#!/usr/bin/perl\n").unwrap();
        fs::write(at.join("letter"), "Dear Anna,\n").unwrap();
        fs::write(at.join("bytes"), [0u8, 1, 2, 3]).unwrap();
        fs::write(at.join("empty"), "").unwrap();
        fs::write(at.join("quiet"), "hi there").unwrap();
        // The name is asked before the bytes.
        fs::write(at.join("not-a-picture.py"), b"\x89PNG\r\n\x1a\n").unwrap();
        fs::create_dir(at.join("folder.png")).unwrap();
        let of = |name: &str| types.of(&at.join(name));
        assert_eq!(of("picture"), "image/png");
        assert_eq!(of("script"), "application/x-shellscript");
        assert_eq!(of("perl"), "text/plain");
        assert_eq!(of("letter"), "text/plain");
        assert_eq!(of("bytes"), UNKNOWN);
        assert_eq!(of("empty"), "application/x-zerosize");
        assert_eq!(of("quiet"), "text/x-shout");
        assert_eq!(of("not-a-picture.py"), "text/x-python");
        assert_eq!(of("folder.png"), FOLDER);
        assert_eq!(of("gone.png"), "image/png");
        assert_eq!(of("gone"), UNKNOWN);
    }

    #[test]
    fn a_type_is_also_the_types_above_it() {
        let (_dir, types) = sample();
        assert_eq!(
            types.line("text/x-python"),
            ["text/x-python", "text/plain", UNKNOWN]
        );
        assert_eq!(
            types.line("image/svg+xml"),
            ["image/svg+xml", "application/xml", "text/plain", UNKNOWN]
        );
        // Another name for a type is the type.
        assert_eq!(
            types.line("application/x-gzip"),
            ["application/gzip", UNKNOWN]
        );
        assert_eq!(types.line(FOLDER), [FOLDER]);
        assert_eq!(types.line(UNKNOWN), [UNKNOWN]);
    }

    #[test]
    fn without_a_desktop_a_file_is_text_or_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let types = Types::read(&[dir.path().join("mime")]);
        fs::write(dir.path().join("a.png"), "not known here").unwrap();
        assert_eq!(types.of(&dir.path().join("a.png")), "text/plain");
        assert_eq!(types.of(dir.path()), FOLDER);
    }

    #[test]
    fn a_magic_file_cut_short_is_read_up_to_there() {
        assert!(magic(b"not one").is_empty());
        let types = magic(b"MIME-Magic\0\n[50:a/b]\n>0=\0\x02ab\n[50:c/d]\n>0=\0\x09ab");
        assert_eq!(types.len(), 2);
        assert_eq!(types[0].2.len(), 1);
        assert!(types[1].2.is_empty());
    }

    /// The types of this machine, where it has them: the files a real
    /// desktop wrote are read whole and say what they are known to say.
    #[test]
    fn the_types_of_this_machine_are_read() {
        let dir = PathBuf::from("/usr/share/mime");
        if !dir.join("globs2").exists() || !dir.join("magic").exists() {
            return;
        }
        let types = Types::read(&[dir]);
        assert_eq!(types.of_name("a.png"), Some("image/png"));
        assert_eq!(
            types.of_name("a.tar.gz"),
            Some("application/x-compressed-tar")
        );
        assert_eq!(
            types.of_bytes(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
            "image/png"
        );
        assert_eq!(types.of_bytes(b"%PDF-1.7\n"), "application/pdf");
        assert!(
            types
                .line("text/x-python")
                .contains(&"text/plain".to_owned())
        );
    }

    #[test]
    fn the_usual_ends_of_names_say_a_type_without_a_desktop() {
        assert_eq!(usual("Beach.JPG"), Some("image/jpeg"));
        assert_eq!(usual("notes.tar.gz"), Some("application/gzip"));
        assert_eq!(usual("README"), None);
        assert_eq!(usual("odd.zzz"), None);
        // The ends are looked up in halves, which needs them in order.
        assert!(USUAL.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }
}
