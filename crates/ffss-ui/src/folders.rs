//! The folder the app keeps its own files in: the saved session, the
//! notes of a crash, the diagnostics' logs.
//!
//! The system names it and eframe knows where it is, from the app's name
//! ([`crate::app::name`]). A test, or a system that says where only as
//! The app starts, names it with [`set_own`].

use std::path::PathBuf;
use std::sync::OnceLock;

static OWN: OnceLock<PathBuf> = OnceLock::new();

/// Names the folder. The first call counts.
pub fn set_own(dir: PathBuf) {
    let _ = OWN.set(dir);
}

/// The folder, or `None` where the system names none. A page in a
/// browser has no folders at all.
pub fn own() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        (OWN.get().cloned()).or_else(|| eframe::storage_dir(crate::app::name()))
    }
    #[cfg(target_arch = "wasm32")]
    {
        OWN.get().cloned()
    }
}
