//! The editor of code, driven as a user does: the list of suggestions
//! and its keys, the Find bar, replacing, and a text that is only read.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_ui::code_editor::{CodeEditor, Ink, Problem, Span, Suggestion, Suggestions};

/// What a test's window holds.
#[derive(Default)]
struct Held {
    text: String,
    /// The text is only shown.
    read: bool,
    fill: bool,
    problems: Vec<Problem>,
    /// What the editor said last.
    cursor: Option<std::ops::Range<usize>>,
    changes: usize,
}

const WORDS: [&str; 4] = ["select", "set", "from", "where"];

/// The words that start with what is typed before the cursor.
fn suggest(text: &str, cursor: usize, asked: bool) -> Suggestions {
    let start = (text[..cursor].char_indices().rev())
        .take_while(|(_, c)| c.is_alphanumeric())
        .last()
        .map_or(cursor, |(i, _)| i);
    let typed = &text[start..cursor];
    let items = (WORDS.iter())
        .filter(|w| (asked || !typed.is_empty()) && w.starts_with(typed))
        .map(|w| Suggestion::new(*w, "keyword").inserting(format!("{w} ")))
        .collect();
    Suggestions {
        replace: start..cursor,
        items,
    }
}

/// Keywords in their colour, the rest plain.
fn colour(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut at = 0;
    for word in text.split_inclusive(' ') {
        let end = at + word.trim_end().len();
        let ink = match WORDS.contains(&word.trim_end()) {
            true => Ink::Keyword,
            false => Ink::Plain,
        };
        spans.push(Span { end, ink });
        at += word.len();
    }
    spans
}

fn harness(held: Held) -> Harness<'static, Held> {
    let mut h = Harness::builder().with_size([640.0, 400.0]).build_ui_state(
        |ui, held: &mut Held| {
            let id = egui::Id::unique("editor");
            let mut complete = suggest;
            let editor = match held.read {
                true => CodeEditor::read(id, &held.text),
                false => CodeEditor::new(id, &mut held.text).complete(&mut complete),
            };
            let out = editor
                .colours("words", &colour)
                .problems(&held.problems)
                .hint("Write here")
                .line_numbers(true)
                .fill(held.fill)
                .show(ui);
            held.cursor = out.cursor.clone();
            held.changes += usize::from(out.changed);
        },
        held,
    );
    h.run_steps(2);
    h
}

fn text_box<'h>(h: &'h Harness<'static, Held>) -> egui_kittest::Node<'h> {
    h.get_by_role(Role::MultilineTextInput)
}

fn shows(h: &Harness<'static, Held>, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

/// Whether the list of suggestions offers `word`.
fn offers(h: &Harness<'static, Held>, word: &str) -> bool {
    shows(h, &format!("{word} keyword"))
}

fn press(h: &mut Harness<'static, Held>, key: Key) {
    h.key_press(key);
    h.run_steps(2);
}

fn press_with(h: &mut Harness<'static, Held>, modifiers: Modifiers, key: Key) {
    h.key_press_modifiers(modifiers, key);
    h.run_steps(2);
}

fn write(h: &mut Harness<'static, Held>, text: &str) {
    text_box(h).type_text(text);
    h.run_steps(2);
}

#[test]
fn typing_a_word_opens_the_list_and_tab_takes_the_first() {
    let mut h = harness(Held::default());
    text_box(&h).focus();
    h.run_steps(2);
    assert!(!offers(&h, "select"));
    write(&mut h, "se");
    assert!(offers(&h, "select") && offers(&h, "set"));
    assert!(!offers(&h, "from"));
    press(&mut h, Key::Tab);
    assert_eq!(h.state().text, "select ");
    assert_eq!(h.state().cursor, Some(7..7));
    assert!(!offers(&h, "set"));
    assert!(h.state().changes >= 2);
}

#[test]
fn enter_starts_a_line_until_the_user_moves_in_the_list() {
    let mut h = harness(Held::default());
    text_box(&h).focus();
    h.run_steps(2);
    write(&mut h, "se");
    press(&mut h, Key::Enter);
    assert_eq!(h.state().text, "se\n");
    assert!(!offers(&h, "select"));

    write(&mut h, "se");
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::ArrowUp);
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Enter);
    assert_eq!(h.state().text, "se\nset ");
}

#[test]
fn the_key_asks_for_the_whole_list_and_escape_closes_it() {
    let mut h = harness(Held::default());
    text_box(&h).focus();
    h.run_steps(2);
    press_with(&mut h, Modifiers::CTRL, Key::Space);
    assert!(WORDS.iter().all(|w| offers(&h, w)));
    press(&mut h, Key::Escape);
    assert!(!offers(&h, "from"));
    assert_eq!(h.state().text, "");

    // Asked for, Enter takes the first at once.
    press_with(&mut h, Modifiers::CTRL, Key::Space);
    press(&mut h, Key::Enter);
    assert_eq!(h.state().text, "select ");
}

#[test]
fn a_click_takes_a_suggestion_and_the_editor_keeps_the_keyboard() {
    let mut h = harness(Held::default());
    text_box(&h).focus();
    h.run_steps(2);
    write(&mut h, "s");
    // The press and the release each in a frame of their own, as a hand
    // does it.
    let at = h.get_by_label("set keyword").rect().center();
    h.hover_at(at);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(2);
    }
    assert_eq!(h.state().text, "set ");
    write(&mut h, "x");
    assert_eq!(h.state().text, "set x");
}

#[test]
fn a_list_with_nothing_in_it_is_not_open() {
    let mut h = harness(Held::default());
    text_box(&h).focus();
    h.run_steps(2);
    write(&mut h, "zz");
    press(&mut h, Key::Tab);
    // Tab went to the text, not to a list.
    assert!(h.state().text.starts_with("zz"));
    assert!(!offers(&h, "select"));
    // Taking a letter away closes a list that was open.
    write(&mut h, " se");
    assert!(offers(&h, "select"));
    press(&mut h, Key::Backspace);
    assert!(!offers(&h, "select"));
}

fn find(h: &mut Harness<'static, Held>, needle: &str) {
    text_box(h).focus();
    h.run_steps(2);
    press_with(h, Modifiers::COMMAND, Key::F);
    h.get_by_role_and_label(Role::TextInput, "Find")
        .type_text(needle);
    h.run_steps(2);
}

#[test]
fn the_find_bar_counts_the_places_and_goes_through_them() {
    let mut h = harness(Held {
        text: "select a from t where a = 1 and A = 2".to_owned(),
        ..Held::default()
    });
    find(&mut h, "a");
    assert!(shows(&h, "1 of 4"));
    press(&mut h, Key::Enter);
    assert!(shows(&h, "2 of 4"));
    h.get_by_label("⏷").click();
    h.run_steps(2);
    assert!(shows(&h, "3 of 4"));
    h.get_by_label("⏶").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "Find").focus();
    h.run_steps(2);
    press_with(&mut h, Modifiers::SHIFT, Key::Enter);
    press_with(&mut h, Modifiers::SHIFT, Key::Enter);
    assert!(shows(&h, "4 of 4"));

    // Whole words, then capitals told apart.
    h.get_by_label("Aa").click();
    h.run_steps(2);
    assert!(shows(&h, "1 of 3"));
    h.get_by_label("\"w\"").click();
    h.run_steps(2);
    assert!(shows(&h, "1 of 2"));

    // Closing leaves the place selected, and the keyboard in the text.
    h.get_by_role_and_label(Role::TextInput, "Find").focus();
    h.run_steps(2);
    press(&mut h, Key::Enter);
    press(&mut h, Key::Escape);
    assert!(h.query_by_role_and_label(Role::TextInput, "Find").is_none());
    assert_eq!(h.state().cursor, Some(22..23));
    write(&mut h, "b");
    assert_eq!(h.state().text, "select a from t where b = 1 and A = 2");
}

#[test]
fn what_is_selected_is_looked_for_and_a_needle_not_there_says_so() {
    let mut h = harness(Held {
        text: "one two one".to_owned(),
        ..Held::default()
    });
    text_box(&h).focus();
    h.run_steps(2);
    let ctx = h.ctx.clone();
    ffss_ui::code_editor::select(&ctx, egui::Id::unique("editor"), "one two one", 0..3);
    h.run_steps(2);
    press_with(&mut h, Modifiers::COMMAND, Key::F);
    assert!(shows(&h, "1 of 2"));
    h.get_by_role_and_label(Role::TextInput, "Find")
        .type_text("x");
    h.run_steps(2);
    assert!(shows(&h, "Not found"));
    h.get_by_label("✖").click();
    h.run_steps(2);
    assert!(!shows(&h, "Not found"));
}

#[test]
fn a_place_is_replaced_and_then_all_of_them() {
    let mut h = harness(Held {
        text: "a = b and a = c or a".to_owned(),
        ..Held::default()
    });
    text_box(&h).focus();
    h.run_steps(2);
    let replace = ffss_ui::code_editor::Keys::default().replace[0];
    press_with(&mut h, replace.modifiers, replace.logical_key);
    h.get_by_role_and_label(Role::TextInput, "Find")
        .type_text("a");
    h.run_steps(2);
    h.get_by_label("\"w\"").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "Replace with")
        .focus();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "Replace with")
        .type_text("left");
    h.run_steps(2);
    press(&mut h, Key::Enter);
    assert_eq!(h.state().text, "left = b and a = c or a");
    assert!(shows(&h, "1 of 2"));
    h.get_by_label("Replace").click();
    h.run_steps(2);
    assert_eq!(h.state().text, "left = b and left = c or a");
    h.get_by_label("Replace all").click();
    h.run_steps(2);
    assert_eq!(h.state().text, "left = b and left = c or left");
    assert!(shows(&h, "Replaced 1"));
    assert!(shows(&h, "Not found"));
    h.get_by_role_and_label(Role::TextInput, "Replace with")
        .focus();
    h.run_steps(2);
    press(&mut h, Key::Escape);
    assert!(
        h.query_by_role_and_label(Role::TextInput, "Replace with")
            .is_none()
    );
}

#[test]
fn a_text_that_is_only_read_is_searched_and_not_changed() {
    let text = (1..=200)
        .map(|n| format!("line {n} from here"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut h = harness(Held {
        text: text.clone(),
        read: true,
        fill: true,
        ..Held::default()
    });
    text_box(&h).focus();
    h.run_steps(2);
    let replace = ffss_ui::code_editor::Keys::default().replace[0];
    // The key that replaces does nothing here.
    press_with(&mut h, replace.modifiers, replace.logical_key);
    assert!(h.query_by_role_and_label(Role::TextInput, "Find").is_none());
    find(&mut h, "line 150");
    assert!(shows(&h, "1 of 1"));
    assert!(h.query_by_label("Replace").is_none());
    press(&mut h, Key::Escape);
    // The place found was scrolled to and is selected.
    let at = text.find("line 150").unwrap();
    assert_eq!(h.state().cursor, Some(at..at + 8));
    assert_eq!(h.state().text, text);
    assert_eq!(h.state().changes, 0);
}

#[test]
fn what_is_wrong_is_said_under_the_pointer() {
    let mut h = harness(Held {
        text: "select nme from t".to_owned(),
        problems: vec![Problem {
            range: 8..8,
            message: "No column is called nme".to_owned(),
        }],
        ..Held::default()
    });
    let rect = text_box(&h).rect();
    // The fourth line of numbers is wide enough for two digits; the
    // word starts eight letters in.
    let letter = 8.0;
    let mut said = false;
    for step in 0..40 {
        h.hover_at(rect.left_top() + egui::vec2(4.0 + step as f32 * letter, 10.0));
        h.run_steps(40);
        if shows(&h, "No column is called nme") {
            said = true;
            break;
        }
    }
    assert!(said, "the problem was never said");
}
