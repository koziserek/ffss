#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    ffss_app::introduce();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ffss")
            // On Wayland this is how the desktop finds ffss.desktop, which
            // names the icon there. It is also the name eframe keeps the
            // settings under.
            .with_app_id("ffss")
            .with_icon(ffss_app::app_icon())
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    // `ffss-app some/folder` starts in that folder.
    let folder = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    ffss_app::run(options, folder)
}
