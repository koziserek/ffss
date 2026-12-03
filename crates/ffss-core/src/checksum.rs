//! Checksums of files: made, to note them down or hand them on, and
//! checked against a file that lists them, as the programs `sha256sum`
//! and `md5sum` write it (`hash  name` on each line) or as BSD writes it
//! (`SHA256 (name) = hash`).
//!
//! A file is read in pieces, beside the window, and a reading can be
//! stopped. The kind of checksum of a list is told by the ending of its
//! name (`.sha256`, `SHA256SUMS`) or else by the length of its hashes.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU64};

use sha2::Digest as _;

/// A kind of checksum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Algo {
    #[default]
    Sha256,
    Sha512,
    Sha1,
    Md5,
    Crc32,
}

impl Algo {
    pub const ALL: [Algo; 5] = [
        Algo::Sha256,
        Algo::Sha512,
        Algo::Sha1,
        Algo::Md5,
        Algo::Crc32,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Algo::Sha256 => "SHA-256",
            Algo::Sha512 => "SHA-512",
            Algo::Sha1 => "SHA-1",
            Algo::Md5 => "MD5",
            Algo::Crc32 => "CRC32",
        }
    }

    /// The ending of a file that lists checksums of this kind.
    pub fn ending(self) -> &'static str {
        match self {
            Algo::Sha256 => "sha256",
            Algo::Sha512 => "sha512",
            Algo::Sha1 => "sha1",
            Algo::Md5 => "md5",
            Algo::Crc32 => "sfv",
        }
    }

    /// The name of a file that lists the checksums of many files.
    pub fn list_name(self) -> &'static str {
        match self {
            Algo::Sha256 => "SHA256SUMS",
            Algo::Sha512 => "SHA512SUMS",
            Algo::Sha1 => "SHA1SUMS",
            Algo::Md5 => "MD5SUMS",
            Algo::Crc32 => "CRC32SUMS",
        }
    }

    /// How many hex digits a checksum of this kind has.
    fn digits(self) -> usize {
        match self {
            Algo::Sha256 => 64,
            Algo::Sha512 => 128,
            Algo::Sha1 => 40,
            Algo::Md5 => 32,
            Algo::Crc32 => 8,
        }
    }

    /// The word BSD writes for it.
    fn bsd(self) -> &'static str {
        match self {
            Algo::Sha256 => "SHA256",
            Algo::Sha512 => "SHA512",
            Algo::Sha1 => "SHA1",
            Algo::Md5 => "MD5",
            Algo::Crc32 => "CRC32",
        }
    }
}

/// How far a reading is, and a way to stop it.
#[derive(Debug, Default)]
pub struct Progress {
    pub stop: AtomicBool,
    /// The bytes read so far.
    pub bytes: AtomicU64,
    /// The files done so far.
    pub files: AtomicU64,
}

enum Hasher {
    Sha256(sha2::Sha256),
    Sha512(sha2::Sha512),
    Sha1(sha1::Sha1),
    Md5(md5::Context),
    Crc32(crc32fast::Hasher),
}

impl Hasher {
    fn new(algo: Algo) -> Hasher {
        match algo {
            Algo::Sha256 => Hasher::Sha256(sha2::Sha256::new()),
            Algo::Sha512 => Hasher::Sha512(sha2::Sha512::new()),
            Algo::Sha1 => Hasher::Sha1(sha1::Sha1::new()),
            Algo::Md5 => Hasher::Md5(md5::Context::new()),
            Algo::Crc32 => Hasher::Crc32(crc32fast::Hasher::new()),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Hasher::Sha256(h) => h.update(bytes),
            Hasher::Sha512(h) => h.update(bytes),
            Hasher::Sha1(h) => h.update(bytes),
            Hasher::Md5(h) => h.consume(bytes),
            Hasher::Crc32(h) => h.update(bytes),
        }
    }

    fn hex(self) -> String {
        let bytes: Vec<u8> = match self {
            Hasher::Sha256(h) => h.finalize().to_vec(),
            Hasher::Sha512(h) => h.finalize().to_vec(),
            Hasher::Sha1(h) => h.finalize().to_vec(),
            Hasher::Md5(h) => h.finalize().0.to_vec(),
            Hasher::Crc32(h) => h.finalize().to_be_bytes().to_vec(),
        };
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// The checksum of the bytes, as small hex digits.
pub fn of_bytes(bytes: &[u8], algo: Algo) -> String {
    let mut hasher = Hasher::new(algo);
    hasher.update(bytes);
    hasher.hex()
}

/// The checksum of the file at `path`, as small hex digits.
pub fn of_file(path: &Path, algo: Algo, progress: &Progress) -> Result<String, String> {
    if crate::remote::is_inside(path) || crate::archive::is_inside(path) {
        return Err(format!(
            "{} is not on this machine's disk: copy it here to make its checksum",
            path.display()
        ));
    }
    let wrong = |e: std::io::Error| format!("Could not read {}: {e}", path.display());
    let mut file = std::fs::File::open(path).map_err(wrong)?;
    if file.metadata().map_err(wrong)?.is_dir() {
        return Err(format!(
            "{} is a folder: checksums are made of files",
            path.display()
        ));
    }
    let mut hasher = Hasher::new(algo);
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if progress.stop.load(Relaxed) {
            return Err("Stopped".into());
        }
        let n = file.read(&mut buf).map_err(wrong)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        progress.bytes.fetch_add(n as u64, Relaxed);
    }
    progress.files.fetch_add(1, Relaxed);
    Ok(hasher.hex())
}

/// The lines of a list of checksums, as `sha256sum` writes them: each
/// hash, two spaces and the name.
pub fn list(sums: &[(String, String)]) -> String {
    sums.iter()
        .map(|(hash, name)| format!("{hash}  {name}\n"))
        .collect()
}

/// A line of a list of checksums: the hash and the name, and the kind
/// when the line says it.
fn line(text: &str) -> Option<(String, String, Option<Algo>)> {
    let text = text.trim_end_matches(['\r', '\n']);
    if text.trim().is_empty() || text.starts_with('#') || text.starts_with(';') {
        return None;
    }
    // BSD: SHA256 (name) = hash
    for algo in Algo::ALL {
        if let Some(rest) = text
            .strip_prefix(algo.bsd())
            .and_then(|r| r.strip_prefix(" ("))
            && let Some((name, hash)) = rest.rsplit_once(") = ")
        {
            return Some((hash.trim().to_lowercase(), name.to_owned(), Some(algo)));
        }
    }
    // An SFV file: name, a space, the CRC32 at the end.
    if let Some((name, hash)) = text.rsplit_once(' ')
        && hash.len() == 8
        && hash.chars().all(|c| c.is_ascii_hexdigit())
        && !name.trim().is_empty()
        && !(name.len() >= 8
            && name[..8].chars().all(|c| c.is_ascii_hexdigit())
            && name[8..].starts_with(' '))
    {
        return Some((
            hash.to_lowercase(),
            name.trim().to_owned(),
            Some(Algo::Crc32),
        ));
    }
    // GNU: hash, a space, a space or a star, the name.
    let (hash, rest) = text.split_once(' ')?;
    let name = rest.strip_prefix([' ', '*']).unwrap_or(rest);
    if hash.is_empty() || !hash.chars().all(|c| c.is_ascii_hexdigit()) || name.is_empty() {
        return None;
    }
    Some((hash.to_lowercase(), name.to_owned(), None))
}

/// The kind of checksum a list at `path` holds, by its name, or else by
/// the length of `hash`.
pub fn algo_of(path: &Path, hash: &str) -> Option<Algo> {
    let name = (path.file_name())
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    for algo in Algo::ALL {
        if name.ends_with(&format!(".{}", algo.ending()))
            || name.starts_with(&algo.list_name().to_lowercase())
            || name.starts_with(algo.ending())
        {
            return Some(algo);
        }
    }
    Algo::ALL
        .into_iter()
        .find(|algo| algo.digits() == hash.len())
}

/// Whether the file at `path` lists checksums, by its name.
pub fn is_list(path: &Path) -> bool {
    let name = (path.file_name())
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    Algo::ALL.into_iter().any(|algo| {
        name.ends_with(&format!(".{}", algo.ending()))
            || name.ends_with("sums")
            || name.ends_with(".sums")
    })
}

/// How one file of a list held against its checksum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub name: String,
    /// `Ok(true)` when the file has the checksum the list says.
    pub went: Result<bool, String>,
}

/// Reads the list of checksums at `list`, and holds each file it names
/// (beside it, when the name is not a whole path) against its checksum.
/// `each` is told how each went, as it goes.
pub fn check(
    list: &Path,
    progress: &Progress,
    mut each: impl FnMut(Checked),
) -> Result<(), String> {
    let text = std::fs::read_to_string(list)
        .map_err(|e| format!("Could not read {}: {e}", list.display()))?;
    let dir = list.parent().unwrap_or(Path::new("."));
    let lines: Vec<_> = text.lines().filter_map(line).collect();
    if lines.is_empty() {
        return Err(format!(
            "{} lists no checksums that ffss knows",
            list.display()
        ));
    }
    for (hash, name, said) in lines {
        if progress.stop.load(Relaxed) {
            return Err("Stopped".into());
        }
        let went = match said.or_else(|| algo_of(list, &hash)) {
            None => Err(format!(
                "A checksum of {} hex digits is of no kind that ffss knows",
                hash.len()
            )),
            Some(algo) => {
                let path: PathBuf = match Path::new(&name).is_absolute() {
                    true => PathBuf::from(&name),
                    false => dir.join(&name),
                };
                of_file(&path, algo, progress).map(|found| found == hash)
            }
        };
        each(Checked { name, went });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_checksums_of_a_text() {
        let abc = b"abc";
        assert_eq!(
            of_bytes(abc, Algo::Sha256),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            of_bytes(abc, Algo::Sha1),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(of_bytes(abc, Algo::Md5), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(of_bytes(abc, Algo::Crc32), "352441c2");
        assert_eq!(of_bytes(abc, Algo::Sha512).len(), 128);
    }

    #[test]
    fn reads_the_lines_of_gnu_bsd_and_sfv() {
        let hash = "900150983cd24fb0d6963f7d28e17f72";
        assert_eq!(
            line(&format!("{hash}  a b.txt")),
            Some((hash.into(), "a b.txt".into(), None))
        );
        assert_eq!(
            line(&format!("{hash} *bin.iso")),
            Some((hash.into(), "bin.iso".into(), None))
        );
        assert_eq!(
            line(&format!("MD5 (x.txt) = {}", hash.to_uppercase())),
            Some((hash.into(), "x.txt".into(), Some(Algo::Md5)))
        );
        assert_eq!(
            line("song one.mp3 352441C2"),
            Some(("352441c2".into(), "song one.mp3".into(), Some(Algo::Crc32)))
        );
        assert_eq!(line("; made by a program"), None);
        assert_eq!(line(""), None);
        assert_eq!(algo_of(Path::new("/x/SHA256SUMS"), ""), Some(Algo::Sha256));
        assert_eq!(algo_of(Path::new("/x/a.iso.md5"), ""), Some(Algo::Md5));
        assert_eq!(
            algo_of(Path::new("/x/list.txt"), &"0".repeat(40)),
            Some(Algo::Sha1)
        );
        assert!(is_list(Path::new("/x/SHA256SUMS")) && is_list(Path::new("a.sha256")));
        assert!(!is_list(Path::new("a.txt")));
    }

    #[test]
    fn makes_a_list_and_checks_the_files_against_it() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::fs::write(at.join("a.txt"), "abc").unwrap();
        std::fs::write(at.join("b.txt"), "changed").unwrap();
        let progress = Progress::default();
        let a = of_file(&at.join("a.txt"), Algo::Sha256, &progress).unwrap();
        let sums = vec![
            (a, "a.txt".to_owned()),
            (of_bytes(b"before", Algo::Sha256), "b.txt".to_owned()),
            (of_bytes(b"x", Algo::Sha256), "gone.txt".to_owned()),
        ];
        std::fs::write(at.join("SHA256SUMS"), list(&sums)).unwrap();
        let mut found = Vec::new();
        check(&at.join("SHA256SUMS"), &progress, |c| found.push(c)).unwrap();
        assert_eq!(found[0].went, Ok(true));
        assert_eq!(found[1].went, Ok(false));
        assert!(found[2].went.is_err());
        assert!(of_file(at, Algo::Md5, &progress).is_err());
    }
}
