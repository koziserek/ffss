//! Changing a ZIP archive.
//!
//! Every change is one [`Edit`]: what goes out, what gets another name,
//! what comes in from the disk. The archive is written anew into a file
//! beside it, and that file takes its place once it is complete. What
//! stays in the archive is copied as it is packed, without unpacking it.
//! So a change that fails or is stopped leaves the archive untouched,
//! and a change costs the time to copy the archive once.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use ::zip::write::SimpleFileOptions;
use ::zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use super::below;
use super::read::clean;
use crate::ops::Progress;

/// One change to a ZIP archive. Paths in the archive are the names on
/// the way, joined by `/`.
#[derive(Debug, Default)]
pub(crate) struct Edit {
    /// These go out, with all that is in them.
    pub remove: Vec<String>,
    /// These get another path, with all that is in them.
    pub rename: Vec<(String, String)>,
    /// These files and folders of the disk come in at these paths. A file
    /// takes the place of the file there; a folder is put into the
    /// folder there.
    pub add: Vec<(PathBuf, String)>,
    /// New folders with nothing in them.
    pub folders: Vec<String>,
}

fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Makes a ZIP archive with nothing in it at `file`.
pub fn create(file: &Path) -> Result<(), String> {
    let made = fs::File::create_new(file).map_err(say)?;
    ZipWriter::new(made).finish().map_err(say)?;
    Ok(())
}

/// One thing of the disk that comes in.
struct Coming {
    from: PathBuf,
    to: String,
    folder: bool,
    len: u64,
}

/// Lists `from` and all that is in it, as it comes in at `to`.
fn coming(from: &Path, to: &str, all: &mut Vec<Coming>) -> Result<(), String> {
    let failed = |e: io::Error| format!("{} could not be read: {e}", from.display());
    // What a link leads to comes in: an archive holds no links to the
    // disk it was made on.
    let meta = fs::metadata(from).map_err(failed)?;
    all.push(Coming {
        from: from.to_owned(),
        to: to.to_owned(),
        folder: meta.is_dir(),
        len: meta.len(),
    });
    if meta.is_dir() {
        let mut inside: Vec<_> = (fs::read_dir(from).map_err(failed)?)
            .collect::<io::Result<_>>()
            .map_err(failed)?;
        inside.sort_by_key(|e| e.file_name());
        for entry in inside {
            let name = entry.file_name().to_string_lossy().into_owned();
            coming(&entry.path(), &format!("{to}/{name}"), all)?;
        }
    }
    Ok(())
}

/// When a file of the disk was changed, as a ZIP archive notes it: by
/// the clock of this machine.
fn noted(meta: &fs::Metadata) -> Option<DateTime> {
    use chrono::{Datelike as _, Timelike as _};
    let at: chrono::DateTime<chrono::Local> = meta.modified().ok()?.into();
    DateTime::from_date_and_time(
        u16::try_from(at.year()).ok()?,
        at.month() as u8,
        at.day() as u8,
        at.hour() as u8,
        at.minute() as u8,
        at.second() as u8,
    )
    .ok()
}

fn options(meta: &fs::Metadata) -> SimpleFileOptions {
    let mut options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(meta.len() >= u32::MAX as u64);
    if let Some(at) = noted(meta) {
        options = options.last_modified_time(at);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        options = options.unix_permissions(meta.permissions().mode() & 0o7777);
    }
    options
}

/// A file beside `file` that is not there yet, for the new archive.
fn beside(file: &Path) -> PathBuf {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = name.unwrap_or_default();
    (1..)
        .map(|n| file.with_file_name(format!(".{name}.ffss-{}-{n}", std::process::id())))
        .find(|p| fs::symlink_metadata(p).is_err())
        .expect("a name that is free")
}

/// Carries out `edit` on the ZIP archive `file`. False when it was asked
/// to stop: then the archive is as it was.
pub(crate) fn edit(file: &Path, edit: &Edit, progress: &Progress) -> Result<bool, String> {
    let mut all = Vec::new();
    for (from, to) in &edit.add {
        coming(from, to, &mut all)?;
    }
    let bytes: u64 = all.iter().map(|c| c.len).sum();
    progress.bytes_total.fetch_add(bytes, Relaxed);
    // A file that comes in takes the place of the one at its path.
    let replaced: HashSet<&str> = (all.iter())
        .filter(|c| !c.folder)
        .map(|c| c.to.as_str())
        .collect();
    let new_path = |path: &str| {
        (edit.rename.iter())
            .find(|(from, _)| below(path, from))
            .map(|(from, to)| format!("{to}{}", &path[from.len()..]))
    };

    let mut old =
        ZipArchive::new(BufReader::new(fs::File::open(file).map_err(say)?)).map_err(say)?;
    let temp = beside(file);
    let made = fs::File::create_new(&temp)
        .map_err(|e| format!("the folder it is in cannot be written to ({e})"))?;
    let result = (|| -> Result<bool, String> {
        let mut new = ZipWriter::new(BufWriter::new(made));
        // The folders the new archive lists, so that none is listed twice.
        let mut folders: HashSet<String> = HashSet::new();
        // Where a file of the same path is, to say so before it is
        // replaced by a folder.
        let mut kinds: HashMap<String, bool> = HashMap::new();
        for i in 0..old.len() {
            if progress.stopped() {
                return Ok(false);
            }
            let entry = old.by_index_raw(i).map_err(say)?;
            let folder = entry.is_dir();
            // A name that cannot be read as a path stays as it is.
            let Some(path) = entry.name().ok().and_then(|n| clean(&n, false)) else {
                new.raw_copy_file(entry).map_err(say)?;
                continue;
            };
            if edit.remove.iter().any(|gone| below(&path, gone)) {
                continue;
            }
            let path = match new_path(&path) {
                Some(to) => to,
                None => path.clone(),
            };
            if !folder && replaced.contains(path.as_str()) {
                continue;
            }
            if folder && !folders.insert(path.clone()) {
                continue;
            }
            kinds.insert(path.clone(), folder);
            let name = match folder {
                true => format!("{path}/"),
                false => path,
            };
            match entry.name().is_ok_and(|n| *n == *name) {
                true => new.raw_copy_file(entry).map_err(say)?,
                false => new.raw_copy_file_rename(entry, name).map_err(say)?,
            }
        }
        let plain = SimpleFileOptions::default();
        for path in &edit.folders {
            if folders.insert(path.clone()) {
                new.add_directory(format!("{path}/"), plain).map_err(say)?;
            }
        }
        let mut piece = vec![0u8; 256 * 1024];
        for coming in &all {
            if progress.stopped() {
                return Ok(false);
            }
            progress.set_now(&coming.from);
            let failed = |e: &dyn std::fmt::Display| {
                format!("{} could not be put in: {e}", coming.from.display())
            };
            match (coming.folder, kinds.get(&coming.to)) {
                (true, Some(false)) => {
                    return Err(failed(&"a file with that name is in the archive"));
                }
                (false, Some(true)) => {
                    return Err(failed(&"a folder with that name is in the archive"));
                }
                _ => {}
            }
            let meta = fs::metadata(&coming.from).map_err(|e| failed(&e))?;
            if coming.folder {
                if folders.insert(coming.to.clone()) {
                    let options = options(&meta).compression_method(CompressionMethod::Stored);
                    (new.add_directory(format!("{}/", coming.to), options))
                        .map_err(|e| failed(&e))?;
                }
                continue;
            }
            let mut from = fs::File::open(&coming.from).map_err(|e| failed(&e))?;
            (new.start_file(coming.to.as_str(), options(&meta))).map_err(|e| failed(&e))?;
            loop {
                if progress.stopped() {
                    return Ok(false);
                }
                match from.read(&mut piece) {
                    Ok(0) => break,
                    Ok(n) => {
                        new.write_all(&piece[..n]).map_err(|e| failed(&e))?;
                        progress.bytes.fetch_add(n as u64, Relaxed);
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(failed(&e)),
                }
            }
        }
        let mut made = new.finish().map_err(say)?;
        made.flush().map_err(say)?;
        Ok(true)
    })();
    drop(old);
    match result {
        Ok(true) => {
            // The new archive may be used as the old one could.
            if let Ok(meta) = fs::metadata(file) {
                let _ = fs::set_permissions(&temp, meta.permissions());
            }
            fs::rename(&temp, file).map_err(|e| {
                let _ = fs::remove_file(&temp);
                say(e)
            })?;
            Ok(true)
        }
        other => {
            let _ = fs::remove_file(&temp);
            other
        }
    }
}
