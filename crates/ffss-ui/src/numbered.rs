//! A list to pick from by number: each line has one, and its digits pick
//! the line at once, without Enter. Typing letters narrows the list as
//! the search does, and the arrows and the mouse choose as well.
//!
//! Line 0 is a fold: it stands for more lines, which take the place of
//! the list when 0 is typed and are numbered from 1 themselves. So 0 and
//! then 3 picks the third line of the fold. Backspace in the empty box
//! goes back to the list.
//!
//! A number is taken as soon as no other number starts with what was
//! typed: among twelve lines 3 picks at once, and 1 waits for Enter or
//! for the second digit of 10, 11 or 12. Digits that are the number of
//! no line are text, like letters.

use egui::{Key, RichText};

use crate::palette::{backdrop, fuzzy_score};

/// One line of the list.
pub struct Line<A> {
    pub label: String,
    /// Shown faintly at the end of the line.
    pub aside: String,
    /// What typing is matched against. It need not be the label.
    pub find: String,
    /// What picking the line asks for.
    pub action: A,
}

/// Line 0: the lines it unfolds into.
pub struct Fold<A> {
    pub label: String,
    /// Shown in the empty text box while the fold is open.
    pub hint: &'static str,
    /// Shown at the end of line 0 while there is nothing to unfold.
    pub none: &'static str,
    pub lines: Vec<Line<A>>,
}

/// What a list says.
pub struct Words {
    /// The window's name. No two boxes share one.
    pub name: &'static str,
    /// Shown in the empty text box.
    pub hint: &'static str,
    /// Shown when nothing matches what was typed.
    pub none: &'static str,
    /// Shown when the list has no lines at all.
    pub empty: &'static str,
    /// The checkbox that lets typing pick the one line it leaves.
    pub alone: &'static str,
    /// Says how to leave the fold.
    pub back: &'static str,
}

#[derive(Default)]
pub struct Numbered {
    pub open: bool,
    query: String,
    /// Whether the lines of the fold are shown in place of the list.
    unfolded: bool,
    /// The line the cursor is on, among the ones that are left.
    selected: usize,
    /// The cursor is on line 0 instead.
    on_fold: bool,
}

/// Which lines `query` leaves, by their place in the list and the best
/// first, and the one it picks without Enter. `finds` is what each line is
/// matched by. With `alone`, text that leaves one line picks it.
fn narrow(query: &str, finds: &[&str], alone: bool) -> (Vec<usize>, Option<usize>) {
    if query.is_empty() {
        return ((0..finds.len()).collect(), None);
    }
    if query.bytes().all(|b| b.is_ascii_digit()) {
        // The first of them is the line whose number was typed in full.
        let numbered: Vec<usize> = (0..finds.len())
            .filter(|i| (i + 1).to_string().starts_with(query))
            .collect();
        match numbered.as_slice() {
            [] => {}
            [one] => return (vec![*one], Some(*one)),
            _ => return (numbered, None),
        }
    }
    let mut left: Vec<(usize, usize)> = (finds.iter().enumerate())
        .filter_map(|(i, find)| fuzzy_score(query, find).map(|score| (score, i)))
        .collect();
    left.sort_by_key(|(score, _)| *score);
    let left: Vec<usize> = left.into_iter().map(|(_, i)| i).collect();
    let pick = match left.as_slice() {
        [one] if alone => Some(*one),
        _ => None,
    };
    (left, pick)
}

/// The width of the widest number among `count` lines.
fn number_width(ui: &egui::Ui, count: usize) -> f32 {
    // 8 is as wide as any digit.
    let widest = "8".repeat(count.max(1).to_string().len());
    egui::WidgetText::from(widest)
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        )
        .size()
        .x
        .ceil()
}

/// Draws a line: its number in a column of its own, so that the labels
/// line up, the label, and the aside at the end.
fn line(
    ui: &mut egui::Ui,
    on: bool,
    number: usize,
    width: f32,
    label: &str,
    aside: &str,
) -> egui::Response {
    use egui::{AtomExt as _, IntoAtoms as _};
    ui.horizontal(|ui| {
        let cell = egui::vec2(width, ui.text_style_height(&egui::TextStyle::Button));
        let number = RichText::new(number.to_string())
            .weak()
            .atom_size(cell)
            .atom_align(egui::Align2::RIGHT_CENTER);
        let r = ui.selectable_label(on, (number, label.to_owned()).into_atoms());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // A long one is cut short: it never pushes the label away.
            ui.add(egui::Label::new(RichText::new(aside).weak()).truncate())
        });
        r
    })
    .inner
}

impl Numbered {
    pub fn toggle(&mut self) {
        *self = Numbered {
            open: !self.open,
            ..Numbered::default()
        };
    }

    /// Draws the list of `lines` under line 0, `fold`. Returns the action
    /// of the line the user picked. `alone` is whether typing picks the
    /// one line it leaves; the user can change it here.
    pub fn show<A: Clone>(
        &mut self,
        ctx: &egui::Context,
        words: &Words,
        fold: Fold<A>,
        lines: Vec<Line<A>>,
        alone: &mut bool,
    ) -> Option<A> {
        if !self.open {
            return None;
        }
        let (up, down, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        });
        // With nothing left to take away, Backspace leaves the fold.
        let back = self.query.is_empty() && ctx.input(|i| i.key_pressed(Key::Backspace));
        if back || fold.lines.is_empty() {
            self.fold_up();
        }
        let away = backdrop(ctx);
        let mut picked = None;

        egui::Window::new(words.name)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 60.0])
            .min_width(440.0)
            .max_width(440.0)
            .show(ctx, |ui| {
                let hint = match self.unfolded {
                    true => fold.hint,
                    false => words.hint,
                };
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
                r.request_focus();
                if r.changed() {
                    self.selected = 0;
                    self.on_fold = false;
                    // 0 is the fold's number. It never stays in the box.
                    if !self.unfolded && self.query.starts_with('0') {
                        self.query.remove(0);
                        self.unfolded = !fold.lines.is_empty();
                    }
                }
                ui.separator();

                let shown = match self.unfolded {
                    true => &fold.lines,
                    false => &lines,
                };
                let finds: Vec<&str> = shown.iter().map(|l| l.find.as_str()).collect();
                let (left, at_once) = narrow(&self.query, &finds, *alone);
                if let Some(i) = at_once {
                    picked = Some(shown[i].action.clone());
                }
                // Line 0 is offered until something is typed.
                let offered = !self.unfolded && self.query.is_empty();
                self.on_fold &= offered;
                self.selected = self.selected.min(left.len().saturating_sub(1));
                if up {
                    match self.selected {
                        0 => self.on_fold = offered,
                        _ => self.selected -= 1,
                    }
                }
                if down {
                    match self.on_fold {
                        true => self.on_fold = left.is_empty(),
                        false if self.selected + 1 < left.len() => self.selected += 1,
                        false => {}
                    }
                }
                let mut unfold = enter && self.on_fold;
                if enter
                    && !self.on_fold
                    && let Some(i) = left.get(self.selected)
                {
                    picked = Some(shown[*i].action.clone());
                }
                let mut fold_up = false;

                let width = number_width(ui, shown.len());
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .min_scrolled_height(320.0)
                    .show(ui, |ui| {
                        if self.unfolded {
                            // The way back, for the mouse.
                            fold_up = line(ui, false, 0, width, &fold.label, "").clicked();
                        } else if offered {
                            let aside = match fold.lines.is_empty() {
                                true => fold.none,
                                false => "⏵",
                            };
                            let r = line(ui, self.on_fold, 0, width, &fold.label, aside);
                            if self.on_fold {
                                r.scroll_to_me(None);
                            }
                            unfold |= r.clicked();
                        }
                        for (at, i) in left.iter().enumerate() {
                            let l = &shown[*i];
                            let on = at == self.selected && !self.on_fold;
                            let r = ui
                                .horizontal(|ui| {
                                    if self.unfolded {
                                        ui.add_space(width);
                                    }
                                    line(ui, on, i + 1, width, &l.label, &l.aside)
                                })
                                .inner;
                            if on {
                                r.scroll_to_me(None);
                            }
                            if r.clicked() {
                                picked = Some(l.action.clone());
                            }
                        }
                        if left.is_empty() {
                            ui.weak(match shown.is_empty() {
                                true => words.empty,
                                false => words.none,
                            });
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.checkbox(alone, words.alone);
                    if self.unfolded {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(words.back)
                        });
                    }
                });

                if unfold && !fold.lines.is_empty() {
                    self.unfolded = true;
                    self.on_fold = false;
                    self.selected = 0;
                    self.query.clear();
                }
                if fold_up {
                    self.fold_up();
                }
            });
        if picked.is_some() || escape || away {
            self.open = false;
        }
        picked
    }

    /// Shows the list again in place of the lines of the fold.
    fn fold_up(&mut self) {
        if self.unfolded {
            self.unfolded = false;
            self.selected = 0;
            self.query.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDERS: [&str; 3] = ["/hive", "/srv/music", "/home/verso"];

    #[test]
    fn a_number_picks_its_line_without_enter() {
        assert_eq!(narrow("", &FOLDERS, false), (vec![0, 1, 2], None));
        assert_eq!(narrow("3", &FOLDERS, false), (vec![2], Some(2)));
    }

    #[test]
    fn a_number_that_starts_another_one_waits() {
        let twelve = [""; 12];
        // 1 may be the start of 10, 11 or 12: Enter picks line 1.
        assert_eq!(narrow("1", &twelve, false), (vec![0, 9, 10, 11], None));
        assert_eq!(narrow("12", &twelve, false), (vec![11], Some(11)));
        assert_eq!(narrow("2", &twelve, false), (vec![1], Some(1)));
    }

    #[test]
    fn letters_narrow_the_list_and_wait_for_enter_unless_asked_not_to() {
        // /home/verso first: both its letters after h start a word.
        assert_eq!(narrow("hve", &FOLDERS, false), (vec![2, 0], None));
        assert_eq!(narrow("hve", &FOLDERS, true), (vec![2, 0], None));
        assert_eq!(narrow("mus", &FOLDERS, false), (vec![1], None));
        assert_eq!(narrow("mus", &FOLDERS, true), (vec![1], Some(1)));
        assert_eq!(narrow("xyz", &FOLDERS, true), (vec![], None));
    }

    #[test]
    fn digits_that_number_no_line_are_text() {
        let years = ["/photos/2025", "/photos/2026"];
        assert_eq!(narrow("26", &years, false), (vec![1], None));
        // And so are digits after a letter.
        assert_eq!(narrow("p2", &years, false), (vec![0, 1], None));
    }
}
