//! What an app says about its panes: the kinds there are, and what a pane
//! of a kind holds. And what the interface keeps about them for the user:
//! which kinds are on offer, and the names given to panes.

use std::collections::BTreeMap;
use std::fmt::Debug;

use egui::{RichText, Ui};
use egui_tiles::TileId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// A kind of pane ("editor" in Blender's terms). Any pane can be switched
/// to any other kind from its header.
pub trait Kind: Copy + Eq + Debug + Serialize + DeserializeOwned + 'static {
    /// Every kind, in the usual order: as View > Panes > Modules lists them until
    /// someone moves them.
    fn all() -> &'static [Self];

    fn label(self) -> &'static str;

    /// One glyph that stands for the kind on tabs and in lists.
    fn icon(self) -> &'static str;

    /// Some glyphs are drawn lighter than the others at one size: such a
    /// kind is drawn this much bigger in lists, to look as heavy.
    fn icon_scale(self) -> f32 {
        1.0
    }
}

/// A pane and what it shows. Each kind carries its own state.
pub trait Pane: Clone + 'static {
    type Kind: Kind;

    /// An empty pane of `kind`.
    fn new(kind: Self::Kind) -> Self;

    fn kind(&self) -> Self::Kind;

    /// What the pane is called when the user has not named it: what it
    /// shows, else its kind.
    fn default_title(&self) -> String {
        self.kind().label().to_owned()
    }
}

/// The icon of a kind as lists draw it.
pub fn icon_text<K: Kind>(kind: K, ui: &Ui) -> RichText {
    let size = egui::TextStyle::Button.resolve(ui.style()).size;
    RichText::new(kind.icon()).size(size * kind.icon_scale())
}

/// The icon and the name, as a list of kinds shows them. The icon sits
/// in a cell as wide as the widest icon, so the names in a list start
/// at one place whatever the icon's width. Read out, it is still
/// "icon name".
pub fn atoms<K: Kind>(kind: K, ui: &Ui) -> egui::Atoms<'static> {
    use egui::{AtomExt as _, IntoAtoms as _};
    let height = ui.text_style_height(&egui::TextStyle::Button);
    let cell = egui::vec2(icon_width::<K>(ui), height);
    // A bigger icon is laid out taller than the line, and its glyph
    // lower: put at the top of the cell, it is back in the middle.
    let icon = (icon_text(kind, ui).atom_size(cell)).atom_align(egui::Align2::CENTER_TOP);
    (icon, kind.label()).into_atoms()
}

/// The width of the widest icon of a kind, as [`icon_text`] draws it.
fn icon_width<K: Kind>(ui: &Ui) -> f32 {
    K::all()
        .iter()
        .map(|k| {
            egui::WidgetText::from(icon_text(*k, ui))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Button,
                )
                .size()
                .x
        })
        .fold(0.0, f32::max)
        .ceil()
}

/// Which pane kinds ("modules") the app offers, and in which order: in the
/// pane type switch and the menus that add a pane. Someone who never uses
/// a kind can untick it under View, and move the kinds used most to the
/// top. Panes already open stay as they are until closed. Saved with the
/// app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "K: Serialize", deserialize = "K: DeserializeOwned"))]
pub struct Modules<K> {
    /// The kinds left out. Kept this way round, so a kind added by a later
    /// version shows up without being asked for.
    #[serde(default = "Vec::new")]
    hidden: Vec<K>,
    /// The kinds in the order the user gave them. Empty while the order is
    /// the usual one. A kind it does not name, as one added by a later
    /// version, comes after the ones it names.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    order: Vec<K>,
}

impl<K> Default for Modules<K> {
    fn default() -> Self {
        Modules {
            hidden: Vec::new(),
            order: Vec::new(),
        }
    }
}

impl<K: Kind> Modules<K> {
    pub fn shows(&self, kind: K) -> bool {
        !self.hidden.contains(&kind)
    }

    /// Offers `kind` or not. The last kind offered stays, so there is
    /// always something to open.
    pub fn set(&mut self, kind: K, shown: bool) {
        if shown {
            self.hidden.retain(|k| *k != kind);
        } else if self.shows(kind) && self.offered().count() > 1 {
            self.hidden.push(kind);
        }
    }

    /// Every kind, hidden or not, in the user's order.
    pub fn all(&self) -> Vec<K> {
        let mut all = Vec::with_capacity(K::all().len());
        for k in self.order.iter().chain(K::all()).copied() {
            if !all.contains(&k) {
                all.push(k);
            }
        }
        all
    }

    /// The kinds offered, in the user's order.
    pub fn offered(&self) -> impl Iterator<Item = K> + '_ {
        self.all().into_iter().filter(|k| self.shows(*k))
    }

    /// Moves `kind` to place `to`, counted from 0 among all kinds as View >
    /// Panes > Modules lists them. A place past the end is the last one.
    pub fn move_to(&mut self, kind: K, to: usize) {
        let mut all = self.all();
        let Some(at) = all.iter().position(|k| *k == kind) else {
            return;
        };
        let kind = all.remove(at);
        all.insert(to.min(all.len()), kind);
        self.set_order(all);
    }

    /// Whether the order is another than the usual one.
    pub fn reordered(&self) -> bool {
        self.all() != K::all()
    }

    /// Back to the usual order. What is hidden stays hidden.
    pub fn usual_order(&mut self) {
        self.order.clear();
    }

    /// The usual order is kept as no order at all, so it follows a later
    /// version that changes it.
    fn set_order(&mut self, order: Vec<K>) {
        self.order = if order == K::all() { Vec::new() } else { order };
    }

    /// The list under View > Panes > Modules: a tick for each kind, and a
    /// grip to
    /// move it by.
    pub fn menu(&mut self, ui: &mut Ui) {
        ui.weak("Pane types on offer, in this order");
        let last = self.offered().count() == 1;
        let all = self.all();
        let mut rows = crate::grip::Rows::default();
        for k in all.iter().copied() {
            let row = ui.horizontal(|ui| {
                // The grip is told apart by its kind, so it keeps the focus
                // when an arrow key moves its row.
                rows.grip(ui, egui::Id::unique(("module grip", k.label())), k.label());
                let mut shown = self.shows(k);
                let label = atoms(k, ui);
                // The last one stays, so there is something to open.
                let tick = ui.add_enabled(!(shown && last), egui::Checkbox::new(&mut shown, label));
                if tick
                    .on_hover_text(
                        "Unticked, this pane type is left out of the menus and the \
                         command search. Panes already open stay until closed.",
                    )
                    .changed()
                {
                    self.set(k, shown);
                }
            });
            rows.row(row.response.rect);
        }
        if let Some((from, to)) = rows.moved(ui) {
            self.move_to(all[from], to);
        }
        ui.separator();
        if ui
            .add_enabled(self.reordered(), egui::Button::new("Usual order"))
            .on_hover_text("Lists the pane types in the order the app comes with")
            .clicked()
        {
            self.usual_order();
        }
    }
}

/// The names the user gave to panes, by tile, for one window's tree. A pane
/// without one is titled by what it shows. Kept beside the tree and saved
/// with it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaneNames(BTreeMap<u64, String>);

impl PaneNames {
    /// The name given to the pane of `tile`, if any.
    pub fn get(&self, tile: TileId) -> Option<&str> {
        self.0.get(&tile.0).map(|n| n.trim())
    }

    /// Names the pane of `tile`. An empty name takes the name away.
    pub fn set(&mut self, tile: TileId, name: &str) {
        if name.trim().is_empty() {
            self.0.remove(&tile.0);
        } else {
            self.0.insert(tile.0, name.to_owned());
        }
    }

    /// Takes the name of `tile` away and returns it, to go with a pane
    /// that moves to another window.
    pub fn take(&mut self, tile: TileId) -> Option<String> {
        self.0.remove(&tile.0)
    }

    /// Forgets the names of tiles that are no longer panes of `tree`, so a
    /// later pane that gets the same tile is not given an old name.
    pub fn prune<P>(&mut self, tree: &egui_tiles::Tree<P>) {
        self.0.retain(|id, _| {
            let tile = tree.tiles.get(TileId::from_u64(*id));
            matches!(tile, Some(egui_tiles::Tile::Pane(_)))
        });
    }
}

/// What a pane is called on its tab and anywhere else that refers to it:
/// the name the user gave it, else [`Pane::default_title`].
pub fn title<P: Pane>(pane: &P, name: Option<&str>) -> String {
    match name {
        Some(name) => name.to_owned(),
        None => pane.default_title(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testpane::{Kind as K, Pane as P};
    use egui_tiles::Tiles;

    #[test]
    fn a_hidden_module_is_not_offered_and_the_last_one_stays() {
        let mut m = Modules::<K>::default();
        assert_eq!(m.offered().count(), 3);
        m.set(K::Detail, false);
        m.set(K::Detail, false);
        assert!(!m.shows(K::Detail));
        assert!(m.offered().all(|k| k != K::Detail));
        // It is saved as the kinds left out, and read back the same.
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(json, r#"{"hidden":["Detail"]}"#);
        assert_eq!(serde_json::from_str::<Modules<K>>(&json).unwrap(), m);
        m.set(K::Detail, true);
        assert_eq!(m, Modules::default());
        for k in <K as Kind>::all() {
            m.set(*k, false);
        }
        assert_eq!(m.offered().collect::<Vec<_>>(), [K::Log]);
    }

    #[test]
    fn modules_are_offered_in_the_order_they_were_moved_to() {
        let mut m = Modules::<K>::default();
        assert!(!m.reordered());
        // A kind moved to where it is stays, and the end of the list is
        // as far as one goes.
        m.move_to(K::List, 0);
        m.move_to(K::Log, 7);
        assert_eq!(m, Modules::default());
        m.move_to(K::Log, 0);
        assert!(m.reordered());
        assert_eq!(m.all(), [K::Log, K::List, K::Detail]);
        // A hidden kind keeps its place for when it is ticked again.
        m.set(K::Log, false);
        assert_eq!(m.offered().next(), Some(K::List));
        m.set(K::Log, true);
        assert_eq!(m.offered().next(), Some(K::Log));
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Modules<K>>(&json).unwrap(), m);
        // An order from an older version names fewer kinds, and may name
        // one twice after a hand edit: the rest follow in the usual order.
        let old: Modules<K> =
            serde_json::from_str(r#"{"hidden":[],"order":["Detail","Detail"]}"#).unwrap();
        assert_eq!(old.all(), [K::Detail, K::List, K::Log]);
        m.usual_order();
        assert_eq!(m, Modules::default());
    }

    #[test]
    fn names_are_kept_by_tile_and_forgotten_with_it() {
        let mut tiles = Tiles::default();
        let list = tiles.insert_pane(P::List);
        let log = tiles.insert_pane(P::Log);
        let root = tiles.insert_tab_tile(vec![list, log]);
        let mut tree = egui_tiles::Tree::new(egui::Id::unique("names"), root, tiles);
        let mut names = PaneNames::default();
        assert_eq!(title(&P::List, names.get(list)), "List");
        names.set(list, " Orders ");
        names.set(log, "What I did");
        assert_eq!(title(&P::List, names.get(list)), "Orders");
        // Saved as a plain map.
        let json = serde_json::to_string(&names).unwrap();
        assert_eq!(serde_json::from_str::<PaneNames>(&json).unwrap(), names);
        // Only spaces is no name.
        names.set(list, "  ");
        assert_eq!(names.get(list), None);
        // A closed pane's name does not wait for the next pane.
        tree.remove_recursively(log);
        names.prune(&tree);
        assert_eq!(names, PaneNames::default());
        // A tab group is not a pane to name.
        names.set(root, "group");
        names.prune(&tree);
        assert_eq!(names.take(root), None);
    }
}
