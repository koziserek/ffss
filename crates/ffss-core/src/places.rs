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

/// The usual folders in home, as the system names them.
#[cfg(not(target_os = "android"))]
const OWN_FOLDERS: [&str; 6] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Pictures",
    "Music",
    "Videos",
];

/// The usual folders of an Android device's storage, which is home there.
#[cfg(target_os = "android")]
const OWN_FOLDERS: [&str; 6] = [
    "Documents",
    "Download",
    "DCIM",
    "Pictures",
    "Music",
    "Movies",
];

/// The user's own folders that exist: home, and the usual ones in it.
pub fn own() -> Vec<Place> {
    let Some(home) = home() else {
        return Vec::new();
    };
    let mut places = vec![place("Home", &home)];
    for name in OWN_FOLDERS {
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
        // The storage of the device itself is home (see `home`); a card
        // or a stick is a folder of its own under /storage.
        #[cfg(target_os = "android")]
        places.extend(android_volumes(std::path::Path::new("/storage")));
        places
    }
}

/// The cards and sticks that Android shows under `storage`: each folder
/// there but `emulated`, which is the device's own storage, and `self`,
/// which is a link into it.
#[cfg(any(target_os = "android", test))]
fn android_volumes(storage: &Path) -> Vec<Place> {
    let Ok(found) = std::fs::read_dir(storage) else {
        return Vec::new();
    };
    let mut volumes: Vec<Place> = (found.flatten())
        .filter(|v| !matches!(v.file_name().to_str(), Some("emulated" | "self")))
        .filter(|v| v.path().is_dir())
        .map(|v| place(&v.file_name().to_string_lossy(), v.path()))
        .collect();
    volumes.sort_by(|a, b| crate::list::by_name(&a.name, &b.name));
    volumes
}

/// The roots of the disks of this machine, for reading every name on
/// them: each disk once, whatever names lead to it, and nothing that is
/// on another machine. On Linux these are all the disks that are
/// mounted, wherever that is ([`linux_disks`]), and not only the ones
/// [`devices`] offers to go to: a disk mounted at `/hive` or `/data` is
/// as much a disk as one in `/media`.
pub fn local_disks() -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
        return read_apart(linux_disks(&mounts));
    }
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

/// Of the places where something is mounted, those to read apart from
/// one another: a folder, each once, and not one that the reading of
/// the folder above it goes into anyway. That reading stops where
/// another disk begins (see `index.rs`), so a place on the same disk as
/// the folder above it is read with that one: `/nix/store` of NixOS,
/// which is the disk of `/` mounted once more.
#[cfg(target_os = "linux")]
fn read_apart(mounted: Vec<PathBuf>) -> Vec<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let mut disks = Vec::new();
    let mut seen = Vec::new();
    // In a Flatpak the system's folders are asked about where the
    // sandbox shows them.
    let ask = |at: &Path| std::fs::metadata(crate::host::disk_at(at));
    for at in mounted {
        let Ok(meta) = ask(&at) else {
            continue;
        };
        // The same folder of the same disk, mounted in two places.
        let same = (meta.dev(), meta.ino());
        if !meta.is_dir() || seen.contains(&same) {
            continue;
        }
        let above = at.parent().and_then(|above| ask(above).ok());
        if above.is_some_and(|above| above.dev() == meta.dev()) {
            continue;
        }
        seen.push(same);
        disks.push(at);
    }
    disks
}

/// One line of `/proc/mounts`: what is mounted, where, and the kind of
/// file system.
pub(crate) fn mount_lines(text: &str) -> impl Iterator<Item = (&str, String, &str)> {
    text.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        Some((words.next()?, unescape(words.next()?), words.next()?))
    })
}

/// One line of `/proc/mounts`: where it is mounted, and the kind of file
/// system.
fn mounts(text: &str) -> impl Iterator<Item = (String, &str)> {
    mount_lines(text).map(|(_, at, kind)| (at, kind))
}

/// The kinds of file system that hold the files of another machine and
/// are mounted by a user for their files, wherever that is: shares of
/// Windows and NFS, WebDAV, and what `sshfs`, `rclone mount` and the like
/// mount.
pub(crate) const REMOTE: [&str; 15] = [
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

/// The kinds of file system that hold files on the disks of this
/// machine without being mounted from a device in `/dev`: ZFS, which
/// names a pool, and those that show folders of other disks as one or
/// in the clear.
const ON_DISKS: [&str; 7] = [
    "zfs",
    "fuse.mergerfs",
    "mergerfs",
    "ecryptfs",
    "fuse.gocryptfs",
    "fuse.encfs",
    "fuse.cryfs",
];

/// The kinds of file system that are a picture of a disk with a
/// program in it, mounted by the system to run the program: a snap, an
/// AppImage.
const PROGRAMS: [&str; 2] = ["squashfs", "erofs"];

/// Where the system keeps what is not the user's files, though some of
/// it is mounted from a device.
const SYSTEMS: [&str; 5] = ["/proc", "/sys", "/dev", "/run", "/snap"];

/// The places of `/proc/mounts` where a disk of this machine is
/// mounted, wherever that is, with `/` first: what is mounted from a
/// device or is of a kind that is on disks, and what is mounted where
/// people look for disks. What is on another machine is left out, and
/// so are the system's own (`/proc`, a snap). One disk can be in it
/// under several places.
pub fn linux_disks(text: &str) -> Vec<PathBuf> {
    const WHERE: [&str; 3] = ["/media/", "/mnt/", "/run/media/"];
    let mut disks: Vec<PathBuf> = mount_lines(text)
        // In a Flatpak, what the system has mounted is also seen under
        // /run/host/root, and is named as the system names it; what is
        // mounted at /usr is the sandbox's own.
        .filter(|(_, at, _)| {
            let at = Path::new(at);
            crate::host::system_of(at) != at || !crate::host::sandbox_own(at)
        })
        .map(|(what, at, kind)| {
            let at = crate::host::system_of(Path::new(&at))
                .to_string_lossy()
                .into_owned();
            (what, at, kind)
        })
        .filter(|(what, at, kind)| {
            let at = Path::new(at);
            let looked_for = WHERE.iter().any(|w| at.starts_with(w));
            let system = SYSTEMS.iter().any(|s| at.starts_with(s)) || PROGRAMS.contains(kind);
            let disk = what.starts_with("/dev/") || ON_DISKS.contains(kind);
            at != Path::new("/") && (looked_for || (disk && !system))
        })
        .map(|(_, at, _)| PathBuf::from(at))
        .filter(|at| !linux_remote(text, at))
        .collect();
    disks.sort();
    disks.dedup();
    disks.insert(0, PathBuf::from("/"));
    disks
}

/// The folder gvfs shows its shares in, one folder for each.
pub(crate) const GVFS: &str = "fuse.gvfsd-fuse";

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
    fn on_android_cards_are_places_and_the_own_storage_is_not() {
        let storage = tempfile::tempdir().unwrap();
        for name in ["emulated", "self", "1A2B-3C4D", "0000-0001"] {
            std::fs::create_dir(storage.path().join(name)).unwrap();
        }
        std::fs::write(storage.path().join("a file"), "").unwrap();
        let found: Vec<String> = (android_volumes(storage.path()).into_iter())
            .map(|p| p.name)
            .collect();
        assert_eq!(found, ["0000-0001", "1A2B-3C4D"]);
        assert!(android_volumes(&storage.path().join("not there")).is_empty());
    }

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
    fn a_disk_is_read_wherever_it_is_mounted_and_a_share_is_not() {
        let mounts = "\
proc /proc proc rw 0 0
/dev/nvme0n1p2 / btrfs rw,subvol=/root 0 0
/dev/nvme0n1p2 /nix/store btrfs ro,subvol=/root 0 0
/dev/nvme0n1p2 /home btrfs rw,subvol=/home 0 0
/dev/nvme0n1p1 /boot vfat rw 0 0
tmpfs /run/user/1000 tmpfs rw 0 0
/dev/sda1 /hive ext4 rw 0 0
tank/photos /tank/My\\040photos zfs rw 0 0
1:2 /pool fuse.mergerfs rw 0 0
/dev/loop3 /snap/core/1 squashfs ro 0 0
/dev/loop4 /var/lib/app squashfs ro 0 0
/dev/sdb1 /run/media/anna/USB vfat rw 0 0
/dev/sr0 /media/cd squashfs ro 0 0
//nas/share /mnt/nas cifs rw 0 0
anna@nas:/srv /hive/nas fuse.sshfs rw 0 0
overlay /var/lib/docker/overlay2/1/merged overlay rw 0 0
gvfsd-fuse /run/user/1000/gvfs fuse.gvfsd-fuse rw 0 0
";
        let found = linux_disks(mounts);
        let found: Vec<_> = found.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(
            found,
            [
                "/",
                "/boot",
                "/hive",
                "/home",
                "/media/cd",
                "/nix/store",
                "/pool",
                "/run/media/anna/USB",
                "/tank/My photos",
            ]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_of_the_disk_above_it_is_not_read_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir(&a).unwrap();
        std::fs::write(&b, "").unwrap();
        // The root is read; a folder on the disk of the one above it is
        // read with that, a file is no disk, and what is not there is
        // left out.
        let root = PathBuf::from("/");
        let gone = dir.path().join("gone");
        let mounted = vec![root.clone(), a, b, root.clone(), gone];
        assert_eq!(read_apart(mounted), [root]);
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
