//! The interface an app is built on: a window of rearrangeable panes, its
//! workspaces, commands with keys the user can change, a search over
//! them, themes, fonts and zoom.
//!
//! Nothing here knows what the app is for. An app brings:
//!
//! - its kinds of pane ([`pane::Kind`]) and what a pane holds
//!   ([`pane::Pane`]);
//! - a [`shell::Host`], which draws what is in a pane;
//! - its commands ([`keymap::Command`]).
//!
//! and gets the rest: the tile tree and the ☰ menu of a pane
//! ([`shell`], [`layout`]), workspaces and windows of their own
//! ([`desk`], [`windows`]), drawers that slide in from the edges of the
//! main window ([`drawers`]), the search box ([`palette`]), a list to pick
//! from by number ([`numbered`]), the shortcuts
//! window ([`shortcuts`]), themes and their window ([`theme`],
//! [`themes`]), fonts and zoom ([`fonts`], [`ui_zoom`]), an editor of
//! code that the app gives the colours and the suggestions of
//! ([`code_editor`]), a table of rows of text ([`table`]), and what keeps
//! an app honest when it stops or is slow ([`crash`], [`diagnostics`]), and
//! a report of a problem or an idea for its issues on GitHub ([`report`]).
//! On Android it also gets the edges the system keeps for itself
//! ([`bars`]) and what a pen or a mouse does there ([`pen`]).
//!
//! Before anything else an app says what it is called: [`app::set`].

// What the compiler cannot check is refused here, except in the few
// functions that call into the system or a decoder, each of which is
// marked `#[allow(unsafe_code)]` and says why at every such call. A new
// one needs that mark, so that it is seen when it is added.
#![deny(unsafe_code)]

pub mod app;
pub mod bars;
pub mod code_editor;
pub mod crash;
pub mod desk;
pub mod diagnostics;
pub mod drawers;
pub mod folders;
pub mod fonts;
pub mod grip;
pub mod keybar;
pub mod keymap;
pub mod layout;
pub mod long_list;
pub mod messages;
pub mod numbered;
pub mod palette;
pub mod pane;
pub mod pen;
pub mod report;
pub mod shell;
pub mod shortcuts;
pub mod swipe;
pub mod table;
#[cfg(test)]
mod testpane;
pub mod theme;
pub mod themes;
pub mod touch;
pub mod ui_zoom;
pub mod widgets;
pub mod windows;
pub mod wl_dnd;
