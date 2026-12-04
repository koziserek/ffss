//! ffss as an Android app: what the Java activity in `android/` loads and
//! starts.
//!
//! The app itself is `ffss-app`, the same as on a desktop. This crate is
//! only how Android starts it, and what it has to be told there:
//!
//! - The activity passes on what a pen or a mouse does
//!   ([`pointer_event`]): hover, the side buttons, the right button, the
//!   wheel (`ffss_ui::pen`).
//! - A finger slid on the screen scrolls, and drags only after it was
//!   held still (`ffss_ui::touch`, from the app's `raw_input_hook`).
//! - The activity says which edges of the screen Android keeps for its
//!   own bars and for the keyboard on the screen ([`screen_edges`]),
//!   where nothing can be clicked (`ffss_ui::bars`).
//! - Android names the app's own folder as it starts. The settings, the
//!   crash notes and the temporary files go there, since an app may write
//!   nowhere else of its own. The device's storage is home.
//!
//! It is aimed at a tablet with a mouse, a keyboard or a pen: the
//! interface is the desktop's. A finger scrolls, taps and holds, and
//! nothing else is made for fingers or a phone.
//! For every other system the crate is empty.

#![cfg(target_os = "android")]

use std::path::Path;

use jni::EnvUnowned;
use jni::jni_mangle;
use jni::objects::JClass;
use winit::platform::android::activity::AndroidApp;

/// Called by `MainActivity` for everything a pen or a mouse does, which
/// the windowing library would drop or take for a finger.
#[jni_mangle("io.github.koziserek.ffss.MainActivity")]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn pointer_event<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    action: i32,
    x: f32,
    y: f32,
    buttons: i32,
    mouse: bool,
    scroll_x: f32,
    scroll_y: f32,
) {
    ffss_ui::pen::push(ffss_ui::pen::Raw {
        action,
        x,
        y,
        buttons,
        mouse,
        scroll_x,
        scroll_y,
    });
}

/// Called by `MainActivity` with the edges of the screen that Android
/// keeps for its own bars and its keyboard, in pixels.
#[jni_mangle("io.github.koziserek.ffss.MainActivity")]
pub extern "system" fn screen_edges<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    top: i32,
    bottom: i32,
    left: i32,
    right: i32,
) {
    ffss_ui::bars::set(top as f32, bottom as f32, left as f32, right as f32);
}

/// The device's own storage, which an app with access to all files reads
/// and writes by its paths. It is home, where a Files pane starts.
const STORAGE: &str = "/storage/emulated/0";

/// Where Android starts the app, on a thread of its own, once the
/// activity is up.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let own = app.internal_data_path();
    let temp = own.as_ref().map(|d| d.join("tmp"));
    let temp = temp.filter(|t| std::fs::create_dir_all(t).is_ok());
    // SAFETY: nothing else runs yet that reads or sets the environment:
    // this is the first thing the app's own thread does, before it starts
    // any other, and the activity's Java thread does not read it.
    unsafe {
        // The folder std names for temporary files is one no app may
        // write to: what is unpacked out of an archive goes here.
        if let Some(temp) = &temp {
            std::env::set_var("TMPDIR", temp);
        }
        // Android names no home: the storage is the user's.
        if Path::new(STORAGE).is_dir() {
            std::env::set_var("HOME", STORAGE);
        }
        // The shell of a Terminal pane: Android's is not at /bin/sh.
        if std::env::var_os("SHELL").is_none() {
            std::env::set_var("SHELL", "/system/bin/sh");
        }
    }
    if let Some(own) = &own {
        ffss_ui::folders::set_own(own.clone());
    }
    // As on a desktop (crates/ffss-app/src/main.rs): a file that a copy or
    // a move replaces is kept, so that the change can be undone.
    ffss_core::kept::set_root(ffss_core::kept::Root::Auto);
    std::thread::spawn(ffss_core::kept::sweep);
    ffss_app::introduce();
    let options = eframe::NativeOptions {
        android_app: Some(app),
        // eframe knows no folder for the settings on Android.
        persistence_path: own.map(|d| d.join("app.ron")),
        ..Default::default()
    };
    // The start writes a note for a failure itself, which the next start
    // shows; there is no terminal to print it to.
    let _ = ffss_app::run(options, Vec::new(), None);
}
