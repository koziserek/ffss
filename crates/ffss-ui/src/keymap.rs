//! Shortcuts: the keys and mouse buttons of every command an app has, the
//! ones it starts with and the user's changes, which are kept between runs.

use std::collections::BTreeMap;

use egui::{Event, Key, KeyboardShortcut, ModifierNames, Modifiers, PointerButton, RawInput};
use serde::{Deserialize, Serialize};

/// A command that can be given keyboard shortcuts. An app has one type of
/// them, usually an enum, and lists every one in [`Command::all`]: that is
/// what the command search offers and the shortcuts window shows.
pub trait Command: Copy + PartialEq + 'static {
    /// Every command, in the order the shortcuts window lists them.
    fn all() -> Vec<Self>;

    /// A stable name, used to save the user's shortcuts. Never change one.
    fn id(self) -> String;

    /// What the command search and the shortcuts window call it.
    fn label(self) -> String;

    /// The shortcuts a new install starts with.
    fn defaults(self) -> Vec<KeyboardShortcut> {
        Vec::new()
    }

    /// The mouse buttons a new install starts with.
    fn mouse_defaults(self) -> Vec<MouseShortcut> {
        Vec::new()
    }

    /// Whether its keys work anywhere in the window. A command that
    /// belongs to one kind of pane says no, and that pane looks for its
    /// keys itself.
    fn everywhere(self) -> bool {
        true
    }

    /// For a command that does not work everywhere: where it does, as the
    /// shortcuts window says after its name.
    fn place(self) -> Option<&'static str> {
        None
    }
}

/// A mouse button that runs a command: the middle one or one of the two
/// on the side (4 and 5), with modifiers, or with the right button held
/// down as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseShortcut {
    pub modifiers: Modifiers,
    pub button: PointerButton,
    /// Pressed while the right button is held down.
    #[serde(default)]
    pub hold_right: bool,
}

impl MouseShortcut {
    pub const fn new(modifiers: Modifiers, button: PointerButton) -> Self {
        MouseShortcut {
            modifiers,
            button,
            hold_right: false,
        }
    }

    /// The same button pressed while the right one is held down.
    pub const fn holding_right(self) -> Self {
        MouseShortcut {
            hold_right: true,
            ..self
        }
    }

    /// Whether `button` can be a shortcut. The left button is for
    /// clicking, and the right one alone for menus.
    pub fn can_be(button: PointerButton) -> bool {
        matches!(
            button,
            PointerButton::Middle | PointerButton::Extra1 | PointerButton::Extra2
        )
    }
}

/// A key or a mouse button, with its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Key(KeyboardShortcut),
    Mouse(MouseShortcut),
}

impl From<KeyboardShortcut> for Shortcut {
    fn from(k: KeyboardShortcut) -> Self {
        Shortcut::Key(k)
    }
}

impl From<MouseShortcut> for Shortcut {
    fn from(m: MouseShortcut) -> Self {
        Shortcut::Mouse(m)
    }
}

/// The user's shortcuts. Only commands they changed are stored; the rest
/// use their defaults, so new defaults reach existing installs. Keys and
/// mouse buttons are kept apart, so that a keymap saved before mouse
/// buttons could be shortcuts still reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Keymap {
    changed: BTreeMap<String, Vec<KeyboardShortcut>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mouse: BTreeMap<String, Vec<MouseShortcut>>,
}

impl Keymap {
    pub fn bindings<C: Command>(&self, cmd: C) -> Vec<KeyboardShortcut> {
        self.changed
            .get(&cmd.id())
            .cloned()
            .unwrap_or_else(|| cmd.defaults())
    }

    /// The mouse buttons of `cmd`.
    pub fn mouse<C: Command>(&self, cmd: C) -> Vec<MouseShortcut> {
        self.mouse
            .get(&cmd.id())
            .cloned()
            .unwrap_or_else(|| cmd.mouse_defaults())
    }

    /// Every shortcut of `cmd`: its keys, then its mouse buttons.
    pub fn shortcuts<C: Command>(&self, cmd: C) -> Vec<Shortcut> {
        let keys = self.bindings(cmd).into_iter().map(Shortcut::Key);
        keys.chain(self.mouse(cmd).into_iter().map(Shortcut::Mouse))
            .collect()
    }

    /// How many commands have shortcuts other than their usual ones.
    pub fn changed(&self) -> usize {
        let mouse = self
            .mouse
            .keys()
            .filter(|id| !self.changed.contains_key(*id));
        self.changed.len() + mouse.count()
    }

    pub fn is_changed<C: Command>(&self, cmd: C) -> bool {
        let id = cmd.id();
        self.changed.contains_key(&id) || self.mouse.contains_key(&id)
    }

    /// Sets a command's keys. Setting the defaults forgets the change.
    pub fn set<C: Command>(&mut self, cmd: C, keys: Vec<KeyboardShortcut>) {
        if keys == cmd.defaults() {
            self.changed.remove(&cmd.id());
        } else {
            self.changed.insert(cmd.id(), keys);
        }
    }

    /// Sets a command's mouse buttons. Setting the defaults forgets the
    /// change.
    pub fn set_mouse<C: Command>(&mut self, cmd: C, buttons: Vec<MouseShortcut>) {
        if buttons == cmd.mouse_defaults() {
            self.mouse.remove(&cmd.id());
        } else {
            self.mouse.insert(cmd.id(), buttons);
        }
    }

    /// Sets every shortcut of a command, keys and mouse buttons.
    pub fn set_shortcuts<C: Command>(&mut self, cmd: C, all: Vec<Shortcut>) {
        let (mut keys, mut buttons) = (Vec::new(), Vec::new());
        for s in all {
            match s {
                Shortcut::Key(k) => keys.push(k),
                Shortcut::Mouse(m) => buttons.push(m),
            }
        }
        self.set(cmd, keys);
        self.set_mouse(cmd, buttons);
    }

    pub fn reset<C: Command>(&mut self, cmd: C) {
        self.changed.remove(&cmd.id());
        self.mouse.remove(&cmd.id());
    }

    pub fn reset_all(&mut self) {
        self.changed.clear();
        self.mouse.clear();
    }

    /// The command that `key`, a key or a mouse button, runs, if any.
    pub fn owner<C: Command>(&self, key: &(impl Into<Shortcut> + Copy)) -> Option<C> {
        let key: Shortcut = (*key).into();
        C::all()
            .into_iter()
            .find(|c| self.shortcuts(*c).contains(&key))
    }

    /// Gives `cmd` the shortcut `key`, in place of its `replace`th one or in
    /// addition to the others. A command that had `key` loses it, and is
    /// returned so the user can be told.
    pub fn assign<C: Command>(
        &mut self,
        cmd: C,
        replace: Option<usize>,
        key: impl Into<Shortcut>,
    ) -> Option<C> {
        let key: Shortcut = key.into();
        let taken = self.owner::<C>(&key).filter(|c| *c != cmd);
        if let Some(other) = taken {
            let keys = self.shortcuts(other).into_iter().filter(|k| *k != key);
            self.set_shortcuts(other, keys.collect());
        }
        let mut keys = self.shortcuts(cmd);
        keys.retain(|k| *k != key);
        match replace {
            Some(i) if i < keys.len() => keys[i] = key,
            Some(i) if i <= keys.len() => keys.insert(i, key),
            _ => keys.push(key),
        }
        self.set_shortcuts(cmd, keys);
        taken
    }

    /// Takes away the `index`th of [`Keymap::shortcuts`].
    pub fn remove<C: Command>(&mut self, cmd: C, index: usize) {
        let mut keys = self.shortcuts(cmd);
        if index < keys.len() {
            keys.remove(index);
            self.set_shortcuts(cmd, keys);
        }
    }

    /// The first shortcut of `cmd` as text, or "" when it has none.
    pub fn text<C: Command>(&self, cmd: C) -> String {
        self.shortcuts(cmd)
            .first()
            .map(format_any)
            .unwrap_or_default()
    }

    /// The command a mouse button runs, of those that work anywhere.
    pub fn mouse_owner<C: Command>(&self, button: &MouseShortcut) -> Option<C> {
        C::all()
            .into_iter()
            .filter(|c| c.everywhere())
            .find(|c| self.mouse(*c).contains(button))
    }

    /// Global shortcuts, the most specific first: egui ignores extra Shift
    /// and Alt when matching, so Ctrl+Shift+Z must be tried before Ctrl+Z.
    pub fn global<C: Command>(&self) -> Vec<(C, KeyboardShortcut)> {
        let mut v: Vec<_> = C::all()
            .into_iter()
            .filter(|c| c.everywhere())
            .flat_map(|c| self.bindings(c).into_iter().map(move |k| (c, k)))
            .collect();
        v.sort_by_key(|(_, k)| std::cmp::Reverse(modifier_count(k.modifiers)));
        v
    }
}

fn modifier_count(m: Modifiers) -> usize {
    [m.alt, m.shift, m.ctrl || m.command || m.mac_cmd]
        .into_iter()
        .filter(|b| *b)
        .count()
}

/// Whether a shortcut may fire while a text box has focus: only chords
/// with Ctrl, Cmd or Alt, and function keys, since anything else is typing.
pub fn works_while_typing(k: &KeyboardShortcut) -> bool {
    let m = k.modifiers;
    m.ctrl || m.command || m.mac_cmd || m.alt || is_function_key(k.logical_key)
}

fn is_function_key(key: Key) -> bool {
    let n = key.name();
    n.len() >= 2 && n.starts_with('F') && n[1..].chars().all(|c| c.is_ascii_digit())
}

/// Whether a text box uses these keys itself, to move the cursor or to
/// change the text. A shortcut on them gives way while a text box has
/// focus: Ctrl+Right is then the next word, not a split.
///
/// Cut, copy, paste and undo are among them. A desktop window turns Ctrl+X, C
/// and V into the clipboard event before they are keys (egui-winit), so a
/// shortcut on one of them never fires, and cannot be recorded.
///
/// With Shift they are keys and mean nothing to a text box, so
/// Ctrl+Shift+V works while typing.
pub fn text_box_uses(k: &KeyboardShortcut) -> bool {
    use Key::*;
    let m = k.modifiers;
    let clipboard = m.command && !m.shift;
    matches!(
        k.logical_key,
        ArrowLeft | ArrowRight | ArrowUp | ArrowDown | Home | End | Backspace | Delete
    ) || (clipboard && matches!(k.logical_key, A | C | V | X | Z))
}

/// A shortcut as text, such as "Ctrl+Shift+Z".
pub fn format(k: &KeyboardShortcut) -> String {
    k.format(&ModifierNames::NAMES, cfg!(target_os = "macos"))
}

/// A mouse button as text, such as "Ctrl+Mouse 4" or "Hold right+Mouse 5".
pub fn format_mouse(m: &MouseShortcut) -> String {
    let names = &ModifierNames::NAMES;
    let mut s = names.format(&m.modifiers, cfg!(target_os = "macos"));
    if m.hold_right {
        if !s.is_empty() {
            s += names.concat;
        }
        s += "Hold right";
    }
    if !s.is_empty() {
        s += "+";
    }
    s += match m.button {
        PointerButton::Primary => "Left click",
        PointerButton::Secondary => "Right click",
        PointerButton::Middle => "Middle click",
        PointerButton::Extra1 => "Mouse 4",
        PointerButton::Extra2 => "Mouse 5",
    };
    s
}

/// A key or a mouse button as text.
pub fn format_any(s: &Shortcut) -> String {
    match s {
        Shortcut::Key(k) => format(k),
        Shortcut::Mouse(m) => format_mouse(m),
    }
}

/// Follows the mouse buttons as they arrive from the window, before egui
/// sees them, to run the ones that are shortcuts.
///
/// A button that runs a command is taken out, pressed and let go, so that
/// it does nothing else as well: a middle click does not open a folder in
/// a new tab too.
///
/// The right button is let through, since it is pressed before anyone can
/// know whether a chord follows. A context menu opens when it is let go,
/// as a click; after a chord the release is made to look like the end of
/// a drag instead, so no menu opens.
#[derive(Debug, Default)]
pub struct MouseButtons {
    right_down: bool,
    /// A chord was made while the right button is down.
    chorded: bool,
    /// The buttons taken out when pressed, whose release is taken out too.
    taken: [bool; egui::NUM_POINTER_BUTTONS],
}

impl MouseButtons {
    /// Goes through this frame's events. `fire` is asked about each press
    /// of a button that can be a shortcut, and says whether it used it.
    pub fn filter(
        &mut self,
        raw: &mut RawInput,
        mut fire: impl FnMut(MouseShortcut, egui::Pos2) -> bool,
    ) {
        let mut out = Vec::with_capacity(raw.events.len());
        for event in raw.events.drain(..) {
            match event {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let i = button as usize;
                    if button == PointerButton::Secondary {
                        if pressed {
                            self.right_down = true;
                            self.chorded = false;
                        } else {
                            self.right_down = false;
                            if std::mem::take(&mut self.chorded) {
                                // Too far from where it was pressed to be a
                                // click, then back.
                                let away = egui::pos2(-1.0e6, -1.0e6);
                                out.push(Event::PointerMoved(away));
                                out.push(Event::PointerButton {
                                    pos: away,
                                    button,
                                    pressed,
                                    modifiers,
                                });
                                out.push(Event::PointerMoved(pos));
                                continue;
                            }
                        }
                    } else if pressed && MouseShortcut::can_be(button) {
                        let mut m = MouseShortcut::new(normalize(modifiers), button);
                        m.hold_right = self.right_down;
                        if fire(m, pos) {
                            self.taken[i] = true;
                            self.chorded |= m.hold_right;
                            continue;
                        }
                    } else if !pressed && std::mem::take(&mut self.taken[i]) {
                        continue;
                    }
                    out.push(event);
                }
                // A button let go of outside the window may never be said.
                Event::WindowFocused(false) => {
                    self.right_down = false;
                    self.chorded = false;
                    out.push(event);
                }
                other => out.push(other),
            }
        }
        raw.events = out;
    }
}

/// Turns pressed modifiers into the ones a shortcut is stored with: Ctrl on
/// Windows and Linux and Cmd on a Mac both become "command", so a saved
/// shortcut works on either.
pub fn normalize(m: Modifiers) -> Modifiers {
    let mac = cfg!(target_os = "macos");
    Modifiers {
        alt: m.alt,
        shift: m.shift,
        ctrl: mac && m.ctrl,
        mac_cmd: false,
        command: m.command || (!mac && m.ctrl),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Cmd {
        Undo,
        Redo,
        Save,
        SaveAs,
        Complete,
    }

    impl Command for Cmd {
        fn all() -> Vec<Cmd> {
            vec![Cmd::Undo, Cmd::Redo, Cmd::Save, Cmd::SaveAs, Cmd::Complete]
        }

        fn id(self) -> String {
            format!("{self:?}").to_lowercase()
        }

        fn label(self) -> String {
            format!("{self:?}")
        }

        fn defaults(self) -> Vec<KeyboardShortcut> {
            let cmd = Modifiers::COMMAND;
            match self {
                Cmd::Undo => vec![ks(cmd, Key::Z)],
                Cmd::Redo => vec![ks(cmd | Modifiers::SHIFT, Key::Z), ks(cmd, Key::Y)],
                Cmd::Save => vec![ks(cmd, Key::S)],
                Cmd::SaveAs => Vec::new(),
                Cmd::Complete => vec![ks(Modifiers::CTRL, Key::Space)],
            }
        }

        fn everywhere(self) -> bool {
            self != Cmd::Complete
        }
    }

    fn ks(m: Modifiers, k: Key) -> KeyboardShortcut {
        KeyboardShortcut::new(m, k)
    }

    #[test]
    fn defaults_until_changed_and_only_changes_are_saved() {
        let mut k = Keymap::default();
        assert_eq!(k.text(Cmd::Save), format(&ks(Modifiers::COMMAND, Key::S)));
        k.assign(Cmd::Save, Some(0), ks(Modifiers::COMMAND, Key::K));
        assert!(k.is_changed(Cmd::Save));
        let json = serde_json::to_string(&k).unwrap();
        assert!(json.contains("save"));
        assert!(!json.contains("undo"));
        let back: Keymap = serde_json::from_str(&json).unwrap();
        assert_eq!(back, k);
        assert_eq!(
            back.bindings(Cmd::Save),
            vec![ks(Modifiers::COMMAND, Key::K)]
        );
        k.reset(Cmd::Save);
        assert_eq!(k, Keymap::default());
    }

    #[test]
    fn a_taken_shortcut_moves_to_the_new_command() {
        let mut k = Keymap::default();
        let save = ks(Modifiers::COMMAND, Key::S);
        let taken = k.assign(Cmd::SaveAs, None, save);
        assert_eq!(taken, Some(Cmd::Save));
        assert!(k.bindings(Cmd::Save).is_empty());
        assert_eq!(k.bindings(Cmd::SaveAs), vec![save]);
        assert_eq!(k.owner::<Cmd>(&save), Some(Cmd::SaveAs));
    }

    #[test]
    fn removing_and_adding_keeps_order() {
        let mut k = Keymap::default();
        k.remove(Cmd::Redo, 0);
        assert_eq!(k.bindings(Cmd::Redo), vec![ks(Modifiers::COMMAND, Key::Y)]);
        k.assign(
            Cmd::Redo,
            None,
            ks(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z),
        );
        assert_eq!(k.bindings(Cmd::Redo).len(), 2);
    }

    #[test]
    fn most_specific_global_shortcuts_come_first() {
        let g = Keymap::default().global::<Cmd>();
        let pos = |c, key| g.iter().position(|e| *e == (c, key)).unwrap();
        assert!(
            pos(Cmd::Redo, ks(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z))
                < pos(Cmd::Undo, ks(Modifiers::COMMAND, Key::Z))
        );
        assert!(!g.iter().any(|(c, _)| *c == Cmd::Complete));
    }

    #[test]
    fn plain_keys_do_not_fire_while_typing() {
        assert!(works_while_typing(&ks(Modifiers::NONE, Key::F3)));
        assert!(works_while_typing(&ks(Modifiers::COMMAND, Key::S)));
        assert!(!works_while_typing(&ks(Modifiers::NONE, Key::Delete)));
        assert!(!works_while_typing(&ks(Modifiers::SHIFT, Key::A)));
        assert!(!is_function_key(Key::Escape));
    }

    #[test]
    fn keys_a_text_box_uses_give_way_to_it() {
        let cmd = Modifiers::COMMAND;
        assert!(text_box_uses(&ks(cmd, Key::ArrowRight)));
        assert!(text_box_uses(&ks(cmd, Key::ArrowDown)));
        assert!(text_box_uses(&ks(cmd, Key::V)));
        assert!(!text_box_uses(&ks(cmd | Modifiers::SHIFT, Key::V)));
        assert!(text_box_uses(&ks(cmd | Modifiers::SHIFT, Key::Home)));
        // These mean nothing to a text box, so they work while typing.
        for key in [Key::L, Key::G, Key::M, Key::S, Key::W, Key::Comma] {
            assert!(!text_box_uses(&ks(cmd, key)), "{key:?}");
        }
        assert!(!text_box_uses(&ks(Modifiers::ALT, Key::V)));
    }

    fn mouse(b: PointerButton) -> MouseShortcut {
        MouseShortcut::new(Modifiers::NONE, b)
    }

    #[test]
    fn mouse_buttons_are_kept_with_the_keys_and_an_old_keymap_reads() {
        let mut k = Keymap::default();
        let chord = mouse(PointerButton::Extra1).holding_right();
        k.assign(Cmd::Undo, None, chord);
        assert_eq!(
            k.shortcuts(Cmd::Undo),
            vec![
                Shortcut::Key(ks(Modifiers::COMMAND, Key::Z)),
                Shortcut::Mouse(chord)
            ]
        );
        assert_eq!(k.owner::<Cmd>(&chord), Some(Cmd::Undo));
        assert_eq!(k.mouse_owner::<Cmd>(&chord), Some(Cmd::Undo));
        assert_eq!(k.mouse_owner::<Cmd>(&mouse(PointerButton::Extra1)), None);
        assert_eq!(k.changed(), 1);
        let json = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<Keymap>(&json).unwrap(), k);
        // Saved before there were mouse buttons.
        let old = r#"{"changed":{"save":[{"modifiers":{"alt":false,"ctrl":false,"shift":false,"mac_cmd":false,"command":true},"logical_key":"K"}]}}"#;
        let old: Keymap = serde_json::from_str(old).unwrap();
        assert_eq!(
            old.bindings(Cmd::Save),
            vec![ks(Modifiers::COMMAND, Key::K)]
        );
        // Taken by another command, and removed.
        assert_eq!(k.assign(Cmd::Save, None, chord), Some(Cmd::Undo));
        k.remove(Cmd::Save, 1);
        k.reset(Cmd::Undo);
        assert_eq!(k, Keymap::default());
    }

    #[test]
    fn mouse_buttons_read_as_text() {
        let ctrl4 = MouseShortcut::new(Modifiers::COMMAND, PointerButton::Extra1);
        assert!(format_mouse(&ctrl4).ends_with("Mouse 4"));
        assert_ne!(format_mouse(&ctrl4), "Mouse 4");
        let chord = mouse(PointerButton::Middle).holding_right();
        assert_eq!(format_mouse(&chord), "Hold right+Middle click");
        assert_eq!(format_mouse(&mouse(PointerButton::Extra2)), "Mouse 5");
    }

    fn button(button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton {
            pos: egui::pos2(10.0, 10.0),
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Runs `events` through `m`, the buttons `bound` firing.
    fn filtered(
        m: &mut MouseButtons,
        events: Vec<Event>,
        bound: &[MouseShortcut],
    ) -> (Vec<Event>, Vec<MouseShortcut>) {
        let mut raw = RawInput {
            events,
            ..Default::default()
        };
        let mut fired = Vec::new();
        m.filter(&mut raw, |b, _| {
            let used = bound.contains(&b);
            if used {
                fired.push(b);
            }
            used
        });
        (raw.events, fired)
    }

    #[test]
    fn a_chord_is_taken_and_the_right_button_then_opens_no_menu() {
        use PointerButton::{Extra1, Secondary};
        let chord = mouse(Extra1).holding_right();
        let mut m = MouseButtons::default();
        let (out, _) = filtered(&mut m, vec![button(Secondary, true)], &[chord]);
        assert_eq!(out, vec![button(Secondary, true)]);
        let (out, fired) = filtered(
            &mut m,
            vec![button(Extra1, true), button(Extra1, false)],
            &[chord],
        );
        assert!(out.is_empty());
        assert_eq!(fired, vec![chord]);
        // Let go of far away, then back where it is.
        let (out, _) = filtered(&mut m, vec![button(Secondary, false)], &[chord]);
        assert_eq!(out.len(), 3);
        assert!(
            matches!(out[1], Event::PointerButton { pos, pressed: false, .. } if pos.x < -1000.0)
        );
        assert_eq!(out[2], Event::PointerMoved(egui::pos2(10.0, 10.0)));

        // Without a chord the right button is left as it is, and so is a
        // button that is no shortcut.
        let events = vec![
            button(Secondary, true),
            button(Extra1, true),
            button(Extra1, false),
            button(Secondary, false),
        ];
        let (out, fired) = filtered(&mut m, events.clone(), &[]);
        assert_eq!(out, events);
        assert!(fired.is_empty());
    }
}
