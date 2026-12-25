//! What ffss knows about files, without a window: reading a folder, the
//! order its entries are listed in, the places a machine has, the start
//! of a file for a preview, and what is done to files: copy, move, trash,
//! delete, rename, and the other names of a file with hard links. An
//! archive is a folder to all of them: see [`archive`]. So is a folder on
//! a server that a path names: see [`remote`]. Every name under a folder
//! can be kept in memory and searched at once: see [`index`]. A text can
//! be looked for inside the files that were found: see [`contents`]. What
//! is in the trash is listed by [`trashed`], a disk is asked for its room
//! and ejected by [`disks`], and what a user may not do is done as the
//! administrator by [`admin`]. What the desktop of a Linux machine offers
//! for a file, its programs and its actions, is read by [`offers`].
//! The tags, the stars and the comment that other programs gave a file
//! are read by [`tags`]. A table of the user's that says something by
//! the kind of a file, such as the program that opens it, is asked by
//! [`by_kind`].
//!
//! The app only asks for these and shows the result, so that anything it
//! can do can later be done the same from a command line.

// What the compiler cannot check is refused here, except in the few
// functions that call into the system or a decoder, each of which is
// marked `#[allow(unsafe_code)]` and says why at every such call. A new
// one needs that mark, so that it is seen when it is added.
#![deny(unsafe_code)]

pub mod admin;
pub mod archive;
pub mod by_kind;
pub mod checksum;
pub mod compare;
pub mod contents;
mod copy;
pub mod desktop;
pub mod diff;
pub mod disks;
pub mod flat;
pub mod folded;
pub mod frecency;
pub mod guard;
pub mod hardlinks;
pub mod history;
pub mod host;
pub mod index;
pub mod info;
pub mod journal;
pub mod kept;
pub mod list;
pub mod meta;
pub mod mime;
mod noted;
pub mod offers;
pub mod only;
pub mod open;
pub mod ops;
pub mod pattern;
pub mod places;
pub mod preview;
pub mod relations;
pub mod remote;
pub mod rename;
pub mod report;
pub mod run;
pub mod shells;
pub mod sidecar;
pub mod size;
pub mod sqlite;
pub mod tags;
pub mod trashed;
pub mod usercmd;
pub mod xmp;

pub use list::{Entry, Kind, Listing, Sort, SortBy};
