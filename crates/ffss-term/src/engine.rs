//! The session, made of a terminal library: `alacritty_terminal` reads
//! what the programs write, keeps the screen and the lines scrolled off
//! it, and runs the shell on a pty (on Windows, on ConPTY). This is the
//! one file that names the library.
//!
//! The library reads the shell on a thread of its own and tells this
//! side with events. They are kept in a channel until [`Session::poll`]
//! takes them, and each one wakes the app for a new frame.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, TermMode, color};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{self, NamedColor, Rgb};

use crate::keys::{self, Button, Key, Mods, Motion};
use crate::{Cell, Color, Cursor, CursorShape, Palette, Said, Screen, Select, Size, Start};

/// How many lines that scrolled off the screen are kept.
const HISTORY: usize = 10_000;

/// Hands the library's events to the session, and wakes the app.
#[derive(Clone)]
struct Listener {
    tx: Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.tx.send(event);
        (self.wake)();
    }
}

/// The size of a screen, as the library asks for it.
struct Room(Size);

impl Dimensions for Room {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.0.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.0.cols)
    }
}

fn window_size(size: Size) -> WindowSize {
    WindowSize {
        num_lines: size.rows,
        num_cols: size.cols,
        cell_width: size.cell.0,
        cell_height: size.cell.1,
    }
}

/// A shell that runs, and the screen of its programs.
pub struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    to_shell: EventLoopSender,
    events: Receiver<Event>,
    size: Size,
    palette: Option<Palette>,
    ended: bool,
    /// The number the system gave the program on the terminal, where it
    /// gives one.
    pid: Option<u32>,
}

impl Session {
    /// Starts the shell. `wake` is called, from another thread, each
    /// time there is something new to draw or to [`Session::poll`].
    pub fn start(start: Start, wake: impl Fn() + Send + Sync + 'static) -> Result<Session, String> {
        let size = Size {
            cols: start.size.cols.max(2),
            rows: start.size.rows.max(1),
            ..start.size
        };
        let (tx, events) = channel();
        let listener = Listener {
            tx,
            wake: Arc::new(wake),
        };
        // What a program is told this terminal can do: what xterm can,
        // which every system knows, and colours by their red, green and
        // blue.
        let env = HashMap::from([
            ("TERM".to_owned(), "xterm-256color".to_owned()),
            ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ]);
        let options = tty::Options {
            shell: (start.program).map(|(program, args)| tty::Shell::new(program, args)),
            working_directory: start.dir.filter(|dir| dir.is_dir()),
            drain_on_exit: true,
            env,
            // What the program is given is passed on as it is written.
            #[cfg(windows)]
            escape_args: true,
        };
        let pty = tty::new(&options, window_size(size), 0)
            .map_err(|e| format!("The shell could not be started: {e}"))?;
        #[cfg(unix)]
        let pid = Some(pty.child().id());
        #[cfg(not(unix))]
        let pid = None;
        let config = Config {
            scrolling_history: HISTORY,
            ..Config::default()
        };
        let mut term = Term::new(config, &Room(size), listener.clone());
        if let Some(before) = &start.before {
            show_before(&mut term, before);
        }
        let term = Arc::new(FairMutex::new(term));
        let reader = EventLoop::new(term.clone(), listener, pty, true, false)
            .map_err(|e| format!("The shell could not be read: {e}"))?;
        let to_shell = reader.channel();
        reader.spawn();
        Ok(Session {
            term,
            to_shell,
            events,
            size,
            palette: None,
            ended: false,
            pid,
        })
    }

    /// The number the system gave the program on the terminal: the
    /// shell, or what runs in its place. None where the system gives
    /// none.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// What the terminal showed, to be shown again in the next run (see
    /// [`Start::before`]): the lines scrolled off and the screen, the
    /// last `most` of them, with their colours. None while a program
    /// fills the screen, as an editor does: the lines of the shell are
    /// hidden behind it then.
    pub fn kept(&self, most: usize) -> Option<String> {
        self.with(|term| kept(term, most))
    }

    /// Looks at the terminal, or changes it, while the reader waits.
    ///
    /// The reader asks for its turn before it reads the shell, and keeps
    /// it until what it read is on the screen. Taking the same turn here
    /// keeps the two apart. The reader does not wait for the terminal in
    /// the middle of a read: it reads on, and when the shell has ended
    /// by then, what it had read is dropped: the last lines a program
    /// wrote before it ended. So it must never find the terminal taken.
    fn with<R>(&self, look: impl FnOnce(&mut Term<Listener>) -> R) -> R {
        let _turn = self.term.lease();
        look(&mut self.term.lock_unfair())
    }

    fn mode(&self) -> TermMode {
        self.with(|term| *term.mode())
    }

    /// Whether the shell ended. Its screen stays as it was.
    pub fn ended(&self) -> bool {
        self.ended
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Gives the screen another size. The lines are wrapped again, and
    /// the program is told.
    pub fn resize(&mut self, size: Size) {
        let size = Size {
            cols: size.cols.max(2),
            rows: size.rows.max(1),
            ..size
        };
        if size == self.size {
            return;
        }
        self.size = size;
        self.with(|term| term.resize(Room(size)));
        let _ = self.to_shell.send(Msg::Resize(window_size(size)));
    }

    /// The colours the app draws in, for the programs that ask.
    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = Some(palette);
    }

    /// Sends bytes to the program as they are.
    pub fn send(&self, bytes: impl Into<Vec<u8>>) {
        let bytes: Vec<u8> = bytes.into();
        if !bytes.is_empty() && !self.ended {
            let _ = self.to_shell.send(Msg::Input(bytes.into()));
        }
    }

    /// What was typed: it is sent, and the screen shows its end again,
    /// where the typing lands.
    fn typed(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        self.with(|term| {
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        });
        self.send(bytes);
    }

    /// Text that was typed.
    pub fn text(&self, text: &str) {
        self.typed(text.as_bytes().to_vec());
    }

    /// A key that is not text. False for one that has no bytes.
    pub fn key(&self, key: Key, mods: Mods) -> bool {
        let app_cursor = self.mode().contains(TermMode::APP_CURSOR);
        match keys::encode(key, mods, app_cursor) {
            Some(bytes) => {
                self.typed(bytes);
                true
            }
            None => false,
        }
    }

    /// Text from the clipboard.
    pub fn paste(&self, text: &str) {
        let bracketed = self.mode().contains(TermMode::BRACKETED_PASTE);
        self.typed(keys::paste(text, bracketed));
    }

    /// The pane got the keys, or lost them: a program that asked is
    /// told.
    pub fn focused(&self, focused: bool) {
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.send(if focused { "\x1b[I" } else { "\x1b[O" });
        }
    }

    /// Scrolls the screen back by `lines`, or forward again by less
    /// than none.
    pub fn scroll(&self, lines: i32) {
        self.with(|term| term.scroll_display(Scroll::Delta(lines)));
    }

    /// The wheel of the mouse over a cell, `lines` up or, below 0, down.
    /// A program that asked about the mouse is told. A program that
    /// fills the screen gets the arrow keys, as it has nothing to scroll
    /// back to. Otherwise the screen scrolls back.
    pub fn wheel(&self, lines: i32, col: usize, row: usize, mods: Mods) {
        let mode = self.mode();
        let times = lines.unsigned_abs() as usize;
        if mode.intersects(TermMode::MOUSE_MODE) && !mods.shift {
            let button = if lines > 0 {
                Button::WheelUp
            } else {
                Button::WheelDown
            };
            for _ in 0..times {
                self.mouse(Some(button), Motion::Press, col, row, mods);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) && !mods.shift {
            let key = if lines > 0 { Key::Up } else { Key::Down };
            let app_cursor = mode.contains(TermMode::APP_CURSOR);
            let bytes = keys::encode(key, Mods::NONE, app_cursor).unwrap_or_default();
            self.send(bytes.repeat(times));
        } else {
            self.scroll(lines);
        }
    }

    /// Tells a program what the mouse did at a cell, if it asked to be
    /// told about that. True when it was told.
    pub fn mouse(
        &self,
        button: Option<Button>,
        motion: Motion,
        col: usize,
        row: usize,
        mods: Mods,
    ) -> bool {
        let mode = self.mode();
        let asked = match motion {
            Motion::Press | Motion::Release => mode.intersects(TermMode::MOUSE_MODE),
            Motion::Move if button.is_some() => {
                mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
            }
            Motion::Move => mode.contains(TermMode::MOUSE_MOTION),
        };
        if !asked {
            return false;
        }
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        match keys::mouse(button, motion, col, row, mods, sgr) {
            Some(bytes) => {
                self.send(bytes);
                true
            }
            None => false,
        }
    }

    /// The place in the library's lines of a cell on screen.
    fn point(term: &Term<Listener>, col: usize, row: usize) -> Point {
        let scrolled = term.grid().display_offset() as i32;
        let row = row.min(term.screen_lines().saturating_sub(1));
        let col = col.min(term.columns().saturating_sub(1));
        Point::new(Line(row as i32 - scrolled), Column(col))
    }

    fn side(right_half: bool) -> Side {
        if right_half { Side::Right } else { Side::Left }
    }

    /// Starts a selection at a cell on screen. `right_half` says which
    /// half of the cell the pointer is on: a selection starts and ends
    /// between two characters.
    pub fn select(&self, how: Select, col: usize, row: usize, right_half: bool) {
        let kind = match how {
            Select::Chars => SelectionType::Simple,
            Select::Words => SelectionType::Semantic,
            Select::Lines => SelectionType::Lines,
        };
        self.with(|term| {
            let at = Self::point(term, col, row);
            term.selection = Some(Selection::new(kind, at, Self::side(right_half)));
        });
    }

    /// Takes the selection as far as a cell on screen.
    pub fn select_to(&self, col: usize, row: usize, right_half: bool) {
        self.with(|term| {
            let at = Self::point(term, col, row);
            if let Some(selection) = &mut term.selection {
                selection.update(at, Self::side(right_half));
            }
        });
    }

    pub fn unselect(&self) {
        self.with(|term| term.selection = None);
    }

    /// The text that is selected, if any is.
    pub fn selected(&self) -> Option<String> {
        self.with(|term| term.selection_to_string())
            .filter(|text| !text.is_empty())
    }

    /// Takes in what the programs said since the last time. Call once a
    /// frame.
    pub fn poll(&mut self) -> Vec<Said> {
        let mut said = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Title(title) => said.push(Said::Title(Some(title))),
                Event::ResetTitle => said.push(Said::Title(None)),
                Event::ClipboardStore(_, text) => said.push(Said::Copy(text)),
                // A program is not told what is on the clipboard: it
                // may be a password, and the program may run far away.
                Event::ClipboardLoad(..) => {}
                Event::ColorRequest(index, answer) => {
                    if let Some(rgb) = self.palette.and_then(|p| asked_color(&p, index)) {
                        self.send(answer(rgb));
                    }
                }
                Event::PtyWrite(text) => self.send(text),
                Event::TextAreaSizeRequest(answer) => self.send(answer(window_size(self.size))),
                Event::Bell => said.push(Said::Bell),
                Event::ChildExit(status) => {
                    self.ended = true;
                    said.push(Said::Ended(status.code()));
                }
                // The reader stopped. When the shell ended, that was
                // said just before; otherwise it could not be read.
                Event::Exit => {
                    if !self.ended {
                        self.ended = true;
                        said.push(Said::Ended(None));
                    }
                }
                Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange => {}
            }
        }
        said
    }

    /// Writes what the terminal shows now into `screen`.
    pub fn screen(&self, screen: &mut Screen) {
        self.with(|term| show(term, screen));
    }
}

impl Drop for Session {
    /// Closes the terminal: the shell is told to go, as when the window
    /// of a terminal is closed.
    fn drop(&mut self) {
        let _ = self.to_shell.send(Msg::Shutdown);
    }
}

/// Writes what an earlier run showed (`before`, made by [`kept`]) into
/// a terminal that is new, dim, and with the cursor on the line after.
fn show_before<T: EventListener>(term: &mut Term<T>, before: &str) {
    let mut parser: ansi::Processor = ansi::Processor::new();
    parser.advance(term, before.as_bytes());
    parser.advance(term, b"\x1b[0m\r\n");
    let grid = term.grid_mut();
    let (top, cursor) = (grid.topmost_line(), grid.cursor.point.line);
    let cols = grid.columns();
    for line in top.0..cursor.0 {
        for col in 0..cols {
            grid[Line(line)][Column(col)].flags.insert(Flags::DIM);
        }
    }
}

/// The text of the shell's lines with the colours and styles of its
/// cells, as a program writes them: see [`Session::kept`].
fn kept<T: EventListener>(term: &Term<T>, most: usize) -> Option<String> {
    if term.mode().contains(TermMode::ALT_SCREEN) {
        return None;
    }
    let grid = term.grid();
    let cols = grid.columns();
    let mut rows: Vec<(String, bool)> = Vec::new();
    for line in grid.topmost_line().0..=grid.bottommost_line().0 {
        let row = &grid[Line(line)];
        let wraps = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        // Up to the last cell that shows something.
        let used = (0..cols)
            .rposition(|c| {
                let cell = &row[Column(c)];
                cell.c != ' '
                    || cell.bg != ansi::Color::Named(NamedColor::Background)
                    || cell
                        .flags
                        .intersects(Flags::INVERSE | Flags::ALL_UNDERLINES)
            })
            .map_or(0, |c| c + 1);
        let mut text = String::new();
        let mut style = PLAIN;
        for c in 0..used {
            let cell = &row[Column(c)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let now = (cell.fg, cell.bg, cell.flags & STYLES);
            if style != now {
                sgr(&mut text, now);
                style = now;
            }
            if cell.flags.contains(Flags::HIDDEN) {
                text.push(' ');
                continue;
            }
            text.push(cell.c);
            text.extend(cell.zerowidth().into_iter().flatten());
        }
        if style != PLAIN {
            text.push_str("\x1b[0m");
        }
        rows.push((text, wraps && used == cols));
    }
    while rows.last().is_some_and(|(text, _)| text.is_empty()) {
        rows.pop();
    }
    if rows.is_empty() {
        return None;
    }
    let from = rows.len().saturating_sub(most);
    let mut out = String::new();
    for i in from..rows.len() {
        // A line that went on past the edge goes on without a new line,
        // and is wrapped again at the width of the next run.
        if i > from && !rows[i - 1].1 {
            out.push_str("\r\n");
        }
        out.push_str(&rows[i].0);
    }
    Some(out)
}

/// The colours and styles of text that was given none.
const PLAIN: (ansi::Color, ansi::Color, Flags) = (
    ansi::Color::Named(NamedColor::Foreground),
    ansi::Color::Named(NamedColor::Background),
    Flags::empty(),
);

/// The styles of a cell that [`kept`] keeps.
const STYLES: Flags = Flags::BOLD
    .union(Flags::DIM)
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::INVERSE)
    .union(Flags::STRIKEOUT);

/// What a program writes to give text the colours and styles `style`.
fn sgr(out: &mut String, (fg, bg, flags): (ansi::Color, ansi::Color, Flags)) {
    out.push_str("\x1b[0");
    let codes = [
        (Flags::BOLD, ";1"),
        (Flags::DIM, ";2"),
        (Flags::ITALIC, ";3"),
        (Flags::ALL_UNDERLINES, ";4"),
        (Flags::INVERSE, ";7"),
        (Flags::STRIKEOUT, ";9"),
    ];
    for (flag, code) in codes {
        if flags.intersects(flag) {
            out.push_str(code);
        }
    }
    sgr_color(out, fg, 30, 90, 38);
    sgr_color(out, bg, 40, 100, 48);
    out.push('m');
}

/// The part of [`sgr`] that gives a colour of the text (`plain` 30,
/// `bright` 90, `any` 38) or of what is behind it (40, 100, 48).
fn sgr_color(out: &mut String, color: ansi::Color, plain: usize, bright: usize, any: usize) {
    use std::fmt::Write;
    const DIM: usize = NamedColor::DimBlack as usize;
    let _ = match color {
        ansi::Color::Spec(Rgb { r, g, b }) => write!(out, ";{any};2;{r};{g};{b}"),
        ansi::Color::Indexed(i) => write!(out, ";{any};5;{i}"),
        ansi::Color::Named(name) => match name as usize {
            i @ 0..8 => write!(out, ";{}", plain + i),
            i @ 8..16 => write!(out, ";{}", bright + i - 8),
            i if (DIM..DIM + 8).contains(&i) => write!(out, ";2;{}", plain + i - DIM),
            // The colour of text or of the ground that was given none.
            _ => Ok(()),
        },
    };
}

/// The colour a program asked about, by the number terminals give it.
fn asked_color(palette: &Palette, index: usize) -> Option<Rgb> {
    let [r, g, b] = match index {
        0..=15 => palette.ansi[index],
        16..=255 => crate::fixed_color(index as u8),
        // The text, what is behind it, and the cursor.
        256 | 258 => palette.text,
        257 => palette.ground,
        _ => return None,
    };
    Some(Rgb { r, g, b })
}

/// A colour of the library as one of ours. True along with it when the
/// colour is the dim one of its kind.
fn our_color(color: ansi::Color, changed: &color::Colors) -> (Color, bool) {
    let index = match color {
        ansi::Color::Spec(Rgb { r, g, b }) => return (Color::Rgb([r, g, b]), false),
        ansi::Color::Indexed(index) => usize::from(index),
        ansi::Color::Named(name) => name as usize,
    };
    // A program can give a colour of the terminal another value.
    if let Some(Rgb { r, g, b }) = changed[index] {
        return (Color::Rgb([r, g, b]), false);
    }
    const DIM: usize = NamedColor::DimBlack as usize;
    match index {
        0..=15 => (Color::Ansi(index as u8), false),
        16..=255 => (Color::Rgb(crate::fixed_color(index as u8)), false),
        i if i == NamedColor::Background as usize => (Color::Ground, false),
        i if (DIM..DIM + 8).contains(&i) => (Color::Ansi((i - DIM) as u8), true),
        i if i == NamedColor::DimForeground as usize => (Color::Text, true),
        // The text, the bright text and the cursor.
        _ => (Color::Text, false),
    }
}

/// Writes what `term` shows into `screen`.
fn show<T: EventListener>(term: &Term<T>, screen: &mut Screen) {
    let (cols, rows) = (term.columns(), term.screen_lines());
    let content = term.renderable_content();
    let scrolled = content.display_offset as i32;
    screen.cols = cols;
    screen.rows = rows;
    screen.cells.clear();
    screen.cells.resize(cols * rows, Cell::default());
    screen.marks.clear();
    screen.scrolled = content.display_offset;
    screen.history = term.grid().history_size();
    screen.mouse = content.mode.intersects(TermMode::MOUSE_MODE);
    screen.full_screen = content.mode.contains(TermMode::ALT_SCREEN);
    let selection = content.selection;
    for cell in content.display_iter {
        let row = cell.point.line.0 + scrolled;
        let col = cell.point.column.0;
        if row < 0 || row as usize >= rows || col >= cols {
            continue;
        }
        let at = row as usize * cols + col;
        let flags = cell.flags;
        let (mut fg, dim_fg) = our_color(cell.fg, content.colors);
        let (mut bg, _) = our_color(cell.bg, content.colors);
        if flags.contains(Flags::INVERSE) {
            // Text in the colour of the ground, on the colour of text.
            (fg, bg) = (bg, fg);
        }
        screen.cells[at] = Cell {
            ch: if flags.contains(Flags::HIDDEN) {
                ' '
            } else {
                cell.c
            },
            fg,
            bg,
            bold: flags.contains(Flags::BOLD),
            dim: flags.contains(Flags::DIM) || dim_fg,
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            strike: flags.contains(Flags::STRIKEOUT),
            wide: flags.contains(Flags::WIDE_CHAR),
            spacer: flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
            selected: selection.is_some_and(|s| s.contains(cell.point)),
        };
        if !flags.contains(Flags::HIDDEN) {
            for mark in cell.zerowidth().into_iter().flatten() {
                screen.marks.push((at, *mark));
            }
        }
    }
    let cursor = content.cursor;
    let row = cursor.point.line.0 + scrolled;
    let shape = match cursor.shape {
        ansi::CursorShape::Block => Some(CursorShape::Block),
        ansi::CursorShape::Underline => Some(CursorShape::Underline),
        ansi::CursorShape::Beam => Some(CursorShape::Beam),
        ansi::CursorShape::HollowBlock => Some(CursorShape::Hollow),
        ansi::CursorShape::Hidden => None,
    };
    screen.cursor = shape
        .filter(|_| (0..rows as i32).contains(&row))
        .map(|shape| Cursor {
            col: cursor.point.column.0.min(cols.saturating_sub(1)),
            row: row as usize,
            shape,
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;

    /// What a terminal of 20 by 4 shows after a program wrote `bytes`.
    fn after(bytes: &str) -> Screen {
        let size = Size {
            cols: 20,
            rows: 4,
            cell: (8, 16),
        };
        let mut term = Term::new(Config::default(), &Room(size), VoidListener);
        let mut parser: ansi::Processor = ansi::Processor::new();
        parser.advance(&mut term, bytes.as_bytes());
        let mut screen = Screen::default();
        show(&term, &mut screen);
        screen
    }

    #[test]
    fn what_a_program_writes_is_on_the_screen() {
        let screen = after("one\r\ntwo");
        assert_eq!((screen.cols, screen.rows), (20, 4));
        assert_eq!(screen.text(), "one\ntwo");
        let cursor = screen.cursor.unwrap();
        assert_eq!((cursor.col, cursor.row), (3, 1));
        assert_eq!(cursor.shape, CursorShape::Block);
        assert!(!screen.full_screen && !screen.mouse);
        assert_eq!(*screen.cell(5, 3), Cell::default());
    }

    #[test]
    fn colours_and_styles_are_kept_with_each_cell() {
        let screen =
            after("\x1b[1;31mR\x1b[0;4;38;5;67mB\x1b[0;48;2;1;2;3mT\x1b[0;7mI\x1b[0;2;9mD");
        let red = screen.cell(0, 0);
        assert_eq!((red.ch, red.fg, red.bold), ('R', Color::Ansi(1), true));
        let fixed = screen.cell(1, 0);
        assert_eq!(fixed.fg, Color::Rgb([95, 135, 175]));
        assert!(fixed.underline && !fixed.bold);
        assert_eq!(screen.cell(2, 0).bg, Color::Rgb([1, 2, 3]));
        // Inverse text is the ground's colour on the text's.
        let inverse = screen.cell(3, 0);
        assert_eq!((inverse.fg, inverse.bg), (Color::Ground, Color::Text));
        let dim = screen.cell(4, 0);
        assert!(dim.dim && dim.strike);
    }

    #[test]
    fn a_wide_character_takes_two_cells_and_a_mark_sits_on_its_letter() {
        let screen = after("a\u{0301}日b");
        assert_eq!(screen.marks, [(0, '\u{0301}')]);
        assert!(screen.cell(1, 0).wide);
        assert!(screen.cell(2, 0).spacer);
        assert_eq!(screen.cell(3, 0).ch, 'b');
        assert_eq!(screen.row_text(0), "a日b");
    }

    #[test]
    fn a_program_says_when_it_fills_the_screen_and_hides_the_cursor() {
        let screen = after("shell\x1b[?1049h\x1b[?25l\x1b[?1000hedit");
        assert!(screen.full_screen && screen.mouse);
        assert_eq!(screen.cursor, None);
        assert_eq!(screen.text(), "     edit");
    }

    #[test]
    fn lines_that_scroll_off_are_kept_to_scroll_back_to() {
        let mut term = Term::new(Config::default(), &Room(Size::default()), VoidListener);
        let mut parser: ansi::Processor = ansi::Processor::new();
        for line in 0..30 {
            parser.advance(&mut term, format!("line {line}\r\n").as_bytes());
        }
        let mut screen = Screen::default();
        show(&term, &mut screen);
        assert_eq!(screen.history, 7);
        assert_eq!(screen.row_text(0), "line 7");
        term.scroll_display(Scroll::Delta(5));
        show(&term, &mut screen);
        assert_eq!(screen.scrolled, 5);
        assert_eq!(screen.row_text(0), "line 2");
        // The cursor is below what shows now.
        assert_eq!(screen.cursor, None);
    }

    #[test]
    fn what_a_terminal_showed_is_kept_with_its_colours_and_shown_dim_again() {
        let size = Size {
            cols: 20,
            rows: 4,
            cell: (8, 16),
        };
        let mut term = Term::new(Config::default(), &Room(size), VoidListener);
        let mut parser: ansi::Processor = ansi::Processor::new();
        let long = "x".repeat(25);
        for line in 0..6 {
            parser.advance(&mut term, format!("line {line}\r\n").as_bytes());
        }
        let text = format!("\x1b[1;31mred\x1b[0m \x1b[38;5;67mfixed\x1b[0m 日\r\n{long}\r\n$ ");
        parser.advance(&mut term, text.as_bytes());
        let text = kept(&term, 1000).unwrap();
        assert!(text.starts_with("line 0\r\n"), "{text:?}");
        assert!(text.contains("\x1b[0;1;31mred"), "{text:?}");
        assert!(text.contains("\x1b[0;38;5;67mfixed"), "{text:?}");
        // A line wrapped at the edge is one line again.
        assert!(text.contains(&format!("\r\n{long}\r\n$")), "{text:?}");
        // Only the last lines, when there are more.
        assert_eq!(kept(&term, 3).unwrap(), format!("{long}\r\n$"));

        // The next run, in a wider terminal: the lines are back, dim,
        // and the cursor is on the line after them.
        let size = Size {
            cols: 30,
            rows: 4,
            cell: (8, 16),
        };
        let mut again = Term::new(Config::default(), &Room(size), VoidListener);
        show_before(&mut again, &text);
        parser.advance(&mut again, b"new");
        let mut screen = Screen::default();
        show(&again, &mut screen);
        assert_eq!(screen.row_text(1), long);
        assert_eq!(screen.row_text(2), "$");
        assert_eq!(screen.row_text(3), "new");
        assert!(screen.cell(0, 1).dim && !screen.cell(0, 3).dim);
        let red = screen.cell(0, 0);
        assert_eq!(screen.row_text(0), "red fixed 日");
        assert_eq!((red.fg, red.bold, red.dim), (Color::Ansi(1), true, true));
    }

    #[test]
    fn nothing_is_kept_while_a_program_fills_the_screen() {
        let mut term = Term::new(Config::default(), &Room(Size::default()), VoidListener);
        let mut parser: ansi::Processor = ansi::Processor::new();
        parser.advance(&mut term, b"shell\r\n");
        assert_eq!(kept(&term, 10).as_deref(), Some("shell"));
        parser.advance(&mut term, b"\x1b[?1049hedit");
        assert_eq!(kept(&term, 10), None);
        let empty = Term::new(Config::default(), &Room(Size::default()), VoidListener);
        assert_eq!(kept(&empty, 10), None);
    }

    /// Polls until `done` says so of the screen, and gives what was said
    /// on the way.
    #[cfg(unix)]
    fn until(session: &mut Session, done: impl Fn(&Screen, &[Said]) -> bool) -> Vec<Said> {
        let mut said = Vec::new();
        let mut screen = Screen::default();
        for _ in 0..500 {
            said.extend(session.poll());
            session.screen(&mut screen);
            if done(&screen, &said) {
                return said;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never got there. The screen:\n{}", screen.text());
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_runs_in_its_folder_reads_what_is_typed_and_ends() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let script = "pwd; printf '\\033]0;hello\\007'; read word; echo \"got $word $TERM\"";
        let woken = Arc::new(AtomicUsize::new(0));
        let count = woken.clone();
        let start = Start {
            dir: Some(dir.clone()),
            program: Some(("/bin/sh".into(), vec!["-c".into(), script.into()])),
            size: Size {
                cols: 60,
                rows: 10,
                cell: (8, 16),
            },
            before: None,
        };
        let mut session = Session::start(start, move || {
            count.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
        let here = dir.display().to_string();
        let said = until(&mut session, |screen, said| {
            screen.row_text(0) == here && !said.is_empty()
        });
        assert_eq!(said, [Said::Title(Some("hello".into()))]);
        session.text("abc");
        assert!(session.key(Key::Enter, Mods::NONE));
        let said = until(&mut session, |_, said| said.contains(&Said::Ended(Some(0))));
        assert_eq!(said, [Said::Ended(Some(0))]);
        assert!(session.ended());
        let mut screen = Screen::default();
        session.screen(&mut screen);
        assert_eq!(screen.row_text(2), "got abc xterm-256color");
        assert!(woken.load(Ordering::Relaxed) > 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_selection_is_text_and_a_new_size_wraps_the_lines_again() {
        let start = Start {
            program: Some((
                "/bin/sh".into(),
                vec!["-c".into(), "echo 'alpha beta gamma'; read wait".into()],
            )),
            size: Size {
                cols: 40,
                rows: 5,
                cell: (8, 16),
            },
            ..Start::default()
        };
        let mut session = Session::start(start, || {}).unwrap();
        until(&mut session, |screen, _| {
            screen.row_text(0).ends_with("gamma")
        });
        assert_eq!(session.selected(), None);
        session.select(Select::Chars, 6, 0, false);
        session.select_to(9, 0, true);
        assert_eq!(session.selected().as_deref(), Some("beta"));
        let mut screen = Screen::default();
        session.screen(&mut screen);
        let lit: Vec<usize> = (0..40).filter(|c| screen.cell(*c, 0).selected).collect();
        assert_eq!(lit, [6, 7, 8, 9]);
        session.select(Select::Words, 12, 0, false);
        assert_eq!(session.selected().as_deref(), Some("gamma"));
        session.select(Select::Lines, 2, 0, false);
        assert_eq!(session.selected().as_deref(), Some("alpha beta gamma\n"));
        session.unselect();
        assert_eq!(session.selected(), None);
        session.resize(Size {
            cols: 10,
            rows: 5,
            cell: (8, 16),
        });
        // The line is two lines now, and the first may have scrolled off.
        session.scroll(100);
        session.screen(&mut screen);
        assert_eq!(screen.cols, 10);
        assert_eq!(screen.row_text(0), "alpha beta");
        assert_eq!(screen.row_text(1), " gamma");
    }

    /// The reader drops what it read when it finds the terminal taken
    /// and the shell gone: see `Session::with`. Here the screen is read
    /// without a pause while a shell writes a line and ends.
    #[cfg(unix)]
    #[test]
    fn what_a_program_writes_just_before_it_ends_is_kept() {
        for _ in 0..10 {
            let start = Start {
                program: Some(("/bin/sh".into(), Vec::new())),
                ..Start::default()
            };
            let mut session = Session::start(start, || {}).unwrap();
            // Once the shell asks for a line, it gets one.
            until(&mut session, |screen, _| !screen.text().is_empty());
            session.text("echo la''st; exit 3");
            until(&mut session, |screen, _| screen.text().ends_with("exit 3"));
            session.key(Key::Enter, Mods::NONE);
            let mut screen = Screen::default();
            let mut said = Vec::new();
            for _ in 0..2_000_000 {
                said.extend(session.poll());
                session.screen(&mut screen);
                if said.contains(&Said::Ended(Some(3))) {
                    break;
                }
            }
            assert_eq!(said, [Said::Ended(Some(3))]);
            std::thread::sleep(std::time::Duration::from_millis(20));
            session.screen(&mut screen);
            assert!(screen.text().contains("\nlast"), "{}", screen.text());
        }
    }
}
