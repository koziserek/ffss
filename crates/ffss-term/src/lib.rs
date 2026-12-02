//! A terminal without a window: a shell that runs in a folder, and the
//! screen its programs draw.
//!
//! A [`Session`] starts the shell and keeps its screen. The app asks it
//! for a [`Screen`] to draw, hands it the keys and the mouse, and is told
//! what the programs said beyond the screen ([`Said`]): a title, text for
//! the clipboard, that the shell ended.
//!
//! What the bytes of a program mean is not written here: that is a
//! terminal library's work, and `engine.rs` is the one file that names
//! the library. The rest of ffss sees only the types of this page, so
//! another library can take its place without a change outside this
//! crate. What a key or a mouse button is sent as is in `keys.rs`: no
//! library is needed for that.

// Nothing in this crate needs what the compiler cannot check, and nothing
// may start to: the calls into the system are in `ffss-core` and `ffss-ui`.
#![forbid(unsafe_code)]

mod engine;
pub mod keys;

use std::path::PathBuf;

pub use engine::Session;

/// How a session starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Start {
    /// The folder the shell starts in. The folder of ffss itself when
    /// there is none, or when it is no longer there.
    pub dir: Option<PathBuf>,
    /// The program to run and what it is given, in place of the user's
    /// shell.
    pub program: Option<(String, Vec<String>)>,
    pub size: Size,
    /// What the terminal showed in an earlier run, as
    /// [`Session::kept`] gave it: shown dim above what the shell writes.
    pub before: Option<String>,
}

/// How much room a screen has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    /// The width and height of one cell in pixels, for the programs that
    /// ask.
    pub cell: (u16, u16),
}

impl Default for Size {
    fn default() -> Self {
        Size {
            cols: 80,
            rows: 24,
            cell: (8, 16),
        }
    }
}

/// The colour of a cell's text or of what is behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    /// The colour of text that was given none.
    Text,
    /// The colour behind text that was given none.
    Ground,
    /// One of the sixteen colours a terminal names: black, red, green,
    /// yellow, blue, magenta, cyan and white, then the bright ones.
    Ansi(u8),
    Rgb([u8; 3]),
}

/// One place for a character on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// The character is two cells wide: the cell after it is `spacer`.
    pub wide: bool,
    /// The second half of a wide character: nothing is drawn for it.
    pub spacer: bool,
    /// Part of what is selected.
    pub selected: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Cell {
            ch: ' ',
            fg: Color::Text,
            bg: Color::Ground,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            strike: false,
            wide: false,
            spacer: false,
            selected: false,
        }
    }
}

/// How the cursor is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
    /// The outline of a block.
    Hollow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub col: usize,
    pub row: usize,
    pub shape: CursorShape,
}

/// What a terminal shows at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Screen {
    pub cols: usize,
    pub rows: usize,
    /// Row after row, `cols` cells each.
    pub cells: Vec<Cell>,
    /// Marks that sit on the character of a cell, such as an accent typed
    /// apart: the place of the cell in `cells`, and the mark. Few cells
    /// have one, so they are kept apart.
    pub marks: Vec<(usize, char)>,
    /// None while a program hides the cursor, and while the screen is
    /// scrolled back past it.
    pub cursor: Option<Cursor>,
    /// How many lines the screen is scrolled back, and how many lines
    /// there are to scroll back to.
    pub scrolled: usize,
    pub history: usize,
    /// A program asked to be told about the mouse.
    pub mouse: bool,
    /// A program that fills the screen is running, as an editor does.
    pub full_screen: bool,
}

impl Screen {
    pub fn cell(&self, col: usize, row: usize) -> &Cell {
        &self.cells[row * self.cols + col]
    }

    /// The text of a row, without the spaces after it.
    pub fn row_text(&self, row: usize) -> String {
        let cells = &self.cells[row * self.cols..(row + 1) * self.cols];
        let text: String = (cells.iter().filter(|c| !c.spacer)).map(|c| c.ch).collect();
        text.trim_end().to_owned()
    }

    /// The text of the whole screen, a row to a line, without the empty
    /// rows after the last one that has text.
    pub fn text(&self) -> String {
        let rows: Vec<String> = (0..self.rows).map(|r| self.row_text(r)).collect();
        let used = rows
            .iter()
            .rposition(|r| !r.is_empty())
            .map_or(0, |r| r + 1);
        rows[..used].join("\n")
    }
}

/// What a program said beyond what it drew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// What the terminal is to be called, or that its own name is back.
    Title(Option<String>),
    /// Text for the clipboard of the system.
    Copy(String),
    Bell,
    /// The shell ended, with this code where the system gave one.
    Ended(Option<i32>),
}

/// How much a selection takes in around where it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Select {
    Chars,
    Words,
    Lines,
}

/// The colours the app draws the terminal in, for the programs that ask
/// which they are: an editor picks its own by what is behind the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub text: [u8; 3],
    pub ground: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

/// The colour a terminal has at `index` of its 256 when nobody changed
/// it, for the 240 after the sixteen that have names: a cube of six
/// steps of red, green and blue, then 24 greys.
pub fn fixed_color(index: u8) -> [u8; 3] {
    match index {
        0..=15 => [0, 0, 0],
        16..=231 => {
            let i = index - 16;
            let step = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            [step(i / 36), step(i / 6 % 6), step(i % 6)]
        }
        232..=255 => [8 + 10 * (index - 232); 3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colours_after_the_named_ones_are_a_cube_and_greys() {
        assert_eq!(fixed_color(16), [0, 0, 0]);
        assert_eq!(fixed_color(21), [0, 0, 255]);
        assert_eq!(fixed_color(196), [255, 0, 0]);
        assert_eq!(fixed_color(231), [255, 255, 255]);
        assert_eq!(fixed_color(67), [95, 135, 175]);
        assert_eq!(fixed_color(232), [8, 8, 8]);
        assert_eq!(fixed_color(255), [238, 238, 238]);
    }
}
