//! The bar of the function keys: a row along the bottom of the window that
//! says what F1 to F10 do, as file managers with two panes have shown
//! since the days of text screens. While Shift, Ctrl or Alt is held it
//! says what the keys do with it, and a click on a key does what pressing
//! it does.
//!
//! It shows the keys as they are now, the user's own changes and the
//! preset in use with them: nothing in it is fixed to one command.

use egui::{Key, KeyboardShortcut, Modifiers, RichText, Ui};

use crate::keymap::{self, Command, Keymap};

/// The keys on the bar, in their order.
pub const KEYS: [Key; 10] = [
    Key::F1,
    Key::F2,
    Key::F3,
    Key::F4,
    Key::F5,
    Key::F6,
    Key::F7,
    Key::F8,
    Key::F9,
    Key::F10,
];

/// Each key of the bar with the modifiers `held`, and the command it runs
/// that way, if any.
pub fn layer<C: Command>(keymap: &Keymap, held: Modifiers) -> Vec<(KeyboardShortcut, Option<C>)> {
    let held = keymap::normalize(held);
    (KEYS.into_iter())
        .map(|key| {
            let shortcut = KeyboardShortcut::new(held, key);
            (shortcut, keymap.owner::<C>(&shortcut))
        })
        .collect()
}

/// What a key of the bar says: its name, and what it does.
pub fn text<C: Command>(shortcut: &KeyboardShortcut, cmd: Option<C>) -> String {
    let key = keymap::format(shortcut);
    match cmd {
        Some(cmd) => format!("{key} {}", cmd.short()),
        None => key,
    }
}

/// Draws the bar across the width of `ui`. Returns the command of the
/// key that was clicked.
pub fn show<C: Command>(ui: &mut Ui, keymap: &Keymap) -> Option<C> {
    let held = ui.input(|i| i.modifiers);
    let keys = layer::<C>(keymap, held);
    let gap = ui.spacing().item_spacing.x;
    let width =
        ((ui.available_width() - gap * (KEYS.len() - 1) as f32) / KEYS.len() as f32).max(24.0);
    let height = ui.spacing().interact_size.y;
    let mut clicked = None;
    ui.horizontal(|ui| {
        for (shortcut, cmd) in keys {
            let label = text(&shortcut, cmd);
            let button = egui::Button::new(RichText::new(label)).truncate();
            let r = ui.add_enabled_ui(cmd.is_some(), |ui| ui.add_sized([width, height], button));
            let r = r.inner;
            if let Some(cmd) = cmd
                && r.on_hover_text(cmd.label()).clicked()
            {
                clicked = Some(cmd);
            }
        }
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Cmd {
        Rename,
        Search,
        Delete,
    }

    impl Command for Cmd {
        fn all() -> Vec<Cmd> {
            vec![Cmd::Rename, Cmd::Search, Cmd::Delete]
        }

        fn id(self) -> String {
            format!("{self:?}").to_lowercase()
        }

        fn label(self) -> String {
            format!("{self:?} something")
        }

        fn short(self) -> String {
            format!("{self:?}")
        }

        fn defaults(self) -> Vec<KeyboardShortcut> {
            match self {
                Cmd::Rename => vec![KeyboardShortcut::new(Modifiers::NONE, Key::F2)],
                Cmd::Search => vec![KeyboardShortcut::new(Modifiers::NONE, Key::F3)],
                Cmd::Delete => vec![KeyboardShortcut::new(Modifiers::SHIFT, Key::F8)],
            }
        }
    }

    #[test]
    fn each_key_says_what_it_does_with_the_keys_held() {
        let k = Keymap::default();
        let plain = layer::<Cmd>(&k, Modifiers::NONE);
        assert_eq!(plain.len(), 10);
        assert_eq!(plain[1].1, Some(Cmd::Rename));
        assert_eq!(plain[2].1, Some(Cmd::Search));
        assert_eq!(plain[7].1, None);
        assert_eq!(text(&plain[1].0, plain[1].1), "F2 Rename");
        assert_eq!(text(&plain[0].0, plain[0].1), "F1");
        let shift = layer::<Cmd>(&k, Modifiers::SHIFT);
        assert_eq!(shift[7].1, Some(Cmd::Delete));
        assert_eq!(shift[1].1, None);
    }

    #[test]
    fn a_changed_key_shows_where_it_went() {
        let mut k = Keymap::default();
        k.assign(
            Cmd::Search,
            None,
            KeyboardShortcut::new(Modifiers::NONE, Key::F7),
        );
        let plain = layer::<Cmd>(&k, Modifiers::NONE);
        assert_eq!(plain[6].1, Some(Cmd::Search));
        assert_eq!(plain[2].1, Some(Cmd::Search));
        k.remove(Cmd::Search, 0);
        assert_eq!(layer::<Cmd>(&k, Modifiers::NONE)[2].1, None);
    }
}
