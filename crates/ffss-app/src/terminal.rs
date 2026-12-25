//! The Terminal pane: the user's shell in a folder, drawn as a grid of
//! characters.
//!
//! The shell and its screen are a `Session` of `ffss-term`. A pane only
//! names its session, by a number: the sessions are kept in
//! [`Terminals`], since a pane is copied, compared and saved, and a
//! running shell is none of that. A session lives as long as a pane
//! names it, shown or not, and its shell is told to go when the pane is
//! closed or becomes another kind.
//!
//! While a Terminal pane has the keys, they are the shell's: F5 and
//! Ctrl+L mean something to the programs in it. The commands of ffss
//! whose keys are Ctrl+Shift with another key still run, as terminals
//! have it, and so does everything in the menus. Ctrl+Shift+C copies
//! what is selected and Ctrl+Shift+V pastes. A click on another pane
//! gives the keys back.
//!
//! A pane can close by itself when its program or its shell ends: the
//! tick in its bar says so for the pane, and File > Close terminals when
//! done for every pane that was not ticked or unticked by itself. Only an
//! end with no error closes it. A program that failed, or was stopped by
//! a signal, leaves its pane open with the code, so that what it wrote
//! can be read.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_tiles::TileId;
use ffss_core::shells::{self, Doing, Shell};
use ffss_term::keys::{Button, Key, Mods, Motion};
use ffss_term::{Cell, Color, CursorShape, Palette, Said, Screen, Select, Session, Size, Start};
use ffss_ui::drawers::Edge;
use ffss_ui::layout::PaneOp;
use ffss_ui::shell::{Ask, Head};
use ffss_ui::theme;
use serde::{Deserialize, Serialize};

use crate::state::AppState;

/// What a Terminal pane keeps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TerminalPane {
    /// The folder the shell starts in. None until it starts: then it is
    /// the folder of the Files pane last used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    /// Which session of [`Terminals`] is the pane's. 0 until it is drawn
    /// first, and again in the next run: a shell does not outlive ffss.
    #[serde(skip)]
    pub id: u64,
    /// The program the pane runs in place of a shell, a file the user
    /// asked to run. Not kept for the next run, where the pane is a shell:
    /// a program runs only when it is asked to.
    #[serde(skip)]
    pub run: Option<PathBuf>,
    /// A line for the system's shell the pane runs in place of a shell:
    /// one of the user's own commands. Not kept for the next run either.
    #[serde(skip)]
    pub line: Option<String>,
    /// The program that ran in front in the shell when ffss closed, and
    /// what it was given: the next run offers to run it again, and never
    /// runs it by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Vec<String>>,
    /// The name of the file that keeps what the terminal showed, for the
    /// next run: see [`Terminals::keep_for_next_run`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// Whether the pane closes when its command ends with no error, as
    /// the user ticked it in the pane. None follows
    /// [`AppState::close_done_terminals`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_when_done: Option<bool>,
}

impl TerminalPane {
    /// A pane whose shell starts in `dir`.
    pub fn at(dir: PathBuf) -> Self {
        TerminalPane {
            dir: Some(dir),
            ..TerminalPane::default()
        }
    }

    /// A pane that runs the program `file` in its folder.
    pub fn running(file: PathBuf) -> Self {
        TerminalPane {
            dir: file.parent().map(PathBuf::from),
            run: Some(file),
            ..TerminalPane::default()
        }
    }

    /// A pane that runs `line`, one of the user's own commands, in the
    /// folder `dir`.
    pub fn running_line(line: String, dir: PathBuf) -> Self {
        TerminalPane {
            dir: Some(dir),
            line: Some(line),
            ..TerminalPane::default()
        }
    }

    /// Whether the pane closes when its command ends with no error: its
    /// own tick, or else what `usual` says for every pane.
    pub fn closes_when_done(&self, usual: bool) -> bool {
        self.close_when_done.unwrap_or(usual)
    }

    /// Whether a command that ended with `code` closes the pane: only one
    /// that said it went well. With no code it was stopped by a signal,
    /// or could not be read, and what it wrote stays to be read.
    pub fn closes_on(&self, usual: bool, code: Option<i32>) -> bool {
        self.closes_when_done(usual) && code == Some(0)
    }

    /// Whether the pane runs a program in place of a shell.
    fn runs(&self) -> bool {
        self.run.is_some() || self.line.is_some()
    }

    /// The name of the program the pane runs, if it runs one.
    fn program_name(&self) -> Option<String> {
        if let Some(line) = &self.line {
            return Some(line.clone());
        }
        let file = self.run.as_ref()?;
        Some(
            file.file_name()
                .unwrap_or(file.as_os_str())
                .to_string_lossy()
                .into_owned(),
        )
    }
}

/// The shells that run, by the number their pane has for them.
#[derive(Default)]
pub struct Terminals {
    live: HashMap<u64, Live>,
    last_id: u64,
    /// A program to run in place of the user's shell, and what it is
    /// given: a test knows what its own program writes.
    pub program: Option<(String, Vec<String>)>,
    /// The pane that has the keys is to let them go: see [`Self::let_go`].
    pub leave: bool,
    /// The folder the text of the terminals is kept in between runs: the
    /// app's own folder when none is given, as only a test does.
    pub folder: Option<PathBuf>,
    /// When the shells were last asked what they are doing, and where
    /// the answers come.
    asked: Option<Instant>,
    answers: Option<Receiver<Answers>>,
}

/// What each shell said it is doing, by the number of its session.
type Answers = Vec<(u64, Option<Doing>)>;

/// How often the shells are asked what they are doing.
const ASK_EVERY: Duration = Duration::from_secs(2);

/// How many lines of a terminal are kept for the next run.
const KEPT_LINES: usize = 1000;

/// A session and what the pane keeps about it between frames.
struct Live {
    /// The session, or why it could not be started.
    session: Result<Session, String>,
    screen: Screen,
    /// What a program called the terminal.
    title: Option<String>,
    /// The shell ended, with this code where the system gave one.
    ended: Option<Option<i32>>,
    /// The mouse button is held since it started a selection.
    selecting: bool,
    /// The button a program was told is held, and the cell the pointer
    /// was last said to be on.
    held: Option<Button>,
    told: Option<(usize, usize)>,
    had_keys: bool,
    /// The pane is to take the keys when it is drawn next.
    take_keys: bool,
    /// The frame the pane was last drawn in.
    seen: u64,
    /// How far the wheel has turned short of a whole line.
    wheel: f32,
    /// The shell, to ask what it is doing; none for a program the user
    /// asked to run.
    shell: Option<Arc<Shell>>,
    /// What the shell said it is doing, the last time it was asked.
    doing: Option<Doing>,
    /// The program that ran in the last run, offered to run again.
    offer: Option<Vec<String>>,
    /// What the text last written for the next run was, as a hash.
    written: Option<u64>,
}

impl Terminals {
    fn take_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// How many shells there are, running or ended.
    pub fn len(&self) -> usize {
        self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// Whether `id` is the grid of a Terminal pane: a shortcut gives way
    /// to the shell while one has the keys.
    pub fn has(&self, id: egui::Id) -> bool {
        self.live.keys().any(|session| widget_id(*session) == id)
    }

    /// A Terminal pane that has the keys lets them go, when it was asked
    /// to. With no widget holding them, they are the app's again.
    pub fn let_go(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.leave) {
            return;
        }
        let held = ctx.memory(|m| m.focused()).filter(|id| self.has(*id));
        if let Some(id) = held {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
    }

    /// Ends the shells no pane names any more. `named` are the numbers
    /// the panes have.
    pub fn keep(&mut self, named: &[u64]) {
        self.live.retain(|id, _| named.contains(id));
    }

    /// What the terminal of a pane shows, for a test.
    pub fn text(&self, pane: &TerminalPane) -> Option<String> {
        self.live.get(&pane.id).map(|live| live.screen.text())
    }

    /// The folder the text of the terminals is kept in.
    fn folder(&self) -> Option<PathBuf> {
        (self.folder.clone()).or_else(|| ffss_ui::folders::own().map(|d| d.join("terminals")))
    }

    /// Asks the shells what they are doing, every [`ASK_EVERY`], on a
    /// thread: a shell on the system is asked by starting a program
    /// there. Takes the answers in when they came.
    pub fn ask(&mut self) {
        if let Some(answers) = &self.answers {
            match answers.try_recv() {
                Ok(answers) => {
                    for (id, doing) in answers {
                        if let (Some(live), Some(doing)) = (self.live.get_mut(&id), doing) {
                            live.doing = Some(doing);
                        }
                    }
                    self.answers = None;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.answers = None,
            }
        }
        if self.asked.is_some_and(|at| at.elapsed() < ASK_EVERY) {
            return;
        }
        let asked: Vec<(u64, Arc<Shell>)> = (self.live.iter())
            .filter(|(_, live)| live.ended.is_none())
            .filter_map(|(id, live)| Some((*id, live.shell.clone()?)))
            .collect();
        if asked.is_empty() {
            return;
        }
        self.asked = Some(Instant::now());
        let (tx, rx) = channel();
        self.answers = Some(rx);
        std::thread::spawn(move || {
            let answers = asked.iter().map(|(id, shell)| (*id, shells::ask(shell)));
            let _ = tx.send(answers.collect());
        });
    }

    /// Notes in `panes` what their shells are doing, for the next run:
    /// the folder each is in, and the program in front. When `keep_text`
    /// says so, what each terminal shows is kept too, in a file of its
    /// own, and the files of panes that are gone are taken away. The
    /// lines of a shell hidden behind a program that fills the screen
    /// cannot be read: the file written before stays then.
    pub fn keep_for_next_run<'a>(
        &mut self,
        panes: impl IntoIterator<Item = &'a mut TerminalPane>,
        keep_text: bool,
    ) {
        let folder = self.folder();
        let mut names = HashSet::new();
        for pane in panes {
            let Some(live) = self.live.get_mut(&pane.id) else {
                // A pane not drawn in this run keeps what it had.
                if let Some(name) = pane.kept.clone().filter(|_| keep_text) {
                    names.insert(name);
                }
                pane.kept = pane.kept.take().filter(|_| keep_text);
                continue;
            };
            // A shell on this machine is asked again: that costs nothing.
            if let Some(shell @ Shell::Here(_)) = live.shell.as_deref()
                && live.ended.is_none()
                && let Some(doing) = shells::ask(shell)
            {
                live.doing = Some(doing);
            }
            if let Some(doing) = &live.doing {
                if let Some(dir) = doing.dir.clone().filter(|dir| dir.is_dir()) {
                    pane.dir = Some(dir);
                }
                pane.was = doing.program.clone();
            }
            if live.ended.is_some() || pane.runs() {
                pane.was = None;
            }
            if !keep_text {
                pane.kept = None;
                continue;
            }
            let (Ok(session), Some(folder)) = (&live.session, &folder) else {
                continue;
            };
            // A pane that was copied names the file of the first.
            let name = (pane.kept.take())
                .filter(|name| !names.contains(name))
                .unwrap_or_else(new_name);
            names.insert(name.clone());
            pane.kept = Some(name.clone());
            let Some(text) = session.kept(KEPT_LINES) else {
                continue;
            };
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut hasher);
            let hash = hasher.finish();
            if live.written != Some(hash) && write_kept(&folder.join(&name), &text).is_ok() {
                live.written = Some(hash);
            }
        }
        let Some(folder) = folder else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_str().is_some_and(|name| names.contains(name)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// A name for the file of a pane's text that no other pane has.
fn new_name() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let now = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
        .map_or(0, |d| d.as_nanos());
    format!("{now:x}-{}", COUNT.fetch_add(1, Ordering::Relaxed))
}

/// Writes the text of a terminal to `file`, which only the user may
/// read: a terminal shows what was typed and what programs said.
fn write_kept(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(text.as_bytes())
}

/// A program and what it is given as a line the shell runs again: a
/// word with a space or a sign the shell reads is put in quotes.
fn command_line(words: &[String]) -> String {
    let plain = |w: &str| {
        !w.is_empty()
            && w.chars()
                .all(|c| c.is_alphanumeric() || "_-./=:@%+,".contains(c))
    };
    let quoted = words.iter().map(|w| match plain(w) {
        true => w.clone(),
        false => format!("'{}'", w.replace('\'', "'\\''")),
    });
    quoted.collect::<Vec<_>>().join(" ")
}

/// Whether a shortcut still runs its command while a Terminal pane has
/// the keys: one with Ctrl and Shift, but for the two the pane uses
/// itself, to copy and to paste. And F12 by itself, which focus mode
/// is left with: few programs of a shell use it.
pub fn leaves(key: &egui::KeyboardShortcut) -> bool {
    let m = key.modifiers;
    let own = matches!(key.logical_key, egui::Key::C | egui::Key::V) && !m.alt;
    (m.command && m.shift && !own) || (key.logical_key == egui::Key::F12 && m.is_none())
}

/// The id of the grid of a session, which is what has the keys.
fn widget_id(session: u64) -> egui::Id {
    egui::Id::unique(("terminal", session))
}

/// Whether `dir` is a folder, as far as its disk says so at once: a shell
/// started in one that does not answer would hang.
fn is_folder(dir: &Path) -> bool {
    let dir = dir.to_owned();
    crate::state::soon(move || dir.is_dir()).unwrap_or(false)
}

/// The folder a new shell starts in: the one the Files pane last used
/// shows, or the one its archive is in; else home.
fn start_dir(state: &AppState) -> PathBuf {
    let within = (state.active_archive.as_ref()).and_then(|a| a.file.parent().map(PathBuf::from));
    within
        .or_else(|| state.active_dir.clone())
        .filter(|dir| is_folder(dir))
        .unwrap_or_else(ffss_core::places::start)
}

/// The size of a cell of the grid: every character of the font is as
/// wide as this one.
fn cell_size(ui: &Ui, font: &FontId) -> egui::Vec2 {
    ui.fonts_mut(|f| vec2(f.glyph_width(font, 'M'), f.row_height(font)))
}

pub fn ui(mut head: Head<'_>, tile: TileId, pane: &mut TerminalPane, state: &mut AppState) {
    // The first shell of the pane in this run, which takes up what the
    // last run kept.
    let first = pane.id == 0;
    if first {
        pane.id = state.terminals.take_id();
    }
    let mut live = state.terminals.live.remove(&pane.id);
    let mut again = false;
    // What is done with the program the last run offers to run again.
    let mut offered = None;
    {
        let bar = head.bar();
        let ended = live.as_ref().and_then(|l| l.ended);
        let program = pane.program_name();
        let title = (live.as_ref().and_then(|l| l.title.clone()))
            .or_else(|| program.clone())
            .or_else(|| pane.dir.as_ref().map(|dir| dir.display().to_string()))
            .unwrap_or_default();
        if let Some(code) = ended {
            let (again_label, hover, what) = match &program {
                Some(name) => ("Run again", "Run it again (Enter)", name.clone()),
                None => (
                    "Start again",
                    "Start a new shell in the same folder (Enter)",
                    "The shell".to_owned(),
                ),
            };
            if bar.button(again_label).on_hover_text(hover).clicked() {
                again = true;
            }
            if program.is_some()
                && bar
                    .button("Open a shell")
                    .on_hover_text("Start a shell in the same folder")
                    .clicked()
            {
                pane.run = None;
                pane.line = None;
                again = true;
            }
            bar.weak(match code {
                Some(code) if code != 0 => format!("{what} ended with code {code}."),
                _ => format!("{what} ended."),
            });
        } else if let Some(words) = live.as_ref().and_then(|l| l.offer.as_ref()) {
            let line = command_line(words);
            let hover = format!("Run {line} in the shell again");
            if bar.button("Run again").on_hover_text(hover).clicked() {
                offered = Some(true);
            }
            if bar.button("Not now").clicked() {
                offered = Some(false);
            }
            let said = format!("{line} was running when ffss closed.");
            bar.add(egui::Label::new(RichText::new(said).weak()).truncate());
        } else {
            let mut on = pane.closes_when_done(state.close_done_terminals);
            let hover = "Close this pane when its command ends with no error. \
                         One that fails stays open, so that what it wrote can be read";
            if bar
                .checkbox(&mut on, "Close when done")
                .on_hover_text(hover)
                .changed()
            {
                pane.close_when_done = Some(on);
            }
            bar.add(egui::Label::new(RichText::new(title).strong()).truncate());
        }
    }
    let ui = &mut head.body();
    let font = ffss_ui::fonts::terminal_font(ui.ctx(), ui.style());
    let cell = cell_size(ui, &font);
    let rect = ui.available_rect_before_wrap();
    let pixels = ui.pixels_per_point();
    let size = Size {
        cols: (rect.width() / cell.x).floor().clamp(2.0, 1000.0) as u16,
        rows: (rect.height() / cell.y).floor().clamp(1.0, 1000.0) as u16,
        cell: ((cell.x * pixels) as u16, (cell.y * pixels) as u16),
    };
    let mut live = live.take().unwrap_or_else(|| {
        let dir =
            (pane.dir.clone().filter(|dir| is_folder(dir))).unwrap_or_else(|| start_dir(state));
        pane.dir = Some(dir.clone());
        let wake = state.wake.clone();
        // A program the user asked to run, also on the system from a
        // Flatpak; else the shell, which in a Flatpak is the user's shell
        // on the system.
        // The shell on the system writes the number it has there to a
        // file, to be asked about.
        let mut number = None;
        let program = match (&pane.line, &pane.run) {
            (Some(line), _) => ffss_core::usercmd::in_terminal(line, &dir).map(Some),
            (None, Some(file)) => ffss_core::run::in_terminal(file).map(Some),
            (None, None) => Ok((state.terminals.program.clone()).or_else(|| {
                number = shells::number_file();
                ffss_core::host::shell(&dir, number.as_deref())
            })),
        };
        // What the terminal showed when ffss closed, shown again dim.
        let before = (pane.kept.as_ref())
            .filter(|_| first && state.keep_terminal_text)
            .zip(state.terminals.folder())
            .and_then(|(name, folder)| std::fs::read_to_string(folder.join(name)).ok());
        let session = program.and_then(|program| {
            let start = Start {
                dir: Some(dir.clone()),
                program,
                size,
                before,
            };
            Session::start(start, move || wake.call())
        });
        let shell = match (&session, number) {
            (Ok(_), Some(number)) => Some(Shell::OnSystem(number)),
            (Ok(session), None) if !pane.runs() => session.pid().map(Shell::Here),
            _ => None,
        };
        Live {
            session,
            screen: Screen::default(),
            title: None,
            ended: None,
            selecting: false,
            held: None,
            told: None,
            had_keys: false,
            // Someone who opens a terminal is about to type in it.
            take_keys: true,
            seen: ui.ctx().cumulative_frame_nr(),
            wheel: 0.0,
            shell: shell.map(Arc::new),
            doing: None,
            offer: pane.was.clone().filter(|_| first && !pane.runs()),
            written: None,
        }
    });
    if let Some(run) = offered {
        if let (true, Some(words), Ok(session)) = (run, &live.offer, &live.session) {
            session.text(&command_line(words));
            session.key(Key::Enter, Mods::NONE);
        }
        live.offer = None;
        live.take_keys = true;
    }
    // A terminal in a drawer that slides in takes the keys, as one that
    // drops down from the top of a desktop does: the keys that showed it
    // are followed by a command.
    let frame = ui.ctx().cumulative_frame_nr();
    let slid_in = live.seen + 1 < frame && Edge::of_tile(tile).is_some();
    if slid_in && state.shell.focused_pane == Some(tile) {
        live.take_keys = true;
    }
    live.seen = frame;
    let ended_before = live.ended;
    again |= grid_ui(ui, rect, size, (font, cell), pane.id, &mut live, state);
    // A command that ended well closes the pane, with its session, when
    // the pane says so. The pane goes in the next frame; its session no
    // longer lives.
    let ended_now = live.ended.filter(|_| ended_before.is_none());
    if let Some(code) = ended_now
        && pane.closes_on(state.close_done_terminals, code)
    {
        let what = pane
            .program_name()
            .unwrap_or_else(|| "The shell".to_owned());
        state.info(format!("{what} ended, and its terminal closed"));
        let op = PaneOp::Close;
        state.shell.ask(Ask::Pane {
            op,
            tile: Some(tile),
        });
        ui.ctx().request_repaint();
        return;
    }
    match again {
        // The pane starts a new shell when it is drawn next.
        true => ui.ctx().request_repaint(),
        false => drop(state.terminals.live.insert(pane.id, live)),
    }
}

/// The grid of a session, with its keys and its mouse. True when a new
/// shell was asked for.
fn grid_ui(
    ui: &mut Ui,
    rect: Rect,
    size: Size,
    (font, cell): (FontId, egui::Vec2),
    id: u64,
    live: &mut Live,
    state: &mut AppState,
) -> bool {
    let session = match &mut live.session {
        Ok(session) => session,
        Err(why) => {
            ui.colored_label(ui.visuals().error_fg_color, why.as_str());
            return ui.button("Try again").clicked();
        }
    };
    for said in session.poll() {
        match said {
            Said::Title(title) => live.title = title,
            Said::Copy(text) => state.to_clipboard = Some(text),
            Said::Bell => {}
            Said::Ended(code) => live.ended = Some(code),
        }
    }
    session.resize(size);
    let colors = theme::colors(ui.ctx());
    let paint = Paint::new(ui, &colors, font, cell);
    session.set_palette(paint.palette());

    let wid = widget_id(id);
    let r = ui.interact(rect, wid, Sense::click_and_drag());
    if std::mem::take(&mut live.take_keys) || (r.is_pointer_button_down_on() && !r.has_focus()) {
        r.request_focus();
    }
    // The keys that would move the focus on are the shell's.
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            wid,
            egui::EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        );
    });
    // A menu that is open has the keys: Escape closes it.
    let has_keys = r.has_focus() && !state.modal && !egui::Popup::is_any_open(ui.ctx());
    if has_keys != live.had_keys {
        live.had_keys = has_keys;
        session.focused(has_keys);
    }
    let mut again = false;
    if has_keys {
        match live.ended {
            Some(_) => {
                again = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            }
            None => keys(ui, session, state, &live.screen),
        }
    }
    let grid = Grid {
        origin: rect.min,
        cell,
        cols: usize::from(size.cols),
        rows: usize::from(size.rows),
    };
    mouse(ui, &r, &grid, live, state);
    if let Ok(session) = &live.session {
        session.screen(&mut live.screen);
    }
    paint.screen(ui, rect, &live.screen, has_keys);
    r.widget_info(|| {
        let text = format!("Terminal\n{}", live.screen.text());
        egui::WidgetInfo::labeled(egui::Role::Terminal, true, text)
    });
    again
}

/// Where the cells of the grid are in the window.
struct Grid {
    origin: Pos2,
    cell: egui::Vec2,
    cols: usize,
    rows: usize,
}

impl Grid {
    /// The cell at a point of the window, the nearest one for a point
    /// outside the grid, and whether the point is in its right half.
    fn at(&self, pos: Pos2) -> (usize, usize, bool) {
        let x = ((pos.x - self.origin.x) / self.cell.x).max(0.0);
        let y = ((pos.y - self.origin.y) / self.cell.y).max(0.0);
        let col = (x as usize).min(self.cols.saturating_sub(1));
        let row = (y as usize).min(self.rows.saturating_sub(1));
        (col, row, x.fract() >= 0.5 || x as usize >= self.cols)
    }

    fn rect(&self, col: usize, row: usize, cols: usize) -> Rect {
        let min = self.origin + vec2(col as f32 * self.cell.x, row as f32 * self.cell.y);
        Rect::from_min_size(min, vec2(cols as f32 * self.cell.x, self.cell.y))
    }
}

fn mods(m: egui::Modifiers) -> Mods {
    Mods {
        shift: m.shift,
        alt: m.alt,
        // On a Mac, Cmd is the key of the app's commands and Ctrl is
        // the shell's. Elsewhere the two are one key.
        ctrl: m.ctrl || (m.command && !cfg!(target_os = "macos")),
    }
}

/// The key of a terminal that a key of the window is, if it is one that
/// is not text.
fn named(key: egui::Key) -> Option<Key> {
    use egui::Key as K;
    Some(match key {
        K::Enter => Key::Enter,
        K::Tab => Key::Tab,
        K::Backspace => Key::Backspace,
        K::Escape => Key::Escape,
        K::ArrowUp => Key::Up,
        K::ArrowDown => Key::Down,
        K::ArrowLeft => Key::Left,
        K::ArrowRight => Key::Right,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::Insert => Key::Insert,
        K::Delete => Key::Delete,
        _ => {
            let number = key.name().strip_prefix('F')?.parse().ok()?;
            Key::F(number)
        }
    })
}

/// The character on a key, for the keys Ctrl makes something of.
fn key_char(key: egui::Key) -> Option<char> {
    use egui::Key as K;
    Some(match key {
        K::Space => ' ',
        K::Minus => '-',
        K::OpenBracket => '[',
        K::CloseBracket => ']',
        K::Backslash => '\\',
        K::Slash => '/',
        K::Questionmark => '?',
        _ => {
            let mut name = key.name().chars();
            let c = name.next().filter(char::is_ascii_alphanumeric)?;
            name.next().is_none().then_some(c)?
        }
    })
}

/// Hands the keys of this frame to the shell, and takes them from the
/// window so that nothing else acts on them.
fn keys(ui: &Ui, session: &Session, state: &mut AppState, screen: &Screen) {
    let mac = cfg!(target_os = "macos");
    let mut mine = Vec::new();
    ui.input_mut(|i| {
        i.events.retain(|event| {
            use egui::Event as E;
            let take = matches!(
                event,
                E::Text(_) | E::Key { .. } | E::Copy | E::Cut | E::Paste(_) | E::Ime(_)
            );
            if take {
                mine.push(event.clone());
            }
            !take
        });
    });
    // What is selected goes to the clipboard, and is selected no more.
    let copy = |state: &mut AppState| match session.selected() {
        Some(text) => {
            state.to_clipboard = Some(text);
            session.unselect();
            true
        }
        None => false,
    };
    let ctrl = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    let alt = ui.input(|i| i.modifiers.alt);
    for event in mine {
        match event {
            // Alt with a letter is Escape and the letter, except on a
            // Mac, where it types another letter.
            egui::Event::Text(text) if alt && !mac => session.text(&format!("\x1b{text}")),
            egui::Event::Text(text) => session.text(&text),
            egui::Event::Ime(egui::ImeEvent::Commit(text)) => session.text(&text),
            egui::Event::Paste(text) => session.paste(&text),
            // Cmd+C on a Mac copies. Elsewhere the window hands over
            // Ctrl+C as this: it copies what is selected, and with
            // nothing selected it is the key that stops a program.
            egui::Event::Copy => {
                if !copy(state) && !mac {
                    session.key(Key::Char('c'), ctrl);
                }
            }
            egui::Event::Cut if !mac => drop(session.key(Key::Char('x'), ctrl)),
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let chord = modifiers.command && modifiers.shift && !modifiers.alt;
                let page = screen.rows.saturating_sub(1).max(1) as i32;
                match key {
                    egui::Key::C if chord => drop(copy(state)),
                    egui::Key::V if chord => {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                    // A program that fills the screen has nothing to
                    // scroll back to, and gets the key.
                    egui::Key::PageUp if modifiers.shift_only() && !screen.full_screen => {
                        session.scroll(page);
                    }
                    egui::Key::PageDown if modifiers.shift_only() && !screen.full_screen => {
                        session.scroll(-page);
                    }
                    _ => {
                        let key = named(key).or_else(|| {
                            // Without Ctrl, the key of a character
                            // arrives as text.
                            key_char(key)
                                .filter(|_| mods(modifiers).ctrl)
                                .map(Key::Char)
                        });
                        if let Some(key) = key {
                            session.key(key, mods(modifiers));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// What the mouse does in the grid: a program that asked is told, and
/// otherwise a drag selects, the wheel scrolls back and the right button
/// opens a menu. Shift keeps the mouse from a program.
fn mouse(ui: &Ui, r: &egui::Response, grid: &Grid, live: &mut Live, state: &mut AppState) {
    let Ok(session) = &live.session else {
        return;
    };
    let (modifiers, pos) = ui.input(|i| (i.modifiers, i.pointer.latest_pos()));
    let over = r.contains_pointer();
    let m = mods(modifiers);
    let to_program = live.screen.mouse && !modifiers.shift && live.ended.is_none();

    if let Some(pos) = pos.filter(|_| over && !modifiers.command) {
        // The wheel says how far in points: a line is as high as a row.
        live.wheel += ui.input(|i| i.smooth_scroll_delta().y);
        let lines = (live.wheel / grid.cell.y).trunc();
        live.wheel -= lines * grid.cell.y;
        if lines != 0.0 {
            let (col, row, _) = grid.at(pos);
            session.wheel(lines as i32, col, row, m);
        }
    }

    if to_program {
        live.selecting = false;
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    let button = match button {
                        egui::PointerButton::Primary => Button::Left,
                        egui::PointerButton::Middle => Button::Middle,
                        egui::PointerButton::Secondary => Button::Right,
                        _ => continue,
                    };
                    // A button let go outside the grid was still
                    // pressed in it.
                    if !(over && pressed) && live.held != Some(button) {
                        continue;
                    }
                    let (col, row, _) = grid.at(pos);
                    let motion = if pressed {
                        Motion::Press
                    } else {
                        Motion::Release
                    };
                    session.mouse(Some(button), motion, col, row, m);
                    live.held = pressed.then_some(button);
                    live.told = Some((col, row));
                }
                egui::Event::PointerMoved(pos) if over || live.held.is_some() => {
                    let (col, row, _) = grid.at(pos);
                    if live.told != Some((col, row)) {
                        live.told = Some((col, row));
                        session.mouse(live.held, Motion::Move, col, row, m);
                    }
                }
                _ => {}
            }
        }
        return;
    }
    live.held = None;

    let (pressed, down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
    if let Some(pos) = pos {
        let (col, row, right) = grid.at(pos);
        if pressed && over {
            session.select(Select::Chars, col, row, right);
            live.selecting = true;
        } else if live.selecting && down {
            session.select_to(col, row, right);
            // Past the top or the bottom, the screen follows.
            if pos.y < r.rect.top() {
                session.scroll(1);
                ui.ctx().request_repaint();
            } else if pos.y > r.rect.bottom() {
                session.scroll(-1);
                ui.ctx().request_repaint();
            }
        }
        // A second click takes the word, a third the line.
        if r.triple_clicked() {
            session.select(Select::Lines, col, row, right);
        } else if r.double_clicked() {
            session.select(Select::Words, col, row, right);
        }
    }
    if !down {
        live.selecting = false;
    }

    let mut paste = false;
    r.context_menu(|ui| {
        let selected = session.selected();
        if ui
            .add_enabled(selected.is_some(), egui::Button::new("Copy"))
            .clicked()
        {
            state.to_clipboard = selected;
            session.unselect();
        }
        paste = ui.button("Paste").clicked();
    });
    if paste {
        // What is pasted arrives as a key press does, for the pane
        // that has the keys.
        live.take_keys = true;
        (ui.ctx()).send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
}

/// A separator of Powerline (U+E0B0 to U+E0BF, from the Private Use
/// Area, which prompts and status lines write between their parts) as a
/// shape that fills the cell `at` from edge to edge: a font's glyph for
/// it is drawn as tall as the font, not as the cell, and leaves a seam.
/// None for any other character.
fn powerline(c: char, at: Rect, color: Color32) -> Option<egui::Shape> {
    let (l, r, t, b, y) = (at.left(), at.right(), at.top(), at.bottom(), at.center().y);
    let fill = |points: Vec<Pos2>| egui::Shape::convex_polygon(points, color, Stroke::NONE);
    let line = |points: Vec<Pos2>| egui::Shape::line(points, Stroke::new(1.0, color));
    // Half of an ellipse, its flat side on the edge at `x`, bulging
    // towards the other edge (`dir` 1.0 to the right, -1.0 to the left).
    let half = |x: f32, dir: f32| -> Vec<Pos2> {
        const STEPS: usize = 16;
        (0..=STEPS)
            .map(|i| {
                let a = std::f32::consts::PI * (i as f32 / STEPS as f32 - 0.5);
                pos2(
                    x + dir * at.width() * a.cos(),
                    y + at.height() / 2.0 * a.sin(),
                )
            })
            .collect()
    };
    Some(match c {
        '\u{E0B0}' => fill(vec![pos2(l, t), pos2(r, y), pos2(l, b)]),
        '\u{E0B1}' => line(vec![pos2(l, t), pos2(r, y), pos2(l, b)]),
        '\u{E0B2}' => fill(vec![pos2(r, t), pos2(r, b), pos2(l, y)]),
        '\u{E0B3}' => line(vec![pos2(r, t), pos2(l, y), pos2(r, b)]),
        '\u{E0B4}' => fill(half(l, 1.0)),
        '\u{E0B5}' => line(half(l, 1.0)),
        '\u{E0B6}' => fill(half(r, -1.0)),
        '\u{E0B7}' => line(half(r, -1.0)),
        '\u{E0B8}' => fill(vec![pos2(l, t), pos2(r, b), pos2(l, b)]),
        '\u{E0B9}' => line(vec![pos2(l, t), pos2(r, b)]),
        '\u{E0BA}' => fill(vec![pos2(r, t), pos2(r, b), pos2(l, b)]),
        '\u{E0BB}' => line(vec![pos2(r, t), pos2(l, b)]),
        '\u{E0BC}' => fill(vec![pos2(l, t), pos2(r, t), pos2(l, b)]),
        '\u{E0BD}' => line(vec![pos2(l, b), pos2(r, t)]),
        '\u{E0BE}' => fill(vec![pos2(l, t), pos2(r, t), pos2(r, b)]),
        '\u{E0BF}' => line(vec![pos2(l, t), pos2(r, b)]),
        _ => return None,
    })
}

/// What the grid is painted with.
struct Paint {
    font: FontId,
    cell: egui::Vec2,
    text: Color32,
    strong: Color32,
    ground: Color32,
    selection: Color32,
    selection_text: Color32,
    bar: Color32,
    ansi: [Color32; 16],
}

/// How a run of characters is drawn.
#[derive(Clone, Copy, PartialEq)]
struct Style {
    color: Color32,
    italic: bool,
    underline: bool,
    strike: bool,
}

impl Paint {
    fn new(ui: &Ui, colors: &theme::Colors, font: FontId, cell: egui::Vec2) -> Self {
        let v = ui.visuals();
        Paint {
            font,
            cell,
            text: v.text_color(),
            strong: v.strong_text_color(),
            ground: v.text_edit_bg_color(),
            selection: v.selection.bg_fill,
            selection_text: v.selection.stroke.color,
            bar: v.widgets.inactive.bg_fill,
            ansi: colors.terminal,
        }
    }

    /// The colours, for the programs that ask which they are.
    fn palette(&self) -> Palette {
        let rgb = |c: Color32| [c.r(), c.g(), c.b()];
        Palette {
            text: rgb(self.text),
            ground: rgb(self.ground),
            ansi: self.ansi.map(rgb),
        }
    }

    /// A colour of a cell. No font here is bold, so bold text is the
    /// bright one of its colour, as terminals without a bold font have
    /// it.
    fn color(&self, color: Color, bold: bool) -> Color32 {
        match color {
            Color::Text if bold => self.strong,
            Color::Text => self.text,
            Color::Ground => self.ground,
            Color::Ansi(i) if bold && i < 8 => self.ansi[usize::from(i) + 8],
            Color::Ansi(i) => self.ansi[usize::from(i) % 16],
            Color::Rgb([r, g, b]) => Color32::from_rgb(r, g, b),
        }
    }

    fn style(&self, cell: &Cell) -> Style {
        let color = match cell.selected {
            true => self.selection_text,
            false => {
                let color = self.color(cell.fg, cell.bold);
                // Dim text lets the ground through.
                if cell.dim {
                    color.gamma_multiply(0.6)
                } else {
                    color
                }
            }
        };
        Style {
            color,
            italic: cell.italic,
            underline: cell.underline,
            strike: cell.strike,
        }
    }

    /// Draws `text` from the left edge of a cell.
    fn run(&self, p: &egui::Painter, at: Pos2, text: &str, style: Style) {
        self.run_in(p, at, text, style, self.font.clone());
    }

    /// Draws one character that is not plain ASCII, with the marks that
    /// go with it, from the left edge of the cell `one`. The separators of
    /// Powerline are drawn by hand, so that they meet the cells beside
    /// them as other terminals draw them. Any other sign that is wider
    /// than `room` (its cell, or two for a wide one or one with a blank
    /// after it), such as an emoji or an icon of a Nerd Font, which are a
    /// whole em wide, is made smaller to fit, in the middle of the row.
    fn alone(&self, p: &egui::Painter, one: Rect, room: Rect, text: &str, style: Style) {
        let mut chars = text.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && let Some(shape) = powerline(c, one, style.color)
        {
            p.add(shape);
            return;
        }
        let width = |font: FontId| p.layout_no_wrap(text.to_owned(), font, style.color).size();
        let size = width(self.font.clone());
        if size.x <= room.width() + 0.5 || size.x <= 0.0 {
            self.run(p, one.min, text, style);
            return;
        }
        let font = FontId::new(
            self.font.size * room.width() / size.x,
            self.font.family.clone(),
        );
        let fits = width(font.clone());
        let at = pos2(
            room.left() + (room.width() - fits.x) / 2.0,
            one.center().y - fits.y / 2.0,
        );
        self.run_in(p, at, text, style, font);
    }

    /// Draws `text` in `font` from `at`, its top left corner.
    fn run_in(&self, p: &egui::Painter, at: Pos2, text: &str, style: Style, font: FontId) {
        let text = text.trim_end_matches(' ');
        if text.is_empty() {
            return;
        }
        if !(style.italic || style.underline || style.strike) {
            p.text(at, Align2::LEFT_TOP, text, font, style.color);
            return;
        }
        let line = Stroke::new(1.0, style.color);
        let format = egui::TextFormat {
            font_id: font,
            color: style.color,
            italics: style.italic,
            underline: if style.underline { line } else { Stroke::NONE },
            strikethrough: if style.strike { line } else { Stroke::NONE },
            ..Default::default()
        };
        let job = egui::text::LayoutJob::single_section(text.to_owned(), format);
        p.galley(at, p.layout_job(job), style.color);
    }

    fn screen(&self, ui: &Ui, rect: Rect, screen: &Screen, has_keys: bool) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, self.ground);
        let grid = Grid {
            origin: rect.min,
            cell: self.cell,
            cols: screen.cols,
            rows: screen.rows,
        };
        let mut marks = screen.marks.iter().peekable();
        for row in 0..screen.rows {
            let cells = &screen.cells[row * screen.cols..(row + 1) * screen.cols];
            // What is behind the text, a run of one colour at a time.
            let behind = |cell: &Cell| match cell.selected {
                true => self.selection,
                false => self.color(cell.bg, false),
            };
            let mut from = 0;
            for col in 1..=cells.len() {
                let color = behind(&cells[from]);
                if col == cells.len() || behind(&cells[col]) != color {
                    if color != self.ground {
                        p.rect_filled(grid.rect(from, row, col - from), 0.0, color);
                    }
                    from = col;
                }
            }
            // The text. Letters of one style are drawn as one piece. A
            // character that may be wider or narrower than a cell is
            // drawn alone, so that what follows it stays in its column.
            let mut run = String::new();
            let mut run_at = 0;
            let mut run_style = None;
            let flush = |run: &mut String, at: usize, style: &mut Option<Style>| {
                if let Some(style) = style.take() {
                    self.run(&p, grid.rect(at, row, 1).min, run, style);
                }
                run.clear();
            };
            for (col, cell) in cells.iter().enumerate() {
                let at = row * screen.cols + col;
                let mut marked = String::new();
                while let Some((_, mark)) = marks.next_if(|(place, _)| *place <= at) {
                    marked.push(*mark);
                }
                if cell.spacer {
                    continue;
                }
                let plain = !(cell.underline || cell.strike);
                if cell.ch == ' ' && plain && marked.is_empty() {
                    // A blank is part of whatever run it is in.
                    if run_style.is_some() {
                        run.push(' ');
                    }
                    continue;
                }
                let style = self.style(cell);
                if !cell.ch.is_ascii() || cell.wide || !marked.is_empty() {
                    flush(&mut run, run_at, &mut run_style);
                    let alone = format!("{}{marked}", cell.ch);
                    // An icon may take the blank after it, as other
                    // terminals let it.
                    let next_blank = cells.get(col + 1).is_some_and(|c| c.ch == ' ');
                    let span = if cell.wide || next_blank { 2 } else { 1 };
                    let room = grid.rect(col, row, 1).union(grid.rect(col, row, span));
                    self.alone(&p, grid.rect(col, row, 1), room, &alone, style);
                    continue;
                }
                if run_style != Some(style) {
                    flush(&mut run, run_at, &mut run_style);
                    run_at = col;
                    run_style = Some(style);
                }
                run.push(cell.ch);
            }
            flush(&mut run, run_at, &mut run_style);
        }
        if let Some(cursor) = screen.cursor {
            let cell = screen.cell(cursor.col, cursor.row);
            let at = grid.rect(cursor.col, cursor.row, if cell.wide { 2 } else { 1 });
            let color = self.text;
            let thin = (self.cell.y / 8.0).max(1.0);
            match (cursor.shape, has_keys) {
                // Without the keys, the cursor is an outline.
                (CursorShape::Hollow, _) | (_, false) => {
                    p.rect_stroke(at, 0.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
                }
                (CursorShape::Block, true) => {
                    p.rect_filled(at, 0.0, color);
                    let style = Style {
                        color: self.ground,
                        ..self.style(cell)
                    };
                    let one = grid.rect(cursor.col, cursor.row, 1);
                    self.alone(&p, one, at, &cell.ch.to_string(), style);
                }
                (CursorShape::Underline, true) => {
                    let line = Rect::from_min_max(pos2(at.left(), at.bottom() - thin), at.max);
                    p.rect_filled(line, 0.0, color);
                }
                (CursorShape::Beam, true) => {
                    let line = Rect::from_min_max(at.min, pos2(at.left() + thin, at.bottom()));
                    p.rect_filled(line, 0.0, color);
                }
            }
        }
        // While it is scrolled back, a bar at the right says how far.
        if screen.scrolled > 0 {
            let all = (screen.history + screen.rows) as f32;
            let top = (screen.history - screen.scrolled.min(screen.history)) as f32 / all;
            let part = (screen.rows as f32 / all).max(12.0 / rect.height().max(12.0));
            let y = rect.top() + top * rect.height();
            let bar = Rect::from_min_max(
                pos2(rect.right() - 4.0, y),
                pos2(rect.right(), (y + part * rect.height()).min(rect.bottom())),
            );
            p.rect_filled(bar, 2.0, self.bar);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_the_window_is_a_cell_and_one_of_its_halves() {
        let grid = Grid {
            origin: pos2(100.0, 50.0),
            cell: vec2(8.0, 16.0),
            cols: 80,
            rows: 24,
        };
        assert_eq!(grid.at(pos2(100.0, 50.0)), (0, 0, false));
        assert_eq!(grid.at(pos2(121.0, 83.0)), (2, 2, true));
        assert_eq!(grid.at(pos2(117.0, 66.0)), (2, 1, false));
        // Outside, it is the nearest cell: a drag goes on past the edge.
        assert_eq!(grid.at(pos2(10.0, 10.0)), (0, 0, false));
        assert_eq!(grid.at(pos2(5000.0, 5000.0)), (79, 23, true));
        assert_eq!(grid.rect(2, 1, 2).min, pos2(116.0, 66.0));
        assert_eq!(grid.rect(2, 1, 2).size(), vec2(16.0, 16.0));
    }

    #[test]
    fn powerline_separators_fill_their_cell() {
        let at = Rect::from_min_size(pos2(10.0, 20.0), vec2(8.0, 16.0));
        for c in '\u{E0B0}'..='\u{E0BF}' {
            let shape = powerline(c, at, Color32::WHITE).expect("drawn by hand");
            let bounds = shape.visual_bounding_rect();
            assert!(
                at.expand(1.0).contains_rect(bounds),
                "{c:?} stays in its cell"
            );
            assert!(
                bounds.height() >= at.height() - 0.5,
                "{c:?} is as tall as the cell"
            );
        }
        // The rounded ends are as wide as the cell too.
        let round = powerline('\u{E0B4}', at, Color32::WHITE).unwrap();
        assert!(round.visual_bounding_rect().width() >= at.width() - 0.5);
        for c in ['a', '\u{E0A0}', '\u{E0C0}', '\u{F07B}'] {
            assert!(powerline(c, at, Color32::WHITE).is_none(), "{c:?}");
        }
    }

    #[test]
    fn keys_of_the_window_are_keys_of_a_terminal() {
        assert_eq!(named(egui::Key::ArrowUp), Some(Key::Up));
        assert_eq!(named(egui::Key::F5), Some(Key::F(5)));
        assert_eq!(named(egui::Key::F12), Some(Key::F(12)));
        assert_eq!(named(egui::Key::A), None);
        assert_eq!(named(egui::Key::F), None);
        assert_eq!(key_char(egui::Key::C), Some('C'));
        assert_eq!(key_char(egui::Key::Num2), Some('2'));
        assert_eq!(key_char(egui::Key::Space), Some(' '));
        assert_eq!(key_char(egui::Key::OpenBracket), Some('['));
        assert_eq!(key_char(egui::Key::F5), None);
        assert_eq!(key_char(egui::Key::Enter), None);
    }

    #[test]
    fn only_ctrl_and_shift_chords_are_left_to_the_app() {
        use egui::{Key, KeyboardShortcut as Ks, Modifiers as M};
        assert!(leaves(&Ks::new(M::COMMAND | M::SHIFT, Key::P)));
        assert!(leaves(&Ks::new(M::COMMAND | M::SHIFT, Key::T)));
        // These are the pane's own: copy and paste.
        assert!(!leaves(&Ks::new(M::COMMAND | M::SHIFT, Key::C)));
        assert!(!leaves(&Ks::new(M::COMMAND | M::SHIFT, Key::V)));
        // And these mean something to a shell or to a program in it.
        assert!(!leaves(&Ks::new(M::COMMAND, Key::L)));
        assert!(!leaves(&Ks::new(M::NONE, Key::F5)));
        assert!(!leaves(&Ks::new(M::ALT, Key::ArrowLeft)));
        assert!(!leaves(&Ks::new(M::NONE, Key::Delete)));
    }

    #[test]
    fn a_pane_is_saved_with_its_folder_and_without_its_shell() {
        let mut pane = TerminalPane::at("/home/anna".into());
        pane.id = 7;
        let json = serde_json::to_string(&pane).unwrap();
        assert_eq!(json, r#"{"dir":"/home/anna"}"#);
        let back: TerminalPane = serde_json::from_str(&json).unwrap();
        assert_eq!(back, TerminalPane::at("/home/anna".into()));
        // One that never started names no folder.
        assert_eq!(
            serde_json::to_string(&TerminalPane::default()).unwrap(),
            "{}"
        );
    }

    #[test]
    fn a_pane_closes_on_an_end_with_no_error_by_its_tick_or_the_usual() {
        let mut pane = TerminalPane::at("/home/anna".into());
        // It follows the option for every pane until it is ticked.
        assert!(pane.closes_on(true, Some(0)));
        assert!(!pane.closes_on(false, Some(0)));
        // A failure, or a stop by a signal, leaves it open.
        assert!(!pane.closes_on(true, Some(1)));
        assert!(!pane.closes_on(true, None));
        // Its own tick wins either way, and is kept for the next run.
        pane.close_when_done = Some(true);
        assert!(pane.closes_on(false, Some(0)));
        let json = serde_json::to_string(&pane).unwrap();
        assert_eq!(json, r#"{"dir":"/home/anna","close_when_done":true}"#);
        let back: TerminalPane = serde_json::from_str(&json).unwrap();
        assert_eq!(back, pane);
        pane.close_when_done = Some(false);
        assert!(!pane.closes_on(true, Some(0)));
    }
}
