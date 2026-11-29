//! A Markdown file previewed as a page: quotes, lists that count and lists
//! of things to do, tables, rules, and pictures, of the folder and of the
//! web, that a click on them may lead on from.

use std::path::Path;
use std::time::Duration;

use egui::Key;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ffss_app::FfssApp;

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

fn wait_for(h: &mut Harness<'static, FfssApp>, text: &str) {
    for _ in 0..300 {
        h.run_steps(3);
        if shown(h, text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{text:?} was never shown");
}

/// A PNG of 2 by 2 pixels.
const DOT: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xfd, 0xd4, 0x9a,
    0x73, 0x00, 0x00, 0x00, 0x10, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x44, 0x0c, 0x10, 0x0a, 0x00, 0x1f, 0xee, 0x03, 0xfd, 0x8b, 0x5f, 0x14, 0xd4, 0x00, 0x00, 0x00,
    0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

const PAGE: &str = "\
# Harbour rules

> Ships that come in
> keep to the left.

3. third
4. fourth

- [ ] paint the hull
- [x] count the ropes

| Ship | Flag |
| --- | --- |
| *Aurora* | NO |

---

![a dot](dot.png)

![not a picture](notes.txt)

[![the dot, linked](dot.png)](notes.txt)

[![from the web](https://example.org/ship.png)](https://example.org/ships)
";

#[test]
fn a_page_shows_its_quotes_lists_tables_rules_and_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(at.join("a page.md"), PAGE).unwrap();
    std::fs::write(at.join("dot.png"), DOT).unwrap();
    std::fs::write(at.join("notes.txt"), "the notes\n").unwrap();
    let mut h = harness(at);
    wait_for(&mut h, "notes.txt");
    // The page comes first.
    h.key_press(Key::ArrowDown);
    wait_for(&mut h, "Harbour rules");
    assert!(shown(&h, "Ships that come in"));
    for mark in ["3.", "4.", "☐", "☑"] {
        assert!(shown(&h, mark), "{mark}");
    }
    assert!(shown(&h, "paint the hull"));
    assert!(shown(&h, "Aurora"));
    assert!(shown(&h, "Flag"));
    // A file that is not a picture shows its words.
    wait_for(&mut h, "🖼 not a picture");
    // A picture of the web is not fetched: its words lead to where the
    // page says.
    h.get_by_label("🖼 from the web").click();
    h.step();
    let opened: Vec<String> = (h.output().platform_output.commands.iter())
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, ["https://example.org/ships"]);
    h.run_steps(3);
}
