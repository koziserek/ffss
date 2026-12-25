//! The windows over the panes that change how the app looks and which
//! keys it answers to: Themes and Keyboard shortcuts, driven as a person
//! would, with clicks and keys.

use std::path::Path;

use egui::accesskit::Role;
use egui::{Key, KeyboardShortcut, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ffss_app::FfssApp;
use ffss_app::commands::Cmd;
use ffss_app::state::Action;

fn harness(dir: &Path) -> Harness<'static, FfssApp> {
    let dir = dir.to_owned();
    let mut h = Harness::builder()
        .with_size([1280.0, 800.0])
        .build_eframe(move |cc| {
            cc.egui_ctx.set_visuals(ffss_ui::theme::dark());
            FfssApp::new(&dir)
        });
    h.run_steps(3);
    h
}

fn shown(h: &Harness<'static, FfssApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn click(h: &mut Harness<'static, FfssApp>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

/// The app with the Themes window open.
fn themes() -> (tempfile::TempDir, Harness<'static, FfssApp>) {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    h.state_mut().run(Action::OpenThemes);
    h.run_steps(3);
    assert!(h.state().themes_window.open);
    (dir, h)
}

fn chosen(h: &Harness<'static, FfssApp>) -> String {
    h.state().themes.chosen().to_owned()
}

#[test]
fn a_theme_that_is_clicked_is_used_and_the_window_closes_with_its_cross() {
    let (_dir, mut h) = themes();
    let other = (ffss_ui::theme::builtins().iter())
        .map(|t| t.name.clone())
        .find(|n| *n != chosen(&h))
        .unwrap();
    click(&mut h, &other);
    assert_eq!(chosen(&h), other);
    // The list says which one is in use.
    let row = h.get_by_role_and_label(Role::RadioButton, &other);
    assert_eq!(
        row.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    h.state_mut().run(Action::OpenThemes);
    h.run_steps(3);
    assert!(!h.state().themes_window.open);
    assert!(!shown(&h, "Theme name"));
}

#[test]
fn a_theme_that_comes_with_the_app_is_duplicated_renamed_and_deleted_and_undone() {
    let (_dir, mut h) = themes();
    let was = chosen(&h);
    // One that comes with the app cannot be renamed or deleted.
    assert!(h.get_by_label("Delete").accesskit_node().is_disabled());
    click(&mut h, "Duplicate");
    let copy = format!("{was} copy");
    assert_eq!(chosen(&h), copy);
    assert!(h.state().themes.is_custom(&copy));
    assert!(shown(&h, &format!("\"{copy}\" is a copy of \"{was}\".")));
    assert!(shown(&h, "Yours"));

    // A new name, typed over the old one.
    let name = h.get_by_role_and_label(Role::TextInput, "Theme name");
    name.focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.get_by_role_and_label(Role::TextInput, "Theme name")
        .type_text("Night shift");
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(chosen(&h), "Night shift");

    // A name another theme has is not taken.
    let name = h.get_by_role_and_label(Role::TextInput, "Theme name");
    name.focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.get_by_role_and_label(Role::TextInput, "Theme name")
        .type_text(&was);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(chosen(&h), "Night shift");

    click(&mut h, "Delete");
    assert!(!h.state().themes.is_custom("Night shift"));
    assert!(shown(&h, "\"Night shift\" was removed."));
    click(&mut h, "Undo");
    assert!(h.state().themes.is_custom("Night shift"));
    assert_eq!(chosen(&h), "Night shift");
    assert!(shown(&h, "\"Night shift\" is back."));
}

#[test]
fn a_change_to_a_theme_that_comes_with_the_app_is_made_to_a_copy() {
    let (_dir, mut h) = themes();
    let was = chosen(&h);
    let dark = h.state().themes.current().dark;
    h.get_by_role_and_label(Role::CheckBox, "Dark").click();
    h.run_steps(3);
    let now = chosen(&h);
    assert_eq!(now, format!("My {was}"));
    assert!(shown(&h, "comes with the app and stays as it is"));
    assert_eq!(h.state().themes.current().dark, !dark);
    // The one it came from is as it was.
    let builtin = (ffss_ui::theme::builtins().iter())
        .find(|t| t.name == was)
        .unwrap();
    assert_eq!(builtin.dark, dark);
}

#[test]
fn a_colour_typed_as_text_changes_the_theme() {
    use ffss_ui::theme::Slot;
    let (_dir, mut h) = themes();
    let label = Slot::Accent.label();
    let field = (h.query_all_by_role(Role::TextInput))
        .find(|n| n.accesskit_node().label().as_deref() == Some(label))
        .expect("a box for the accent's colour");
    field.focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    let field = (h.query_all_by_role(Role::TextInput))
        .find(|n| n.accesskit_node().label().as_deref() == Some(label))
        .unwrap();
    field.type_text("#204080");
    h.run_steps(3);
    assert_eq!(
        ffss_ui::theme::to_hex(h.state().themes.current().get(Slot::Accent)),
        "#204080"
    );
    assert!(h.state().themes.is_custom(&chosen(&h)));
}

#[test]
fn colours_are_loaded_from_a_theme_that_comes_with_the_app() {
    let (_dir, mut h) = themes();
    click(&mut h, "Duplicate");
    let copy = chosen(&h);
    let from = (ffss_ui::theme::builtins().iter())
        .find(|t| t.dark != h.state().themes.current().dark)
        .unwrap()
        .clone();
    click(&mut h, "Load colours from");
    // The presets are in a list of their own in the menu.
    h.get_by_role_and_label(Role::Button, &from.name).click();
    h.run_steps(3);
    let now = h.state().themes.current().clone();
    assert_eq!(now.name, copy);
    assert_eq!(now.dark, from.dark);
    assert!(shown(
        &h,
        &format!("has the colours of \"{}\" now", from.name)
    ));
}

#[test]
fn a_theme_is_copied_as_text_and_pasted_back_as_a_new_one() {
    let (_dir, mut h) = themes();
    let was = chosen(&h);
    h.get_by_label("Copy").click();
    h.step();
    let copied = (h.output().platform_output.commands.iter())
        .find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
        .expect("the theme is put on the clipboard");
    h.run_steps(3);
    assert!(shown(&h, "is on the clipboard as text"));

    click(&mut h, "Paste…");
    assert!(h.get_by_label("Add theme").accesskit_node().is_disabled());
    // Text that is not a theme says why.
    let paste = |h: &mut Harness<'static, FfssApp>, text: &str| {
        let boxed = (h.query_all_by_role(Role::MultilineTextInput))
            .next()
            .unwrap();
        boxed.focus();
        h.run_steps(2);
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        let boxed = (h.query_all_by_role(Role::MultilineTextInput))
            .next()
            .unwrap();
        boxed.type_text(text);
        h.run_steps(3);
        click(h, "Add theme");
    };
    paste(&mut h, "not a theme");
    assert_eq!(chosen(&h), was);
    assert!(h.state().themes.custom().is_empty());

    paste(&mut h, &copied);
    let added = chosen(&h);
    assert_ne!(added, was, "a theme with the same name gets another");
    assert!(added.starts_with(&was));
    assert!(shown(&h, &format!("\"{added}\" was added to your themes.")));
    assert!(!shown(&h, "Add theme"), "the box closes");

    // Cancel closes the box with nothing added.
    click(&mut h, "Paste…");
    click(&mut h, "Cancel");
    assert!(!shown(&h, "Add theme"));
    assert_eq!(h.state().themes.custom().len(), 1);
    // And Paste… again closes it too.
    click(&mut h, "Paste…");
    click(&mut h, "Paste…");
    assert!(!shown(&h, "Add theme"));
}

#[test]
fn a_narrow_window_has_no_picture_of_the_theme() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Harness::builder().with_size([560.0, 700.0]).build_eframe({
        let dir = dir.path().to_owned();
        move |_| FfssApp::new(&dir)
    });
    h.run_steps(3);
    h.state_mut().run(Action::OpenThemes);
    h.run_steps(3);
    assert!(shown(&h, "Theme name"));
    assert!(!shown(&h, "Text in a pane"));
}

/// The app with the Keyboard shortcuts window open.
fn shortcuts() -> (tempfile::TempDir, Harness<'static, FfssApp>) {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(dir.path());
    h.state_mut().run(Action::OpenShortcuts);
    h.run_steps(3);
    assert!(h.state().shortcuts_window.open);
    (dir, h)
}

fn filter(h: &mut Harness<'static, FfssApp>, text: &str) {
    // The first box: the one below names a preset.
    let first = h.get_all_by_role(Role::TextInput).next();
    first.expect("no filter").type_text(text);
    h.run_steps(3);
}

fn keys(h: &Harness<'static, FfssApp>, cmd: Cmd) -> Vec<KeyboardShortcut> {
    h.state().state.keymap.bindings(cmd)
}

/// The button called `label` in the row of Rename, the one after its keys:
/// the filter leaves other commands whose names have its letters.
fn rename_row<'a>(h: &'a Harness<'static, FfssApp>, label: &str) -> egui_kittest::Node<'a> {
    (h.query_all_by_role(Role::Button))
        .skip_while(|n| n.accesskit_node().label().as_deref() != Some("Shift+F6"))
        .find(|n| n.accesskit_node().label().as_deref() == Some(label))
        .expect("the row of Rename")
}

const SHIFT_F6: KeyboardShortcut = KeyboardShortcut::new(Modifiers::SHIFT, Key::F6);

#[test]
fn the_filter_leaves_only_the_commands_that_match() {
    let (_dir, mut h) = shortcuts();
    assert!(shown(&h, "Themes…"));
    filter(&mut h, "Rename");
    assert!(shown(&h, "Rename…"));
    assert!(!shown(&h, "Themes…"));
}

#[test]
fn a_shortcut_is_changed_by_pressing_new_keys_and_esc_cancels() {
    let (_dir, mut h) = shortcuts();
    filter(&mut h, "Rename");
    assert_eq!(keys(&h, Cmd::Rename), vec![SHIFT_F6]);
    click(&mut h, "Shift+F6");
    assert!(shown(&h, "Press keys…"));
    // Esc leaves it as it was.
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(!shown(&h, "Press keys…"));
    assert_eq!(keys(&h, Cmd::Rename), vec![SHIFT_F6]);

    click(&mut h, "Shift+F6");
    h.key_press(Key::F4);
    h.run_steps(3);
    let f4 = KeyboardShortcut::new(Modifiers::NONE, Key::F4);
    assert_eq!(keys(&h, Cmd::Rename), vec![f4]);
    assert!(h.state().state.keymap.is_changed(Cmd::Rename));

    // Reset gives it back the key it came with.
    let reset = (h.query_all_by_label("Reset"))
        .find(|n| !n.accesskit_node().is_disabled())
        .unwrap();
    reset.click();
    h.run_steps(3);
    assert_eq!(keys(&h, Cmd::Rename), vec![SHIFT_F6]);
}

#[test]
fn a_key_another_command_has_is_taken_from_it_and_that_is_said() {
    let (_dir, mut h) = shortcuts();
    filter(&mut h, "Rename");
    rename_row(&h, "➕").click();
    h.run_steps(3);
    assert!(shown(&h, "Press keys…"));
    // The keys of the Themes window's own command go to Rename.
    let comma = KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    h.run_steps(3);
    assert_eq!(keys(&h, Cmd::Rename), vec![SHIFT_F6, comma]);
    assert!(!keys(&h, Cmd::Shortcuts).contains(&comma));
    assert!(shown(&h, "was removed from \"Keyboard shortcuts…\""));
    // The window stays open: the keys went to the shortcut, not to the
    // command they were of.
    assert!(h.state().shortcuts_window.open);

    // Reset all gives every command its keys back.
    click(&mut h, "Reset all");
    assert!(shown(&h, "All shortcuts reset"));
    assert_eq!(keys(&h, Cmd::Rename), vec![SHIFT_F6]);
    assert!(keys(&h, Cmd::Shortcuts).contains(&comma));
    assert!(h.get_by_label("Reset all").accesskit_node().is_disabled());
}

#[test]
fn a_mouse_button_held_with_the_right_one_becomes_a_shortcut() {
    use eframe::App as _;
    use egui::PointerButton::{Extra2, Secondary};
    use ffss_ui::keymap::{MouseShortcut, Shortcut};
    let (_dir, mut h) = shortcuts();
    filter(&mut h, "Rename");
    rename_row(&h, "➕").click();
    h.run_steps(3);
    assert!(shown(&h, "Press keys…"));
    let pos = h.get_by_label("Press keys…").rect().center();
    let button = |button, pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let ctx = h.ctx.clone();
    for events in [
        vec![button(Secondary, true)],
        vec![button(Extra2, true), button(Extra2, false)],
        vec![button(Secondary, false)],
    ] {
        let mut raw = egui::RawInput {
            events,
            ..Default::default()
        };
        h.state_mut().raw_input_hook(&ctx, &mut raw);
        for e in raw.events {
            h.event(e);
        }
        h.run_steps(1);
    }
    h.run_steps(3);
    let chord = MouseShortcut::new(Modifiers::NONE, Extra2).holding_right();
    let all = h.state().state.keymap.shortcuts(Cmd::Rename);
    assert_eq!(all, vec![Shortcut::Key(SHIFT_F6), Shortcut::Mouse(chord)]);
    // Mouse 5 alone is still going forward's.
    assert!(!h.state().state.keymap.mouse(Cmd::GoForward).is_empty());
    assert!(shown(&h, "Hold right+Mouse 5"));
    assert!(!egui::Popup::is_any_open(&h.ctx));
}

#[test]
fn a_shortcut_is_removed_with_its_cross() {
    let (_dir, mut h) = shortcuts();
    filter(&mut h, "Rename");
    rename_row(&h, "✖").click();
    h.run_steps(3);
    assert!(keys(&h, Cmd::Rename).is_empty());
    assert!(!shown(&h, "Shift+F6"));
}

#[test]
fn the_shortcuts_window_closes_as_it_opened() {
    let (_dir, mut h) = shortcuts();
    filter(&mut h, "Rename");
    click(&mut h, "Shift+F6");
    h.state_mut().run(Action::OpenShortcuts);
    h.run_steps(3);
    assert!(!h.state().shortcuts_window.open);
    assert!(!shown(&h, "Filter commands"));
    // A key pressed now is not taken for a shortcut.
    h.key_press(Key::F4);
    h.run_steps(3);
    assert_eq!(keys(&h, Cmd::Rename), vec![SHIFT_F6]);
}

#[test]
fn the_keys_are_saved_as_a_preset_taken_again_and_the_preset_deleted() {
    let (_dir, mut h) = shortcuts();
    let f12 = KeyboardShortcut::new(Modifiers::NONE, Key::F12);
    h.state_mut().state.keymap.assign(Cmd::Themes, None, f12);
    h.run_steps(2);
    // The second box names the new preset.
    name_preset(&mut h, "Mine");
    h.get_by_label("Save as preset").click();
    h.run_steps(3);
    assert!(shown(&h, "kept as the preset \"Mine\""));
    let kept = h.state().state.presets.get("Mine").cloned().unwrap();
    assert_eq!(kept.keys, h.state().state.keymap);
    // The usual keys, then Mine again, from the list.
    h.state_mut().state.keymap = Default::default();
    h.run_steps(3);
    (h.get_all_by_role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(ffss_ui::keymap::USUAL))
        .expect("no list of presets")
        .click();
    h.run_steps(3);
    h.get_by_label("Mine").click();
    h.run_steps(3);
    assert_eq!(keys(&h, Cmd::Themes), [f12]);
    // A preset of the app's own cannot be saved over.
    name_preset(&mut h, "Commander");
    h.get_by_label("Save as preset").click();
    h.run_steps(3);
    assert!(shown(&h, "comes with the app"));
    h.get_by_label("Delete preset").click();
    h.run_steps(3);
    assert!(h.state().state.presets.is_empty());
    assert_eq!(keys(&h, Cmd::Themes), [f12]);
}

/// Types `name` in the box for the name of a new preset.
fn name_preset(h: &mut Harness<'static, FfssApp>, name: &str) {
    let first = h.get_all_by_role(Role::TextInput).nth(1);
    first.expect("no box for a name").focus();
    h.run_steps(2);
    let first = h.get_all_by_role(Role::TextInput).nth(1);
    first.expect("no box for a name").type_text(name);
    h.run_steps(3);
}

#[test]
fn the_themes_window_keeps_its_width() {
    // At some scales of the screen the window grew by a fraction of a
    // pixel with every frame while it was open: 133% and 175% did.
    for scale in [1.0, 4.0 / 3.0, 1.75] {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().to_owned();
        let mut h = Harness::builder()
            .with_size([1600.0, 900.0])
            .with_pixels_per_point(scale)
            .build_eframe(move |cc| {
                cc.egui_ctx.set_visuals(ffss_ui::theme::dark());
                FfssApp::new(&at)
            });
        h.run_steps(3);
        h.state_mut().run(Action::OpenThemes);
        h.run_steps(3);
        let width = |h: &Harness<'static, FfssApp>| {
            (h.get_by_role_and_label(Role::Window, "Themes").rect()).width()
        };
        let was = width(&h);
        h.run_steps(60);
        assert_eq!(width(&h), was, "at a scale of {scale}");
    }
}
