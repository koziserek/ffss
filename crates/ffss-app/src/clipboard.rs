//! Lists of files on the clipboard of the system, so that what is copied
//! in ffss can be pasted in another file manager, and the other way
//! round: `text/uri-list` on Linux, the file list of Windows Explorer, and
//! file URLs on macOS.
//!
//! The window library knows only text on the clipboard, so this goes
//! beside it. Text that is copied, as with Copy path, still goes through
//! the window.
//!
//! Android has no clipboard of files that this can reach: there
//! [`Clipboard::new`] gives none, and files that are copied stay in
//! ffss.

use std::path::PathBuf;

/// The clipboard of the system, for lists of files.
#[cfg(not(target_os = "android"))]
pub struct Clipboard(arboard::Clipboard);

#[cfg(not(target_os = "android"))]
impl Clipboard {
    /// None where the system has no clipboard that can be reached.
    pub fn new() -> Option<Clipboard> {
        arboard::Clipboard::new().ok().map(Clipboard)
    }

    /// Puts `paths` on the clipboard, as files.
    pub fn put(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        (self.0.set().file_list(paths))
            .map_err(|e| format!("Other programs cannot paste these files: {e}"))
    }

    /// The files on the clipboard, when it holds files. None when it holds
    /// something else or nothing.
    pub fn files(&mut self) -> Option<Vec<PathBuf>> {
        let files = self.0.get().file_list().ok()?;
        (!files.is_empty()).then_some(files)
    }
}

/// The clipboard of the system, for lists of files: never one on Android.
#[cfg(target_os = "android")]
pub enum Clipboard {}

#[cfg(target_os = "android")]
impl Clipboard {
    /// None: Android has no clipboard of files that can be reached.
    pub fn new() -> Option<Clipboard> {
        None
    }

    pub fn put(&mut self, _paths: &[PathBuf]) -> Result<(), String> {
        match *self {}
    }

    pub fn files(&mut self) -> Option<Vec<PathBuf>> {
        match *self {}
    }
}
