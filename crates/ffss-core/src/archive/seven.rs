//! Changing a 7z archive.
//!
//! The files of a 7z archive are often packed together as one run, so
//! nothing of it can be copied as it is: a change unpacks every file
//! that stays and packs it again into the new archive, each file on its
//! own. That takes as long as packing the archive did, and an archive
//! that was packed as one run grows somewhat.
//!
//! An archive that is locked with a password is written locked again,
//! with the same password, and with its list of names locked if it was.
//! The password has to be known for any change. A new archive that is
//! given a password has its files and its list of names locked.

use std::fs;
use std::io::Read;
use std::path::Path;

use sevenz_rust2::encoder_options::AesEncoderOptions;
use sevenz_rust2::{
    Archive, ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderMethod, EntryDecision, Password,
};

use super::edit::{Edit, Out, Plan, bring_in, in_place, say};
use super::lock::Lock;
use super::read::{clean, seven_z_password, seven_z_said};
use crate::ops::Progress;

/// Makes a 7z archive with nothing in it at `file`.
pub(super) fn create(file: &Path) -> Result<(), String> {
    let made = fs::File::create_new(file).map_err(say)?;
    let new = ArchiveWriter::new(made).map_err(say)?;
    new.finish().map_err(say)?;
    Ok(())
}

struct Writing(ArchiveWriter<fs::File>);

impl Out for Writing {
    fn folder(&mut self, path: &str, from: Option<&Path>) -> Result<(), String> {
        let entry = match from {
            Some(from) => {
                let mut entry = ArchiveEntry::from_path(from, path.to_owned());
                entry.is_directory = true;
                entry
            }
            None => ArchiveEntry::new_directory(path),
        };
        (self.0.push_archive_entry::<&[u8]>(entry, None)).map_err(say)?;
        Ok(())
    }

    fn file(&mut self, path: &str, from: &Path, bytes: &mut dyn Read) -> Result<(), String> {
        let entry = ArchiveEntry::from_path(from, path.to_owned());
        // A file with nothing in it has no packed bytes in a 7z archive.
        let bytes = fs::metadata(from)
            .is_ok_and(|m| m.len() > 0)
            .then_some(bytes);
        self.0.push_archive_entry(entry, bytes).map_err(say)?;
        Ok(())
    }
}

/// Carries out `edit` on the 7z archive `file`. False when it was asked
/// to stop: then the archive is as it was.
pub(super) fn edit(
    file: &Path,
    edit: &Edit,
    lock: &Lock,
    progress: &Progress,
) -> Result<bool, String> {
    let mut plan = Plan::new(edit, progress)?;
    let locked = |e: sevenz_rust2::Error| seven_z_said(e, lock);
    // The list of names is locked when it does not open without a
    // password; a file is locked when its packed run is.
    // One that is being made with a password has both locked.
    let names_locked =
        lock.new_and_locked() || Archive::open_with_password(file, &Password::empty()).is_err();
    let mut old = ArchiveReader::open(file, seven_z_password(lock)).map_err(locked)?;
    let files = old.archive().files.len();
    let any_locked = names_locked || (0..files).any(|i| old.archive().is_file_encrypted(i));
    if any_locked && lock.password().is_none() {
        return Err(lock.refuse());
    }
    in_place(file, move |made| {
        let mut new = ArchiveWriter::new(made).map_err(say)?;
        if any_locked {
            new.set_content_methods(vec![
                AesEncoderOptions::new(seven_z_password(lock)).into(),
                EncoderMethod::LZMA2.into(),
            ]);
        }
        new.set_encrypt_header(names_locked);
        let mut failed = None;
        let mut stopped = false;
        let read = old.for_each_entries_with_decision(|entry, from| {
            if progress.stopped() {
                stopped = true;
                return Ok(EntryDecision::Stop);
            }
            let folder = entry.is_directory();
            let mut entry = entry.clone();
            // A name that cannot be read as a path stays as it is.
            if let Some(path) = clean(entry.name(), true) {
                match plan.stays(&path, folder) {
                    Some(to) => entry.name = to,
                    None => return Ok(EntryDecision::Continue),
                }
            }
            let bytes = (!folder && entry.has_stream()).then_some(from);
            match new.push_archive_entry(entry, bytes) {
                Ok(_) => Ok(EntryDecision::Continue),
                Err(e) => {
                    failed = Some(say(e));
                    Ok(EntryDecision::Stop)
                }
            }
        });
        if stopped {
            return Ok(false);
        }
        if let Some(e) = failed {
            return Err(e);
        }
        // With a password that is not the right one, what is unpacked
        // is not what was packed.
        read.map_err(|e| match any_locked {
            true => lock.refuse(),
            false => say(e),
        })?;
        let mut writing = Writing(new);
        if !bring_in(&mut plan, &mut writing, progress)? {
            return Ok(false);
        }
        writing.0.finish().map_err(say)?;
        Ok(true)
    })
}
