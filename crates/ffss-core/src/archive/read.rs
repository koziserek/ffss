//! Reading each kind of archive: what is in it, and the bytes of its
//! files.
//!
//! Every kind is read by a library written in Rust, so ffss needs nothing
//! installed to open any of them. Each kind has two things here: the list
//! of what is in it ([`items`]), and a walk over its files that hands the
//! bytes of the wanted ones to a [`Sink`] ([`each`]). A walk goes through
//! the archive once, in its own order: many kinds are packed as one run,
//! where a file can only be reached through the ones before it.
//!
//! ZIP, 7z and RAR archives can be locked with a password. A walk takes
//! a [`Lock`] with the password that is known, and notes there when the
//! archive wanted one, or another one.

use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::lock::Lock;
use super::{Format, Item, Pack};
use crate::list::Kind;

/// Takes the files of an archive as they are read.
pub(super) trait Sink {
    /// Whether the file at `path` is wanted. Its bytes follow if it is.
    fn begin(&mut self, path: &str) -> io::Result<bool>;
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// The file that began is complete.
    fn end(&mut self) -> io::Result<()>;
    /// Whether nothing more is wanted, so that the rest need not be read.
    fn done(&self) -> bool;
    /// The file that began could not be read, and `why`. True to go on
    /// with the files after it, which it has then noted; false when it
    /// was the taker itself that failed, or it has no use for the rest.
    fn failed(&mut self, _path: &str, _why: &str) -> bool {
        false
    }
}

/// A [`Sink`] as something to write to, for the libraries that ask for
/// one.
struct Into<'a>(&'a mut dyn Sink);

impl Write for Into<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes).map(|()| bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Hands what `from` reads to `sink`, as the file that began.
fn pour(from: &mut dyn Read, sink: &mut dyn Sink) -> io::Result<()> {
    let mut piece = vec![0u8; 256 * 1024];
    loop {
        match from.read(&mut piece) {
            Ok(0) => return sink.end(),
            Ok(n) => sink.write(&piece[..n])?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// A path as an archive names it, as the names on the way joined by `/`.
/// `None` for one that leads out of the archive, or names nothing.
pub(super) fn clean(raw: &str, backslash: bool) -> Option<String> {
    let raw = match backslash {
        true => raw.replace('\\', "/"),
        false => raw.to_owned(),
    };
    let mut parts = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn unix(seconds: u64) -> Option<SystemTime> {
    (seconds > 0).then(|| UNIX_EPOCH + Duration::from_secs(seconds))
}

/// A date and time of day that an archive holds as the clock showed it
/// where it was packed, taken as this machine's clock.
fn local(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> Option<SystemTime> {
    use chrono::TimeZone as _;
    let naive = chrono::NaiveDate::from_ymd_opt(y, mo, d)?.and_hms_opt(h, mi, s.min(59))?;
    let at = chrono::Local.from_local_datetime(&naive).earliest()?;
    u64::try_from(at.timestamp()).ok().and_then(unix)
}

fn open(file: &Path) -> Result<BufReader<File>, String> {
    File::open(file).map(BufReader::new).map_err(say)
}

/// What is packed with `pack` in `from`, unpacked as it is read.
pub(super) fn unpacked<'a>(from: impl Read + 'a, pack: Pack) -> Result<Box<dyn Read + 'a>, String> {
    Ok(match pack {
        Pack::Gz => Box::new(flate2::read::MultiGzDecoder::new(from)),
        Pack::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(from)),
        Pack::Xz => Box::new(lzma_rust2::XzReader::new(from, true)),
        Pack::Lzma => {
            Box::new(lzma_rust2::LzmaReader::new_mem_limit(from, u32::MAX, None).map_err(say)?)
        }
        Pack::Lzip => Box::new(lzma_rust2::LzipReader::new(from)),
        Pack::Zst => Box::new(ruzstd::decoding::StreamingDecoder::new(from).map_err(say)?),
        Pack::Lz4 => Box::new(lz4_flex::frame::FrameDecoder::new(from)),
    })
}

/// The name of the one file in a packed file: its own without the ending.
pub(super) fn packed_name(file: &Path) -> String {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = name.unwrap_or_default();
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_owned(),
        _ => format!("{name}.unpacked"),
    }
}

/// Collects the items of an archive as its files go by, without their
/// bytes.
struct Listed(Vec<Item>);

impl Listed {
    fn add(
        &mut self,
        path: Option<String>,
        kind: Kind,
        link: bool,
        size: Option<u64>,
        modified: Option<SystemTime>,
        mode: Option<u32>,
    ) {
        if let Some(path) = path {
            self.0.push(Item {
                path,
                kind,
                link,
                size: size.filter(|_| kind == Kind::File),
                modified,
                mode: mode.map(|m| m & 0o7777).filter(|m| m & 0o777 != 0),
            });
        }
    }
}

/// What a walk does with the files: lists them, or hands their bytes on.
enum Walk<'a> {
    List(Listed),
    /// The second is set for the kinds where a file that cannot be read
    /// does not stand in the way of the ones after it.
    Read(&'a mut dyn Sink, bool, &'a Lock),
}

impl Walk<'_> {
    /// Notes an item, or hands its bytes on when it is a file that is
    /// wanted. False once nothing more is wanted.
    #[allow(clippy::too_many_arguments)]
    fn item(
        &mut self,
        path: Option<String>,
        kind: Kind,
        link: bool,
        size: Option<u64>,
        modified: Option<SystemTime>,
        mode: Option<u32>,
        bytes: &mut dyn FnMut(&mut dyn Sink) -> Result<(), String>,
    ) -> Result<bool, String> {
        match self {
            Walk::List(listed) => listed.add(path, kind, link, size, modified, mode),
            Walk::Read(sink, apart, lock) => {
                if let Some(path) = path
                    && kind == Kind::File
                    && !link
                    && sink.begin(&path).map_err(say)?
                    && let Err(why) = bytes(*sink)
                    // Without the password the next file fails the same.
                    && (lock.refused() || !(*apart && sink.failed(&path, &why)))
                {
                    return Err(why);
                }
                if sink.done() {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn reads(&self) -> bool {
        matches!(self, Walk::Read(..))
    }
}

/// Everything in the archive `file`.
pub(super) fn items(file: &Path, format: Format, lock: &Lock) -> Result<Vec<Item>, String> {
    let mut walk = Walk::List(Listed(Vec::new()));
    go(file, format, &mut walk, lock)?;
    match walk {
        Walk::List(listed) => Ok(listed.0),
        Walk::Read(..) => unreachable!("a walk that lists"),
    }
}

/// Hands the files of the archive `file` that `sink` wants to it.
pub(super) fn each(
    file: &Path,
    format: Format,
    sink: &mut dyn Sink,
    lock: &Lock,
) -> Result<(), String> {
    // In these each file is packed on its own, or found by its place.
    let apart = matches!(
        format,
        Format::Zip | Format::Rar | Format::Xar | Format::Iso | Format::Cab
    );
    go(file, format, &mut Walk::Read(sink, apart, lock), lock)
}

/// Takes the first file that has bytes, and nothing of the others: what
/// a password is tried on.
#[derive(Default)]
struct FirstFile {
    bytes: bool,
    over: bool,
}

impl Sink for FirstFile {
    fn begin(&mut self, _path: &str) -> io::Result<bool> {
        Ok(true)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.bytes |= !bytes.is_empty();
        Ok(())
    }

    fn end(&mut self) -> io::Result<()> {
        self.over = self.bytes;
        Ok(())
    }

    fn done(&self) -> bool {
        self.over
    }
}

/// Tries the password of `lock` on the archive `file`: lists it, and
/// reads a file of it that is locked, to the end. The lock has noted it
/// when the password is not the right one.
pub(super) fn try_password(file: &Path, format: Format, lock: &Lock) -> Result<(), String> {
    let mut first = FirstFile::default();
    let read = items(file, format, lock)
        .and_then(|_| go(file, format, &mut Walk::Read(&mut first, false, lock), lock));
    // What a wrong password unpacks to is not what was packed, and each
    // kind says that in its own way. A ZIP archive tells the two apart.
    if read.is_err() && format != Format::Zip {
        lock.refuse();
    }
    read
}

fn go(file: &Path, format: Format, walk: &mut Walk, lock: &Lock) -> Result<(), String> {
    match format {
        Format::Zip => zip(file, walk, lock),
        Format::Tar(None) => tar(open(file)?, walk),
        Format::Tar(Some(pack)) => tar(unpacked(open(file)?, pack)?, walk),
        Format::Packed(pack) => {
            let name = packed_name(file);
            let mut from = unpacked(open(file)?, pack)?;
            let mut bytes = |sink: &mut dyn Sink| pour(&mut from, sink).map_err(say);
            walk.item(Some(name), Kind::File, false, None, None, None, &mut bytes)?;
            Ok(())
        }
        Format::SevenZ => seven_z(file, walk, lock),
        Format::Rar => rar(file, walk, lock),
        Format::Xar => xar(file, walk),
        Format::Iso => iso(file, walk),
        Format::Cab => cab(file, walk),
        Format::Lzh => lzh(file, walk),
        Format::Ar => ar(file, walk),
        Format::Cpio => cpio(file, walk),
    }
}

fn zip(file: &Path, walk: &mut Walk, lock: &Lock) -> Result<(), String> {
    use ::zip::result::ZipError;
    let mut archive = ::zip::ZipArchive::new(open(file)?).map_err(say)?;
    // A password is tried on the files it locks: the others say nothing
    // about it.
    let trying = lock.trying() && walk.reads();
    for i in 0..archive.len() {
        // What it is can be told without the password of a locked one.
        let (path, kind, link, size, modified, mode, locked) = {
            let entry = archive.by_index_raw(i).map_err(say)?;
            let path = entry.name().ok().and_then(|n| clean(&n, false));
            let kind = match entry.is_dir() {
                true => Kind::Folder,
                false => Kind::File,
            };
            let modified = entry.last_modified().and_then(|t| {
                local(
                    t.year().into(),
                    t.month().into(),
                    t.day().into(),
                    t.hour().into(),
                    t.minute().into(),
                    t.second().into(),
                )
            });
            let locked = entry.encrypted();
            (
                path,
                kind,
                entry.is_symlink(),
                entry.size(),
                modified,
                entry.unix_mode(),
                locked,
            )
        };
        if trying && (!locked || size == 0) {
            continue;
        }
        let mut bytes = |sink: &mut dyn Sink| {
            let mut entry = match (locked, lock.password()) {
                (false, _) => archive.by_index(i).map_err(say)?,
                (true, None) => return Err(lock.refuse()),
                (true, Some(password)) => (archive.by_index_decrypt(i, password.as_bytes()))
                    .map_err(|e| match e {
                        ZipError::InvalidPassword => lock.refuse(),
                        e => say(e),
                    })?,
            };
            pour(&mut entry, sink).map_err(|e| match trying {
                // The older lock of ZIP lets one wrong password in 256
                // through, and what it unpacks is not what was packed.
                true => lock.refuse(),
                false => say(e),
            })
        };
        if !walk.item(path, kind, link, Some(size), modified, mode, &mut bytes)? {
            break;
        }
    }
    Ok(())
}

fn tar(from: impl Read, walk: &mut Walk) -> Result<(), String> {
    let mut archive = ::tar::Archive::new(from);
    for entry in archive.entries().map_err(say)? {
        let mut entry = entry.map_err(say)?;
        let kind = entry.header().entry_type();
        // A note for the entries that follow is not one itself.
        if kind.is_pax_global_extensions() {
            continue;
        }
        let path = entry.path().ok();
        let path = path.and_then(|p| clean(&p.to_string_lossy(), false));
        let link = kind.is_symlink() || kind.is_hard_link();
        let what = match (kind.is_dir(), kind.is_file() || link) {
            (true, _) => Kind::Folder,
            (false, true) => Kind::File,
            (false, false) => Kind::Other,
        };
        let size = entry.size();
        let modified = entry.header().mtime().ok().and_then(unix);
        let mode = entry.header().mode().ok();
        let mut bytes = |sink: &mut dyn Sink| pour(&mut entry, sink).map_err(say);
        if !walk.item(path, what, link, Some(size), modified, mode, &mut bytes)? {
            break;
        }
    }
    Ok(())
}

/// What the 7z library says, with a note in `lock` when it is about the
/// password.
pub(super) fn seven_z_said(e: sevenz_rust2::Error, lock: &Lock) -> String {
    match e {
        sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_) => {
            lock.refuse()
        }
        e => say(e),
    }
}

/// The password of `lock` as the 7z library takes it.
pub(super) fn seven_z_password(lock: &Lock) -> sevenz_rust2::Password {
    match lock.password() {
        Some(password) => password.into(),
        None => sevenz_rust2::Password::empty(),
    }
}

fn seven_z(file: &Path, walk: &mut Walk, lock: &Lock) -> Result<(), String> {
    use sevenz_rust2::ArchiveReader;
    let locked = |e: sevenz_rust2::Error| seven_z_said(e, lock);
    let mut archive = ArchiveReader::open(file, seven_z_password(lock)).map_err(locked)?;
    let describe = |entry: &sevenz_rust2::ArchiveEntry| {
        let kind = match entry.is_directory() {
            true => Kind::Folder,
            false => Kind::File,
        };
        let modified = (entry.has_last_modified_date)
            .then(|| SystemTime::from(entry.last_modified_date))
            .filter(|t| *t > UNIX_EPOCH);
        // 7-Zip on Unix keeps the mode in the high half of the
        // attributes, and says so with the bit 0x8000.
        let attributes = entry.windows_attributes();
        let mode =
            (entry.has_windows_attributes && attributes & 0x8000 != 0).then_some(attributes >> 16);
        (
            clean(entry.name(), true),
            kind,
            entry.size(),
            modified,
            mode,
        )
    };
    if !walk.reads() {
        for entry in &archive.archive().files {
            let (path, kind, size, modified, mode) = describe(entry);
            walk.item(path, kind, false, Some(size), modified, mode, &mut |_| {
                Ok(())
            })?;
        }
        return Ok(());
    }
    let mut failed = None;
    let read = archive.for_each_entries(|entry, from| {
        let (path, kind, size, modified, mode) = describe(entry);
        let mut bytes = |sink: &mut dyn Sink| pour(from, sink).map_err(say);
        match walk.item(path, kind, false, Some(size), modified, mode, &mut bytes) {
            Ok(on) => Ok(on),
            Err(e) => {
                failed = Some(e);
                Ok(false)
            }
        }
    });
    match failed {
        Some(e) => Err(e),
        None => read.map_err(locked),
    }
}

fn rar(file: &Path, walk: &mut Walk, lock: &Lock) -> Result<(), String> {
    use rar_rs::ErrorCode;
    let mut options = rar_rs::OpenOptions::new();
    if let Some(password) = lock.password() {
        options = options.password(password);
    }
    let locked = |e: rar_rs::RarError| match e.code() {
        ErrorCode::Encrypted | ErrorCode::WrongPassword => lock.refuse(),
        _ => say(e),
    };
    let mut archive = rar_rs::ArchiveReader::open_with(file, options).map_err(locked)?;
    let all: Vec<_> = (archive.entries())
        .map(|entry| {
            let kind = match entry.is_dir() {
                true => Kind::Folder,
                false => Kind::File,
            };
            let modified = unix(entry.mtime().into());
            let path = clean(entry.name(), true);
            // Made on Unix, the attributes are the mode: RAR 5 keeps it as
            // it is, and the older kinds are read with it in the high half.
            let attributes = entry.attributes();
            let mode = match attributes > 0xFFFF {
                true => attributes >> 16,
                false => attributes,
            };
            let mode = (entry.host_os() == 1).then_some(mode as u32);
            (entry.id(), path, kind, entry.size(), modified, mode)
        })
        .collect();
    for (id, path, kind, size, modified, mode) in all {
        let mut bytes = |sink: &mut dyn Sink| {
            (archive.copy_entry_to(id, &mut Into(sink))).map_err(locked)?;
            sink.end().map_err(say)
        };
        if !walk.item(path, kind, false, Some(size), modified, mode, &mut bytes)? {
            break;
        }
    }
    Ok(())
}

fn xar(file: &Path, walk: &mut Walk) -> Result<(), String> {
    let (mut archive, all) = super::xar::Xar::open(File::open(file).map_err(say)?).map_err(say)?;
    for record in all {
        let kind = match record.folder {
            true => Kind::Folder,
            false => Kind::File,
        };
        let mut bytes = |sink: &mut dyn Sink| {
            (archive.read(&record, &mut |piece| sink.write(piece)))
                .and_then(|()| sink.end())
                .map_err(say)
        };
        let path = clean(&record.path, false);
        let (size, modified, mode) = (record.size, record.modified, record.mode);
        if !walk.item(
            path,
            kind,
            record.link,
            Some(size),
            modified,
            mode,
            &mut bytes,
        )? {
            break;
        }
    }
    Ok(())
}

fn iso(file: &Path, walk: &mut Walk) -> Result<(), String> {
    let mut disc = super::iso::Disc::open(File::open(file).map_err(say)?).map_err(say)?;
    for record in disc.records().map_err(say)? {
        let kind = match record.folder {
            true => Kind::Folder,
            false => Kind::File,
        };
        let mut bytes = |sink: &mut dyn Sink| {
            disc.read(&record, &mut |piece| sink.write(piece))
                .and_then(|()| sink.end())
                .map_err(say)
        };
        let path = clean(&record.path, false);
        let (size, modified, mode) = (record.size(), record.modified, record.mode);
        if !walk.item(
            path,
            kind,
            record.link,
            Some(size),
            modified,
            mode,
            &mut bytes,
        )? {
            break;
        }
    }
    Ok(())
}

fn cab(file: &Path, walk: &mut Walk) -> Result<(), String> {
    let mut cabinet = ::cab::Cabinet::new(open(file)?).map_err(say)?;
    let mut all = Vec::new();
    for folder in cabinet.folder_entries() {
        for entry in folder.file_entries() {
            let modified = entry.datetime().and_then(|t| {
                local(
                    t.year(),
                    t.month() as u32,
                    t.day().into(),
                    t.hour().into(),
                    t.minute().into(),
                    t.second().into(),
                )
            });
            let size = u64::from(entry.uncompressed_size());
            all.push((entry.name().to_owned(), size, modified));
        }
    }
    for (name, size, modified) in all {
        let mut bytes = |sink: &mut dyn Sink| {
            let mut from = cabinet.read_file(&name).map_err(say)?;
            pour(&mut from, sink).map_err(say)
        };
        let path = clean(&name, true);
        if !walk.item(
            path,
            Kind::File,
            false,
            Some(size),
            modified,
            None,
            &mut bytes,
        )? {
            break;
        }
    }
    Ok(())
}

fn lzh(file: &Path, walk: &mut Walk) -> Result<(), String> {
    let mut archive = delharc::parse_file(file).map_err(say)?;
    loop {
        let header = archive.header();
        let path = clean(&header.parse_pathname_to_str(), true);
        let kind = match header.is_directory() {
            true => Kind::Folder,
            false => Kind::File,
        };
        let size = header.original_size;
        let modified = (header.parse_last_modified().to_utc())
            .and_then(|t| u64::try_from(t.timestamp()).ok())
            .and_then(unix);
        // Only an archive made on Unix keeps the mode as Unix has it.
        let mode = (matches!(header.parse_os_type(), Ok(delharc::OsType::Unix)))
            .then(|| header.parse_unix_permissions())
            .flatten()
            .map(|p| u32::from(p.bits()));
        let readable = archive.is_decoder_supported();
        let mut bytes = |sink: &mut dyn Sink| match readable {
            true => pour(&mut archive, sink).map_err(say),
            false => Err("it is packed in a way ffss cannot unpack".to_owned()),
        };
        if !walk.item(path, kind, false, Some(size), modified, mode, &mut bytes)? {
            break;
        }
        if !archive.next_file().map_err(say)? {
            break;
        }
    }
    Ok(())
}

fn ar(file: &Path, walk: &mut Walk) -> Result<(), String> {
    let mut archive = ::ar::Archive::new(open(file)?);
    while let Some(entry) = archive.next_entry() {
        let mut entry = entry.map_err(say)?;
        let header = entry.header();
        let name = String::from_utf8_lossy(header.identifier()).into_owned();
        let (size, modified, mode) = (header.size(), unix(header.mtime()), header.mode());
        let mut bytes = |sink: &mut dyn Sink| pour(&mut entry, sink).map_err(say);
        let path = clean(&name, false);
        if !walk.item(
            path,
            Kind::File,
            false,
            Some(size),
            modified,
            Some(mode),
            &mut bytes,
        )? {
            break;
        }
    }
    Ok(())
}

fn cpio(file: &Path, walk: &mut Walk) -> Result<(), String> {
    let mut from = open(file)?;
    loop {
        let mut reader = ::cpio::NewcReader::new(from).map_err(say)?;
        let entry = reader.entry();
        if entry.is_trailer() {
            break;
        }
        // The kind is in the high bits of the mode, as on a Unix disk.
        let (kind, link) = match entry.mode() & 0o170000 {
            0o040000 => (Kind::Folder, false),
            0o100000 => (Kind::File, false),
            0o120000 => (Kind::File, true),
            _ => (Kind::Other, false),
        };
        let path = clean(entry.name(), false);
        let size = u64::from(entry.file_size());
        let modified = unix(entry.mtime().into());
        let mode = Some(entry.mode());
        let mut bytes = |sink: &mut dyn Sink| pour(&mut reader, sink).map_err(say);
        let on = walk.item(path, kind, link, Some(size), modified, mode, &mut bytes)?;
        if !on {
            break;
        }
        from = reader.finish().map_err(say)?;
    }
    Ok(())
}
