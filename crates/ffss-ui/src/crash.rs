//! What the app writes down when it stops without being asked to, and how
//! it stays up when the graphics card refuses something.
//!
//! A window that is started from the desktop has no terminal, so a panic
//! says its last words to nobody and the window is simply gone. Three
//! things here leave a trace instead, in the folder [`folder`] names
//! (`crashes`, beside the settings):
//!
//! - **A note.** A panic on any thread writes a file with what was said,
//!   where, a backtrace, which app this is and which graphics card it
//!   draws with. It is still printed to the terminal when there is one.
//! - **A marker.** While the app runs it holds a locked file there, and
//!   takes it away when it closes. One that is left and no longer locked
//!   tells the next start that the run before it ended some other way,
//!   also when nothing could write a note: the system killed it, or the
//!   graphics driver brought it down.
//! - **The graphics card's errors.** wgpu, which draws the window, turns
//!   every error nobody asked for into a panic. Here they are written
//!   down and the app goes on: out of memory makes it draw with smaller
//!   textures (see [`texture_side`]), and a card that is lost for good
//!   closes the window in the ordinary way, which keeps the session.
//!
//! The next start says what the last run left ([`last`]), and Help >
//! Report issue or idea… can put the note into a report.
//!
//! Nothing here is sent anywhere. A page in a browser has no folder
//! ([`crate::folders::own`] is `None` there) and shows a panic on the
//! page itself, so there all of this does nothing.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// The widest and tallest texture the app asks the graphics card for, to
/// begin with. egui keeps every letter it has drawn, at every size, in
/// one texture that grows up to a square of this side before it is
/// emptied. The card's own limit is 8192 or more, which is 256 MB of its
/// memory for letters alone; this is 64 MB.
pub const TEXTURE_SIDE: usize = 4096;
/// The smallest side the app goes down to when the card runs out of memory:
/// 4 MB. egui does not work with less.
const TEXTURE_SIDE_MIN: usize = 1024;

/// How many notes are kept; older ones are deleted.
const NOTES_KEPT: usize = 10;
/// How many errors of the graphics card one run writes down. One error
/// is often followed by the same one on every frame.
const GPU_ERRORS_NOTED: usize = 20;

static TEXTURE_SIDE_NOW: AtomicUsize = AtomicUsize::new(TEXTURE_SIDE);
static GPU_LOST: AtomicBool = AtomicBool::new(false);
static GPU_ERRORS: AtomicUsize = AtomicUsize::new(0);
static GRAPHICS: OnceLock<String> = OnceLock::new();
static LAST: OnceLock<Option<Last>> = OnceLock::new();
static TROUBLE: Mutex<Vec<Trouble>> = Mutex::new(Vec::new());
/// The marker of this run: held open, and so locked, until it ends.
/// Says whether a panic now is one that the app expects and catches:
/// such a one leaves no note and is not told of.
static EXPECTED: OnceLock<fn() -> bool> = OnceLock::new();
static MARKER: Mutex<Option<(std::fs::File, PathBuf)>> = Mutex::new(None);

/// Something that went wrong while the app goes on, for the window to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// The graphics card had no memory for something the app drew.
    OutOfMemory,
    /// The graphics card refused something else.
    Graphics(String),
    /// The graphics card is gone and nothing more can be drawn.
    Lost(String),
    /// A part of the app that works in the background stopped.
    Panic(String),
}

/// How the run before this one ended, when it was not closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Last {
    /// The note it wrote, if it could write one.
    pub note: Option<PathBuf>,
    /// The first line of what happened, from the note.
    pub what: Option<String>,
}

impl Last {
    /// What the status line says about it.
    pub fn text(&self) -> String {
        match (&self.what, &self.note) {
            (Some(what), Some(note)) => format!(
                "The app stopped by itself last time: {what}. Its note is {}, and \
                 Help > Report issue or idea… can add it to a report.",
                note.display()
            ),
            (_, Some(note)) => format!(
                "The app stopped by itself last time. Its note is {}, and \
                 Help > Report issue or idea… can add it to a report.",
                note.display()
            ),
            (_, None) => "The app was not closed last time and could write no note: it was \
                          stopped from outside, by the system or the graphics driver."
                .to_owned(),
        }
    }
}

/// The folder the notes are in. `None` where the system names no
/// folder for settings.
pub fn folder() -> Option<PathBuf> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| crate::folders::own().map(|d| d.join("crashes")))
        .clone()
}

/// The side of the largest texture the app asks for now: [`TEXTURE_SIDE`],
/// and less each time the graphics card ran out of memory.
pub fn texture_side() -> usize {
    TEXTURE_SIDE_NOW.load(Ordering::Relaxed)
}

/// Halves [`texture_side`], down to the least egui works with. Whether
/// it changed.
fn lower_texture_side() -> bool {
    let now = texture_side();
    let lower = (now / 2).max(TEXTURE_SIDE_MIN);
    TEXTURE_SIDE_NOW.store(lower, Ordering::Relaxed);
    lower < now
}

/// How the run before this one ended, if it was not closed. Found once,
/// by [`install`].
pub fn last() -> Option<Last> {
    LAST.get().cloned().flatten()
}

/// The newest note there is, of this run or an earlier one, and its
/// text.
pub fn newest_note() -> Option<(PathBuf, String)> {
    let path = notes().pop()?;
    let text = std::fs::read_to_string(&path).ok()?;
    Some((path, text))
}

/// What went wrong since the last call, for the window to say.
pub fn take_trouble() -> Vec<Trouble> {
    std::mem::take(&mut *TROUBLE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Whether the graphics card is gone, so that the window can only close.
pub fn graphics_lost() -> bool {
    GPU_LOST.load(Ordering::Relaxed)
}

fn trouble(t: Trouble) {
    let mut all = TROUBLE.lock().unwrap_or_else(|e| e.into_inner());
    // Nobody may be there to take them: a window that no longer draws.
    if all.len() < 100 && !all.contains(&t) {
        all.push(t);
    }
}

/// What the window says about a trouble, and what the app did about it.
pub fn say(t: &Trouble) -> String {
    let note = match folder() {
        Some(f) => format!(" What happened is written down in {}.", f.display()),
        None => String::new(),
    };
    match t {
        Trouble::OutOfMemory => format!(
            "The graphics card ran out of memory. The app now draws with less of it, and \
             text may look wrong for a moment. Closing a program that uses the card's \
             memory, such as a local AI model, gives it room.{note}"
        ),
        Trouble::Graphics(what) => format!(
            "The graphics card refused something the app drew, so parts of the window may \
             look wrong: {what}.{note}"
        ),
        Trouble::Lost(why) => format!(
            "The graphics card stopped answering ({why}), and the app cannot draw without \
             it. It closes now and keeps the session, as when you close it.{note}"
        ),
        Trouble::Panic(what) => format!(
            "A part of the app stopped on an error of its own: {what}. Save your work and \
             start the app again.{note}"
        ),
    }
}

/// Starts all of it: finds out how the last run ended, leaves this run's
/// marker and takes over what a panic does. Call it once, before the
/// window opens.
pub fn install() {
    let Some(folder) = folder() else {
        return;
    };
    if std::fs::create_dir_all(&folder).is_err() {
        return;
    }
    let _ = LAST.set(left_by_the_last_run(&folder));
    // Where a file cannot be locked no marker is left: the next start
    // could not tell it from one that nobody holds any more.
    let path = folder.join(format!("running-{}", std::process::id()));
    if let Ok(file) = std::fs::File::create(&path) {
        if file.try_lock().is_ok() {
            *MARKER.lock().unwrap_or_else(|e| e.into_inner()) = Some((file, path));
        } else {
            drop(file);
            let _ = std::fs::remove_file(path);
        }
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if EXPECTED.get().is_some_and(|expected| expected()) {
            return;
        }
        let said = panic_text(info);
        let thread = std::thread::current();
        let place = match info.location() {
            Some(l) => format!("{}:{}", l.file(), l.line()),
            None => "an unknown place".to_owned(),
        };
        write_note(&format!(
            "A panic on the thread `{}` at {place}:\n{said}\n\nBacktrace:\n{}",
            thread.name().unwrap_or("without a name"),
            std::backtrace::Backtrace::force_capture()
        ));
        // The window's own thread takes the app down with it. Another one
        // leaves the window up, which then says so.
        if thread.name() != Some("main") {
            trouble(Trouble::Panic(first_line(&said)));
        }
        before(info);
    }));
}

/// Tells the panics that the app expects and catches, by `expected`,
/// which says so on the thread that panics: they leave no note and are
/// not told of. Code of another's that may panic on what it is given is
/// such. Only the first call counts.
pub fn expect_panics_when(expected: fn() -> bool) {
    let _ = EXPECTED.set(expected);
}

/// The run closed as it should: the next start has nothing to say. A
/// run that the graphics card ended keeps its marker, so that the next
/// start says why the window went.
pub fn closed() {
    if graphics_lost() {
        return;
    }
    if let Some((file, path)) = MARKER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        drop(file);
        let _ = std::fs::remove_file(path);
    }
}

/// The window could not open, or ended on an error: `what` goes into
/// the note, and the marker stays, so that the next start that does
/// open tells of it. Without a terminal nobody saw the error itself.
pub fn failed(what: &str) {
    write_note(&format!(
        "The app's window could not open, or ended on an error:\n{what}"
    ));
}

/// Takes the graphics card's errors, which would be panics, and keeps
/// what card it is for the notes.
pub fn watch_graphics(render: &eframe::egui_wgpu::RenderState) {
    let info = render.adapter.get_info();
    let _ = GRAPHICS.set(format!(
        "{} through {:?}, driver {} {}",
        info.name, info.backend, info.driver, info.driver_info
    ));
    watch_device(&render.device);
}

/// Which graphics card the window draws with, once it is known.
pub fn graphics() -> Option<&'static str> {
    GRAPHICS.get().map(String::as_str)
}

/// Takes the errors of one device: see [`watch_graphics`].
pub fn watch_device(device: &eframe::wgpu::Device) {
    use eframe::wgpu;

    device.on_uncaptured_error(std::sync::Arc::new(|error: wgpu::Error| {
        let (what, t) = match &error {
            wgpu::Error::OutOfMemory { .. } => ("out of memory", Trouble::OutOfMemory),
            wgpu::Error::Validation { description, .. } => {
                ("refused", Trouble::Graphics(first_line(description)))
            }
            wgpu::Error::Internal { description, .. } => {
                ("internal", Trouble::Graphics(first_line(description)))
            }
        };
        if GPU_ERRORS.fetch_add(1, Ordering::Relaxed) < GPU_ERRORS_NOTED {
            write_note(&format!(
                "An error of the graphics card ({what}), after which the app went on:\n{error}"
            ));
        }
        trouble(t);
    }));
    device.set_device_lost_callback(|reason, message| {
        // Every device is "lost" when it is let go of as the app closes.
        if matches!(reason, wgpu::DeviceLostReason::Destroyed) {
            return;
        }
        GPU_LOST.store(true, Ordering::Relaxed);
        write_note(&format!(
            "The graphics card was lost ({reason:?}), and the app closed:\n{message}"
        ));
        trouble(Trouble::Lost(first_line(&message)));
    });
}

/// What the window does about each trouble since the last frame, and
/// what it says: first of all how the last run ended, if by itself. Out of memory lowers [`texture_side`], which
/// [`limit_textures`] then hands to egui; a lost card closes the window.
pub fn frame(ctx: &egui::Context) -> Vec<String> {
    let mut said = Vec::new();
    // In the first frame, and not as the window is made: a project
    // that is opened then starts the messages again.
    if !LAST_SAID.swap(true, Ordering::Relaxed)
        && let Some(last) = last()
    {
        said.push(last.text());
    }
    for t in take_trouble() {
        match &t {
            // At the least side there is nothing more to give up, and
            // nothing new to say.
            Trouble::OutOfMemory => {
                if !lower_texture_side() && OOM_SAID.swap(true, Ordering::Relaxed) {
                    continue;
                }
            }
            Trouble::Lost(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Trouble::Graphics(_) | Trouble::Panic(_) => {}
        }
        said.push(say(&t));
    }
    said
}

static OOM_SAID: AtomicBool = AtomicBool::new(false);
static LAST_SAID: AtomicBool = AtomicBool::new(false);

/// The graphics card's own limit, once eframe has said it; 0 before.
static CARD_SIDE: AtomicUsize = AtomicUsize::new(0);

/// Keeps egui's textures within [`texture_side`]: the one that holds
/// the letters most of all. Call it from `eframe::App::raw_input_hook`.
/// A side that changed makes egui start that texture again, small.
///
/// eframe names the card's limit in a window's first frame only, and
/// egui keeps what it was last told.
pub fn limit_textures(raw: &mut egui::RawInput) {
    if let Some(card) = raw.max_texture_side {
        CARD_SIDE.store(card, Ordering::Relaxed);
    }
    let card = CARD_SIDE.load(Ordering::Relaxed);
    if card > 0 {
        raw.max_texture_side = Some(card.min(texture_side()));
    }
}

fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().trim();
    let mut line: String = line.chars().take(200).collect();
    while line.ends_with(['.', ':']) {
        line.pop();
    }
    line
}

fn panic_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "(nothing was said)".to_owned()
    }
}

/// Every note in the folder, the oldest first: their names begin with
/// the time they were written at.
fn notes() -> Vec<PathBuf> {
    let Some(folder) = folder() else {
        return Vec::new();
    };
    let mut notes: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with(&format!("{}-", crate::app::name())) && n.ends_with(".txt")
            })
        })
        .collect();
    notes.sort();
    notes
}

/// The note of this run: one file, which everything that happens in the
/// run is added to.
fn note_path() -> Option<PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        // The folder first: a page in a browser has none, and no
        // process number to ask for either.
        let folder = folder()?;
        let name = format!(
            "{}-{}-{}.txt",
            crate::app::name(),
            chrono::Utc::now().format("%Y-%m-%dT%H-%M-%SZ"),
            std::process::id()
        );
        Some(folder.join(name))
    })
    .clone()
}

/// Adds `what` to this run's note, under a line that says when. The
/// first time it also says which app and which graphics card this is.
/// It runs where a panic is, so it must not panic: what cannot be
/// written is left out.
fn write_note(what: &str) {
    use std::io::Write as _;

    let Some(path) = note_path() else {
        return;
    };
    let new = !path.exists();
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    else {
        return;
    };
    let mut text = String::new();
    if new {
        text += &format!(
            "{}\nGraphics: {}\n",
            crate::app::version_line(),
            GRAPHICS.get().map_or("not known yet", String::as_str)
        );
    }
    text += &format!(
        "\n{}\n{what}\n",
        chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC")
    );
    let _ = file.write_all(text.as_bytes());
    if new {
        let notes = notes();
        for old in notes.iter().take(notes.len().saturating_sub(NOTES_KEPT)) {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// Looks for markers of runs that are over, takes them away and says
/// how the newest of them ended. A marker that is still locked is of a
/// The app that runs now, beside this one.
fn left_by_the_last_run(folder: &std::path::Path) -> Option<Last> {
    let mut left: Vec<(std::time::SystemTime, String)> = Vec::new();
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix("running-")) else {
            continue;
        };
        let path = entry.path();
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        if file.try_lock().is_err() {
            continue;
        }
        let started = (file.metadata().and_then(|m| m.modified())).unwrap_or(std::time::UNIX_EPOCH);
        left.push((started, pid.to_owned()));
        drop(file);
        let _ = std::fs::remove_file(path);
    }
    let (started, pid) = left.into_iter().max()?;
    // Its note, if it wrote one: by its process number, and not older
    // than the run, since the system gives numbers out again.
    let note = notes().into_iter().rev().find(|p| {
        let named = (p.file_name().and_then(|n| n.to_str()))
            .is_some_and(|n| n.ends_with(&format!("-{pid}.txt")));
        let since = (p.metadata().and_then(|m| m.modified())).is_ok_and(|at| at >= started);
        named && since
    });
    let what = note
        .as_ref()
        .and_then(|p| what_happened(&std::fs::read_to_string(p).ok()?));
    Some(Last { note, what })
}

/// The last thing a note tells of, in one line: what a panic said, or
/// which error the graphics card gave.
fn what_happened(note: &str) -> Option<String> {
    // Each thing is a line with the time, a line that says what it is
    // and ends with a colon, and then the words themselves.
    let lines: Vec<&str> = note.lines().collect();
    let at = lines
        .iter()
        .rposition(|l| l.ends_with(" UTC") && l.len() == "2026-01-01 00:00:00 UTC".len())?;
    let said = first_line(lines.get(at + 2)?);
    (!said.is_empty()).then_some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texture_side_goes_down_to_the_least_and_stays() {
        TEXTURE_SIDE_NOW.store(TEXTURE_SIDE, Ordering::Relaxed);
        assert!(lower_texture_side());
        assert_eq!(texture_side(), 2048);
        assert!(lower_texture_side());
        assert_eq!(texture_side(), 1024);
        assert!(!lower_texture_side());
        assert_eq!(texture_side(), 1024);
        // Nothing is said until the card's limit is known.
        CARD_SIDE.store(0, Ordering::Relaxed);
        let mut raw = egui::RawInput::default();
        limit_textures(&mut raw);
        assert_eq!(raw.max_texture_side, None);
        // egui is handed the lower of the card's limit and the app's, also
        // in the frames eframe says nothing in.
        raw.max_texture_side = Some(8192);
        limit_textures(&mut raw);
        assert_eq!(raw.max_texture_side, Some(1024));
        raw.max_texture_side = None;
        limit_textures(&mut raw);
        assert_eq!(raw.max_texture_side, Some(1024));
        raw.max_texture_side = Some(512);
        limit_textures(&mut raw);
        assert_eq!(raw.max_texture_side, Some(512));
        CARD_SIDE.store(0, Ordering::Relaxed);
        TEXTURE_SIDE_NOW.store(TEXTURE_SIDE, Ordering::Relaxed);
    }

    #[test]
    fn a_note_says_in_one_line_what_happened_last() {
        let note = "The app 0.36.0, linux x86_64\nGraphics: a card\n\
                    \n2026-11-18 15:00:00 UTC\n\
                    An error of the graphics card (out of memory), after which the app went on:\n\
                    Not enough memory left.\n\
                    \n2026-11-18 15:00:02 UTC\n\
                    A panic on the thread `main` at src/x.rs:3:\n\
                    Failed to create staging buffer for vertex data.\n\nBacktrace:\n0: there\n";
        assert_eq!(
            what_happened(note).as_deref(),
            Some("Failed to create staging buffer for vertex data")
        );
        assert_eq!(what_happened("The app 0.36.0\n"), None);
    }

    #[test]
    fn a_marker_nobody_holds_tells_of_a_run_that_was_not_closed() {
        let dir = tempfile::tempdir().unwrap();
        // Nothing is left: the last run closed.
        assert_eq!(left_by_the_last_run(dir.path()), None);
        // A run that is still going holds its marker, and is let be.
        let running = dir.path().join("running-1");
        let held = std::fs::File::create(&running).unwrap();
        held.lock().unwrap();
        assert_eq!(left_by_the_last_run(dir.path()), None);
        assert!(running.exists());
        // One that ended without closing left its marker and no note.
        drop(held);
        assert_eq!(
            left_by_the_last_run(dir.path()),
            Some(Last {
                note: None,
                what: None
            })
        );
        // It is told once.
        assert!(!running.exists());
        assert_eq!(left_by_the_last_run(dir.path()), None);
    }
}
