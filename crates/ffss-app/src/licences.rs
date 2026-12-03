//! The Licences window: ffss's own licence, and the components by other
//! authors that the app is built from, each with its licence and the
//! licence's text. The fonts ffss comes with are among them.
//!
//! The list is `third-party.json` beside this crate's `Cargo.toml`, written
//! by `tools/third-party.py` from `Cargo.lock`, the crates' own licence
//! files and the files in `ffss-ui`'s `assets/fonts`. The licences ask for
//! the texts to go along with the program, so the list is compiled in.

use egui::RichText;
use std::sync::OnceLock;

use ffss_ui::widgets;
use serde::Deserialize;

/// ffss's own licence: the `LICENSE` file and the two licences it names.
pub const OWN: &str = concat!(
    include_str!("../../../LICENSE"),
    "\n\n",
    include_str!("../../../LICENSE-MIT"),
    "\n\n",
    include_str!("../../../LICENSE-APACHE"),
);

const THIRD_PARTY: &str = include_str!("../third-party.json");

/// A component by another author that is part of the app.
#[derive(Debug, Deserialize)]
pub struct Component {
    pub name: String,
    pub version: String,
    /// The licence as the component names it, mostly an SPDX expression.
    pub license: String,
    pub authors: Vec<String>,
    /// Where the component comes from; empty when it does not say.
    pub repository: String,
    texts: Vec<TextRef>,
}

#[derive(Debug, Deserialize)]
struct TextRef {
    file: String,
    text: usize,
}

#[derive(Debug, Deserialize)]
pub struct ThirdParty {
    pub components: Vec<Component>,
    /// Many components share a text word for word, so each is kept once.
    texts: Vec<String>,
}

impl ThirdParty {
    /// The licence texts of a component: the name of each file and what it
    /// says.
    pub fn texts<'a>(&'a self, c: &'a Component) -> impl Iterator<Item = (&'a str, &'a str)> {
        c.texts
            .iter()
            .map(|t| (t.file.as_str(), self.texts[t.text].as_str()))
    }

    /// Everything as one text: the list of components, then each licence
    /// text once with the components it belongs to.
    pub fn notices(&self) -> String {
        let mut out = String::from(
            "ffss contains the following components by other authors, under their own licences.\n\n",
        );
        for c in &self.components {
            out.push_str(&format!("{} {}  ({})\n", c.name, c.version, c.license));
        }
        for (i, text) in self.texts.iter().enumerate() {
            out.push_str(&format!("\n\n{}\n", "=".repeat(72)));
            for c in &self.components {
                for t in c.texts.iter().filter(|t| t.text == i) {
                    out.push_str(&format!("{} {}: {}\n", c.name, c.version, t.file));
                }
            }
            out.push_str(&format!("{}\n\n{text}\n", "=".repeat(72)));
        }
        out
    }
}

/// The components by other authors, sorted by name.
pub fn third_party() -> &'static ThirdParty {
    static LIST: OnceLock<ThirdParty> = OnceLock::new();
    LIST.get_or_init(|| {
        serde_json::from_str(THIRD_PARTY)
            .expect("third-party.json is written by tools/third-party.py")
    })
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Tab {
    #[default]
    Own,
    Others,
}

#[derive(Default)]
pub struct LicencesWindow {
    pub open: bool,
    tab: Tab,
    filter: String,
    /// The component whose texts are shown, as its place in the list.
    selected: Option<usize>,
}

impl LicencesWindow {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Licences")
            .open(&mut open)
            .collapsible(false)
            .default_size([680.0, 520.0])
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(widgets::dialog_pos(ctx))
            .show(ctx, |ui| {
                let others = third_party();
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Own, "ffss");
                    ui.selectable_value(
                        &mut self.tab,
                        Tab::Others,
                        format!("Other components ({})", others.components.len()),
                    );
                });
                ui.separator();
                match self.tab {
                    Tab::Own => own(ui),
                    Tab::Others => self.others(ui),
                }
            });
        self.open = open;
    }

    fn others(&mut self, ui: &mut egui::Ui) {
        let list = third_party();
        ui.label(
            "ffss is built with these components by other authors, and comes with these \
             fonts. Each stays under its own licence.",
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Filter by name or licence…")
                .desired_width(280.0),
        );
        let shown: Vec<usize> = list
            .components
            .iter()
            .enumerate()
            .filter(|(_, c)| matches(c, &self.filter))
            .map(|(i, _)| i)
            .collect();
        let row = ui.text_style_height(&egui::TextStyle::Button) + ui.spacing().item_spacing.y;
        egui::ScrollArea::vertical()
            .id_salt("licences.components")
            .max_height(row * 8.0)
            .auto_shrink([false, false])
            .show_rows(ui, row, shown.len(), |ui, rows| {
                for &i in &shown[rows] {
                    let c = &list.components[i];
                    let label = format!("{} {}  ·  {}", c.name, c.version, c.license);
                    if ui
                        .selectable_label(self.selected == Some(i), label)
                        .clicked()
                    {
                        self.selected = Some(i);
                    }
                }
            });
        ui.separator();
        let Some(c) = self.selected.and_then(|i| list.components.get(i)) else {
            ui.weak("Pick a component to read its licence.");
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt("licences.text")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(RichText::new(format!("{} {}", c.name, c.version)).strong());
                ui.label(format!("Licence: {}", c.license));
                if !c.authors.is_empty() {
                    ui.label(format!("By: {}", c.authors.join(", ")));
                }
                if !c.repository.is_empty() {
                    ui.hyperlink(&c.repository);
                }
                for (file, text) in list.texts(c) {
                    ui.add_space(8.0);
                    ui.label(RichText::new(file).strong());
                    ui.label(RichText::new(text).monospace());
                }
            });
    }
}

fn own(ui: &mut egui::Ui) {
    egui::ScrollArea::vertical()
        .id_salt("licences.own")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(RichText::new(format!("ffss {}", env!("CARGO_PKG_VERSION"))).strong());
            ui.add_space(4.0);
            ui.label(RichText::new(OWN).monospace());
        });
}

/// Whether a component fits what was typed, by its name or its licence.
fn matches(c: &Component, filter: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    filter.is_empty()
        || c.name.to_lowercase().contains(&filter)
        || c.license.to_lowercase().contains(&filter)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The components that are fonts of the app's own, not crates.
    const FONTS: [&str; 5] = [
        "Terminus TTF",
        "Iosevka",
        "IBM Plex Sans",
        "IBM Plex Mono",
        "Symbols Nerd Font Mono",
    ];

    #[test]
    fn every_component_has_a_licence_and_its_text() {
        let list = third_party();
        assert!(list.components.len() > 100);
        for c in &list.components {
            assert!(!c.license.is_empty(), "{} names no licence", c.name);
            assert!(list.texts(c).next().is_some(), "{} has no text", c.name);
            assert!(list.texts(c).all(|(_, text)| !text.is_empty()));
        }
    }

    /// The list is made from `Cargo.lock`, so a component in it that the
    /// lock file no longer has means the list was not written again.
    #[test]
    fn the_list_matches_the_lock_file() {
        // On Windows git may check the file out with its own line ends.
        let lock = include_str!("../../../Cargo.lock").replace("\r\n", "\n");
        for c in &third_party().components {
            if FONTS.contains(&c.name.as_str()) {
                continue;
            }
            let entry = format!("name = \"{}\"\nversion = \"{}\"", c.name, c.version);
            assert!(
                lock.contains(&entry),
                "{} {} is not in Cargo.lock: run tools/third-party.py",
                c.name,
                c.version
            );
        }
        // And the other way round for what the app names itself.
        for name in ["egui", "egui_tiles", "notify", "chrono"] {
            assert!(third_party().components.iter().any(|c| c.name == name));
        }
    }

    #[test]
    fn notices_hold_each_text_once() {
        let text = third_party().notices();
        assert!(text.contains("egui "));
        assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"));
        assert!(OWN.contains("ffss"));
    }

    /// A font that is compiled in has its copyright notice and its
    /// licence in the list.
    #[test]
    fn every_font_the_app_comes_with_is_listed_with_its_licence() {
        let list = third_party();
        for (name, holder) in [
            ("Terminus TTF", "Dimitar Toshkov Zhekov"),
            ("Iosevka", "Renzhi Li"),
            ("IBM Plex Sans", "IBM Corp."),
            ("IBM Plex Mono", "IBM Corp."),
        ] {
            assert!(FONTS.contains(&name));
            let c = (list.components.iter().find(|c| c.name == name))
                .unwrap_or_else(|| panic!("{name} is not listed"));
            let (_, text) = list.texts(c).next().unwrap();
            assert!(text.starts_with("Copyright"), "{name}");
            assert!(text.contains(holder), "{name}");
            assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"), "{name}");
        }
    }
}
