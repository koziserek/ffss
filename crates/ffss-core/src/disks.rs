//! The disks of a machine: how much room one has left, whether a copy
//! fits on the disks it goes to, and making one ready to be taken out.
//!
//! A disk is ejected by the program the system has for that, so that
//! what was written to it is on it and nothing has it open any more:
//! `udisksctl` on Linux, which needs no password for a disk the user
//! put in, `diskutil` on macOS, and the Eject of Explorer on Windows.
//! What is mounted from another machine is let go the same way. The
//! disk the system runs from, and what was mounted by the system for
//! itself, is not offered.

use std::path::{Path, PathBuf};

use crate::ops::name_of;

/// The room of a disk, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    /// What this user can still write to it.
    pub free: u64,
}

impl Space {
    /// `12.3 GB free of 500 GB`.
    pub fn text(&self) -> String {
        format!(
            "{} free of {}",
            crate::size::human(self.free),
            crate::size::human(self.total)
        )
    }
}

/// What is known about the disk a place is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Disk {
    pub space: Option<Space>,
    /// Whether the place is the root of a disk or a share that can be
    /// ejected.
    pub eject: bool,
}

/// Asks about the disk `path` is on. This can take long for a disk that
/// does not answer: call it on a thread.
pub fn of(path: &Path) -> Disk {
    if crate::remote::is_inside(path) {
        return Disk::default();
    }
    Disk {
        space: space(path),
        eject: root(path).is_some_and(|root| root == path),
    }
}

/// The room of the disk `path` is on. None when the system does not
/// say, as for a folder on a server.
#[cfg(unix)]
pub fn space(path: &Path) -> Option<Space> {
    // In a Flatpak the sandbox's `/` is a few files in memory: the room
    // shown for it is that of the system's.
    let said = match path == Path::new("/") {
        true => rustix::fs::statvfs(crate::host::disk_at(path)).ok()?,
        false => rustix::fs::statvfs(path).ok()?,
    };
    let space = Space {
        total: said.f_blocks.saturating_mul(said.f_frsize),
        free: said.f_bavail.saturating_mul(said.f_frsize),
    };
    // What has no room at all is no disk: `/proc`.
    (space.total > 0).then_some(space)
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub fn space(path: &Path) -> Option<Space> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: `name` ends with a nul, and the two numbers are ours to
    // write. The call takes a null for what is not asked.
    let asked =
        unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    (asked != 0 && total > 0).then_some(Space { total, free })
}

/// Which disk the folder `path` is on, as a text that is the same for
/// two folders of one disk. None for a folder on a server or in an
/// archive, and where the system does not say.
#[cfg(unix)]
pub fn disk_of(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    if crate::remote::is_inside(path) {
        return None;
    }
    std::fs::metadata(path)
        .ok()
        .map(|meta| meta.dev().to_string())
}

/// Which disk the folder `path` is on: its drive, as `C:`, or its
/// share, as `\\nas\photos`.
#[cfg(not(unix))]
pub fn disk_of(path: &Path) -> Option<String> {
    if crate::remote::is_inside(path) || !path.is_dir() {
        return None;
    }
    match path.components().next()? {
        std::path::Component::Prefix(prefix) => {
            Some(prefix.as_os_str().to_string_lossy().to_uppercase())
        }
        _ => None,
    }
}

/// A disk that has less room than a copy needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Short {
    /// The bytes that go to the disk, into all the folders of it that
    /// are copied to.
    pub needs: u64,
    /// The bytes this user can still write to it.
    pub free: u64,
    /// How many of the folders copied to are on it.
    pub folders: usize,
}

/// Whether the disks that a copy goes to have the room for it. Each of
/// `asks` is a folder and the bytes that go into it; what goes into
/// several folders of one disk is added up. Said for each folder, in
/// the order of `asks`: None where there is room, or where how much
/// there is is not known, as on a server. `room` says the disk of a
/// folder and its room: [`disk_of`] and [`space`], which a test
/// replaces.
pub fn short(
    asks: &[(std::path::PathBuf, u64)],
    room: impl Fn(&Path) -> Option<(String, Space)>,
) -> Vec<Option<Short>> {
    let rooms: Vec<_> = asks.iter().map(|(dir, _)| room(dir)).collect();
    (rooms.iter())
        .map(|room| {
            let (disk, space) = room.as_ref()?;
            let on_it = (asks.iter().zip(&rooms))
                .filter(|(_, other)| other.as_ref().is_some_and(|(d, _)| d == disk));
            let (needs, folders) = on_it
                .filter(|((_, bytes), _)| *bytes > 0)
                .fold((0u64, 0), |(needs, n), ((_, bytes), _)| {
                    (needs.saturating_add(*bytes), n + 1)
                });
            (needs > space.free).then_some(Short {
                needs,
                free: space.free,
                folders,
            })
        })
        .collect()
}

/// The disk of `path` and its room, as the system says them.
pub fn room_of(path: &Path) -> Option<(String, Space)> {
    Some((disk_of(path)?, space(path)?))
}

/// How a disk is let go on Linux: the programs to ask, one after the
/// other until one does it, and what is asked after that, whether it
/// does it or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Where the disk is mounted.
    pub root: PathBuf,
    pub ways: Vec<Vec<String>>,
    pub after: Option<Vec<String>>,
}

/// How the disk that `path` is on is let go, by `/proc/mounts`: the
/// innermost mount `path` is in. None for the disk of `/` and for what
/// the system mounted for itself: only what is mounted where people
/// look for disks, what is on another machine, and a share of gvfs is
/// let go.
pub fn linux_plan(mounts: &str, path: &Path) -> Option<Plan> {
    use crate::places::{GVFS, REMOTE, mount_lines};
    const WHERE: [&str; 3] = ["/media/", "/mnt/", "/run/media/"];
    let words = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let (what, at, kind) = mount_lines(mounts)
        .filter(|(_, at, _)| path.starts_with(at))
        // The innermost is the longest; of two at one place, the later.
        .max_by_key(|(_, at, _)| at.len())?;
    // gvfs shows each share as a folder of the one place it is mounted.
    if kind == GVFS {
        let share = path.strip_prefix(&at).ok()?.components().next()?;
        let root = Path::new(&at).join(share);
        let ways = vec![words(&["gio", "mount", "-u", &root.to_string_lossy()])];
        return Some(Plan {
            root,
            ways,
            after: None,
        });
    }
    let looked_for = WHERE.iter().any(|w| at.starts_with(w));
    if at == "/" || !(looked_for || REMOTE.contains(&kind)) {
        return None;
    }
    let (ways, after) = if what.starts_with("/dev/") {
        // A disk that was put in is switched off after it is let go,
        // so that it can be pulled out: one in `/mnt` was mounted by
        // hand, and stays on.
        let put_in = !at.starts_with("/mnt/");
        (
            vec![
                words(&["udisksctl", "unmount", "-b", what]),
                words(&["umount", &at]),
            ],
            put_in.then(|| words(&["udisksctl", "power-off", "-b", what])),
        )
    } else if kind.starts_with("fuse") {
        (
            vec![
                words(&["fusermount3", "-u", &at]),
                words(&["fusermount", "-u", &at]),
                words(&["umount", &at]),
            ],
            None,
        )
    } else {
        (
            vec![words(&["umount", &at]), words(&["gio", "mount", "-u", &at])],
            None,
        )
    };
    Some(Plan {
        root: PathBuf::from(at),
        ways,
        after,
    })
}

/// Where the disk `path` is on is mounted, when it is one that can be
/// ejected.
#[cfg(target_os = "linux")]
pub fn root(path: &Path) -> Option<PathBuf> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    linux_plan(&mounts, path).map(|plan| plan.root)
}

/// On a Mac every disk but the system's is a folder of `/Volumes`; the
/// system's own is a link there.
#[cfg(target_os = "macos")]
pub fn root(path: &Path) -> Option<PathBuf> {
    let name = path.strip_prefix("/Volumes").ok()?.components().next()?;
    let root = Path::new("/Volumes").join(name);
    let is_link = std::fs::symlink_metadata(&root).is_ok_and(|meta| meta.is_symlink());
    (!is_link).then_some(root)
}

/// On Windows a drive whose disk can be taken out: a stick, a card, a
/// CD.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn root(path: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_CDROM: u32 = 5;
    let std::path::Component::Prefix(drive) = path.components().next()? else {
        return None;
    };
    let (std::path::Prefix::Disk(letter) | std::path::Prefix::VerbatimDisk(letter)) = drive.kind()
    else {
        return None;
    };
    let root = PathBuf::from(format!("{}:\\", letter as char));
    let name: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `name` ends with a nul.
    let kind = unsafe { GetDriveTypeW(name.as_ptr()) };
    matches!(kind, DRIVE_REMOVABLE | DRIVE_CDROM).then_some(root)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn root(_path: &Path) -> Option<PathBuf> {
    None
}

/// What a program wrote when it refused, in one line.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn refusal(said: &std::process::Output) -> String {
    let text = match said.stderr.is_empty() {
        true => String::from_utf8_lossy(&said.stdout),
        false => String::from_utf8_lossy(&said.stderr),
    };
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    line.unwrap_or("it gave no reason").to_owned()
}

/// Asks each of `ways` until one does it. A program that is not on this
/// machine is passed over; the first that refuses is why it failed.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn ask(ways: &[Vec<String>]) -> Result<(), String> {
    let mut why = None;
    for way in ways {
        let Some((program, args)) = way.split_first() else {
            continue;
        };
        match crate::host::command(program).args(args).output() {
            Ok(said) if said.status.success() => return Ok(()),
            Ok(said) => {
                why.get_or_insert_with(|| refusal(&said));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                why.get_or_insert_with(|| format!("{program} could not be started: {e}"));
            }
        }
    }
    let programs: Vec<&str> = ways
        .iter()
        .filter_map(|w| w.first())
        .map(|p| &**p)
        .collect();
    Err(why.unwrap_or_else(|| format!("none of {} is on this machine", programs.join(", "))))
}

/// Makes the disk `path` is on ready to be taken out. Meant for a
/// thread of its own: a disk that is still being written to takes its
/// time.
pub fn eject(path: &Path) -> Result<(), String> {
    let cannot = |why: String| {
        format!(
            "Could not eject {}: {why}. Close what uses it and try again",
            name_of(path)
        )
    };
    if crate::remote::is_inside(path) {
        return Err(format!(
            "{} is on a server ffss is signed in to, not on a disk that can be ejected",
            name_of(path)
        ));
    }
    if root(path).is_none() {
        return Err(format!(
            "{} is not on a disk that can be ejected: it is on a disk this computer runs from",
            name_of(path)
        ));
    }
    let_go(path).map_err(cannot)
}

#[cfg(target_os = "linux")]
fn let_go(path: &Path) -> Result<(), String> {
    let mounts = std::fs::read_to_string("/proc/mounts").map_err(|e| e.to_string())?;
    let plan = linux_plan(&mounts, path).ok_or("it is not mounted any more")?;
    ask(&plan.ways)?;
    // Switching it off is a courtesy: it is safe to pull out either way.
    if let Some(after) = &plan.after {
        let _ = ask(std::slice::from_ref(after));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn let_go(path: &Path) -> Result<(), String> {
    let root = root(path).ok_or("it is not mounted any more")?;
    let root = root.to_string_lossy().into_owned();
    let way = |verb: &str| vec!["diskutil".to_owned(), verb.to_owned(), root.clone()];
    // A share of another machine has no disk to eject, only a mount.
    ask(&[way("eject"), way("unmount")])
}

/// Explorer is asked to eject the drive, as its own menu does, and the
/// drive is looked at until its disk is gone.
#[cfg(windows)]
fn let_go(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;
    // Without a window of its own for the moment it runs.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let root = root(path).ok_or("it is not there any more")?;
    let drive = root.to_string_lossy().trim_end_matches('\\').to_owned();
    let script = format!(
        "(New-Object -ComObject Shell.Application).Namespace(17).ParseName('{drive}').InvokeVerb('Eject')"
    );
    let asked = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("PowerShell could not be started: {e}"))?;
    if !asked.status.success() {
        return Err(String::from_utf8_lossy(&asked.stderr).trim().to_owned());
    }
    // Explorer does not say how it went.
    for _ in 0..20 {
        if !root.exists() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err("Windows did not let it go".into())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn let_go(_path: &Path) -> Result<(), String> {
    Err("ffss does not know how this system ejects a disk".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_to_folders_of_one_disk_is_added_up() {
        let room = |path: &Path| {
            let (disk, free) = match path.to_str()? {
                "/a" | "/b" => ("1", 100),
                "/c" => ("2", 1000),
                _ => return None,
            };
            Some((disk.to_owned(), Space { total: 2000, free }))
        };
        let asks = [
            ("/a".into(), 60),
            ("/b".into(), 60),
            ("/c".into(), 60),
            ("/far".into(), 60),
        ];
        let short_of_room = short(&asks, room);
        let on_one = Some(Short {
            needs: 120,
            free: 100,
            folders: 2,
        });
        assert_eq!(short_of_room, [on_one, on_one, None, None]);
        // A move on one disk needs no room.
        let asks = [("/a".into(), 60), ("/b".into(), 0)];
        assert_eq!(short(&asks, room), [None, None]);
        assert!(disk_of(Path::new(env!("CARGO_MANIFEST_DIR"))).is_some());
    }

    const MOUNTS: &str = "\
proc /proc proc rw 0 0
/dev/nvme0n1p2 / ext4 rw 0 0
/dev/nvme0n1p1 /boot vfat rw 0 0
/dev/sdb1 /run/media/anna/USB\\040Stick vfat rw 0 0
/dev/sdc1 /mnt/backup ext4 rw 0 0
//nas/share /mnt/nas cifs rw 0 0
anna@nas:/srv /home/anna/nas fuse.sshfs rw 0 0
gvfsd-fuse /run/user/1000/gvfs fuse.gvfsd-fuse rw 0 0
";

    fn plan(path: &str) -> Option<Plan> {
        linux_plan(MOUNTS, Path::new(path))
    }

    fn lines(ways: &[Vec<String>]) -> Vec<String> {
        ways.iter().map(|way| way.join(" ")).collect()
    }

    #[test]
    fn a_disk_that_was_put_in_is_let_go_and_switched_off() {
        // From any folder of it.
        let plan = plan("/run/media/anna/USB Stick/photos/2026").unwrap();
        assert_eq!(plan.root, Path::new("/run/media/anna/USB Stick"));
        assert_eq!(
            lines(&plan.ways),
            [
                "udisksctl unmount -b /dev/sdb1",
                "umount /run/media/anna/USB Stick"
            ]
        );
        assert_eq!(
            plan.after.map(|after| after.join(" ")).as_deref(),
            Some("udisksctl power-off -b /dev/sdb1")
        );
    }

    #[test]
    fn a_disk_mounted_by_hand_is_let_go_and_stays_on() {
        let plan = plan("/mnt/backup").unwrap();
        assert_eq!(lines(&plan.ways)[0], "udisksctl unmount -b /dev/sdc1");
        assert_eq!(plan.after, None);
    }

    #[test]
    fn what_is_on_another_machine_is_let_go_by_what_mounted_it() {
        let nas = plan("/mnt/nas/films").unwrap();
        assert_eq!(nas.root, Path::new("/mnt/nas"));
        assert_eq!(
            lines(&nas.ways),
            ["umount /mnt/nas", "gio mount -u /mnt/nas"]
        );
        let ssh = plan("/home/anna/nas").unwrap();
        assert_eq!(lines(&ssh.ways)[0], "fusermount3 -u /home/anna/nas");
        // A share of gvfs is a folder of the one place gvfs is mounted.
        let share = plan("/run/user/1000/gvfs/smb-share:server=nas,share=photos/2026").unwrap();
        let root = "/run/user/1000/gvfs/smb-share:server=nas,share=photos";
        assert_eq!(share.root, Path::new(root));
        // Written as the system writes a path: on Windows, where this
        // plan is only tested, the last step is after a `\`.
        let written = share.root.display();
        assert_eq!(lines(&share.ways), [format!("gio mount -u {written}")]);
        assert_eq!(plan("/run/user/1000/gvfs"), None);
    }

    #[test]
    fn the_disks_the_system_runs_from_are_not_let_go() {
        for path in ["/", "/home/anna", "/boot", "/proc/1", "/mnt", "/media/none"] {
            assert_eq!(plan(path), None, "{path}");
        }
    }

    #[test]
    fn a_disk_says_how_much_room_it_has() {
        let dir = tempfile::tempdir().unwrap();
        let space = space(dir.path()).expect("the room of the disk of a temporary folder");
        assert!(space.free <= space.total);
        assert!(space.text().contains(" free of "));
        assert_eq!(super::space(&dir.path().join("gone")), None);
        // A folder of this machine's own disk is not offered to eject.
        assert_eq!(
            eject(Path::new("sftp://anna@nas.local/srv")).unwrap_err(),
            "srv is on a server ffss is signed in to, not on a disk that can be ejected"
        );
    }
}
