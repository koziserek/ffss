//! What the app is called, said once as it starts: the name of its
//! windows, of the folder its own files are kept in, and of itself in
//! what it tells the user.

use std::sync::{Arc, OnceLock};

/// What an app says about itself.
#[derive(Clone)]
pub struct Info {
    /// The name, as the user knows it. It is also the name of the folder
    /// the saved session is kept in, and the app id of its windows.
    pub name: &'static str,
    pub version: &'static str,
    /// The icon of its windows. `None` leaves them without one.
    pub icon: Option<Arc<egui::IconData>>,
}

static INFO: OnceLock<Info> = OnceLock::new();

/// Says what the app is. The first call counts; call it before a window
/// opens.
pub fn set(info: Info) {
    let _ = INFO.set(info);
}

/// The app's name, or "app" when it has not said one.
pub fn name() -> &'static str {
    INFO.get().map_or("app", |i| i.name)
}

pub fn version() -> &'static str {
    INFO.get().map_or("", |i| i.version)
}

pub fn icon() -> Option<Arc<egui::IconData>> {
    INFO.get().and_then(|i| i.icon.clone())
}

/// Which app this is and what it runs on, in one line: for a note of a
/// crash or a report.
pub fn version_line() -> String {
    format!(
        "{} {}, {} {}",
        name(),
        version(),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}
