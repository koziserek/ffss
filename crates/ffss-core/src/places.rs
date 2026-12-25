//! The places of a machine that a file manager offers to go to: the
//! user's own folders, the roots of the disks that are mounted, and the
//! shares of other machines that are mounted (SMB, NFS, WebDAV, SFTP and
//! the like), each named for people.

use std::path::{Path, PathBuf};

/// A place to go to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
    /// Where a share of another machine is from, for people: `photos on
    /// nas (SMB)`. None for what is on this machine, and where the name
    /// already says it.
    pub from: Option<String>,
}

fn place(name: &str, path: impl Into<PathBuf>) -> Place {
    Place {
        name: name.to_owned(),
        path: path.into(),
        from: None,
    }
}

/// What the machine has mounted, as places to go to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mounted {
    /// The roots of the disks of this machine: `/` and the disks under
    /// it on Linux and macOS, the drives on Windows.
    pub disks: Vec<Place>,
    /// The shares of other machines: SMB, NFS, WebDAV, SFTP and what
    /// else is mounted from a server, wherever it is mounted.
    pub network: Vec<Place>,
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

/// The disks and the shares of other machines that are mounted. On
/// Linux by `/proc/mounts`, with the shares that GNOME's files (gvfs) and
/// KDE's (kio-fuse) are connected to; on macOS by what `mount` says, and
/// what is in `/Volumes`; on Windows by the drives, a network drive among
/// the shares. This can take long where a share does not answer: call it
/// on a thread.
pub fn mounted() -> Mounted {
    #[cfg(windows)]
    {
        let mut found = Mounted::default();
        for letter in b'A'..=b'Z' {
            let drive = format!("{}:\\", letter as char);
            match windows_share(&drive) {
                Some(share) => found.network.push(windows_drive(&drive, &share)),
                None if Path::new(&drive).exists() => found.disks.push(place(&drive, &drive)),
                None => {}
            }
        }
        // A share connected to without a drive, as `net use \\nas\photos`
        // or a password typed in the Explorer, is a place too.
        found
            .network
            .extend(windows_connected().iter().map(|share| windows_unc(share)));
        found.network.dedup_by(|a, b| a.path == b.path);
        found
    }
    #[cfg(not(windows))]
    {
        let mut found = Mounted {
            disks: vec![place("/", "/")],
            network: Vec::new(),
        };
        #[cfg(target_os = "linux")]
        if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
            // A home that is itself on another machine is listed as Home.
            let home = home();
            let holds_home = |p: &Place| home.as_ref().is_some_and(|h| h.starts_with(&p.path));
            let Mounted { disks, network } = linux_mounts(&mounts);
            found.disks.extend(disks);
            found
                .network
                .extend(network.into_iter().filter(|p| !holds_home(p)));
            for at in gvfs_roots(&mounts) {
                let Ok(shares) = std::fs::read_dir(&at) else {
                    continue;
                };
                found.network.extend(
                    (shares.flatten())
                        .map(|s| place(&gvfs_name(&s.file_name().to_string_lossy()), s.path())),
                );
            }
            for at in kio_roots(&mounts) {
                found.network.extend(kio_shares(&at));
            }
        }
        #[cfg(target_os = "macos")]
        {
            let said = std::process::Command::new("/sbin/mount")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output();
            let shares = match said {
                Ok(said) => mac_shares(&String::from_utf8_lossy(&said.stdout)),
                Err(_) => Vec::new(),
            };
            if let Ok(volumes) = std::fs::read_dir("/Volumes") {
                let mut disks: Vec<Place> = volumes
                    .flatten()
                    .filter(|v| !shares.iter().any(|s| s.path == v.path()))
                    .filter(|v| v.path().is_dir())
                    .map(|v| place(&v.file_name().to_string_lossy(), v.path()))
                    .collect();
                disks.sort_by(|a, b| crate::list::by_name(&a.name, &b.name));
                found.disks.extend(disks);
            }
            found.network.extend(shares);
        }
        // The storage of the device itself is home (see `home`); a card
        // or a stick is a folder of its own under /storage.
        #[cfg(target_os = "android")]
        found
            .disks
            .extend(android_volumes(std::path::Path::new("/storage")));
        found
            .network
            .sort_by(|a, b| crate::list::by_name(&a.name, &b.name));
        found.network.dedup_by(|a, b| a.path == b.path);
        found
    }
}

/// The roots of the disks the machine has mounted: [`Mounted::disks`].
pub fn devices() -> Vec<Place> {
    mounted().disks
}

/// A network drive of Windows, as `Z:\`, that is the share `share`:
/// named by the share, `photos on nas (Z:)`. An empty share is one that
/// Windows cannot name.
#[cfg(any(windows, test))]
fn windows_drive(drive: &str, share: &str) -> Place {
    // `\\nas\photos` as `//nas/photos`; a WebDAV server is
    // `\\cloud@SSL\DavWWWRoot\files`.
    let address = (share.replace('\\', "/"))
        .replace("@SSL", "")
        .replace("/DavWWWRoot", "");
    let letter = drive.trim_end_matches('\\');
    Place {
        name: match share_where(&address) {
            Some(at) => format!("{at} ({letter})"),
            None => drive.to_owned(),
        },
        path: PathBuf::from(drive),
        from: (!share.is_empty()).then(|| share.to_owned()),
    }
}

/// A share of Windows connected to without a drive, as `\\nas\photos`:
/// named `photos on nas`, and gone to at `\\nas\photos\`.
#[cfg(any(windows, test))]
fn windows_unc(share: &str) -> Place {
    let address = (share.replace('\\', "/"))
        .replace("@SSL", "")
        .replace("/DavWWWRoot", "");
    let root = format!("{}\\", share.trim_end_matches('\\'));
    Place {
        name: share_where(&address).unwrap_or_else(|| share.to_owned()),
        path: PathBuf::from(root),
        from: Some(share.to_owned()),
    }
}

/// The shares of other machines that Windows is connected to without a
/// drive: `\\nas\photos`, each once. Those with a drive are found by
/// their drive ([`windows_share`]).
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_connected() -> Vec<String> {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::NetworkManagement::WNet::{
        NETRESOURCEW, RESOURCE_CONNECTED, RESOURCETYPE_DISK, WNetCloseEnum, WNetEnumResourceW,
        WNetOpenEnumW,
    };
    const MORE_DATA: u32 = 234;
    /// A text the system wrote, ended by a nul; None for a null.
    ///
    /// SAFETY: `at` is null or points at a nul-ended text that lives as
    /// long as the buffer it was written into, which the caller holds.
    unsafe fn text(at: *const u16) -> Option<String> {
        if at.is_null() {
            return None;
        }
        let mut length = 0;
        // SAFETY: the text ends with a nul, which is read last.
        while unsafe { *at.add(length) } != 0 {
            length += 1;
        }
        // SAFETY: the `length` characters before the nul were just read.
        let wide = unsafe { std::slice::from_raw_parts(at, length) };
        Some(String::from_utf16_lossy(wide))
    }
    let mut found: Vec<String> = Vec::new();
    let mut list: HANDLE = std::ptr::null_mut();
    // SAFETY: a null names no container, which with RESOURCE_CONNECTED
    // asks for all the connections; `list` is ours to write.
    let opened = unsafe {
        WNetOpenEnumW(
            RESOURCE_CONNECTED,
            RESOURCETYPE_DISK,
            0,
            std::ptr::null(),
            &mut list,
        )
    };
    if opened != 0 {
        return found;
    }
    // Kept as u64 so that the records written into it lie as they must.
    let mut buffer: Vec<u64> = vec![0; 2048];
    loop {
        let mut count = u32::MAX;
        let mut size = (buffer.len() * 8) as u32;
        // SAFETY: `buffer` has room for `size` bytes, which the call
        // writes no more than; `list` is open until it is closed below.
        let said =
            unsafe { WNetEnumResourceW(list, &mut count, buffer.as_mut_ptr().cast(), &mut size) };
        match said {
            0 => {
                let records = buffer.as_ptr().cast::<NETRESOURCEW>();
                for at in 0..count as usize {
                    // SAFETY: the call wrote `count` records at the start
                    // of `buffer`, and the texts they point at after them.
                    let record = unsafe { &*records.add(at) };
                    // SAFETY: the texts are in `buffer`, which is held.
                    let local = unsafe { text(record.lpLocalName) };
                    // SAFETY: as above.
                    let remote = unsafe { text(record.lpRemoteName) };
                    if let (None | Some(""), Some(remote)) = (local.as_deref(), remote)
                        && remote.starts_with("\\\\")
                        && !found.iter().any(|f| f.eq_ignore_ascii_case(&remote))
                    {
                        found.push(remote);
                    }
                }
            }
            // One record needs more room than there is: `size` says how
            // much.
            MORE_DATA => buffer.resize((size as usize).div_ceil(8).max(buffer.len() * 2), 0),
            // No more records (259), or an error.
            _ => break,
        }
    }
    // SAFETY: `list` was opened above and is closed once.
    unsafe { WNetCloseEnum(list) };
    found
}

/// The share a drive of Windows is, as `\\nas\photos`: None for a
/// drive of this machine, and an empty text where Windows cannot say
/// which share it is.
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_share(drive: &str) -> Option<String> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::NetworkManagement::WNet::WNetGetConnectionW;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    /// What `GetDriveTypeW` says of a drive of another machine.
    const DRIVE_REMOTE: u32 = 4;
    let root: Vec<u16> = std::ffi::OsStr::new(drive)
        .encode_wide()
        .chain([0])
        .collect();
    // SAFETY: `root` ends with a nul, and the call only reads it.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_REMOTE {
        return None;
    }
    // The drive is named without its `\`: `Z:`.
    let local: Vec<u16> = std::ffi::OsStr::new(drive.trim_end_matches('\\'))
        .encode_wide()
        .chain([0])
        .collect();
    let mut remote = vec![0u16; 1024];
    let mut length = remote.len() as u32;
    // SAFETY: `local` ends with a nul; `remote` has room for `length`
    // characters, which the call writes no more than, nul included.
    let said = unsafe { WNetGetConnectionW(local.as_ptr(), remote.as_mut_ptr(), &mut length) };
    let share = match said {
        0 => {
            let end = remote.iter().position(|c| *c == 0).unwrap_or(remote.len());
            String::from_utf16_lossy(&remote[..end])
        }
        // Another machine's, though Windows cannot say which (`subst` of
        // a share, or one it lost).
        _ => String::new(),
    };
    Some(share)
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
/// Windows and NFS, WebDAV, AFP, the folders a virtual machine is given
/// by its host, what `sshfs`, `rclone mount` and the like mount, and
/// KDE's kio-fuse.
pub(crate) const REMOTE: [&str; 23] = [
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
    "fuse.kio-fuse",
    "afpfs",
    "fuse.afpfs",
    "ceph",
    "fuse.ceph-fuse",
    "glusterfs",
    "fuse.glusterfs",
    "fuse.juicefs",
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
/// another machine wherever it is, but not the system's own. What is
/// from another machine is a share, named by the folder it is mounted
/// at, and says where it is from.
pub fn linux_mounts(text: &str) -> Mounted {
    const WHERE: [&str; 4] = ["/media/", "/mnt/", "/run/media/", "/Volumes/"];
    let mut found = Mounted::default();
    for (what, at, kind) in mount_lines(text) {
        // The folder of kio-fuse holds the servers, each a share of
        // its own (`kio_shares`).
        if kind == KIO {
            continue;
        }
        let remote = REMOTE.contains(&kind);
        if !(WHERE.iter().any(|w| at.starts_with(w)) || remote && at != "/") {
            continue;
        }
        let name = Path::new(&at)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| at.clone());
        let mut place = place(&name, &at);
        match remote {
            true => {
                place.from = Some(share_name(what, kind));
                found.network.push(place);
            }
            false => found.disks.push(place),
        }
    }
    for places in [&mut found.disks, &mut found.network] {
        places.sort_by(|a, b| a.path.cmp(&b.path));
        places.dedup_by(|a, b| a.path == b.path);
    }
    found
}

/// What a share mounted from `what`, a file system of the kind `kind`,
/// is, for people: `//nas/photos` of `cifs` is `photos on nas (SMB)`,
/// `nas:/volume1/photos` of `nfs4` is `photos on nas (NFS)`, and
/// `https://cloud.example.com/remote.php/dav` of `davfs` is
/// `cloud.example.com (WebDAV)`. The kinds are those of Linux and macOS.
pub fn share_name(what: &str, kind: &str) -> String {
    let kind = match kind {
        "cifs" | "smb3" | "smbfs" | "smb" | "fuse.mount.cifs" | "fuse.smbnetfs" => "SMB",
        "nfs" | "nfs4" => "NFS",
        "davfs" | "fuse.davfs2" | "webdav" => "WebDAV",
        "fuse.sshfs" | "sshfs" => "SFTP",
        "fuse.curlftpfs" | "ftp" => "FTP",
        "afpfs" => "AFP",
        "fuse.rclone" => "rclone",
        "fuse.s3fs" | "fuse.goofys" => "S3",
        "fuse.gcsfuse" => "Google Cloud Storage",
        "ceph" | "fuse.ceph-fuse" => "Ceph",
        "glusterfs" | "fuse.glusterfs" => "GlusterFS",
        other => other.strip_prefix("fuse.").unwrap_or(other),
    };
    match share_where(what) {
        Some(at) => format!("{at} ({kind})"),
        None => kind.to_owned(),
    }
}

/// The folder and the server of a share's address, for people: `photos
/// on nas` for `//anna@nas/photos`. None when the address names neither.
fn share_where(what: &str) -> Option<String> {
    // The server and the folder on it, by how the address is written:
    // `//server/share` (SMB), `scheme://server/…` (WebDAV), or
    // `server:/folder` (NFS, SFTP, a remote of rclone).
    let (host, folder) = if let Some(rest) = what.strip_prefix("//") {
        let (host, share) = rest.split_once('/').unwrap_or((rest, ""));
        (host, share)
    } else if let Some((_, rest)) = what.split_once("://") {
        (rest.split('/').next().unwrap_or(rest), "")
    } else if let Some(rest) = what.strip_prefix('[') {
        // An address of IPv6: `[fe80::1]:/export`.
        let (host, rest) = rest.split_once(']').unwrap_or((rest, ""));
        (host, rest.trim_start_matches(':'))
    } else if let Some((host, folder)) = what.split_once(':') {
        (host, folder)
    } else {
        ("", what)
    };
    // Who signs in is not where: `anna@nas`, `WORKGROUP;anna@nas`. A Mac
    // names a server it found by Bonjour as `nas._smb._tcp.local`.
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split("._").next().unwrap_or(host);
    let host = percent_decoded(host);
    // The last folder says the most: `photos` of `/volume1/photos`.
    let folder = percent_decoded(folder.trim_end_matches('/'))
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    match (folder.is_empty(), host.is_empty()) {
        (false, false) => Some(format!("{folder} on {host}")),
        (true, false) => Some(host),
        (false, true) => Some(folder),
        (true, true) => None,
    }
}

/// The shares `mount` says a Mac has mounted: the lines of a kind that
/// is on another machine, as `//anna@nas/photos on /Volumes/photos
/// (smbfs, nodev, nosuid, mounted by anna)`. What the Finder does not
/// show (`nobrowse`) is left out.
#[cfg(any(target_os = "macos", test))]
fn mac_shares(said: &str) -> Vec<Place> {
    const KINDS: [&str; 6] = ["smbfs", "nfs", "webdav", "afpfs", "ftp", "cifs"];
    let mut found = Vec::new();
    for line in said.lines() {
        let Some((what, rest)) = line.split_once(" on ") else {
            continue;
        };
        let Some((at, how)) = rest.rsplit_once(" (") else {
            continue;
        };
        let mut how = how.trim_end_matches(')').split(", ");
        let kind = how.next().unwrap_or_default();
        if !KINDS.contains(&kind) || how.any(|word| word == "nobrowse") {
            continue;
        }
        let name = Path::new(at)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| at.to_owned());
        found.push(Place {
            name,
            path: PathBuf::from(at),
            from: Some(share_name(what, kind)),
        });
    }
    found
}

/// The kind of file system of kio-fuse, which shows what KDE's programs
/// are connected to as folders.
pub(crate) const KIO: &str = "fuse.kio-fuse";

/// Where kio-fuse shows the servers KDE's programs went to, by
/// `/proc/mounts`: `/run/user/1000/kio-fuse-AbCdEf`.
pub fn kio_roots(text: &str) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = mounts(text)
        .filter(|(_, kind)| *kind == KIO)
        .map(|(at, _)| PathBuf::from(at))
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

/// The servers in a folder of kio-fuse: it holds a folder for each kind
/// of address (`smb`, `sftp`) and in that one for each server, as
/// `anna@nas`.
#[cfg(any(target_os = "linux", test))]
fn kio_shares(root: &Path) -> Vec<Place> {
    let Ok(schemes) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for scheme in schemes.flatten() {
        let Ok(servers) = std::fs::read_dir(scheme.path()) else {
            continue;
        };
        let scheme = scheme.file_name().to_string_lossy().into_owned();
        let kind = match scheme.as_str() {
            "smb" => "SMB".to_owned(),
            "sftp" | "fish" => "SFTP".to_owned(),
            "webdav" | "webdavs" => "WebDAV".to_owned(),
            "ftp" | "ftps" => "FTP".to_owned(),
            "nfs" => "NFS".to_owned(),
            other => other.to_owned(),
        };
        for server in servers.flatten() {
            let name = server.file_name().to_string_lossy().into_owned();
            let host = name.rsplit('@').next().unwrap_or(&name);
            found.push(place(&format!("{host} ({kind})"), server.path()));
        }
    }
    found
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

    /// The names and paths of places, and where each is from.
    fn named(places: &[Place]) -> Vec<(&str, &str, Option<&str>)> {
        (places.iter())
            .map(|p| (p.name.as_str(), p.path.to_str().unwrap(), p.from.as_deref()))
            .collect()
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
        let found = linux_mounts(mounts);
        assert_eq!(
            named(&found.disks),
            [("USB Stick", "/media/anna/USB Stick", None)]
        );
        assert_eq!(
            named(&found.network),
            [("nas", "/mnt/nas", Some("share on nas (SMB)"))]
        );
    }

    #[test]
    fn what_is_mounted_from_another_machine_is_a_share_wherever_it_is() {
        let mounts = "\
/dev/sda2 / ext4 rw 0 0
anna@nas:/srv /home/anna/nas fuse.sshfs rw 0 0
cloud: /home/anna/My\\040cloud fuse.rclone rw 0 0
portal /run/user/1000/doc fuse.portal rw 0 0
gvfsd-fuse /run/user/1000/gvfs fuse.gvfsd-fuse rw 0 0
server:/export /srv/shared nfs4 rw 0 0
https://cloud.example.com/remote.php/dav/files/anna /home/anna/Cloud davfs rw 0 0
kio-fuse /run/user/1000/kio-fuse-AbCdEf fuse.kio-fuse rw 0 0
";
        let found = linux_mounts(mounts);
        assert!(found.disks.is_empty());
        assert_eq!(
            named(&found.network),
            [
                (
                    "Cloud",
                    "/home/anna/Cloud",
                    Some("cloud.example.com (WebDAV)")
                ),
                ("My cloud", "/home/anna/My cloud", Some("cloud (rclone)")),
                ("nas", "/home/anna/nas", Some("srv on nas (SFTP)")),
                ("shared", "/srv/shared", Some("export on server (NFS)")),
            ]
        );
        assert_eq!(gvfs_roots(mounts), [PathBuf::from("/run/user/1000/gvfs")]);
        let kio = PathBuf::from("/run/user/1000/kio-fuse-AbCdEf");
        assert_eq!(kio_roots(mounts), [kio]);
        let remote = |path: &str| linux_remote(mounts, Path::new(path));
        assert!(remote("/home/anna/nas"));
        assert!(remote("/home/anna/nas/photos/2026"));
        assert!(remote("/run/user/1000/gvfs/sftp:host=nas"));
        assert!(remote("/run/user/1000/kio-fuse-AbCdEf/smb/nas/photos"));
        assert!(!remote("/home/anna"));
        assert!(!remote("/home/anna/nassau"));
        assert!(!remote("/run/user/1000/doc"));
    }

    #[test]
    fn a_share_says_where_it_is_from_for_people() {
        let named = [
            ("//nas/photos", "cifs", "photos on nas (SMB)"),
            ("//anna@nas/photos/2026/", "smb3", "2026 on nas (SMB)"),
            ("//nas", "cifs", "nas (SMB)"),
            ("nas:/volume1/photos", "nfs4", "photos on nas (NFS)"),
            ("[fe80::1]:/export", "nfs", "export on fe80::1 (NFS)"),
            ("anna@nas:", "fuse.sshfs", "nas (SFTP)"),
            (
                "gdrive:Photos/2026",
                "fuse.rclone",
                "2026 on gdrive (rclone)",
            ),
            (
                "https://anna@cloud.example.com:8443/dav",
                "davfs",
                "cloud.example.com:8443 (WebDAV)",
            ),
            (
                "//anna@nas._smb._tcp.local/my%20files",
                "smbfs",
                "my files on nas (SMB)",
            ),
            ("s3fs", "fuse.s3fs", "s3fs (S3)"),
            ("", "fuse.unknownfs", "unknownfs"),
        ];
        for (what, kind, name) in named {
            assert_eq!(share_name(what, kind), name, "{what}");
        }
    }

    #[test]
    fn a_network_drive_of_windows_is_named_by_its_share() {
        let drives = [
            ("Z:\\", "\\\\nas\\photos", "photos on nas (Z:)"),
            (
                "Y:\\",
                "\\\\cloud.example.com@SSL\\DavWWWRoot",
                "cloud.example.com (Y:)",
            ),
            ("X:\\", "", "X:\\"),
        ];
        for (drive, share, name) in drives {
            let place = windows_drive(drive, share);
            assert_eq!(place.name, name);
            assert_eq!(place.path, PathBuf::from(drive));
            assert_eq!(place.from.is_some(), !share.is_empty());
        }
    }

    #[test]
    fn a_share_of_windows_without_a_drive_is_named_by_where_it_is() {
        let place = windows_unc("\\\\nas\\photos");
        assert_eq!(place.name, "photos on nas");
        assert_eq!(place.path, PathBuf::from("\\\\nas\\photos\\"));
        assert_eq!(place.from.as_deref(), Some("\\\\nas\\photos"));
        let dav = windows_unc("\\\\cloud.example.com@SSL\\DavWWWRoot");
        assert_eq!(dav.name, "cloud.example.com");
        assert_eq!(
            dav.path,
            PathBuf::from("\\\\cloud.example.com@SSL\\DavWWWRoot\\")
        );
    }

    #[test]
    fn a_mac_lists_the_shares_the_finder_shows() {
        let said = "\
/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)
devfs on /dev (devfs, local, nobrowse)
/dev/disk5s1 on /Volumes/USB Stick (msdos, local, nodev, nosuid, noowners)
//anna@nas._smb._tcp.local/photos on /Volumes/photos (smbfs, nodev, nosuid, mounted by anna)
https://cloud.example.com/remote.php/webdav/ on /Volumes/webdav (webdav, nodev, noexec, nosuid, mounted by anna)
nas:/export on /Users/anna/nfs (nfs, nodev, nosuid, mounted by anna)
map auto_home on /System/Volumes/Data/home (autofs, automounted, nobrowse)
//nas/hidden on /Volumes/hidden (smbfs, nobrowse)
";
        assert_eq!(
            named(&mac_shares(said)),
            [
                ("photos", "/Volumes/photos", Some("photos on nas (SMB)")),
                (
                    "webdav",
                    "/Volumes/webdav",
                    Some("cloud.example.com (WebDAV)")
                ),
                ("nfs", "/Users/anna/nfs", Some("export on nas (NFS)")),
            ]
        );
    }

    #[test]
    fn the_servers_kde_went_to_are_shares() {
        let root = tempfile::tempdir().unwrap();
        for server in [
            "smb/nas",
            "sftp/anna@box.local",
            "webdavs/cloud.example.com",
        ] {
            std::fs::create_dir_all(root.path().join(server)).unwrap();
        }
        std::fs::write(root.path().join("a file"), "").unwrap();
        let mut found: Vec<_> = (kio_shares(root.path()).into_iter())
            .map(|p| (p.name, p.path.strip_prefix(root.path()).unwrap().to_owned()))
            .collect();
        found.sort();
        let at = PathBuf::from;
        assert_eq!(
            found,
            [
                ("box.local (SFTP)".to_owned(), at("sftp/anna@box.local")),
                (
                    "cloud.example.com (WebDAV)".to_owned(),
                    at("webdavs/cloud.example.com")
                ),
                ("nas (SMB)".to_owned(), at("smb/nas")),
            ]
        );
        assert!(kio_shares(&root.path().join("not there")).is_empty());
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
