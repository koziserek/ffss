//! What ffss knows about files, without a window: reading a folder, the
//! order its entries are listed in, the places a machine has, the start
//! of a file for a preview, and what is done to files: copy, move, trash,
//! delete, rename, and the other names of a file with hard links. An
//! archive is a folder to all of them: see [`archive`]. So is a folder on
//! another machine that a path names: see [`remote`]. So is a folder on
//! a server: see [`remote`].
//!
//! The app only asks for these and shows the result, so that anything it
//! can do can later be done the same from a command line.

pub mod archive;
pub mod hardlinks;
pub mod host;
pub mod info;
pub mod list;
pub mod open;
pub mod ops;
pub mod places;
pub mod preview;
pub mod remote;
pub mod size;

pub use list::{Entry, Kind, Listing, Sort, SortBy};
