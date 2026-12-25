#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// As in the crate's library: nothing here needs it.
#![forbid(unsafe_code)]

fn main() -> eframe::Result {
    // Started by ffss itself to do one job as the administrator: it does
    // that, and no window is opened (see `ffss_core::admin`).
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = ffss_core::admin::serve(&args) {
        std::process::exit(code);
    }
    // Started by ffss itself to read a picture that could take the whole
    // program down with it (see `ffss_core::preview::avif`).
    if let Some(code) = ffss_core::preview::avif::serve(&args) {
        std::process::exit(code);
    }
    ffss_core::preview::avif::apart();
    // Started by ffss itself, in a Flatpak, to start the shell of a
    // Terminal pane on the system (see `ffss_core::host::shell`): it
    // becomes that program, and returns only when it could not.
    if let Some(code) = ffss_core::host::serve(&args) {
        std::process::exit(code);
    }
    // `ffss-app some/folder` starts in that folder: in the ffss that runs
    // already, when there is one, which then shows it (see
    // `ffss_app::instance`).
    let cwd = std::env::current_dir().unwrap_or_default();
    let folders = ffss_app::instance::folders(&args, &cwd);
    let listener = match ffss_app::instance::start(&args, &folders) {
        ffss_app::instance::Start::Handed => return Ok(()),
        ffss_app::instance::Start::Own(listener) => listener,
    };
    // From here on, a file that a copy or a move replaces is kept, so
    // that the change can be undone. What an earlier run kept is taken
    // away, unless the user has the history kept for the next run.
    ffss_core::kept::set_root(ffss_core::kept::Root::Auto);
    std::thread::spawn(ffss_core::kept::sweep);
    // What the Relations pane reads of each file is kept here, so that
    // the next run reads only what changed.
    ffss_core::relations::cache::set_root(ffss_core::relations::cache::usual_root());
    ffss_app::introduce();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ffss")
            // On Wayland this is how the desktop finds ffss.desktop, which
            // names the icon there (in a Flatpak, the Flatpak's id).
            .with_app_id(ffss_ui::app::window_id())
            .with_icon(ffss_app::app_icon())
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        persistence_path: ffss_app::storage_file(),
        ..Default::default()
    };
    ffss_app::run(options, folders, listener)
}
