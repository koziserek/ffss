//! Reading files that other people made, with libraries that may stumble
//! over them.
//!
//! A damaged file, or one made to do harm, can make a library panic.
//! That is no fault of the app's, and must not end what waits for the
//! file: [`caught`] catches it, and the file is then one that cannot be
//! read. Meanwhile [`expected`] says so, for whatever reports panics to
//! leave this one alone.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

thread_local! {
    static READING: Cell<bool> = const { Cell::new(false) };
}

/// Whether this thread reads a file now with a library that may panic: a
/// panic then is caught.
pub fn expected() -> bool {
    READING.with(Cell::get)
}

/// What `read` gives, or `None` when it panicked. What `read` changes
/// must be let go of then, as it may be half done.
pub(crate) fn caught<T>(read: impl FnOnce() -> T) -> Option<T> {
    let before = READING.with(|reading| reading.replace(true));
    let read = catch_unwind(AssertUnwindSafe(read));
    READING.with(|reading| reading.set(before));
    read.ok()
}

/// As [`caught`], for a reading that can fail, with what to say of a file
/// that made the library panic.
pub(crate) fn caught_or<T>(
    why: &str,
    read: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    caught(read).unwrap_or_else(|| Err(why.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_caught_and_only_expected_meanwhile() {
        assert_eq!(caught(|| (expected(), caught(expected), expected())), {
            Some((true, Some(true), true))
        });
        assert!(!expected());
        assert_eq!(caught(|| -> u8 { panic!("a damaged file") }), None);
        assert!(!expected());
        let read = caught_or("it is damaged", || -> Result<(), String> { panic!() });
        assert_eq!(read, Err("it is damaged".to_owned()));
    }
}
