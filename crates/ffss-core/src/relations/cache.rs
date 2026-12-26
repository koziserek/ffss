//! What was read from each file of a source, kept on the disk between
//! runs, so that only the files that changed since are read again.
//!
//! - **What a file says** ([`Said`]) is kept as the readers give it:
//!   the things in it ([`Piece`]), with their tags and the links as
//!   written. A name that is more than a plain tag says which list of
//!   the source it is of ([`Label`], [`Facet`]): a person, an album, a
//!   category, or a tag under others. The graph is put together from these each time
//!   (`relations.rs`), which takes a moment; reading the files is what
//!   takes long.
//! - **A file is taken as unchanged** while its size and the time it
//!   was last written are what they were ([`Mark`]). A library of photos
//!   is also changed when its log (`-wal`) is.
//! - **One file for each source**, in the folder the system has for
//!   what a program can make again, named by the kind and the path of
//!   the source. It is written by way of a file beside it, so that one
//!   half written is never read, and one that cannot be read is as if
//!   there were none: it is only ever a copy of what the sources say.
//! - **What is written inside a thing is kept too** (`Piece::text`):
//!   the body of a note, a description, a caption, the words of a
//!   highlight, for the search of the Relations pane. So the file of a
//!   vault holds about what the notes say, packed. [`clear`] takes all
//!   that is kept away.
//! - **Nothing is kept until [`set_root`] says where**, which only the
//!   app's `main.rs` does: a test reads its sources each time.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::{NodeKind, SourceKind};

/// The version of what is kept. A file of another is not read.
const VERSION: u32 = 4;

/// Which list of a source a name is of.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub enum Facet {
    /// A tag or a keyword.
    #[default]
    Tag,
    /// Someone in a photo.
    Person,
    /// An album a photo is in.
    Album,
    /// A category of an event.
    Category,
}

impl Facet {
    pub const ALL: [Facet; 4] = [Facet::Tag, Facet::Person, Facet::Album, Facet::Category];

    /// What the list of such names is called.
    pub fn label(self) -> &'static str {
        match self {
            Facet::Tag => "Tags",
            Facet::Person => "People",
            Facet::Album => "Albums",
            Facet::Category => "Categories",
        }
    }
}

/// What a name of [`Piece::tags`] is, where it is more than a tag by
/// itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// As in [`Piece::tags`], whatever its case.
    pub name: String,
    pub facet: Facet,
    /// The names it lies under in its source, with `/` after each:
    /// `People/` for digiKam's tag Anna under People. Empty for most.
    #[serde(default)]
    pub under: String,
}

/// One thing a file holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub kind: NodeKind,
    /// What tells it from every other node (see `Node::key`).
    pub key: String,
    pub title: String,
    /// The file it is, where that is not the file read: a photo of a
    /// library.
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub at: Option<i64>,
    #[serde(default)]
    pub end: Option<i64>,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// What those of the tags are that are more than a tag by itself.
    /// A name that is in two lists of its source is here twice.
    #[serde(default)]
    pub lists: Vec<Label>,
    /// The piece of the same file this one lies in, by its place: a
    /// highlight in its PDF file.
    #[serde(default)]
    pub within: Option<usize>,
    /// What it links to, as written (`notes.rs`).
    #[serde(default)]
    pub links: Vec<String>,
    /// The names of the person it stands for, the one it is called by
    /// first: a note of a person (`notes.rs`). What links to it carries
    /// that name.
    #[serde(default)]
    pub stands: Vec<String>,
    /// What is written inside it, for a search (`search.rs`): the body
    /// of a note, the description of an event, what was typed with a
    /// highlight and the words it marks, the caption of a photo. Cut
    /// to `search::LONGEST`.
    #[serde(default, skip_serializing_if = "str::is_empty")]
    pub text: std::sync::Arc<str>,
}

impl Piece {
    pub fn new(kind: NodeKind, key: String, title: String) -> Piece {
        Piece {
            kind,
            key,
            title,
            path: None,
            at: None,
            end: None,
            detail: String::new(),
            tags: Vec::new(),
            lists: Vec::new(),
            within: None,
            links: Vec::new(),
            stands: Vec::new(),
            text: Default::default(),
        }
    }
}

impl Piece {
    /// Notes that the tag `name` is of the list `facet`, under `under`,
    /// and gives the piece the tag where it has it not.
    pub fn list(&mut self, name: &str, facet: Facet, under: &str) {
        let name = name.trim();
        if !(self.tags.iter()).any(|tag| tag.to_lowercase() == name.to_lowercase())
            && !name.is_empty()
        {
            self.tags.push(name.to_owned());
        }
        let had = (self.lists.iter()).any(|l| {
            l.facet == facet && l.under == under && l.name.to_lowercase() == name.to_lowercase()
        });
        if !had && !name.is_empty() {
            self.lists.push(Label {
                name: name.to_owned(),
                facet,
                under: under.to_owned(),
            });
        }
    }

    /// The lists the tag `name` is of: a plain tag where nothing else
    /// was noted.
    pub fn lists_of(&self, name: &str) -> Vec<(Facet, &str)> {
        let found: Vec<(Facet, &str)> = (self.lists.iter())
            .filter(|l| l.name.to_lowercase() == name.to_lowercase())
            .map(|l| (l.facet, l.under.as_str()))
            .collect();
        match found.is_empty() {
            true => vec![(Facet::Tag, "")],
            false => found,
        }
    }
}

/// What one file says.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub pieces: Vec<Piece>,
    /// What went wrong reading it, for the list of problems.
    #[serde(default)]
    pub problem: Option<String>,
}

impl Said {
    pub fn problem(problem: String) -> Said {
        Said {
            pieces: Vec::new(),
            problem: Some(problem),
        }
    }
}

/// What tells whether a file changed: its size and when it was last
/// written, in nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub size: u64,
    pub written: i128,
}

impl Mark {
    /// The mark of the file at `path`, and of its log for a library.
    pub fn of(path: &Path, kind: SourceKind) -> Option<Mark> {
        let one = |path: &Path| -> Option<Mark> {
            let meta = std::fs::metadata(path).ok()?;
            let written = (meta.modified().ok()?)
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as i128);
            Some(Mark {
                size: meta.len(),
                written,
            })
        };
        let mut mark = one(path)?;
        // A database's log holds changes that are not in it yet.
        let _ = kind;
        if let Some(log) = one(Path::new(&format!("{}-wal", path.display()))) {
            mark.size = mark.size.wrapping_add(log.size);
            mark.written = mark.written.max(log.written);
        }
        Some(mark)
    }
}

/// What is kept of one source.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Kept {
    version: u32,
    /// Each file read, by its path, with its mark when it was read.
    files: HashMap<PathBuf, (Mark, Said)>,
    #[serde(skip)]
    changed: bool,
}

impl Kept {
    /// What file `path` said, while it is unchanged since.
    pub fn said(&self, path: &Path, mark: Mark) -> Option<&Said> {
        match self.files.get(path) {
            Some((kept, said)) if *kept == mark => Some(said),
            _ => None,
        }
    }

    pub fn keep(&mut self, path: PathBuf, mark: Mark, said: Said) {
        self.files.insert(path, (mark, said));
        self.changed = true;
    }

    /// Lets go of every file but those in `still`.
    pub fn only(&mut self, still: &std::collections::HashSet<PathBuf>) {
        let before = self.files.len();
        self.files.retain(|path, _| still.contains(path));
        self.changed |= self.files.len() != before;
    }

    pub fn changed(&self) -> bool {
        self.changed
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

static ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Says the folder that what is read is kept in, or None for none.
pub fn set_root(root: Option<PathBuf>) {
    if let Ok(mut kept) = ROOT.lock() {
        *kept = root;
    }
}

/// The folder the system has for what a program can make again, with
/// a folder of ffss's in it.
pub fn usual_root() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let dir = if cfg!(windows) {
        PathBuf::from(var("LOCALAPPDATA")?).join("ffss")
    } else if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?).join("Library/Caches/ffss")
    } else {
        match var("XDG_CACHE_HOME") {
            Some(dir) => PathBuf::from(dir).join("ffss"),
            None => PathBuf::from(var("HOME")?).join(".cache/ffss"),
        }
    };
    Some(dir.join("relations"))
}

/// Takes away all that is kept in `root` of every source, and says how
/// many files that were. It is only ever a copy of what the sources
/// say, and is made again the next time they are read.
pub fn clear(root: &Path) -> std::io::Result<usize> {
    let mut gone = 0;
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|ending| ending == "lz4") && path.is_file() {
            std::fs::remove_file(&path)?;
            gone += 1;
        }
    }
    Ok(gone)
}

/// The file what is read of `kind` at `path` is kept in.
fn file_for(root: &Path, kind: SourceKind, path: &Path) -> PathBuf {
    // FNV-1a: a name that stays the same from run to run.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in format!("{kind:?}\0{}", path.display()).bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    root.join(format!("{kind:?}-{hash:016x}.lz4").to_lowercase())
}

/// The folder [`set_root`] said.
pub fn root() -> Option<PathBuf> {
    ROOT.lock().ok().and_then(|r| r.clone())
}

/// What is kept in `root` of `kind` at `path`: empty where nothing is,
/// or where it cannot be read.
pub fn load(root: &Path, kind: SourceKind, path: &Path) -> Kept {
    load_from(&file_for(root, kind, path))
}

fn load_from(file: &Path) -> Kept {
    let read = || -> Option<Kept> {
        let mut bytes = Vec::new();
        let from = std::fs::File::open(file).ok()?;
        lz4_flex::frame::FrameDecoder::new(from)
            .read_to_end(&mut bytes)
            .ok()?;
        let kept: Kept = serde_json::from_slice(&bytes).ok()?;
        (kept.version == VERSION).then_some(kept)
    };
    read().unwrap_or_default()
}

/// Writes into `root` what is kept of `kind` at `path`, where it
/// changed.
pub fn save(root: &Path, kind: SourceKind, path: &Path, kept: &Kept) -> std::io::Result<()> {
    if !kept.changed {
        return Ok(());
    }
    std::fs::create_dir_all(root)?;
    save_to(&file_for(root, kind, path), kept)
}

fn save_to(file: &Path, kept: &Kept) -> std::io::Result<()> {
    let part = crate::ops::part_name(file);
    let written = (|| {
        let bytes = serde_json::to_vec(&KeptRef {
            version: VERSION,
            files: &kept.files,
        })
        .map_err(std::io::Error::other)?;
        let mut to = lz4_flex::frame::FrameEncoder::new(std::fs::File::create(&part)?);
        to.write_all(&bytes)?;
        to.finish().map_err(std::io::Error::other)?;
        Ok(())
    })();
    match written.and_then(|()| std::fs::rename(&part, file)) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

#[derive(Serialize)]
struct KeptRef<'a> {
    version: u32,
    files: &'a HashMap<PathBuf, (Mark, Said)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_reads_back_and_a_change_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("a.md");
        std::fs::write(&note, "# A").unwrap();
        let mark = Mark::of(&note, SourceKind::Notes).unwrap();
        let mut kept = Kept::default();
        let mut piece = Piece::new(NodeKind::Note, "a".into(), "A".into());
        piece.tags = vec!["sea".into()];
        piece.text = "what it says".into();
        let said = Said {
            pieces: vec![piece],
            problem: None,
        };
        kept.keep(note.clone(), mark, said.clone());
        let file = dir.path().join("kept.lz4");
        save_to(&file, &kept).unwrap();
        let back = load_from(&file);
        assert_eq!(back.said(&note, mark), Some(&said));
        // Another size is another file.
        std::fs::write(&note, "# A, longer").unwrap();
        let now = Mark::of(&note, SourceKind::Notes).unwrap();
        assert_eq!(back.said(&note, now), None);
        // A file that is not one is as if there were none.
        std::fs::write(&file, b"nonsense").unwrap();
        assert!(load_from(&file).is_empty());
        // All that is kept is taken away, and nothing else.
        std::fs::write(dir.path().join("other.txt"), b"stays").unwrap();
        assert_eq!(clear(dir.path()).unwrap(), 1);
        assert!(!file.exists() && note.exists() && dir.path().join("other.txt").exists());
        assert_eq!(clear(&dir.path().join("none")).unwrap(), 0);
    }
}
