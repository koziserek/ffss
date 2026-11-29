//! What a pane's ☰ menu does to the layout: split, maximize, duplicate,
//! merge and close. Each change works on the workspace's tile tree, so the
//! same code serves the menu, the command search and keyboard shortcuts.

use egui_tiles::{Container, ContainerKind, LinearDir, Tile, TileId, Tree};

/// A change to the layout around one pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneOp {
    /// Put the pane in its own panel to the right: a tab moves out of its
    /// group, a pane alone in its panel opens a copy there.
    SplitRight,
    /// The same, below.
    SplitDown,
    /// Show only this panel, or bring the others back.
    ToggleMaximize,
    /// Open a copy of the pane as a new tab beside it.
    Duplicate,
    /// Take the panes of the panel next to this one in as tabs.
    MergeNeighbour,
    /// Close the other tabs of this panel.
    CloseOthers,
    Close,
}

impl PaneOp {
    pub const ALL: [PaneOp; 7] = [
        PaneOp::SplitRight,
        PaneOp::SplitDown,
        PaneOp::ToggleMaximize,
        PaneOp::Duplicate,
        PaneOp::MergeNeighbour,
        PaneOp::CloseOthers,
        PaneOp::Close,
    ];

    pub fn id(self) -> &'static str {
        match self {
            PaneOp::SplitRight => "pane.split_right",
            PaneOp::SplitDown => "pane.split_down",
            PaneOp::ToggleMaximize => "pane.maximize",
            PaneOp::Duplicate => "pane.duplicate",
            PaneOp::MergeNeighbour => "pane.merge",
            PaneOp::CloseOthers => "pane.close_others",
            PaneOp::Close => "pane.close",
        }
    }

    /// The name in the command search.
    pub fn label(self) -> &'static str {
        match self {
            PaneOp::SplitRight => "Pane: split right",
            PaneOp::SplitDown => "Pane: split down",
            PaneOp::ToggleMaximize => "Pane: maximize or restore",
            PaneOp::Duplicate => "Pane: duplicate as a tab",
            PaneOp::MergeNeighbour => "Pane: merge with the panel next to it",
            PaneOp::CloseOthers => "Pane: close other tabs",
            PaneOp::Close => "Pane: close",
        }
    }
}

/// What the ☰ menu of a pane needs to know about where the pane sits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Place {
    /// Tabs in the pane's panel, this one included.
    pub tabs: usize,
    /// A panel sits next to this one, so merging has something to take.
    pub has_neighbour: bool,
    /// Some panels are hidden because one is maximized.
    pub maximized: bool,
    /// The pane is in a drawer, which is one panel of tabs: it is not
    /// split, maximized or merged there. Set by the one who draws it.
    pub tabs_only: bool,
}

pub fn place<P: Clone>(tree: &Tree<P>, pane: TileId) -> Place {
    let group = tree.tiles.parent_of(pane);
    let tabs = match group.and_then(|g| tree.tiles.get(g)) {
        Some(Tile::Container(c)) if c.kind() == ContainerKind::Tabs => c.num_children(),
        _ => 1,
    };
    Place {
        tabs,
        has_neighbour: group.is_some_and(|g| neighbour(tree, g).is_some()),
        maximized: is_maximized(tree),
        tabs_only: false,
    }
}

/// Whether any panel is hidden by [`PaneOp::ToggleMaximize`].
pub fn is_maximized<P: Clone>(tree: &Tree<P>) -> bool {
    tree.tiles.iter().any(|(id, _)| !tree.tiles.is_visible(*id))
}

/// Carries out `op` on `pane`. Returns a message for the status bar when
/// nothing could be done.
pub fn apply<P: Clone>(tree: &mut Tree<P>, pane: TileId, op: PaneOp) -> Result<(), String> {
    if !matches!(tree.tiles.get(pane), Some(Tile::Pane(_))) {
        return Err("No pane to act on".into());
    }
    // A pane always sits in a tab group; panes are given one when added.
    let group = tree.tiles.parent_of(pane).ok_or("The pane has no panel")?;
    match op {
        PaneOp::SplitRight => split(tree, group, pane, LinearDir::Horizontal),
        PaneOp::SplitDown => split(tree, group, pane, LinearDir::Vertical),
        PaneOp::ToggleMaximize => {
            toggle_maximize(tree, group);
            Ok(())
        }
        PaneOp::Duplicate => {
            let copy = copy_of(tree, pane);
            let id = tree.tiles.insert_pane(copy);
            if let Some(Tile::Container(Container::Tabs(t))) = tree.tiles.get_mut(group) {
                t.add_child(id);
                t.set_active(id);
            }
            Ok(())
        }
        PaneOp::MergeNeighbour => merge(tree, group),
        PaneOp::CloseOthers => {
            let others: Vec<TileId> = children(tree, group)
                .into_iter()
                .filter(|c| *c != pane)
                .collect();
            if others.is_empty() {
                return Err("This panel has no other tabs".into());
            }
            for o in others {
                tree.remove_recursively(o);
            }
            Ok(())
        }
        PaneOp::Close => {
            // The tab after the closed one shows next, else the one before it.
            let tabs = children(tree, group);
            let at = tabs.iter().position(|t| *t == pane).unwrap_or(0);
            let next = tabs.get(at + 1).or_else(|| tabs.get(at.wrapping_sub(1)));
            let next = next
                .copied()
                .filter(|_| active_tab(tree, group) == Some(pane));
            tree.remove_recursively(pane);
            if let (Some(next), Some(Tile::Container(Container::Tabs(t)))) =
                (next, tree.tiles.get_mut(group))
            {
                t.set_active(next);
            }
            // Closing the last pane of a maximized panel would leave
            // nothing on screen.
            if is_maximized(tree) && children(tree, group).is_empty() {
                show_all(tree);
            }
            Ok(())
        }
    }
}

/// Takes `pane` out of the tree, to put it in another window.
pub fn take<P: Clone>(tree: &mut Tree<P>, pane: TileId) -> Option<P> {
    if !matches!(tree.tiles.get(pane), Some(Tile::Pane(_))) {
        return None;
    }
    let group = tree.tiles.parent_of(pane);
    let taken = tree
        .remove_recursively(pane)
        .into_iter()
        .find_map(|t| match t {
            Tile::Pane(p) => Some(p),
            Tile::Container(_) => None,
        });
    // As when closing: the last pane of a maximized panel must not leave
    // nothing on screen.
    if is_maximized(tree) && group.is_none_or(|g| children(tree, g).is_empty()) {
        show_all(tree);
    }
    taken
}

/// Adds `pane` as a tab of the tab group `into`, or of the biggest tab
/// group on screen: that is where a new pane has room. Returns its tile.
pub fn insert<P: Clone>(tree: &mut Tree<P>, pane: P, into: Option<TileId>) -> TileId {
    let new = tree.tiles.insert_pane(pane);
    let target = into.or_else(|| biggest_panel(tree));
    match target.and_then(|t| tree.tiles.get_mut(t)) {
        Some(Tile::Container(Container::Tabs(tabs))) => {
            tabs.add_child(new);
            tabs.set_active(new);
        }
        _ => {
            let tabs = tree.tiles.insert_tab_tile(vec![new]);
            match tree.root {
                Some(root) => {
                    let lin = tree.tiles.insert_horizontal_tile(vec![root, tabs]);
                    tree.root = Some(lin);
                }
                None => tree.root = Some(tabs),
            }
        }
    }
    new
}

/// The biggest tab group on screen. Ties go to the lowest id, so the choice
/// does not depend on hash order.
pub fn biggest_panel<P: Clone>(tree: &Tree<P>) -> Option<TileId> {
    tree.tiles
        .iter()
        .filter(|(_, t)| matches!(t, Tile::Container(Container::Tabs(_))))
        .map(|(id, _)| {
            let area = tree.tiles.rect(*id).map_or(0.0, |r| r.area());
            (*id, area)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.0.cmp(&a.0.0)))
        .map(|(id, _)| id)
}

/// The pane showing in a tab group.
pub fn active_tab<P: Clone>(tree: &Tree<P>, group: TileId) -> Option<TileId> {
    match tree.tiles.get(group) {
        // The tab noted as showing may have just been closed.
        Some(Tile::Container(Container::Tabs(t))) => (t.active)
            .filter(|a| t.children.contains(a))
            .or_else(|| t.children.first().copied()),
        _ => None,
    }
}

/// Shows the tab after the one that shows in the panel of `pane`, or the
/// one before it; after the last comes the first. Returns the pane that
/// shows then, or `None` for a pane that is in no panel.
pub fn step_tab<P: Clone>(tree: &mut Tree<P>, pane: TileId, forward: bool) -> Option<TileId> {
    let group = tree.tiles.parent_of(pane)?;
    let tabs = children(tree, group);
    let at = active_tab(tree, group).and_then(|a| tabs.iter().position(|t| *t == a))?;
    let next = match forward {
        true => (at + 1) % tabs.len(),
        false => (at + tabs.len() - 1) % tabs.len(),
    };
    if let Some(Tile::Container(Container::Tabs(t))) = tree.tiles.get_mut(group) {
        t.set_active(tabs[next]);
    }
    Some(tabs[next])
}

/// The panes of a tree as they lie on screen: panel by panel, and the
/// tabs of a panel from the first to the last.
pub fn panes_in_order<P: Clone>(tree: &Tree<P>) -> Vec<TileId> {
    let mut panes = Vec::new();
    let mut todo: Vec<TileId> = tree.root.into_iter().collect();
    while let Some(id) = todo.pop() {
        match tree.tiles.get(id) {
            Some(Tile::Pane(_)) => panes.push(id),
            Some(Tile::Container(c)) => todo.extend(c.children_vec().into_iter().rev()),
            None => {}
        }
    }
    panes
}

/// Brings `pane` on screen: its tab shows in its panel, and so does every
/// tab the panel is nested in. A panel hidden because another one is
/// maximized comes back with the rest. False when the tree has no such pane.
pub fn reveal<P: Clone>(tree: &mut Tree<P>, pane: TileId) -> bool {
    if !matches!(tree.tiles.get(pane), Some(Tile::Pane(_))) {
        return false;
    }
    let mut hidden = false;
    let mut at = pane;
    while let Some(parent) = tree.tiles.parent_of(at) {
        hidden |= !tree.tiles.is_visible(at);
        if let Some(Tile::Container(Container::Tabs(t))) = tree.tiles.get_mut(parent) {
            t.set_active(at);
        }
        at = parent;
    }
    if hidden {
        show_all(tree);
    }
    true
}

fn children<P: Clone>(tree: &Tree<P>, id: TileId) -> Vec<TileId> {
    match tree.tiles.get(id) {
        Some(Tile::Container(c)) => c.children_vec(),
        _ => Vec::new(),
    }
}

/// A copy of a pane, showing the same thing. What is changed in the copy
/// does not change the original.
fn copy_of<P: Clone>(tree: &Tree<P>, pane: TileId) -> P {
    match tree.tiles.get(pane) {
        Some(Tile::Pane(p)) => p.clone(),
        _ => unreachable!("checked by apply"),
    }
}

fn split<P: Clone>(
    tree: &mut Tree<P>,
    group: TileId,
    pane: TileId,
    dir: LinearDir,
) -> Result<(), String> {
    let moved = if children(tree, group).len() > 1 {
        if let Some(Tile::Container(c)) = tree.tiles.get_mut(group) {
            c.remove_child(pane);
        }
        pane
    } else {
        let copy = copy_of(tree, pane);
        tree.tiles.insert_pane(copy)
    };
    let new_group = tree.tiles.insert_tab_tile(vec![moved]);
    place_after(tree, group, new_group, dir);
    Ok(())
}

/// Puts `new` right after `anchor`, in direction `dir`, halving the space
/// `anchor` had.
fn place_after<P: Clone>(tree: &mut Tree<P>, anchor: TileId, new: TileId, dir: LinearDir) {
    let parent = tree.tiles.parent_of(anchor);
    if let Some(p) = parent
        && let Some(Tile::Container(Container::Linear(l))) = tree.tiles.get_mut(p)
        && l.dir == dir
    {
        let at = l.children.iter().position(|c| *c == anchor).unwrap_or(0) + 1;
        l.children.insert(at, new);
        let half = l.shares[anchor] / 2.0;
        l.shares.set_share(anchor, half);
        l.shares.set_share(new, half);
        return;
    }
    let split = match dir {
        LinearDir::Horizontal => tree.tiles.insert_horizontal_tile(vec![anchor, new]),
        LinearDir::Vertical => tree.tiles.insert_vertical_tile(vec![anchor, new]),
    };
    match parent {
        Some(p) => {
            if let Some(Tile::Container(c)) = tree.tiles.get_mut(p) {
                let _ = c.replace_child(anchor, split);
            }
        }
        None => tree.root = Some(split),
    }
}

/// Hides every panel but `group`, or shows them all again.
fn toggle_maximize<P: Clone>(tree: &mut Tree<P>, group: TileId) {
    if is_maximized(tree) {
        show_all(tree);
        return;
    }
    let mut at = group;
    while let Some(parent) = tree.tiles.parent_of(at) {
        // Hide the siblings in splits. Inside a tab group only one child
        // shows anyway, and hiding tabs would hide their buttons too.
        let hide = match tree.tiles.get(parent) {
            Some(Tile::Container(c)) if c.kind() != ContainerKind::Tabs => c.children_vec(),
            _ => Vec::new(),
        };
        for c in hide.into_iter().filter(|c| *c != at) {
            tree.tiles.set_visible(c, false);
        }
        at = parent;
    }
}

fn show_all<P: Clone>(tree: &mut Tree<P>) {
    let ids: Vec<TileId> = tree.tiles.iter().map(|(id, _)| *id).collect();
    for id in ids {
        tree.tiles.set_visible(id, true);
    }
}

/// The tile next to `group` in its split: the one after it, else before.
fn neighbour<P: Clone>(tree: &Tree<P>, group: TileId) -> Option<TileId> {
    let parent = tree.tiles.parent_of(group)?;
    let Some(Tile::Container(c)) = tree.tiles.get(parent) else {
        return None;
    };
    if c.kind() == ContainerKind::Tabs {
        return None;
    }
    let kids: Vec<TileId> = c
        .children_vec()
        .into_iter()
        .filter(|k| tree.tiles.is_visible(*k))
        .collect();
    let i = kids.iter().position(|k| *k == group)?;
    kids.get(i + 1)
        .or_else(|| i.checked_sub(1).and_then(|j| kids.get(j)))
        .copied()
}

/// Moves every pane of the neighbouring tile into `group` as tabs.
fn merge<P: Clone>(tree: &mut Tree<P>, group: TileId) -> Result<(), String> {
    let n = neighbour(tree, group).ok_or("No panel next to this one")?;
    let mut panes = Vec::new();
    collect_panes(tree, n, &mut panes);
    // Take the panes out of their containers, then drop the containers.
    for p in &panes {
        if let Some(parent) = tree.tiles.parent_of(*p)
            && let Some(Tile::Container(c)) = tree.tiles.get_mut(parent)
        {
            c.remove_child(*p);
        }
    }
    tree.remove_recursively(n);
    if let Some(Tile::Container(Container::Tabs(t))) = tree.tiles.get_mut(group) {
        for p in panes {
            t.add_child(p);
        }
    }
    Ok(())
}

fn collect_panes<P: Clone>(tree: &Tree<P>, id: TileId, out: &mut Vec<TileId>) {
    match tree.tiles.get(id) {
        Some(Tile::Pane(_)) => out.push(id),
        Some(Tile::Container(c)) => {
            for k in c.children_vec() {
                collect_panes(tree, k, out);
            }
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testpane::Pane;
    use egui_tiles::Tiles;

    /// List | (Detail, Detail tabs), as a horizontal split.
    fn tree() -> (Tree<Pane>, [TileId; 3]) {
        let mut tiles = Tiles::default();
        let s = tiles.insert_pane(Pane::List);
        let b = tiles.insert_pane(Pane::Detail(None));
        let p = tiles.insert_pane(Pane::Detail(Some("a".into())));
        let left = tiles.insert_tab_tile(vec![s]);
        let right = tiles.insert_tab_tile(vec![b, p]);
        let root = tiles.insert_horizontal_tile(vec![left, right]);
        (Tree::new(egui::Id::unique("t"), root, tiles), [s, b, p])
    }

    fn panes(tree: &Tree<Pane>) -> usize {
        tree.tiles
            .tiles()
            .filter(|t| matches!(t, Tile::Pane(_)))
            .count()
    }

    fn root_kids(tree: &Tree<Pane>) -> Vec<TileId> {
        children(tree, tree.root.unwrap())
    }

    #[test]
    fn splitting_a_tab_moves_it_into_its_own_panel() {
        let (mut t, [_, b, p]) = tree();
        assert_eq!(place(&t, p).tabs, 2);
        apply(&mut t, p, PaneOp::SplitRight).unwrap();
        // Same split gets a third panel, right after the old one.
        let kids = root_kids(&t);
        assert_eq!(kids.len(), 3);
        assert_eq!(children(&t, kids[1]), vec![b]);
        assert_eq!(children(&t, kids[2]), vec![p]);
        assert_eq!(panes(&t), 3);
    }

    #[test]
    fn splitting_a_lone_pane_opens_a_copy_below() {
        let (mut t, [s, ..]) = tree();
        apply(&mut t, s, PaneOp::SplitDown).unwrap();
        assert_eq!(panes(&t), 4);
        let left = root_kids(&t)[0];
        let Some(Tile::Container(c)) = t.tiles.get(left) else {
            panic!("the left panel became a split")
        };
        assert_eq!(c.kind(), ContainerKind::Vertical);
        assert_eq!(c.num_children(), 2);
    }

    #[test]
    fn maximize_hides_the_others_and_restores() {
        let (mut t, [s, _, p]) = tree();
        apply(&mut t, s, PaneOp::ToggleMaximize).unwrap();
        assert!(place(&t, p).maximized);
        let right = root_kids(&t)[1];
        assert!(!t.tiles.is_visible(right));
        apply(&mut t, s, PaneOp::ToggleMaximize).unwrap();
        assert!(!is_maximized(&t));
    }

    #[test]
    fn merge_takes_the_neighbours_tabs() {
        let (mut t, [s, b, p]) = tree();
        assert!(place(&t, s).has_neighbour);
        apply(&mut t, s, PaneOp::MergeNeighbour).unwrap();
        let group = t.tiles.parent_of(s).unwrap();
        assert_eq!(children(&t, group), vec![s, b, p]);
        assert_eq!(panes(&t), 3);
    }

    #[test]
    fn taking_a_pane_out_and_putting_one_in() {
        let (mut t, [s, b, p]) = tree();
        apply(&mut t, s, PaneOp::ToggleMaximize).unwrap();
        // The only pane of the maximized panel leaves: the rest shows again.
        assert_eq!(take(&mut t, s), Some(Pane::List));
        assert!(!is_maximized(&t));
        assert_eq!(panes(&t), 2);
        assert_eq!(take(&mut t, s), None);
        let group = t.tiles.parent_of(b).unwrap();
        let new = insert(&mut t, Pane::Log, Some(group));
        assert_eq!(children(&t, group), vec![b, p, new]);
        // Into an empty tree too.
        take(&mut t, b);
        take(&mut t, p);
        take(&mut t, new);
        assert_eq!(panes(&t), 0);
        let only = insert(&mut t, Pane::Log, None);
        assert_eq!(place(&t, only).tabs, 1);
    }

    #[test]
    fn a_pane_is_revealed_behind_a_tab_and_a_maximized_panel() {
        let (mut t, [s, b, p]) = tree();
        assert_eq!(panes_in_order(&t), vec![s, b, p]);
        let group = t.tiles.parent_of(b).unwrap();
        assert_eq!(active_tab(&t, group), Some(b));
        assert!(reveal(&mut t, p));
        assert_eq!(active_tab(&t, group), Some(p));
        // The panel of `s` is maximized: `b` is in a hidden one.
        apply(&mut t, s, PaneOp::ToggleMaximize).unwrap();
        assert!(is_maximized(&t));
        assert!(reveal(&mut t, b));
        assert!(!is_maximized(&t));
        assert_eq!(active_tab(&t, group), Some(b));
        // Revealing a pane of the maximized panel keeps it maximized.
        apply(&mut t, s, PaneOp::ToggleMaximize).unwrap();
        assert!(reveal(&mut t, s));
        assert!(is_maximized(&t));
        // A container is not a pane.
        assert!(!reveal(&mut t, group));
    }

    #[test]
    fn duplicate_and_close() {
        let (mut t, [s, b, p]) = tree();
        apply(&mut t, s, PaneOp::Duplicate).unwrap();
        assert_eq!(place(&t, s).tabs, 2);
        apply(&mut t, b, PaneOp::CloseOthers).unwrap();
        assert_eq!(place(&t, b).tabs, 1);
        assert!(t.tiles.get(p).is_none());
        apply(&mut t, b, PaneOp::Close).unwrap();
        assert!(t.tiles.get(b).is_none());
    }

    #[test]
    fn closing_the_showing_tab_shows_the_one_next_to_it() {
        let (mut t, [s, b, p]) = tree();
        let group = t.tiles.parent_of(b).unwrap();
        let log = insert(&mut t, Pane::Log, Some(group));
        assert_eq!(active_tab(&t, group), Some(log));
        // The last tab closes: the one before it shows.
        apply(&mut t, log, PaneOp::Close).unwrap();
        assert_eq!(active_tab(&t, group), Some(p));
        // A tab that is not showing closes: the showing one stays.
        apply(&mut t, b, PaneOp::Close).unwrap();
        assert_eq!(active_tab(&t, group), Some(p));
        let _ = s;
        assert!(apply(&mut t, b, PaneOp::Close).is_err());
    }
}
