//! Command search (F3): type a few letters of any action and press Enter.
//!
//! The box it draws is also the pane search's and the list of new panes'
//! (see `desk.rs`), with another list in it.
//! While it is open the pointer is its own: nothing under it lights up,
//! and a click beside it closes it. The list with numbers
//! ([`crate::numbered`]) is laid over the window in the same way.

use egui::{Key, RichText};

/// One line of a search box.
pub struct Entry<A> {
    pub label: String,
    /// Shown faintly at the end of the line: the command's shortcut, or
    /// what kind of thing the entry is.
    pub aside: String,
    /// What picking the entry asks for.
    pub action: A,
    /// Drawn in place of the label when given: an icon in a column of its
    /// own and a name, so that the names line up. The label is still what
    /// typing is matched against.
    pub atoms: Option<fn(&egui::Ui, &str) -> egui::Atoms<'static>>,
}

impl<A> Entry<A> {
    pub fn new(label: impl Into<String>, aside: impl Into<String>, action: A) -> Self {
        Entry {
            label: label.into(),
            aside: aside.into(),
            action,
            atoms: None,
        }
    }
}

/// Scores `label` against `query`: every query character must appear in
/// order. Lower is better; consecutive and word-start matches score best.
/// Each place the first character is found is tried as the start, so a
/// word that matches as a whole later in the label is not lost to a
/// scattered match earlier on: "lett" finds "letters" in
/// `/var/folders/…/letters`.
pub fn fuzzy_score(query: &str, label: &str) -> Option<usize> {
    let label: Vec<char> = label.to_lowercase().chars().collect();
    let query: Vec<char> = (query.to_lowercase().chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    let Some(&first) = query.first() else {
        return Some(0);
    };
    (0..label.len())
        .filter(|&i| label[i] == first)
        .filter_map(|i| score_from(&query, &label, i))
        .min()
}

/// The score of `query` in `label` with its first character at `start`,
/// each one after that at the first place it is found.
fn score_from(query: &[char], label: &[char], start: usize) -> Option<usize> {
    let mut pos = start;
    let mut score = 0;
    let mut last: Option<usize> = None;
    for (n, &q) in query.iter().enumerate() {
        let found = match n {
            0 => start,
            _ => (pos..label.len()).find(|&i| label[i] == q)?,
        };
        let word_start = found == 0 || !label[found - 1].is_alphanumeric();
        // What was passed over before the first character counts from
        // the start of the label, as if it had been searched from there.
        let from = if n == 0 { 0 } else { pos };
        score += match last {
            Some(l) if l + 1 == found => 0,
            _ if word_start => 1,
            _ => 3 + (found - from),
        };
        last = Some(found);
        pos = found + 1;
    }
    Some(score)
}

/// What a search box says: the command search and the other boxes differ
/// only in this and in their entries.
pub struct Words {
    /// The window's name. No two boxes share one.
    pub name: &'static str,
    /// Shown in the empty text box.
    pub hint: &'static str,
    /// Shown when nothing matches what was typed.
    pub none: &'static str,
}

/// Makes the pointer the open search's: nothing under the box lights up
/// or answers. This lies over the panes and windows, under the box.
/// Returns whether a click beside the box asked to close it.
pub(crate) fn backdrop(ctx: &egui::Context) -> bool {
    let all = ctx.content_rect();
    let beside = egui::Area::new(egui::Id::unique("search-backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(all.min)
        .show(ctx, |ui| {
            let r = ui.allocate_rect(all, egui::Sense::click());
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "Close the search")
            });
            r
        });
    ctx.move_to_top(beside.response.layer_id);
    beside.inner.clicked() || beside.inner.secondary_clicked()
}

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    query: String,
    selected: usize,
}

impl Palette {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.query.clear();
        self.selected = 0;
    }

    /// Draws a search box over `entries`: typing narrows them, the arrows
    /// and the mouse choose, Enter or a click picks and Escape closes.
    /// Returns the action of the entry the user picked.
    pub fn show_entries<A: Clone>(
        &mut self,
        ctx: &egui::Context,
        words: &Words,
        entries: Vec<Entry<A>>,
    ) -> Option<A> {
        if !self.open {
            return None;
        }
        let mut matches: Vec<(usize, Entry<A>)> = entries
            .into_iter()
            .filter_map(|e| fuzzy_score(&self.query, &e.label).map(|s| (s, e)))
            .collect();
        matches.sort_by_key(|(s, _)| *s);
        self.selected = self.selected.min(matches.len().saturating_sub(1));

        let mut picked = None;
        let (up, down, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        });
        if up {
            self.selected = self.selected.saturating_sub(1);
        }
        if down && self.selected + 1 < matches.len() {
            self.selected += 1;
        }
        if enter && let Some((_, e)) = matches.get(self.selected) {
            picked = Some(e.action.clone());
        }

        let away = backdrop(ctx);

        egui::Window::new(words.name)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 60.0])
            .min_width(440.0)
            .max_width(440.0)
            .show(ctx, |ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(words.hint)
                        .desired_width(f32::INFINITY),
                );
                r.request_focus();
                if r.changed() {
                    self.selected = 0;
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .min_scrolled_height(320.0)
                    .show(ui, |ui| {
                        for (i, (_, e)) in matches.iter().enumerate() {
                            let r = ui
                                .horizontal(|ui| {
                                    let on = i == self.selected;
                                    let r = match e.atoms {
                                        Some(atoms) => {
                                            let atoms = atoms(ui, &e.label);
                                            ui.selectable_label(on, atoms)
                                        }
                                        None => ui.selectable_label(on, &e.label),
                                    };
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| ui.label(RichText::new(&e.aside).weak()),
                                    );
                                    r
                                })
                                .inner;
                            if i == self.selected {
                                r.scroll_to_me(None);
                            }
                            if r.clicked() {
                                picked = Some(e.action.clone());
                            }
                        }
                        if matches.is_empty() {
                            ui.weak(words.none);
                        }
                    });
            });
        if picked.is_some() || escape || away {
            self.open = false;
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_matching_prefers_word_starts_and_runs() {
        assert!(fuzzy_score("adsrc", "Add source…").is_some());
        assert!(fuzzy_score("xyz", "Add source…").is_none());
        let good = fuzzy_score("undo", "Undo").unwrap();
        let worse = fuzzy_score("undo", "Run checks on selected source").unwrap_or(usize::MAX);
        assert!(good < worse);
        assert_eq!(fuzzy_score("", "anything"), Some(0));
        // A whole word later in a path beats letters strewn before it.
        let word = fuzzy_score("lett", "/var/folders/x/T/.tmp1/letters").unwrap();
        let strewn = fuzzy_score("lett", "/var/folders/x/T/.tmp1/photos").unwrap();
        assert!(word < strewn, "{word} {strewn}");
    }
}
