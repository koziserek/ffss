//! The slots an app adds to the themes ([`ffss_ui::theme::AppSlot`]). The
//! app says them once for the whole program, so they are tried in a
//! program of their own, apart from the tests that have none.

use egui::Color32;
use ffss_ui::theme::{self, AppSlot, Slot, ThemeSpec, Themes};

static SLOTS: [AppSlot; 2] = [
    AppSlot {
        key: "step_input",
        label: "A step that reads",
        group: "Steps",
        usual: |theme| theme.get(Slot::TermGreen),
    },
    AppSlot {
        key: "step_output",
        label: "A step that writes",
        group: "Steps",
        usual: |theme| match theme.dark {
            true => Color32::from_rgb(1, 2, 3),
            false => Color32::from_rgb(250, 251, 252),
        },
    },
];

#[test]
fn an_app_s_own_slots_are_coloured_written_read_and_changed() {
    theme::set_app_slots(&SLOTS);
    // Only the first saying counts.
    theme::set_app_slots(&SLOTS[..1]);
    assert_eq!(theme::app_slots().len(), 2);
    assert_eq!(theme::app_groups(), ["Steps"]);

    // Every built-in theme has them, made from its own colours.
    for t in theme::builtins() {
        assert_eq!(t.app(0), t.get(Slot::TermGreen), "{}", t.name);
        assert_eq!(t.colors().app, [t.app(0), t.app(1)], "{}", t.name);
    }
    // A theme made from a published scheme says which, with the colours
    // the scheme names, and the app's own themes are made from none.
    let nord = theme::palette("Nord").unwrap();
    assert!(nord.dark);
    assert_eq!(theme::rgb(nord.orange), Color32::from_rgb(0xd0, 0x87, 0x70));
    assert!(theme::palette(theme::DARK).is_none());
    for t in theme::builtins() {
        if let Some(p) = theme::palette(&t.name) {
            assert_eq!(p.dark, t.dark, "{}", t.name);
        }
    }
    let dark = &theme::builtins()[0];
    assert_eq!(dark.app(1), Color32::from_rgb(1, 2, 3));
    // A place no slot has is text, not a panic.
    assert_eq!(dark.app(9), dark.get(Slot::Text));

    // A theme is written with them and read back the same.
    let mut themes = Themes::default();
    themes.edit().set_app(1, Color32::from_rgb(9, 8, 7));
    let mine = themes.current().clone();
    assert_eq!(mine.app(1), Color32::from_rgb(9, 8, 7));
    let text = mine.to_text();
    assert!(text.contains(r##""step_output": "#090807""##), "{text}");
    assert_eq!(ThemeSpec::from_text(&text).unwrap(), mine);

    // A theme that names none of them, as one from another app or from
    // before the slot was there, gets the usual colour for what it is:
    // from its own green, and by whether it is dark.
    let other = ThemeSpec::from_text(
        r##"{"name": "Other", "dark": false, "colors": {"term_green": "#00ff00"}}"##,
    )
    .unwrap();
    assert_eq!(other.app(0), Color32::from_rgb(0, 255, 0));
    assert_eq!(other.app(1), Color32::from_rgb(250, 251, 252));

    // The Themes window draws a row for each of them and the app's own
    // picture, in the theme in use, and the theme stays as it is when
    // nothing in the window is touched.
    static DRAWN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    ffss_ui::themes::set_app_picture(|ui, theme| {
        DRAWN.lock().unwrap().push(theme.name.clone());
        ui.label("Steps");
    });
    let ctx = egui::Context::default();
    let mut window = ffss_ui::themes::ThemesWindow::default();
    window.toggle();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 4000.0));
    for _ in 0..2 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            assert!(!window.show(ui.ctx(), &mut themes));
        });
        // Nothing here draws the textures of the letters.
        out.textures_delta.clear();
    }
    assert_eq!(themes.current(), &mine);
    assert_eq!(
        *DRAWN.lock().unwrap(),
        [mine.name.clone(), mine.name.clone()]
    );
}
