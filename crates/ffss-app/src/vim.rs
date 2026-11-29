//! Vim keys for the Files pane: what the letters mean when the user
//! turned them on, as in ranger, lf and yazi.
//!
//! They are off until asked for (Edit > Vim keys). While they are on,
//! a letter is a command and no longer the start of a name to jump to,
//! and `/` finds a name instead.
//!
//! | Keys | What they do |
//! | --- | --- |
//! | `j` `k` | Down and up; `5j` goes five down |
//! | `h` `l` | The Files pane before and the next one, in the workspace |
//! | `gg` `G` | The first and the last entry; `7G` the seventh |
//! | Ctrl+D, Ctrl+U | Half a page down and up |
//! | Ctrl+F, Ctrl+B | A page down and up |
//! | `H` `L` | Back and forward |
//! | `gh` | The home folder |
//! | `v` | Select from here to where the cursor goes; Esc ends it |
//! | `y` | Copy |
//! | `d` `x` | Cut |
//! | `p` | Paste |
//! | `D` | Move to the trash |
//! | `r` | Rename |
//! | `u` `U` | Undo the last change to files, and do it again |
//! | `g-` `g+` | The change made before this one and the one after it, on any branch |
//! | `/` | Find a name; `n` and `N` go to the next and the one before |
//! | `f` | List only the names that contain a text |
//! | `.` `zh` | Show or hide hidden files |
//! | `:` | Search the commands |
//!
//! The three programs do not agree on every key, so each one here was
//! chosen to do no harm to a hand that is used to another: `d` cuts in
//! lf and (twice) in ranger and moves to the trash in yazi, and a cut
//! by mistake costs nothing. Nothing is deleted with a letter. `yy`,
//! `dd` and `pp` of ranger work, since the second letter of such a pair
//! does nothing.
//!
//! This module only says what the keys mean. The Files pane does it.

/// How long the same letter for copy, cut or paste is taken as the
/// second half of `yy`, `dd` or `pp`, in seconds.
const PAIR: f64 = 0.6;

/// The largest count that is taken: more digits change nothing.
const MOST: usize = 999_999;

/// What a key, or a few in a row, asks the Files pane for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// So many entries down.
    Down(usize),
    Up(usize),
    First,
    Last,
    /// The entry with this number, counted from 1.
    Line(usize),
    /// The Files pane before this one, and the next one.
    PreviousPane,
    NextPane,
    Back,
    Forward,
    Home,
    /// Start to select from the cursor, or stop.
    Visual,
    Copy,
    Cut,
    Paste,
    Trash,
    Rename,
    Undo,
    Redo,
    /// The change to files made before the one they are at, and the
    /// one made after it.
    Earlier,
    Later,
    /// Open the box a name to find is typed into.
    Find,
    /// The next name that holds what was found last.
    Next,
    Previous,
    /// Open the box of the filter.
    Filter,
    Hidden,
    /// Open the search over the commands.
    Commands,
}

/// What the keys pressed so far in one Files pane add up to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Keys {
    /// The number typed before a key, such as the 5 of `5j`.
    count: Option<usize>,
    /// A `g` or a `z` that waits for its second key.
    prefix: Option<char>,
    /// Whether moving the cursor selects from where `v` was pressed.
    pub visual: bool,
    /// The name being typed into the find box, while it is open.
    pub find: Option<Finding>,
    /// What was found last, for `n` and `N`.
    pub found: String,
    /// The last letter for copy, cut or paste, and when it came.
    last: Option<(char, f64)>,
}

/// A find that is being typed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Finding {
    pub text: String,
    /// The name the cursor was on before, to go back to on Esc.
    pub from: Option<String>,
    /// The box is new and wants the keys.
    pub focus: bool,
}

impl Keys {
    /// Takes the character `c`, typed at the time `now` in seconds, and
    /// says what it asks for, if it completes anything.
    pub fn press(&mut self, c: char, now: f64) -> Option<Ask> {
        if let Some(digit) = c.to_digit(10)
            && self.prefix.is_none()
            && (digit > 0 || self.count.is_some())
        {
            let count = self.count.unwrap_or(0) * 10 + digit as usize;
            self.count = Some(count.min(MOST));
            return None;
        }
        let count = self.count.take();
        let times = count.unwrap_or(1);
        let prefix = self.prefix.take();
        let last = self.last.take();
        let ask = match (prefix, c) {
            (None, 'g' | 'z') => {
                self.prefix = Some(c);
                self.count = count;
                return None;
            }
            (Some('g'), 'g') => match count {
                Some(n) => Ask::Line(n),
                None => Ask::First,
            },
            (Some('g'), 'h') => Ask::Home,
            (Some('g'), '-') => Ask::Earlier,
            (Some('g'), '+') => Ask::Later,
            (Some('z'), 'h') => Ask::Hidden,
            (Some(_), _) => return None,
            (None, 'j') => Ask::Down(times),
            (None, 'k') => Ask::Up(times),
            (None, 'G') => match count {
                Some(n) => Ask::Line(n),
                None => Ask::Last,
            },
            (None, 'h') => Ask::PreviousPane,
            (None, 'l') => Ask::NextPane,
            (None, 'H') => Ask::Back,
            (None, 'L') => Ask::Forward,
            (None, 'v' | 'V') => Ask::Visual,
            (None, 'y' | 'd' | 'x' | 'p') => {
                self.last = Some((c, now));
                // The second letter of `yy`, `dd` or `pp`.
                if last.is_some_and(|(was, at)| was == c && now - at < PAIR) {
                    self.last = None;
                    return None;
                }
                match c {
                    'y' => Ask::Copy,
                    'p' => Ask::Paste,
                    _ => Ask::Cut,
                }
            }
            (None, 'D') => Ask::Trash,
            (None, 'r') => Ask::Rename,
            (None, 'u') => Ask::Undo,
            (None, 'U') => Ask::Redo,
            (None, '/') => Ask::Find,
            (None, 'n') => Ask::Next,
            (None, 'N') => Ask::Previous,
            (None, 'f') => Ask::Filter,
            (None, '.') => Ask::Hidden,
            (None, ':') => Ask::Commands,
            (None, _) => return None,
        };
        Some(ask)
    }

    /// The keys that wait for more, as the pane shows them: "5", "g".
    pub fn waiting(&self) -> String {
        let count = self.count.map(|n| n.to_string()).unwrap_or_default();
        format!(
            "{count}{}",
            self.prefix.map(String::from).unwrap_or_default()
        )
    }

    /// Forgets the keys that wait for more. Says whether there were any.
    pub fn forget(&mut self) -> bool {
        let waited = self.count.is_some() || self.prefix.is_some();
        self.count = None;
        self.prefix = None;
        waited
    }

    /// What a new folder starts with: nothing waits and nothing is being
    /// selected. What was found last is kept, as `n` works in any folder.
    pub fn arrive(&mut self) {
        self.forget();
        self.visual = false;
        self.find = None;
        self.last = None;
    }
}

/// Whether vim keys use these keys with Ctrl, so that a shortcut on them
/// gives way while the Files pane has the keys.
pub fn claims(k: &egui::KeyboardShortcut) -> bool {
    use egui::Key::{B, D, F, U};
    let m = k.modifiers;
    // On a Mac it is Ctrl itself, and Cmd stays a shortcut.
    let ctrl = match cfg!(target_os = "macos") {
        true => m.ctrl && !m.command,
        false => m.ctrl || m.command,
    };
    ctrl && !m.shift && !m.alt && matches!(k.logical_key, B | D | F | U)
}

/// Where among `names` the text `find` is found next, whatever its case:
/// after the entry `from`, or before it when not `forward`, and round the
/// end of the list. With `here`, the entry `from` itself counts first.
pub fn find<'a>(
    names: impl ExactSizeIterator<Item = &'a str>,
    find: &str,
    from: usize,
    forward: bool,
    here: bool,
) -> Option<usize> {
    let find = find.to_lowercase();
    if find.is_empty() {
        return None;
    }
    let len = names.len();
    let hits: Vec<bool> = names.map(|n| n.to_lowercase().contains(&find)).collect();
    let from = from.min(len.saturating_sub(1));
    (usize::from(!here)..len + usize::from(!here))
        .map(|step| match forward {
            true => (from + step) % len,
            false => (from + len - step % len) % len,
        })
        .find(|i| hits[*i])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(keys: &mut Keys, text: &str) -> Vec<Ask> {
        // A second apart, so that no two letters are a pair.
        (text.chars().enumerate())
            .filter_map(|(i, c)| keys.press(c, i as f64))
            .collect()
    }

    #[test]
    fn letters_move_and_a_number_before_one_says_how_far() {
        let mut k = Keys::default();
        assert_eq!(typed(&mut k, "jk"), [Ask::Down(1), Ask::Up(1)]);
        assert_eq!(typed(&mut k, "5j12k"), [Ask::Down(5), Ask::Up(12)]);
        assert_eq!(
            typed(&mut k, "hlHL"),
            [Ask::PreviousPane, Ask::NextPane, Ask::Back, Ask::Forward]
        );
        assert_eq!(
            typed(&mut k, "uUg-g+"),
            [Ask::Undo, Ask::Redo, Ask::Earlier, Ask::Later]
        );
        // A zero alone is no count, and a count does not outlive its key.
        assert_eq!(typed(&mut k, "0j"), [Ask::Down(1)]);
        assert_eq!(typed(&mut k, "10jj"), [Ask::Down(10), Ask::Down(1)]);
        assert_eq!(typed(&mut k, "99999999j"), [Ask::Down(MOST)]);
    }

    #[test]
    fn g_waits_for_a_second_key() {
        let mut k = Keys::default();
        assert_eq!(k.press('g', 0.0), None);
        assert_eq!(k.waiting(), "g");
        assert_eq!(k.press('g', 0.0), Some(Ask::First));
        assert_eq!(k.waiting(), "");
        assert_eq!(
            typed(&mut k, "G7G3gg"),
            [Ask::Last, Ask::Line(7), Ask::Line(3)]
        );
        assert_eq!(
            typed(&mut k, "ghzh."),
            [Ask::Home, Ask::Hidden, Ask::Hidden]
        );
        // A key that does not follow a g ends it, and is not taken itself.
        assert_eq!(typed(&mut k, "gjj"), [Ask::Down(1)]);
        k.press('4', 0.0);
        k.press('g', 0.0);
        assert_eq!(k.waiting(), "4g");
        assert!(k.forget());
        assert!(!k.forget());
        assert_eq!(typed(&mut k, "j"), [Ask::Down(1)]);
    }

    #[test]
    fn the_second_letter_of_a_pair_does_nothing() {
        let mut k = Keys::default();
        assert_eq!(k.press('y', 1.0), Some(Ask::Copy));
        assert_eq!(k.press('y', 1.2), None);
        // A third one is a new copy.
        assert_eq!(k.press('y', 1.3), Some(Ask::Copy));
        assert_eq!(k.press('p', 1.4), Some(Ask::Paste));
        assert_eq!(k.press('p', 1.5), None);
        assert_eq!(k.press('d', 3.0), Some(Ask::Cut));
        assert_eq!(k.press('d', 3.1), None);
        // After a pause the same letter is meant again.
        assert_eq!(k.press('p', 5.0), Some(Ask::Paste));
        assert_eq!(k.press('p', 6.0), Some(Ask::Paste));
        // Another key in between, and it is no pair.
        assert_eq!(k.press('y', 7.0), Some(Ask::Copy));
        assert_eq!(k.press('j', 7.1), Some(Ask::Down(1)));
        assert_eq!(k.press('y', 7.2), Some(Ask::Copy));
        assert_eq!(k.press('x', 9.0), Some(Ask::Cut));
        assert_eq!(k.press('D', 9.1), Some(Ask::Trash));
    }

    #[test]
    fn a_name_is_found_from_the_cursor_on_and_round_the_end() {
        let names = ["Letters", "photos", "budget.csv", "notes.txt"];
        let at = |text, from, forward, here| find(names.into_iter(), text, from, forward, here);
        assert_eq!(at("T", 0, true, true), Some(0));
        assert_eq!(at("t", 0, true, false), Some(1));
        assert_eq!(at("t", 1, true, false), Some(2));
        assert_eq!(at("t", 3, true, false), Some(0));
        assert_eq!(at("t", 0, false, false), Some(3));
        assert_eq!(at("csv", 2, true, false), Some(2));
        assert_eq!(at("csv", 2, false, false), Some(2));
        assert_eq!(at("zip", 0, true, true), None);
        assert_eq!(at("", 0, true, true), None);
        assert_eq!(find([].into_iter(), "a", 0, true, true), None);
    }

    #[test]
    fn the_keys_with_ctrl_are_claimed() {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let ks = KeyboardShortcut::new;
        let mac = cfg!(target_os = "macos");
        assert_eq!(claims(&ks(Modifiers::COMMAND, Key::D)), !mac);
        assert!(claims(&ks(Modifiers::CTRL, Key::U)));
        assert!(!claims(&ks(Modifiers::COMMAND | Modifiers::SHIFT, Key::D)));
        assert!(!claims(&ks(Modifiers::COMMAND, Key::L)));
        assert!(!claims(&ks(Modifiers::NONE, Key::D)));
    }
}
