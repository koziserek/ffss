//! The places of a machine that a file manager offers to go to: the
//! user's own folders, and the roots of what is mounted.

use std::path::{Path, PathBuf};

/// A place to go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
}

fn place(name: &str, path: impl Into<PathBuf>) -> Place {
    Place {
        name: name.to_owned(),
        path: path.into(),
    }
}

/// The user's home folder, if the system names one.
pub fn home() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The folder a new Files pane starts in: home, else the folder the app
/// was started in, else the root.
pub fn start() -> PathBuf {
    home()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }))
}

/// The user's own folders that exist: home, and the usual ones in it.
pub fn own() -> Vec<Place> {
    let Some(home) = home() else {
        return Vec::new();
    };
    let mut places = vec![place("Home", &home)];
    for name in [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Music",
        "Videos",
    ] {
        let path = home.join(name);
        if path.is_dir() {
            places.push(place(name, path));
        }
    }
    places
}

/// The roots of what the machine has mounted: `/` and the disks and
/// shares under it on Linux and macOS, the drives on Windows.
pub fn devices() -> Vec<Place> {
    #[cfg(windows)]
    {
        (b'A'..=b'Z')
            .map(|letter| format!("{}:\\", letter as char))
            .filter(|drive| Path::new(drive).exists())
            .map(|drive| place(&drive, &drive))
            .collect()
    }
    #[cfg(not(windows))]
    {
        let mut places = vec![place("/", "/")];
        #[cfg(target_os = "linux")]
        if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
            places.extend(linux_mounts(&mounts));
        }
        #[cfg(target_os = "macos")]
        if let Ok(volumes) = std::fs::read_dir("/Volumes") {
            let mut found: Vec<Place> = volumes
                .flatten()
                .filter(|v| v.path().is_dir())
                .map(|v| place(&v.file_name().to_string_lossy(), v.path()))
                .collect();
            found.sort_by(|a, b| crate::list::by_name(&a.name, &b.name));
            places.extend(found);
        }
        places
    }
}

/// The mounts of `/proc/mounts` that hold a user's files: disks and
/// shares mounted where people look for them, and not the system's own.
pub fn linux_mounts(mounts: &str) -> Vec<Place> {
    const WHERE: [&str; 4] = ["/media/", "/mnt/", "/run/media/", "/Volumes/"];
    let mut places: Vec<Place> = mounts
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .map(unescape)
        .filter(|at| WHERE.iter().any(|w| at.starts_with(w)))
        .map(|at| {
            let name = Path::new(&at)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| at.clone());
            place(&name, &at)
        })
        .collect();
    places.sort_by(|a, b| a.path.cmp(&b.path));
    places.dedup();
    places
}

/// `/proc/mounts` writes a space in a path as `\040`, and so on.
fn unescape(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let code = rest.get(at + 1..at + 4);
        match code.and_then(|c| u8::from_str_radix(c, 8).ok()) {
            Some(byte) => {
                out.push(byte as char);
                rest = &rest[at + 4..];
            }
            None => {
                out.push('\\');
                rest = &rest[at + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The folders from the root down to `path`, each with the name its
/// button in a path bar shows: `/`, `home`, `anna`.
pub fn crumbs(path: &Path) -> Vec<Place> {
    let mut crumbs = Vec::new();
    let mut so_far = PathBuf::new();
    for part in path.components() {
        so_far.push(part);
        let name = match part {
            std::path::Component::RootDir => std::path::MAIN_SEPARATOR.to_string(),
            // On Windows the drive and the root after it are one button.
            std::path::Component::Prefix(_) => continue,
            other => other.as_os_str().to_string_lossy().into_owned(),
        };
        let name = match (crumbs.is_empty(), so_far.to_string_lossy()) {
            (true, whole) if cfg!(windows) => whole.into_owned(),
            _ => name,
        };
        crumbs.push(place(&name, &so_far));
    }
    crumbs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_of_disks_and_shares_are_places_and_the_systems_own_are_not() {
        let mounts = "\
proc /proc proc rw 0 0
/dev/sda2 / ext4 rw 0 0
/dev/sdb1 /media/anna/USB\\040Stick vfat rw 0 0
//nas/share /mnt/nas cifs rw 0 0
tmpfs /run/user/1000 tmpfs rw 0 0
/dev/sdb1 /media/anna/USB\\040Stick vfat rw 0 0
";
        let places = linux_mounts(mounts);
        let found: Vec<_> = (places.iter())
            .map(|p| (p.name.as_str(), p.path.to_str().unwrap()))
            .collect();
        assert_eq!(
            found,
            [("USB Stick", "/media/anna/USB Stick"), ("nas", "/mnt/nas")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_path_is_cut_into_the_folders_that_lead_to_it() {
        let crumbs = crumbs(Path::new("/home/anna/My files"));
        let found: Vec<_> = (crumbs.iter())
            .map(|p| (p.name.as_str(), p.path.to_str().unwrap()))
            .collect();
        assert_eq!(
            found,
            [
                ("/", "/"),
                ("home", "/home"),
                ("anna", "/home/anna"),
                ("My files", "/home/anna/My files")
            ]
        );
    }
}
