//! What is known about one file or folder, for its Properties: what it
//! is, how large, when it was made, changed and read, where a link leads,
//! who may read, write and run it, and its tags. Also how a date and the name of a
//! user or a group are written and read, for the Properties that change
//! them.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What is known about the thing at a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub path: PathBuf,
    /// `Folder`, `File`, `Link`, or what else it is.
    pub kind: &'static str,
    /// Where a link leads, as the link says it.
    pub target: Option<PathBuf>,
    /// The bytes of a file. For a folder, see [`Info::inside`].
    pub size: Option<u64>,
    /// How many entries a folder has, when it could be read.
    pub inside: Option<usize>,
    pub modified: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    pub created: Option<SystemTime>,
    /// Who may read, write and run it, as the bits of Unix (`0o644`).
    /// On Windows `0o444` is read-only and `0o644` is not.
    pub mode: u32,
    /// The user and the group it belongs to, by name where the system
    /// lists one. None on Windows.
    pub owner: Option<String>,
    pub group: Option<String>,
    /// The tags, the stars and the comment that were given to it.
    pub tags: crate::tags::Tags,
}

/// Asks the disk about `path`, or the server it names. A link is
/// described as the link it is.
pub fn of(path: &Path) -> Result<Info, String> {
    if let Some(info) = crate::remote::info(path) {
        return info;
    }
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Could not read about {}: {e}", path.display()))?;
    let kind = kind_of(&meta);
    let inside = meta
        .is_dir()
        .then(|| fs::read_dir(path).ok().map(|d| d.count()))
        .flatten();
    let (owner, group) = owners(&meta);
    Ok(Info {
        path: path.to_owned(),
        kind,
        target: fs::read_link(path).ok(),
        size: meta.is_file().then_some(meta.len()),
        inside,
        modified: meta.modified().ok(),
        accessed: meta.accessed().ok(),
        created: meta.created().ok(),
        mode: mode_of(&meta),
        owner,
        group,
        tags: crate::tags::of(path),
    })
}

#[cfg(unix)]
fn kind_of(meta: &fs::Metadata) -> &'static str {
    use std::os::unix::fs::FileTypeExt as _;
    let t = meta.file_type();
    match () {
        _ if t.is_symlink() => "Link",
        _ if t.is_dir() => "Folder",
        _ if t.is_file() => "File",
        _ if t.is_fifo() => "Pipe",
        _ if t.is_socket() => "Socket",
        _ if t.is_block_device() || t.is_char_device() => "Device",
        _ => "Other",
    }
}

#[cfg(not(unix))]
fn kind_of(meta: &fs::Metadata) -> &'static str {
    let t = meta.file_type();
    match () {
        _ if t.is_symlink() => "Link",
        _ if t.is_dir() => "Folder",
        _ if t.is_file() => "File",
        _ => "Other",
    }
}

#[cfg(unix)]
fn mode_of(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
fn mode_of(meta: &fs::Metadata) -> u32 {
    match meta.permissions().readonly() {
        true => 0o444,
        false => 0o644,
    }
}

#[cfg(unix)]
fn owners(meta: &fs::Metadata) -> (Option<String>, Option<String>) {
    use std::os::unix::fs::MetadataExt as _;
    let name = |file: &str, id: u32| {
        let listed = fs::read_to_string(file).ok();
        listed
            .as_deref()
            .and_then(|text| name_in(text, id))
            .unwrap_or_else(|| id.to_string())
    };
    (
        Some(name("/etc/passwd", meta.uid())),
        Some(name("/etc/group", meta.gid())),
    )
}

#[cfg(not(unix))]
fn owners(_meta: &fs::Metadata) -> (Option<String>, Option<String>) {
    (None, None)
}

/// Who `path` belongs to, when that is someone else than the user this
/// program runs as: why the system may refuse to let it be changed.
#[cfg(unix)]
pub(crate) fn owner_if_not_yours(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = fs::metadata(path).ok()?;
    if meta.uid() == rustix::process::geteuid().as_raw() {
        return None;
    }
    owners(&meta).0
}

#[cfg(not(unix))]
pub(crate) fn owner_if_not_yours(_path: &Path) -> Option<String> {
    None
}

/// The name of the number `id` in a file of lines like those of
/// `/etc/passwd` and `/etc/group`: `name:x:id:…`.
#[cfg_attr(not(unix), allow(dead_code))]
fn name_in(text: &str, id: u32) -> Option<String> {
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| {
            let mut parts = line.split(':');
            let name = parts.next()?;
            let number = parts.nth(1)?.parse::<u32>().ok()?;
            (number == id).then(|| name.to_owned())
        })
}

/// A buffer for what the system says about a user or a group: more
/// than any line of `/etc/passwd` or `/etc/group` is long.
#[cfg(unix)]
const ID_ROOM: usize = 1 << 16;

/// The number of the user `name` on this machine, as the system knows
/// its users; a number is taken as it is.
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn user_id(name: &str) -> Option<u32> {
    if let Ok(number) = name.trim().parse() {
        return Some(number);
    }
    let name = std::ffi::CString::new(name.trim()).ok()?;
    // SAFETY: a passwd is numbers and pointers, and all zeros is one
    // of them: the pointers are null until the call fills them in.
    let mut user: libc::passwd = unsafe { std::mem::zeroed() };
    let mut room = vec![0; ID_ROOM];
    let mut found = std::ptr::null_mut();
    // SAFETY: `name` ends with a nul, `room` is as long as is said, and
    // the other two are ours to write. Only a number is read afterwards,
    // not the texts in `room`.
    let asked = unsafe {
        libc::getpwnam_r(
            name.as_ptr(),
            &mut user,
            room.as_mut_ptr(),
            room.len(),
            &mut found,
        )
    };
    (asked == 0 && !found.is_null()).then_some(user.pw_uid)
}

/// The number of the group `name`, as [`user_id`] for a user.
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn group_id(name: &str) -> Option<u32> {
    if let Ok(number) = name.trim().parse() {
        return Some(number);
    }
    let name = std::ffi::CString::new(name.trim()).ok()?;
    // SAFETY: a group is numbers and pointers, and all zeros is one of
    // them: the pointers are null until the call fills them in.
    let mut group: libc::group = unsafe { std::mem::zeroed() };
    let mut room = vec![0; ID_ROOM];
    let mut found = std::ptr::null_mut();
    // SAFETY: `name` ends with a nul, `room` is as long as is said, and
    // the other two are ours to write. Only a number is read afterwards,
    // not the texts in `room`.
    let asked = unsafe {
        libc::getgrnam_r(
            name.as_ptr(),
            &mut group,
            room.as_mut_ptr(),
            room.len(),
            &mut found,
        )
    };
    (asked == 0 && !found.is_null()).then_some(group.gr_gid)
}

/// How a date is written to the second: `2026-11-29 08:15:00`, in the
/// time of this place.
const WHEN: &str = "%Y-%m-%d %H:%M:%S";

/// A time as the Properties write it, to the second.
pub fn when_text(time: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(time)
        .format(WHEN)
        .to_string()
}

/// The time that `text` says, written as [`when_text`] writes one. The
/// seconds may be left out, and so may the time of day, which is then
/// midnight. None when it is no date.
pub fn when_typed(text: &str) -> Option<SystemTime> {
    use chrono::{NaiveDate, NaiveDateTime, TimeZone as _};
    let text = text.trim();
    let naive = NaiveDateTime::parse_from_str(text, WHEN)
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M"))
        .ok()
        .or_else(|| {
            let day = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
            day.and_hms_opt(0, 0, 0)
        })?;
    // An hour that the clocks skip is no time; one they repeat is taken
    // the first time round.
    let local = chrono::Local.from_local_datetime(&naive).earliest()?;
    Some(SystemTime::from(local))
}

/// Permissions as Unix writes them: `rwxr-xr--`.
pub fn mode_text(mode: u32) -> String {
    let mut out = String::new();
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        out.push(if bits & 4 != 0 { 'r' } else { '-' });
        out.push(if bits & 2 != 0 { 'w' } else { '-' });
        out.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_and_a_folder_are_described() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "twelve bytes").unwrap();
        let info = of(&file).unwrap();
        assert_eq!(
            (info.kind, info.size, info.inside),
            ("File", Some(12), None)
        );
        assert!(info.modified.is_some());
        let info = of(dir.path()).unwrap();
        assert_eq!(
            (info.kind, info.size, info.inside),
            ("Folder", None, Some(1))
        );
        assert!(of(&dir.path().join("gone")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_says_where_it_leads() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink("somewhere/else", &link).unwrap();
        let info = of(&link).unwrap();
        assert_eq!(info.kind, "Link");
        assert_eq!(info.target, Some(PathBuf::from("somewhere/else")));
    }

    #[test]
    fn a_date_is_read_back_as_it_was_written() {
        let then = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let text = when_text(then);
        assert_eq!(when_typed(&text), Some(then));
        // Without the seconds, and without the time of day.
        let minute = when_typed(&text[..16]).expect("a time to the minute");
        assert!(minute <= then && then.duration_since(minute).unwrap().as_secs() < 60);
        let day = when_typed(&format!(" {} ", &text[..10])).expect("a day");
        assert!(day <= minute);
        for wrong in ["", "tomorrow", "2026-13-01", "2026-02-30 10:00"] {
            assert_eq!(when_typed(wrong), None, "{wrong}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_user_and_a_group_are_found_by_name_or_number() {
        assert_eq!(user_id("root"), Some(0));
        assert_eq!(user_id("1000"), Some(1000));
        assert_eq!(group_id(" 12 "), Some(12));
        assert_eq!(user_id("nobody who is here"), None);
        assert_eq!(group_id("no such group here"), None);
    }

    #[test]
    fn names_of_users_and_permissions_read_as_on_unix() {
        let passwd = "# users\nroot:x:0:0::/root:/bin/sh\nanna:x:1000:1000::/home/anna:/bin/sh\n";
        assert_eq!(name_in(passwd, 1000).as_deref(), Some("anna"));
        assert_eq!(name_in(passwd, 7), None);
        assert_eq!(mode_text(0o754), "rwxr-xr--");
        assert_eq!(mode_text(0o600), "rw-------");
    }
}
