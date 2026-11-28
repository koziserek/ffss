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
/// shares under it on Linux and macOS, the drives on Windows. On Linux
/// also what is mounted from other machines, wherever it is mounted, and
/// the shares that GNOME's files (gvfs) are connected to.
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
            // A home that is itself on another machine is listed as Home.
            let home = home();
            let holds_home = |p: &Place| home.as_ref().is_some_and(|h| h.starts_with(&p.path));
            places.extend(linux_mounts(&mounts).into_iter().filter(|p| !holds_home(p)));
            for at in gvfs_roots(&mounts) {
                let Ok(shares) = std::fs::read_dir(&at) else {
                    continue;
                };
                let mut found: Vec<Place> = shares
                    .flatten()
                    .map(|s| place(&gvfs_name(&s.file_name().to_string_lossy()), s.path()))
                    .collect();
                found.sort_by(|a, b| crate::list::by_name(&a.name, &b.name));
                places.extend(found);
            }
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

/// The roots of the disks of this machine: [`devices`] without what is
/// on another machine, and each disk once, whatever names lead to it.
pub fn local_disks() -> Vec<PathBuf> {
    let mut disks: Vec<PathBuf> = Vec::new();
    for place in devices() {
        if is_remote(&place.path) {
            continue;
        }
        // On a Mac the disk of the system is also listed by its name.
        let Ok(real) = std::fs::canonicalize(&place.path) else {
            continue;
        };
        let known = |disk: &PathBuf| std::fs::canonicalize(disk).is_ok_and(|d| d == real);
        if !disks.iter().any(known) {
            disks.push(place.path);
        }
    }
    disks
}

/// One line of `/proc/mounts`: where it is mounted, and the kind of file
/// system.
fn mounts(text: &str) -> impl Iterator<Item = (String, &str)> {
    text.lines().filter_map(|line| {
        let mut words = line.split_whitespace().skip(1);
        Some((unescape(words.next()?), words.next()?))
    })
}

/// The kinds of file system that hold the files of another machine and
/// are mounted by a user for their files, wherever that is: shares of
/// Windows and NFS, WebDAV, and what `sshfs`, `rclone mount` and the like
/// mount.
const REMOTE: [&str; 15] = [
    "cifs",
    "smb3",
    "smbfs",
    "nfs",
    "nfs4",
    "davfs",
    "fuse.davfs2",
    "fuse.sshfs",
    "fuse.rclone",
    "fuse.curlftpfs",
    "fuse.s3fs",
    "fuse.goofys",
    "fuse.gcsfuse",
    "fuse.mount.cifs",
    "fuse.smbnetfs",
];

/// The folder gvfs shows its shares in, one folder for each.
const GVFS: &str = "fuse.gvfsd-fuse";

/// The mounts of `/proc/mounts` that hold a user's files: disks and
/// shares mounted where people look for them, and what is mounted from
/// another machine wherever it is, but not the system's own.
pub fn linux_mounts(text: &str) -> Vec<Place> {
    const WHERE: [&str; 4] = ["/media/", "/mnt/", "/run/media/", "/Volumes/"];
    let mut places: Vec<Place> = mounts(text)
        .filter(|(at, kind)| {
            WHERE.iter().any(|w| at.starts_with(w)) || (REMOTE.contains(kind) && at != "/")
        })
        .map(|(at, _)| {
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

/// Where gvfs shows the shares it is connected to, by `/proc/mounts`:
/// `/run/user/1000/gvfs`.
pub fn gvfs_roots(text: &str) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = mounts(text)
        .filter(|(_, kind)| *kind == GVFS)
        .map(|(at, _)| PathBuf::from(at))
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

/// Whether `path` is on another machine, by `/proc/mounts`: in a mount
/// of one of the kinds that are, the innermost mount it is in. The
/// system does not tell when something changes there, unless this
/// machine changed it.
pub fn linux_remote(text: &str, path: &Path) -> bool {
    mounts(text)
        .filter(|(at, _)| path.starts_with(at))
        // The innermost is the longest; of two at one place, the later.
        .max_by_key(|(at, _)| at.len())
        .is_some_and(|(_, kind)| kind == GVFS || REMOTE.contains(&kind))
}

/// Whether `path` is on another machine, where the system does not tell
/// when something changes. Only known on Linux.
pub fn is_remote(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/mounts").is_ok_and(|mounts| linux_remote(&mounts, path))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}

/// The name of a share as gvfs names its folder, for people:
/// `sftp:host=nas.local,user=anna` is `nas.local (SFTP)`, and
/// `smb-share:server=nas,share=photos` is `photos on nas (SMB)`.
pub fn gvfs_name(folder: &str) -> String {
    let Some((scheme, rest)) = folder.split_once(':') else {
        return folder.to_owned();
    };
    let value = |key: &str| {
        rest.split(',')
            .filter_map(|pair| pair.split_once('='))
            .find(|(k, v)| *k == key && !v.is_empty())
            .map(|(_, v)| percent_decoded(v))
    };
    let host = value("host").or_else(|| value("server"));
    let share = value("share").or_else(|| value("volume"));
    let kind = match scheme {
        "sftp" | "ssh" => "SFTP",
        "smb-share" | "smb-server" | "smb" => "SMB",
        "dav" | "davs" | "dav+sd" | "davs+sd" => "WebDAV",
        "ftp" | "ftps" | "ftpis" => "FTP",
        "nfs" => "NFS",
        "afp-volume" | "afp-server" => "AFP",
        "google-drive" => "Google Drive",
        "onedrive" => "OneDrive",
        "mtp" => "MTP",
        "gphoto2" => "camera",
        _ => scheme,
    };
    // An account is named by who it belongs to.
    let account = matches!(scheme, "google-drive" | "onedrive");
    let what = match (share, host, value("user")) {
        (Some(share), Some(host), _) => format!("{share} on {host}"),
        (None, Some(host), Some(user)) if account => format!("{user}@{host}"),
        (Some(one), None, _) | (None, Some(one), _) => one,
        (None, None, _) => return folder.to_owned(),
    };
    format!("{what} ({kind})")
}

/// `%2F` as `/`, and so on. What is not such a code stays.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|c| u8::from_str_radix(c, 16).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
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

/// The folder `dir` is in: where going up leads. None at a root, and at
/// the root of a server.
pub fn parent(dir: &Path) -> Option<PathBuf> {
    match crate::remote::at(dir) {
        Some((_, inner)) if inner == "/" => None,
        _ => dir.parent().map(Path::to_owned),
    }
}

/// The folders from the root down to `path`, each with the name its
/// button in a path bar shows: `/`, `home`, `anna`.
pub fn crumbs(path: &Path) -> Vec<Place> {
    // On a server the first is the server, and the rest are its folders.
    if let Some((server, inner)) = crate::remote::at(path) {
        let mut so_far = server.path("/");
        let mut crumbs = vec![place(&server.host, &so_far)];
        for part in inner.split('/').filter(|part| !part.is_empty()) {
            so_far.push(part);
            crumbs.push(place(part, &so_far));
        }
        return crumbs;
    }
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

    #[test]
    fn what_is_mounted_from_another_machine_is_a_place_wherever_it_is() {
        let mounts = "\
/dev/sda2 / ext4 rw 0 0
anna@nas:/srv /home/anna/nas fuse.sshfs rw 0 0
cloud: /home/anna/My\\040cloud fuse.rclone rw 0 0
portal /run/user/1000/doc fuse.portal rw 0 0
gvfsd-fuse /run/user/1000/gvfs fuse.gvfsd-fuse rw 0 0
server:/export /srv/shared nfs4 rw 0 0
";
        let places = linux_mounts(mounts);
        let found: Vec<_> = (places.iter())
            .map(|p| (p.name.as_str(), p.path.to_str().unwrap()))
            .collect();
        assert_eq!(
            found,
            [
                ("My cloud", "/home/anna/My cloud"),
                ("nas", "/home/anna/nas"),
                ("shared", "/srv/shared")
            ]
        );
        assert_eq!(gvfs_roots(mounts), [PathBuf::from("/run/user/1000/gvfs")]);
        let remote = |path: &str| linux_remote(mounts, Path::new(path));
        assert!(remote("/home/anna/nas"));
        assert!(remote("/home/anna/nas/photos/2026"));
        assert!(remote("/run/user/1000/gvfs/sftp:host=nas"));
        assert!(!remote("/home/anna"));
        assert!(!remote("/home/anna/nassau"));
        assert!(!remote("/run/user/1000/doc"));
    }

    #[test]
    fn a_share_of_gvfs_is_named_for_people() {
        let named = [
            ("sftp:host=nas.local,user=anna", "nas.local (SFTP)"),
            ("smb-share:server=nas,share=photos", "photos on nas (SMB)"),
            (
                "davs:host=cloud.example.com,ssl=true,prefix=%2Fremote.php%2Fwebdav",
                "cloud.example.com (WebDAV)",
            ),
            (
                "google-drive:host=gmail.com,user=anna",
                "anna@gmail.com (Google Drive)",
            ),
            (
                "smb-share:server=nas,share=my%20files",
                "my files on nas (SMB)",
            ),
            ("ftp:host=ftp.example.com", "ftp.example.com (FTP)"),
            ("other:host=there", "there (other)"),
            ("no colon here", "no colon here"),
            ("odd:", "odd:"),
        ];
        for (folder, name) in named {
            assert_eq!(gvfs_name(folder), name);
        }
    }

    #[test]
    fn a_path_on_a_server_starts_at_the_server() {
        let crumbs = crumbs(Path::new("sftp://anna@nas.local/srv/My files"));
        let found: Vec<_> = (crumbs.iter())
            .map(|p| (p.name.as_str(), p.path.clone()))
            .collect();
        let root = PathBuf::from("sftp://anna@nas.local");
        assert_eq!(
            found,
            [
                ("nas.local", root.clone()),
                ("srv", root.join("srv")),
                ("My files", root.join("srv").join("My files")),
            ]
        );
        // Up from the server's root there is nothing.
        assert_eq!(parent(&root), None);
        assert_eq!(parent(&root.join("srv")), Some(root));
        assert_eq!(parent(Path::new("/home")), Some(PathBuf::from("/")));
        assert_eq!(parent(Path::new("/")), None);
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
