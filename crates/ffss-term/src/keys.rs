//! What a key or a mouse button is sent to a program as: the bytes that
//! terminals have agreed on since xterm. Plain text is sent as it is
//! typed, so only the keys that are not text are here.

/// A key that is not text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1 to F20.
    F(u8),
    /// The key of a character, held with Ctrl: no text arrives for it.
    Char(char),
}

/// The keys held along with another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Mods {
    pub const NONE: Mods = Mods {
        shift: false,
        alt: false,
        ctrl: false,
    };

    fn any(self) -> bool {
        self.shift || self.alt || self.ctrl
    }

    /// The number that stands for them in a key's bytes.
    fn number(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }
}

/// The bytes of `key`. `app_cursor` is what a program asks for to tell
/// the arrows from typed text: an editor does. None for a key that has
/// no bytes.
pub fn encode(key: Key, mods: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    // A key that ends in a letter: the arrows, Home, End and F1 to F4.
    let letter = |letter: char, ss3: bool| match (mods.any(), ss3) {
        (true, _) => format!("\x1b[1;{}{letter}", mods.number()),
        (false, true) => format!("\x1bO{letter}"),
        (false, false) => format!("\x1b[{letter}"),
    };
    // A key that is a number and a tilde.
    let tilde = |n: u8| match mods.any() {
        true => format!("\x1b[{n};{}~", mods.number()),
        false => format!("\x1b[{n}~"),
    };
    // Alt is sent as Escape before the key.
    let alt = |bytes: &[u8]| {
        let mut out = Vec::with_capacity(bytes.len() + 1);
        if mods.alt {
            out.push(0x1b);
        }
        out.extend_from_slice(bytes);
        out
    };
    let text = match key {
        Key::Enter => return Some(alt(b"\r")),
        Key::Escape => return Some(alt(b"\x1b")),
        Key::Tab if mods.shift => return Some(b"\x1b[Z".to_vec()),
        Key::Tab => return Some(alt(b"\t")),
        Key::Backspace if mods.ctrl => return Some(alt(b"\x08")),
        Key::Backspace => return Some(alt(b"\x7f")),
        Key::Char(c) => return control(c).map(|byte| alt(&[byte])),
        Key::Up => letter('A', app_cursor),
        Key::Down => letter('B', app_cursor),
        Key::Right => letter('C', app_cursor),
        Key::Left => letter('D', app_cursor),
        Key::Home => letter('H', app_cursor),
        Key::End => letter('F', app_cursor),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n @ 1..=4) => letter(char::from(b'P' + n - 1), true),
        Key::F(n @ 5..=20) => tilde(match n {
            5 => 15,
            6..=10 => n + 11,
            11..=14 => n + 12,
            15..=16 => n + 13,
            _ => n + 14,
        }),
        Key::F(_) => return None,
    };
    Some(text.into_bytes())
}

/// The byte Ctrl makes of the key of `c`.
fn control(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 - b'a' + 1,
        ' ' | '@' | '2' => 0,
        '[' | '3' => 27,
        '\\' | '4' => 28,
        ']' | '5' => 29,
        '^' | '6' => 30,
        '_' | '-' | '/' | '7' => 31,
        '?' | '8' => 127,
        _ => return None,
    })
}

/// Text that is pasted. A program that asked to tell pasted text from
/// typed text (`bracketed`) gets it between two marks, and as written.
/// Any other gets the end of a line as the Enter key.
pub fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    match bracketed {
        true => {
            // The mark that ends pasted text, in the text itself, would
            // end it early and let the rest be read as typed.
            let text = text.replace('\x1b', "");
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        }
        false => text.replace("\r\n", "\r").replace('\n', "\r").into_bytes(),
    }
}

/// What the mouse did, for a program that asked to be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Press,
    Release,
    /// The pointer moved, with this button held or with none.
    Move,
}

/// The bytes that tell a program about the mouse at a cell, counted from
/// 0. `sgr` is the newer way to write them, which a program asks for: it
/// has no limit to the screen's size. None where the older way cannot
/// say it.
pub fn mouse(
    button: Option<Button>,
    motion: Motion,
    col: usize,
    row: usize,
    mods: Mods,
    sgr: bool,
) -> Option<Vec<u8>> {
    let mut code = match button {
        Some(Button::Left) => 0,
        Some(Button::Middle) => 1,
        Some(Button::Right) => 2,
        Some(Button::WheelUp) => 64,
        Some(Button::WheelDown) => 65,
        None => 3,
    };
    if motion == Motion::Move {
        code += 32;
    }
    code += 4 * u8::from(mods.shift) + 8 * u8::from(mods.alt) + 16 * u8::from(mods.ctrl);
    if sgr {
        let end = if motion == Motion::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{};{}{end}", col + 1, row + 1).into_bytes());
    }
    // The older way names no button when one is let go, and writes a
    // place as one byte.
    if motion == Motion::Release {
        code = code & !3 | 3;
    }
    let place = |at: usize| u8::try_from(at + 33).ok().filter(|b| *b < 255);
    Some(vec![0x1b, b'[', b'M', 32 + code, place(col)?, place(row)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(key: Key, mods: Mods, app_cursor: bool) -> String {
        String::from_utf8(encode(key, mods, app_cursor).unwrap()).unwrap()
    }

    const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };
    const ALT: Mods = Mods {
        alt: true,
        ..Mods::NONE
    };
    const CTRL: Mods = Mods {
        ctrl: true,
        ..Mods::NONE
    };

    #[test]
    fn arrows_are_sent_as_a_program_asked_for_them() {
        assert_eq!(sent(Key::Up, Mods::NONE, false), "\x1b[A");
        assert_eq!(sent(Key::Up, Mods::NONE, true), "\x1bOA");
        assert_eq!(sent(Key::Left, CTRL, false), "\x1b[1;5D");
        // Held keys are said the same way whatever the program asked.
        assert_eq!(sent(Key::Right, SHIFT, true), "\x1b[1;2C");
        assert_eq!(sent(Key::Home, Mods::NONE, false), "\x1b[H");
        assert_eq!(sent(Key::End, ALT, false), "\x1b[1;3F");
    }

    #[test]
    fn keys_that_are_not_text_have_their_bytes() {
        assert_eq!(sent(Key::Enter, Mods::NONE, false), "\r");
        assert_eq!(sent(Key::Enter, ALT, false), "\x1b\r");
        assert_eq!(sent(Key::Tab, Mods::NONE, false), "\t");
        assert_eq!(sent(Key::Tab, SHIFT, false), "\x1b[Z");
        assert_eq!(sent(Key::Backspace, Mods::NONE, false), "\x7f");
        assert_eq!(sent(Key::Backspace, CTRL, false), "\x08");
        assert_eq!(sent(Key::Backspace, ALT, false), "\x1b\x7f");
        assert_eq!(sent(Key::Escape, Mods::NONE, false), "\x1b");
        assert_eq!(sent(Key::Delete, Mods::NONE, false), "\x1b[3~");
        assert_eq!(sent(Key::Delete, SHIFT, false), "\x1b[3;2~");
        assert_eq!(sent(Key::Insert, Mods::NONE, false), "\x1b[2~");
        assert_eq!(sent(Key::PageUp, Mods::NONE, false), "\x1b[5~");
        assert_eq!(sent(Key::PageDown, CTRL, false), "\x1b[6;5~");
    }

    #[test]
    fn function_keys_have_the_numbers_of_xterm() {
        assert_eq!(sent(Key::F(1), Mods::NONE, false), "\x1bOP");
        assert_eq!(sent(Key::F(4), Mods::NONE, false), "\x1bOS");
        assert_eq!(sent(Key::F(3), SHIFT, false), "\x1b[1;2R");
        let numbers = [
            15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34,
        ];
        for (key, number) in (5..=20).zip(numbers) {
            let want = format!("\x1b[{number}~");
            assert_eq!(sent(Key::F(key), Mods::NONE, false), want, "F{key}");
        }
        assert_eq!(sent(Key::F(5), CTRL, false), "\x1b[15;5~");
        assert_eq!(encode(Key::F(21), Mods::NONE, false), None);
    }

    #[test]
    fn ctrl_makes_a_control_character_of_a_key() {
        assert_eq!(sent(Key::Char('c'), CTRL, false), "\x03");
        assert_eq!(sent(Key::Char('C'), CTRL, false), "\x03");
        assert_eq!(sent(Key::Char('z'), CTRL, false), "\x1a");
        assert_eq!(sent(Key::Char(' '), CTRL, false), "\0");
        assert_eq!(sent(Key::Char('['), CTRL, false), "\x1b");
        assert_eq!(sent(Key::Char('\\'), CTRL, false), "\x1c");
        assert_eq!(sent(Key::Char('/'), CTRL, false), "\x1f");
        let both = Mods { alt: true, ..CTRL };
        assert_eq!(sent(Key::Char('x'), both, false), "\x1b\x18");
        assert_eq!(encode(Key::Char('.'), CTRL, false), None);
    }

    #[test]
    fn pasted_text_is_marked_for_a_program_that_asked() {
        assert_eq!(paste("ls\nexit\n", true), b"\x1b[200~ls\nexit\n\x1b[201~");
        // The mark that ends it cannot be smuggled in.
        assert_eq!(paste("a\x1b[201~b", true), b"\x1b[200~a[201~b\x1b[201~");
        assert_eq!(paste("one\r\ntwo\n", false), b"one\rtwo\r");
    }

    #[test]
    fn the_mouse_is_told_in_the_way_a_program_asked() {
        let at = |button, motion, sgr| mouse(button, motion, 9, 4, Mods::NONE, sgr).unwrap();
        assert_eq!(
            at(Some(Button::Left), Motion::Press, true),
            b"\x1b[<0;10;5M"
        );
        assert_eq!(
            at(Some(Button::Left), Motion::Release, true),
            b"\x1b[<0;10;5m"
        );
        assert_eq!(
            at(Some(Button::Right), Motion::Move, true),
            b"\x1b[<34;10;5M"
        );
        assert_eq!(
            at(Some(Button::WheelDown), Motion::Press, true),
            b"\x1b[<65;10;5M"
        );
        assert_eq!(at(None, Motion::Move, true), b"\x1b[<35;10;5M");
        assert_eq!(at(Some(Button::Left), Motion::Press, false), b"\x1b[M *%");
        assert_eq!(
            at(Some(Button::Middle), Motion::Release, false),
            b"\x1b[M#*%"
        );
        let held = mouse(Some(Button::Left), Motion::Press, 0, 0, CTRL, true).unwrap();
        assert_eq!(held, b"\x1b[<16;1;1M");
        // The older way has one byte for a place.
        let far = mouse(Some(Button::Left), Motion::Press, 300, 0, Mods::NONE, false);
        assert_eq!(far, None);
    }
}
