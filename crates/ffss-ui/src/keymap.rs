//! Keyboard shortcuts: the keys of every command an app has, the ones it
//! starts with and the user's changes, which are kept between runs.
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

use egui::{Key, KeyboardShortcut, ModifierNames, Modifiers};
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

/// The user's shortcuts. Only commands they changed are stored; the rest
/// use their defaults, so new defaults reach existing installs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Keymap {
    changed: BTreeMap<String, Vec<KeyboardShortcut>>,
    /// The commands whose keys the user said work, or do not, while a
    /// pane that takes every key has them: see [`Keymap::passes`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    through: BTreeMap<String, bool>,
}

impl Keymap {
    pub fn bindings<C: Command>(&self, cmd: C) -> Vec<KeyboardShortcut> {
        self.changed
            .get(&cmd.id())
            .cloned()
            .unwrap_or_else(|| cmd.defaults())
    }

    /// How many commands have keys other than their usual ones, or work
    /// in a pane that takes every key where they did not.
    pub fn changed(&self) -> usize {
        let other = self
            .through
            .keys()
            .filter(|id| !self.changed.contains_key(*id));
        self.changed.len() + other.count()
    }

    pub fn is_changed<C: Command>(&self, cmd: C) -> bool {
        let id = cmd.id();
        self.changed.contains_key(&id) || self.through.contains_key(&id)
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

    /// Sets a command's shortcuts. Setting the defaults forgets the change.
    pub fn set<C: Command>(&mut self, cmd: C, keys: Vec<KeyboardShortcut>) {
        if keys == cmd.defaults() {
            self.changed.remove(&cmd.id());
        } else {
            self.changed.insert(cmd.id(), keys);
        }
    }

    pub fn reset<C: Command>(&mut self, cmd: C) {
        self.changed.remove(&cmd.id());
        self.through.remove(&cmd.id());
    }

    pub fn reset_all(&mut self) {
        self.changed.clear();
        self.through.clear();
    }

    /// The command that `key` runs, if any.
    pub fn owner<C: Command>(&self, key: &KeyboardShortcut) -> Option<C> {
        C::all()
            .into_iter()
            .find(|c| self.bindings(*c).contains(key))
    }

    /// Gives `cmd` the shortcut `key`, in place of its `replace`th one or in
    /// addition to the others. A command that had `key` loses it, and is
    /// returned so the user can be told.
    pub fn assign<C: Command>(
        &mut self,
        cmd: C,
        replace: Option<usize>,
        key: KeyboardShortcut,
    ) -> Option<C> {
        let taken = self.owner::<C>(&key).filter(|c| *c != cmd);
        if let Some(other) = taken {
            let keys = self.bindings(other).into_iter().filter(|k| *k != key);
            self.set(other, keys.collect());
        }
        let mut keys = self.bindings(cmd);
        keys.retain(|k| *k != key);
        match replace {
            Some(i) if i < keys.len() => keys[i] = key,
            Some(i) if i <= keys.len() => keys.insert(i, key),
            _ => keys.push(key),
        }
        self.set(cmd, keys);
        taken
    }

    pub fn remove<C: Command>(&mut self, cmd: C, index: usize) {
        let mut keys = self.bindings(cmd);
        if index < keys.len() {
            keys.remove(index);
            self.set(cmd, keys);
        }
    }

    /// The first shortcut of `cmd` as text, or "" when it has none.
    pub fn text<C: Command>(&self, cmd: C) -> String {
        self.bindings(cmd).first().map(format).unwrap_or_default()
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
    let found = (all.iter().rev()).find(|(p, _)| p.keys == *keymap);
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
        assert!(!text_box_uses(&ks(cmd | Modifiers::SHIFT, Key::V)));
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
}
