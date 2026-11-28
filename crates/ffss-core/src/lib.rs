//! What ffss knows about files, without a window: reading a folder, the
//! order its entries are listed in, the places a machine has, and the
//! start of a file for a preview.
//!
//! The app only asks for these and shows the result, so that anything it
//! can do can later be done the same from a command line.

pub mod list;
pub mod open;
pub mod places;
pub mod preview;
pub mod size;

pub use list::{Entry, Kind, Listing, Sort, SortBy};
