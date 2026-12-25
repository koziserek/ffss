//! Hears when the files of the Relations pane's sources change, so that
//! the pane reads them again without being asked.
//!
//! A [`Watch`] asks the system to tell of changes under each folder of a
//! source, and under the folder a library's database lies in, and calls
//! back for each change that could matter: one to a file of a kind the
//! source reads, outside the hidden folders it passes over, or to the
//! database of a library or its log. What it hears is only ever taken
//! as "read the sources again": reading them again takes only the files
//! that changed (`cache.rs`), so it does not matter which file changed
//! or how. Changes are taken in together by the one who calls back.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Source, SourceKind, endings, library};

/// Watches the files of some sources while it is kept.
pub struct Watch {
    _watchers: Vec<notify::RecommendedWatcher>,
}

impl Watch {
    /// Watches `sources`, calling `changed` on each change that could
    /// matter, on a thread of the system's. A source that cannot be
    /// watched is not: the pane can still be asked to read it again.
    pub fn new(sources: &[Source], changed: impl Fn() + Send + Sync + 'static) -> Watch {
        use notify::Watcher as _;
        let changed = Arc::new(changed);
        let mut watchers = Vec::new();
        for source in sources.iter().filter(|s| s.on) {
            let (at, how, wanted) = match source.kind {
                // An address is fetched again by the clock, not heard.
                SourceKind::CalendarWeb => continue,
                SourceKind::DigiKam | SourceKind::ApplePhotos => {
                    let Some(db) = library::database(source.kind, &source.path) else {
                        continue;
                    };
                    let Some(dir) = db.parent().map(Path::to_owned) else {
                        continue;
                    };
                    (
                        dir,
                        notify::RecursiveMode::NonRecursive,
                        Wanted::Database(db),
                    )
                }
                _ if source.path.is_file() => {
                    let Some(dir) = source.path.parent().map(Path::to_owned) else {
                        continue;
                    };
                    (
                        dir,
                        notify::RecursiveMode::NonRecursive,
                        Wanted::File(source.path.clone()),
                    )
                }
                kind => (
                    source.path.clone(),
                    notify::RecursiveMode::Recursive,
                    Wanted::Under(source.path.clone(), endings(kind)),
                ),
            };
            let call = changed.clone();
            let made = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                if event.kind.is_access() {
                    return;
                }
                if event.need_rescan() || event.paths.iter().any(|p| wanted.matters(p)) {
                    call();
                }
            });
            let Ok(mut watcher) = made else { continue };
            if watcher.watch(&at, how).is_ok() {
                watchers.push(watcher);
            }
        }
        Watch {
            _watchers: watchers,
        }
    }

    /// Whether anything is watched.
    pub fn is_watching(&self) -> bool {
        !self._watchers.is_empty()
    }
}

/// Which changes matter to a source.
enum Wanted {
    /// A file under a folder with one of these endings, or a folder:
    /// one that went may have held some.
    Under(PathBuf, &'static [&'static str]),
    File(PathBuf),
    /// The database of a library, or its log.
    Database(PathBuf),
}

impl Wanted {
    fn matters(&self, path: &Path) -> bool {
        match self {
            Wanted::Under(root, endings) => {
                let inside = path.strip_prefix(root).unwrap_or(path);
                let hidden =
                    (inside.components()).any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
                if hidden {
                    return false;
                }
                match path.extension().and_then(|e| e.to_str()) {
                    Some(e) => endings.iter().any(|want| want.eq_ignore_ascii_case(e)),
                    // A folder, or a file of no ending: a folder that
                    // was moved or deleted is heard only by its name.
                    None => true,
                }
            }
            Wanted::File(file) => path == file,
            Wanted::Database(db) => {
                let wal = PathBuf::from(format!("{}-wal", db.display()));
                path == db || path == wal
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn what_matters_to_a_folder_of_notes() {
        let root = PathBuf::from("/vault");
        let wanted = Wanted::Under(root.clone(), &["md"]);
        assert!(wanted.matters(&root.join("Trips/Hel.md")));
        assert!(wanted.matters(&root.join("Trips")));
        assert!(!wanted.matters(&root.join(".obsidian/workspace.json")));
        assert!(!wanted.matters(&root.join(".trash/old.md")));
        assert!(!wanted.matters(&root.join("photo.jpg")));
        let db = PathBuf::from("/p/digikam4.db");
        let wanted = Wanted::Database(db.clone());
        assert!(wanted.matters(&db));
        assert!(wanted.matters(Path::new("/p/digikam4.db-wal")));
        assert!(!wanted.matters(Path::new("/p/thumbnails-digikam.db")));
    }

    #[test]
    fn a_new_note_is_heard() {
        let dir = tempfile::tempdir().unwrap();
        let heard = Arc::new(AtomicUsize::new(0));
        let count = heard.clone();
        let source = Source {
            kind: SourceKind::Notes,
            path: dir.path().to_owned(),
            on: true,
        };
        let watch = Watch::new(&[source], move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        assert!(watch.is_watching());
        std::fs::write(dir.path().join("new.md"), "# New").unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while heard.load(Ordering::Relaxed) == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            heard.load(Ordering::Relaxed) > 0,
            "the new note was not heard"
        );
    }
}
