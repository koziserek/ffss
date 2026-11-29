//! Changing a ZIP archive.
//!
//! What stays in the archive is copied as it is packed, without
//! unpacking it. So a change costs the time to copy the archive once,
//! and what is locked with a password stays locked without the password
//! being asked for.
//!
//! A file that comes into an archive that has locked files in it is
//! locked too, with the same password, which has to be known then. It
//! is locked with AES, which Windows' own unpacker does not open: the
//! older lock of ZIP is too weak to be worth writing.

use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

use ::zip::write::SimpleFileOptions;
use ::zip::{AesMode, CompressionMethod, DateTime, ZipArchive, ZipWriter};

use super::edit::{Edit, Out, Plan, bring_in, in_place, say};
use super::lock::Lock;
use super::read::clean;
use crate::ops::Progress;

/// Makes a ZIP archive with nothing in it at `file`.
pub(super) fn create(file: &Path) -> Result<(), String> {
    let made = fs::File::create_new(file).map_err(say)?;
    ZipWriter::new(made).finish().map_err(say)?;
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

/// The new archive as it is written, and the password its new files are
/// locked with.
struct Writing<'a> {
    new: ZipWriter<BufWriter<fs::File>>,
    password: Option<&'a str>,
}

impl Out for Writing<'_> {
    fn folder(&mut self, path: &str, from: Option<&Path>) -> Result<(), String> {
        let options = match from {
            Some(from) => options(&fs::metadata(from).map_err(say)?)
                .compression_method(CompressionMethod::Stored),
            None => SimpleFileOptions::default(),
        };
        (self.new.add_directory(format!("{path}/"), options)).map_err(say)
    }

    fn file(&mut self, path: &str, from: &Path, bytes: &mut dyn Read) -> Result<(), String> {
        let mut options = options(&fs::metadata(from).map_err(say)?);
        if let Some(password) = self.password {
            options = options.with_aes_encryption(AesMode::Aes256, password);
        }
        self.new.start_file(path, options).map_err(say)?;
        let mut piece = vec![0u8; 256 * 1024];
        loop {
            match bytes.read(&mut piece) {
                Ok(0) => return Ok(()),
                Ok(n) => self.new.write_all(&piece[..n]).map_err(say)?,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(say(e)),
            }
        }
    }
}

/// Carries out `edit` on the ZIP archive `file`. False when it was asked
/// to stop: then the archive is as it was.
pub(super) fn edit(
    file: &Path,
    edit: &Edit,
    lock: &Lock,
    progress: &Progress,
) -> Result<bool, String> {
    let mut plan = Plan::new(edit, progress)?;
    let mut old =
        ZipArchive::new(BufReader::new(fs::File::open(file).map_err(say)?)).map_err(say)?;
    // What comes into an archive with locked files is locked as they are.
    // So is what comes into one that is being made with a password.
    let locked = lock.new_and_locked()
        || (0..old.len()).any(|i| old.by_index_data(i).is_ok_and(|e| e.encrypted()));
    let password = match (locked && plan.brings_files(), lock.password()) {
        (false, _) => None,
        (true, Some(password)) => Some(password),
        (true, None) => return Err(lock.refuse()),
    };
    in_place(file, move |made| {
        let mut new = ZipWriter::new(BufWriter::new(made));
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
            let Some(path) = plan.stays(&path, folder) else {
                continue;
            };
            let name = match folder {
                true => format!("{path}/"),
                false => path,
            };
            match entry.name().is_ok_and(|n| *n == *name) {
                true => new.raw_copy_file(entry).map_err(say)?,
                false => new.raw_copy_file_rename(entry, name).map_err(say)?,
            }
        }
        let mut writing = Writing { new, password };
        if !bring_in(&mut plan, &mut writing, progress)? {
            return Ok(false);
        }
        let mut made = writing.new.finish().map_err(say)?;
        made.flush().map_err(say)?;
        Ok(true)
    })
}
