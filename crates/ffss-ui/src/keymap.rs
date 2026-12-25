//! Shortcuts: the keys and mouse buttons of every command an app has, the
//! ones it starts with and the user's changes, which are kept between runs.
//!
//! A whole set of keys can be kept under a name as a [`Preset`] and taken
//! again later. The app comes with some ([`Command::presets`]), the user
//! keeps their own ([`Presets`]), and taking one puts its keys in place of
//! all the keys there were.
//!
//! A pane may take every key, as a terminal does. The app says which keys
//! still reach it there ([`Command::through`]), and the user can say so
//! for each command in place of that ([`Keymap::passes`]).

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

    /// The keys that run it while the right mouse button is held down, in
    /// a new install.
    fn right_defaults(self) -> Vec<KeyboardShortcut> {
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

    /// A word or two for it where there is little room, as on the bar of
    /// the function keys.
    fn short(self) -> String {
        self.label()
    }

    /// The sets of keys the app comes with besides its usual ones, such
    /// as those of another program its users may know.
    fn presets() -> Vec<Preset> {
        Vec::new()
    }

    /// What a pane that takes every key is called, as the shortcuts
    /// window says it: "terminal". None when the app has no such pane,
    /// and the window then leaves the choice out.
    fn grabbing_pane() -> Option<&'static str> {
        None
    }

    /// Whether `key` still runs its command while a pane that takes every
    /// key has them, unless the user said otherwise for the command.
    fn through(key: &KeyboardShortcut) -> bool {
        let _ = key;
        false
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
    /// A key pressed while the right mouse button is held down.
    RightKey(KeyboardShortcut),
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
/// use their defaults, so new defaults reach existing installs. A default
/// that the user gave to another command stays with that one. Keys and
/// mouse buttons are kept apart, so that a keymap saved before mouse
/// buttons could be shortcuts still reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Keymap {
    changed: BTreeMap<String, Vec<KeyboardShortcut>>,
    /// The commands whose keys the user said work, or do not, while a
    /// pane that takes every key has them: see [`Keymap::passes`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    through: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mouse: BTreeMap<String, Vec<MouseShortcut>>,
    /// Keys pressed while the right mouse button is held down.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    right: BTreeMap<String, Vec<KeyboardShortcut>>,
}

/// The shortcuts of `defaults` that the user did not give to a command of
/// `changed`.
fn left_over<T: PartialEq>(mut defaults: Vec<T>, changed: &BTreeMap<String, Vec<T>>) -> Vec<T> {
    defaults.retain(|d| !changed.values().any(|theirs| theirs.contains(d)));
    defaults
}

impl Keymap {
    pub fn bindings<C: Command>(&self, cmd: C) -> Vec<KeyboardShortcut> {
        self.changed
            .get(&cmd.id())
            .cloned()
            .unwrap_or_else(|| left_over(cmd.defaults(), &self.changed))
    }

    /// The mouse buttons of `cmd`.
    pub fn mouse<C: Command>(&self, cmd: C) -> Vec<MouseShortcut> {
        self.mouse
            .get(&cmd.id())
            .cloned()
            .unwrap_or_else(|| left_over(cmd.mouse_defaults(), &self.mouse))
    }

    /// The keys of `cmd` that work while the right button is held down.
    pub fn right_keys<C: Command>(&self, cmd: C) -> Vec<KeyboardShortcut> {
        self.right
            .get(&cmd.id())
            .cloned()
            .unwrap_or_else(|| left_over(cmd.right_defaults(), &self.right))
    }

    /// Every shortcut of `cmd`: its keys, its mouse buttons, then its keys
    /// with the right button held.
    pub fn shortcuts<C: Command>(&self, cmd: C) -> Vec<Shortcut> {
        let keys = self.bindings(cmd).into_iter().map(Shortcut::Key);
        let right = self.right_keys(cmd).into_iter().map(Shortcut::RightKey);
        keys.chain(self.mouse(cmd).into_iter().map(Shortcut::Mouse))
            .chain(right)
            .collect()
    }

    /// How many commands have shortcuts other than their usual ones, or
    /// work in a pane that takes every key where they did not.
    pub fn changed(&self) -> usize {
        let ids: std::collections::BTreeSet<_> = (self.changed.keys())
            .chain(self.mouse.keys())
            .chain(self.right.keys())
            .chain(self.through.keys())
            .collect();
        ids.len()
    }

    /// Whether every command has the same shortcuts here as in `other`,
    /// however each of the two came to them: what one keeps as a change
    /// may be what the other has from the start.
    pub fn same_keys<C: Command>(&self, other: &Keymap) -> bool {
        self == other
            || (self.through == other.through
                && (C::all().into_iter()).all(|c| self.shortcuts(c) == other.shortcuts(c)))
    }

    pub fn is_changed<C: Command>(&self, cmd: C) -> bool {
        let id = cmd.id();
        self.changed.contains_key(&id)
            || self.mouse.contains_key(&id)
            || self.right.contains_key(&id)
            || self.through.contains_key(&id)
    }

    /// Whether `key` of `cmd` runs it while a pane that takes every key,
    /// such as a terminal, has them: as the user said for the command,
    /// else as the app says for the key.
    pub fn passes<C: Command>(&self, cmd: C, key: &KeyboardShortcut) -> bool {
        (self.through.get(&cmd.id()).copied()).unwrap_or_else(|| C::through(key))
    }

    /// Whether any key of `cmd` passes: what the shortcuts window shows.
    pub fn any_passes<C: Command>(&self, cmd: C) -> bool {
        match self.through.get(&cmd.id()) {
            Some(on) => *on,
            None => self.bindings(cmd).iter().any(C::through),
        }
    }

    /// Makes every key of `cmd` pass, or none. What the app would do
    /// anyway is not kept as a change.
    pub fn set_passes<C: Command>(&mut self, cmd: C, on: bool) {
        let keys = self.bindings(cmd);
        let usual = !keys.is_empty() && keys.iter().all(|k| C::through(k) == on);
        match usual {
            true => self.through.remove(&cmd.id()),
            false => self.through.insert(cmd.id(), on),
        };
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

    /// Sets the keys of a command that work while the right button is held
    /// down. Setting the defaults forgets the change.
    pub fn set_right<C: Command>(&mut self, cmd: C, keys: Vec<KeyboardShortcut>) {
        if keys == cmd.right_defaults() {
            self.right.remove(&cmd.id());
        } else {
            self.right.insert(cmd.id(), keys);
        }
    }

    /// Sets every shortcut of a command, keys and mouse buttons.
    pub fn set_shortcuts<C: Command>(&mut self, cmd: C, all: Vec<Shortcut>) {
        let (mut keys, mut buttons, mut right) = (Vec::new(), Vec::new(), Vec::new());
        for s in all {
            match s {
                Shortcut::Key(k) => keys.push(k),
                Shortcut::Mouse(m) => buttons.push(m),
                Shortcut::RightKey(k) => right.push(k),
            }
        }
        self.set(cmd, keys);
        self.set_mouse(cmd, buttons);
        self.set_right(cmd, right);
    }

    pub fn reset<C: Command>(&mut self, cmd: C) {
        self.changed.remove(&cmd.id());
        self.through.remove(&cmd.id());
        self.mouse.remove(&cmd.id());
        self.right.remove(&cmd.id());
    }

    pub fn reset_all(&mut self) {
        self.changed.clear();
        self.through.clear();
        self.mouse.clear();
        self.right.clear();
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

    /// The command a mouse button, or a key with the right button held,
    /// runs, of those that work anywhere.
    pub fn mouse_owner<C: Command>(&self, chord: &(impl Into<Shortcut> + Copy)) -> Option<C> {
        let chord: Shortcut = (*chord).into();
        C::all()
            .into_iter()
            .filter(|c| c.everywhere())
            .find(|c| self.shortcuts(*c).contains(&chord))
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

/// The name of the preset that is the keys the app came with.
pub const USUAL: &str = "Usual keys";

/// A whole set of keys under a name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub keys: Keymap,
}

impl Preset {
    pub fn new(name: impl Into<String>, keys: Keymap) -> Preset {
        Preset {
            name: name.into(),
            keys,
        }
    }
}

/// The presets the user kept, in the order they were first kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Presets {
    kept: Vec<Preset>,
}

impl Presets {
    pub fn all(&self) -> &[Preset] {
        &self.kept
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&Preset> {
        self.kept.iter().find(|p| p.name == name)
    }

    /// Keeps `keys` as `name`, in place of a preset of that name.
    pub fn keep(&mut self, name: &str, keys: Keymap) {
        match self.kept.iter_mut().find(|p| p.name == name) {
            Some(p) => p.keys = keys,
            None => self.kept.push(Preset::new(name, keys)),
        }
    }

    pub fn forget(&mut self, name: &str) {
        self.kept.retain(|p| p.name != name);
    }

    /// Takes in presets from elsewhere: one of the same name is replaced,
    /// the others stay.
    pub fn take(&mut self, from: Vec<Preset>) {
        for p in from {
            self.keep(&p.name, p.keys);
        }
    }
}

/// Every preset there is: the usual keys, those the app comes with, then
/// the user's own.
pub fn every_preset<C: Command>(own: &Presets) -> Vec<(Preset, bool)> {
    let mut v = vec![(Preset::new(USUAL, Keymap::default()), true)];
    v.extend(C::presets().into_iter().map(|p| (p, true)));
    v.extend(own.all().iter().cloned().map(|p| (p, false)));
    v
}

/// The name of the preset whose keys `keymap` has now, the user's own
/// first, if any has them.
pub fn current_preset<C: Command>(keymap: &Keymap, own: &Presets) -> Option<String> {
    let all = every_preset::<C>(own);
    let found = (all.iter().rev()).find(|(p, _)| p.keys.same_keys::<C>(keymap));
    found.map(|(p, _)| p.name.clone())
}

/// Whether `name` is taken by a preset the app comes with.
pub fn is_built_in<C: Command>(name: &str) -> bool {
    name == USUAL || C::presets().iter().any(|p| p.name == name)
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
/// shortcut on one of them never fires, and cannot be recorded. A browser
/// sends them as keys and as clipboard events.
///
/// With Shift they are keys on the desktop and mean nothing to a text
/// box, so Ctrl+Shift+V works there while typing. A browser pastes on it
/// (as plain text), so in a browser it gives way as well.
pub fn text_box_uses(k: &KeyboardShortcut) -> bool {
    use Key::*;
    let m = k.modifiers;
    let clipboard = m.command && (!m.shift || cfg!(target_arch = "wasm32"));
    matches!(
        k.logical_key,
        ArrowLeft | ArrowRight | ArrowUp | ArrowDown | Home | End | Backspace | Delete
    ) || (clipboard && matches!(k.logical_key, A | C | V | X | Z))
}

/// Whether egui moves its focus from widget to widget with these keys:
/// Tab and Shift+Tab to the next and the one before, the arrows alone to
/// the one that way. egui decides that from the keys as they arrive,
/// before a shortcut is looked at, so a shortcut on them that fires has
/// to take the move back (`egui::Memory::move_focus` with no direction).
pub fn moves_focus(k: &KeyboardShortcut) -> bool {
    use Key::*;
    let m = k.modifiers;
    match k.logical_key {
        Tab => !m.any() || m.shift_only(),
        ArrowLeft | ArrowRight | ArrowUp | ArrowDown => !m.any(),
        _ => false,
    }
}

/// Whether `key` is Ctrl, Shift, Alt or Super pressed on its own. egui
/// sends these as keys too, but a shortcut holds them as its modifiers and
/// is never one of them alone.
pub fn is_modifier(key: Key) -> bool {
    use Key::*;
    matches!(
        key,
        ShiftLeft
            | ShiftRight
            | ControlLeft
            | ControlRight
            | AltLeft
            | AltRight
            | SuperLeft
            | SuperRight
    )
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
        Shortcut::RightKey(k) => format!("Hold right+{}", format(k)),
    }
}

/// Follows the mouse buttons as they arrive from the window, before egui
/// sees them, to run the ones that are shortcuts, and the keys pressed
/// while the right button is held down.
///
/// A button that runs a command is taken out, pressed and let go, so that
/// it does nothing else as well: a middle click does not open a folder in
/// a new tab too.
///
/// The right button is let through, since it is pressed before anyone can
/// know whether a chord follows. A context menu opens when it is let go,
/// as a click; after a chord the release is made to look like the end of
/// a drag instead, so no menu opens.
///
/// A key that makes a chord is taken out too, with its repeats, the text
/// it would type and its release.
#[derive(Debug, Default)]
pub struct MouseButtons {
    right_down: bool,
    /// A chord was made while the right button is down.
    chorded: bool,
    /// The buttons taken out when pressed, whose release is taken out too.
    taken: [bool; egui::NUM_POINTER_BUTTONS],
    /// The keys taken out when pressed, whose release is taken out too.
    taken_keys: Vec<Key>,
}

impl MouseButtons {
    /// Goes through this frame's events. `fire` is asked about each press
    /// of a button that can be a shortcut, and of each key pressed while
    /// the right button is held, and says whether it used it.
    pub fn filter(&mut self, raw: &mut RawInput, mut fire: impl FnMut(Shortcut) -> bool) {
        let mut out = Vec::with_capacity(raw.events.len());
        // The text a taken key would type follows it.
        let mut no_text = false;
        for event in raw.events.drain(..) {
            match event {
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    no_text = false;
                    let chord =
                        self.right_down && pressed && key != Key::Escape && !is_modifier(key);
                    let fired = chord
                        && fire(Shortcut::RightKey(KeyboardShortcut::new(
                            normalize(modifiers),
                            key,
                        )));
                    if fired {
                        if !self.taken_keys.contains(&key) {
                            self.taken_keys.push(key);
                        }
                        self.chorded = true;
                        no_text = true;
                        continue;
                    }
                    let taken = self.taken_keys.iter().position(|k| *k == key);
                    if let Some(i) = taken {
                        // Its repeats and its release.
                        if !pressed {
                            self.taken_keys.swap_remove(i);
                        }
                        no_text = pressed;
                        continue;
                    }
                    out.push(event);
                }
                Event::Text(_) if no_text => {}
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
                        if fire(Shortcut::Mouse(m)) {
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

        fn right_defaults(self) -> Vec<KeyboardShortcut> {
            match self {
                Cmd::Redo => vec![ks(Modifiers::NONE, Key::R)],
                _ => Vec::new(),
            }
        }

        fn everywhere(self) -> bool {
            self != Cmd::Complete
        }

        // As a terminal does: only Ctrl and Shift together get through.
        fn through(key: &KeyboardShortcut) -> bool {
            key.modifiers.command && key.modifiers.shift
        }

        fn presets() -> Vec<Preset> {
            let mut k = Keymap::default();
            k.assign(Cmd::SaveAs, None, ks(Modifiers::NONE, Key::F2));
            vec![Preset::new("Editor", k)]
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
    fn presets_are_found_by_their_keys_and_the_user_s_own_win() {
        let mut own = Presets::default();
        let mut k = Keymap::default();
        assert_eq!(current_preset::<Cmd>(&k, &own).as_deref(), Some(USUAL));
        let editor = Cmd::presets().remove(0).keys;
        k = editor.clone();
        assert_eq!(current_preset::<Cmd>(&k, &own).as_deref(), Some("Editor"));
        own.keep("Mine", editor.clone());
        assert_eq!(current_preset::<Cmd>(&k, &own).as_deref(), Some("Mine"));
        k.reset(Cmd::SaveAs);
        k.assign(Cmd::Undo, None, ks(Modifiers::NONE, Key::F9));
        assert_eq!(current_preset::<Cmd>(&k, &own), None);
        assert!(is_built_in::<Cmd>("Editor") && is_built_in::<Cmd>(USUAL));
        assert!(!is_built_in::<Cmd>("Mine"));
        let names: Vec<_> = (every_preset::<Cmd>(&own).into_iter())
            .map(|(p, built_in)| (p.name, built_in))
            .collect();
        assert_eq!(
            names,
            [
                (USUAL.to_string(), true),
                ("Editor".into(), true),
                ("Mine".into(), false)
            ]
        );
    }

    #[test]
    fn kept_presets_are_replaced_by_name_and_saved_as_a_list() {
        let mut own = Presets::default();
        own.keep("A", Keymap::default());
        let mut k = Keymap::default();
        k.assign(Cmd::Save, Some(0), ks(Modifiers::NONE, Key::F2));
        own.keep("B", k.clone());
        own.keep("A", k.clone());
        assert_eq!(own.len(), 2);
        assert_eq!(own.get("A").unwrap().keys, k);
        let json = serde_json::to_string(&own).unwrap();
        assert!(json.starts_with('['));
        let back: Presets = serde_json::from_str(&json).unwrap();
        assert_eq!(back, own);
        let mut other = Presets::default();
        other.keep("C", Keymap::default());
        other.keep("A", Keymap::default());
        own.take(other.all().to_vec());
        assert_eq!(own.len(), 3);
        assert_eq!(own.get("A").unwrap().keys, Keymap::default());
        own.forget("B");
        assert!(own.get("B").is_none());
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
    fn the_keys_egui_moves_focus_with_are_known() {
        assert!(moves_focus(&ks(Modifiers::NONE, Key::Tab)));
        assert!(moves_focus(&ks(Modifiers::SHIFT, Key::Tab)));
        assert!(moves_focus(&ks(Modifiers::NONE, Key::ArrowDown)));
        assert!(!moves_focus(&ks(Modifiers::COMMAND, Key::Tab)));
        assert!(!moves_focus(&ks(Modifiers::SHIFT, Key::ArrowDown)));
        assert!(!moves_focus(&ks(Modifiers::NONE, Key::Enter)));
    }

    #[test]
    fn modifiers_alone_are_not_keys_of_a_shortcut() {
        for key in [
            Key::ControlLeft,
            Key::ShiftRight,
            Key::AltLeft,
            Key::SuperLeft,
        ] {
            assert!(is_modifier(key), "{key:?}");
        }
        for key in [Key::Y, Key::F3, Key::Escape, Key::Space] {
            assert!(!is_modifier(key), "{key:?}");
        }
    }

    #[test]
    fn keys_a_text_box_uses_give_way_to_it() {
        let cmd = Modifiers::COMMAND;
        assert!(text_box_uses(&ks(cmd, Key::ArrowRight)));
        assert!(text_box_uses(&ks(cmd, Key::ArrowDown)));
        assert!(text_box_uses(&ks(cmd, Key::V)));
        // Only a browser pastes on Ctrl+Shift+V.
        assert_eq!(
            text_box_uses(&ks(cmd | Modifiers::SHIFT, Key::V)),
            cfg!(target_arch = "wasm32")
        );
        assert!(text_box_uses(&ks(cmd | Modifiers::SHIFT, Key::Home)));
        // These mean nothing to a text box, so they work while typing.
        for key in [Key::L, Key::G, Key::M, Key::S, Key::W, Key::Comma] {
            assert!(!text_box_uses(&ks(cmd, key)), "{key:?}");
        }
        assert!(!text_box_uses(&ks(Modifiers::ALT, Key::V)));
    }

    #[test]
    fn the_user_says_which_commands_work_in_a_pane_that_takes_every_key() {
        let mut k = Keymap::default();
        let redo = ks(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        let undo = ks(Modifiers::COMMAND, Key::Z);
        // As the app says, key by key.
        assert!(k.passes(Cmd::Redo, &redo));
        assert!(!k.passes(Cmd::Redo, &ks(Modifiers::COMMAND, Key::Y)));
        assert!(k.any_passes(Cmd::Redo));
        assert!(!k.any_passes(Cmd::Undo));
        // The user lets Undo through, and keeps Redo out.
        k.set_passes(Cmd::Undo, true);
        k.set_passes(Cmd::Redo, false);
        assert!(k.passes(Cmd::Undo, &undo));
        assert!(!k.passes(Cmd::Redo, &redo));
        assert!(k.is_changed(Cmd::Undo) && k.is_changed(Cmd::Redo));
        assert_eq!(k.changed(), 2);
        // Kept with the rest of the keys, and read from what was kept
        // before there was such a choice.
        let saved = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<Keymap>(&saved).unwrap(), k);
        let old: Keymap = serde_json::from_str(r#"{"changed":{}}"#).unwrap();
        assert_eq!(old, Keymap::default());
        // Saying what the app would do anyway is no change.
        k.set_passes(Cmd::Undo, false);
        assert!(!k.is_changed(Cmd::Undo));
        k.reset(Cmd::Redo);
        assert_eq!(k, Keymap::default());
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
    fn a_default_key_with_the_right_button_held_can_be_taken_away_and_reset() {
        let mut k = Keymap::default();
        let chord = Shortcut::RightKey(ks(Modifiers::NONE, Key::R));
        assert_eq!(k.mouse_owner::<Cmd>(&chord), Some(Cmd::Redo));
        k.remove(Cmd::Redo, 2);
        assert!(k.is_changed(Cmd::Redo));
        assert_eq!(k.mouse_owner::<Cmd>(&chord), None);
        // It stays away the next time the app starts.
        let json = serde_json::to_string(&k).unwrap();
        let back: Keymap = serde_json::from_str(&json).unwrap();
        assert_eq!(back.mouse_owner::<Cmd>(&chord), None);
        k.assign(Cmd::Redo, None, chord);
        assert_eq!(k, Keymap::default());
    }

    #[test]
    fn a_new_default_leaves_a_shortcut_the_user_gave_to_another_command() {
        // As saved by a version whose Redo and Save had no such keys.
        let mut k = Keymap::default();
        let (r, s) = (ks(Modifiers::NONE, Key::R), ks(Modifiers::COMMAND, Key::S));
        k.set(Cmd::Complete, vec![s]);
        k.set_right(Cmd::SaveAs, vec![r]);
        assert_eq!(k.owner::<Cmd>(&s), Some(Cmd::Complete));
        assert!(k.bindings(Cmd::Save).is_empty());
        assert_eq!(
            k.mouse_owner::<Cmd>(&Shortcut::RightKey(r)),
            Some(Cmd::SaveAs)
        );
        assert!(k.right_keys(Cmd::Redo).is_empty());
        k.reset(Cmd::SaveAs);
        assert_eq!(k.right_keys(Cmd::Redo), vec![r]);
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
        bound: &[Shortcut],
    ) -> (Vec<Event>, Vec<Shortcut>) {
        let mut raw = RawInput {
            events,
            ..Default::default()
        };
        let mut fired = Vec::new();
        m.filter(&mut raw, |b| {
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
        let chord: Shortcut = mouse(Extra1).holding_right().into();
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

    fn key(key: Key, pressed: bool, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn a_key_with_the_right_button_held_is_a_chord_and_types_nothing() {
        use PointerButton::Secondary;
        let chord = Shortcut::RightKey(ks(Modifiers::NONE, Key::K));
        let mut m = MouseButtons::default();
        // Without the right button held, K is typed.
        let typed = vec![key(Key::K, true, false), Event::Text("k".into())];
        let (out, fired) = filtered(&mut m, typed.clone(), &[chord]);
        assert_eq!(out, typed);
        assert!(fired.is_empty());

        filtered(&mut m, vec![button(Secondary, true)], &[chord]);
        let events = vec![
            key(Key::K, true, false),
            Event::Text("k".into()),
            key(Key::K, true, true),
            Event::Text("k".into()),
        ];
        let (out, fired) = filtered(&mut m, events, &[chord]);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(fired, vec![chord, chord], "the repeat runs it again");
        // A key that is no chord is left alone, and Escape always is.
        let other = vec![key(Key::J, true, false), key(Key::Escape, true, false)];
        let (out, _) = filtered(&mut m, other.clone(), &[chord]);
        assert_eq!(out, other);
        // The right button let go of first: no menu, and K's release is
        // still taken.
        let (out, _) = filtered(&mut m, vec![button(Secondary, false)], &[chord]);
        assert_eq!(out.len(), 3);
        let (out, _) = filtered(&mut m, vec![key(Key::K, false, false)], &[chord]);
        assert!(out.is_empty());

        let mut k = Keymap::default();
        k.assign(Cmd::Save, None, chord);
        assert_eq!(k.mouse_owner::<Cmd>(&chord), Some(Cmd::Save));
        assert_eq!(format_any(&chord), "Hold right+K");
        let json = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<Keymap>(&json).unwrap(), k);
        k.remove(Cmd::Save, 1);
        assert_eq!(k, Keymap::default());
    }
}
