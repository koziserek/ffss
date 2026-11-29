//! Changing a TAR archive, alone or packed as a whole.
//!
//! A tape archive has no list of what is in it, and a packed one is one
//! run of bytes: a change reads the old archive from start to end and
//! writes all of it anew, packing it again. So a change to a large
//! `.tar.xz` takes as long as packing it did.
//!
//! What stays keeps its header: its owner, its mode, its time, and what
//! a link leads to. Notes that some programs add beside a file (extended
//! attributes) are not carried over.
//!
//! A `.tar.zst` is packed by the one Zstandard packer there is in Rust,
//! which is fast and packs less tightly than the `zstd` program does.

use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use ::tar::{Builder, EntryType, Header, HeaderMode};

use super::Pack;
use super::edit::{Edit, Out, Plan, bring_in, in_place, say};
use super::read::{clean, unpacked};
use crate::ops::Progress;

/// Whether ffss can pack a tape archive this way.
pub(super) fn packs(pack: Option<Pack>) -> bool {
    !matches!(pack, Some(Pack::Lzma))
}

/// What a tape archive is written into: the file itself, or a packer in
/// front of it, which has an end of its own to write.
trait Packer: Write {
    fn done(self: Box<Self>) -> io::Result<()>;
}

type ToFile = BufWriter<fs::File>;

impl Packer for ToFile {
    fn done(mut self: Box<Self>) -> io::Result<()> {
        self.flush()
    }
}

impl Packer for flate2::write::GzEncoder<ToFile> {
    fn done(self: Box<Self>) -> io::Result<()> {
        self.finish()?.flush()
    }
}

impl Packer for bzip2::write::BzEncoder<ToFile> {
    fn done(self: Box<Self>) -> io::Result<()> {
        self.finish()?.flush()
    }
}

impl Packer for lzma_rust2::XzWriter<ToFile> {
    fn done(self: Box<Self>) -> io::Result<()> {
        self.finish()?.flush()
    }
}

impl Packer for lzma_rust2::LzipWriter<ToFile> {
    fn done(self: Box<Self>) -> io::Result<()> {
        self.finish()?.flush()
    }
}

impl Packer for lz4_flex::frame::FrameEncoder<ToFile> {
    fn done(self: Box<Self>) -> io::Result<()> {
        self.finish().map_err(io::Error::other)?.flush()
    }
}

/// The Zstandard packer takes what it packs by reading it, so it runs on
/// a thread of its own, at the other end of a pipe.
struct Zst {
    into: Option<io::PipeWriter>,
    packer: Option<JoinHandle<io::Result<()>>>,
}

impl Zst {
    fn new(to: ToFile) -> io::Result<Zst> {
        use ruzstd::encoding::{CompressionLevel, FrameCompressor};
        let (from, into) = io::pipe()?;
        let packer = std::thread::spawn(move || {
            let mut packer = FrameCompressor::new(CompressionLevel::Fastest);
            packer.set_source(from);
            packer.set_drain(to);
            packer.compress();
            match packer.take_drain() {
                Some(mut to) => to.flush(),
                None => Ok(()),
            }
        });
        Ok(Zst {
            into: Some(into),
            packer: Some(packer),
        })
    }

    /// Ends what is packed, and waits until it is all in the file.
    fn end(&mut self) -> io::Result<()> {
        self.into = None;
        match self.packer.take().map(JoinHandle::join) {
            Some(Ok(went)) => went,
            // The packer has no other way to say that it could not write.
            Some(Err(_)) => Err(io::Error::other("the packed file could not be written")),
            None => Ok(()),
        }
    }
}

impl Write for Zst {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match &mut self.into {
            Some(into) => into.write(bytes),
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Packer for Zst {
    fn done(mut self: Box<Self>) -> io::Result<()> {
        self.end()
    }
}

impl Drop for Zst {
    // The file is let go of before whoever made it takes it away.
    fn drop(&mut self) {
        let _ = self.end();
    }
}

fn packer(to: fs::File, pack: Option<Pack>) -> Result<Box<dyn Packer>, String> {
    let to = BufWriter::new(to);
    Ok(match pack {
        None => Box::new(to),
        Some(Pack::Gz) => Box::new(flate2::write::GzEncoder::new(
            to,
            flate2::Compression::default(),
        )),
        Some(Pack::Bz2) => Box::new(bzip2::write::BzEncoder::new(
            to,
            bzip2::Compression::default(),
        )),
        Some(Pack::Xz) => Box::new(
            lzma_rust2::XzWriter::new(to, lzma_rust2::XzOptions::with_preset(6)).map_err(say)?,
        ),
        Some(Pack::Lzip) => Box::new(lzma_rust2::LzipWriter::new(
            to,
            lzma_rust2::LzipOptions::with_preset(6),
        )),
        Some(Pack::Lz4) => Box::new(lz4_flex::frame::FrameEncoder::new(to)),
        Some(Pack::Zst) => Box::new(Zst::new(to).map_err(say)?),
        Some(Pack::Lzma) => return Err("ffss cannot pack this kind of archive".to_owned()),
    })
}

/// Makes a tape archive with nothing in it at `file`.
pub(super) fn create(file: &Path, pack: Option<Pack>) -> Result<(), String> {
    let made = fs::File::create_new(file).map_err(say)?;
    let mut new = Builder::new(packer(made, pack)?);
    new.finish().map_err(say)?;
    new.into_inner().and_then(Packer::done).map_err(say)
}

fn seconds(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A folder as a tape archive names it.
fn folder_name(path: &str) -> String {
    format!("{path}/")
}

struct Writing(Builder<Box<dyn Packer>>);

impl Out for Writing {
    fn folder(&mut self, path: &str, from: Option<&Path>) -> Result<(), String> {
        let mut header = Header::new_gnu();
        match from {
            Some(from) => {
                let meta = fs::metadata(from).map_err(say)?;
                header.set_metadata_in_mode(&meta, HeaderMode::Complete);
            }
            None => {
                header.set_mode(0o755);
                header.set_mtime(seconds(SystemTime::now()));
            }
        }
        header.set_entry_type(EntryType::Directory);
        header.set_size(0);
        (self
            .0
            .append_data(&mut header, folder_name(path), io::empty()))
        .map_err(say)
    }

    fn file(&mut self, path: &str, from: &Path, bytes: &mut dyn Read) -> Result<(), String> {
        let meta = fs::metadata(from).map_err(say)?;
        let mut header = Header::new_gnu();
        header.set_metadata_in_mode(&meta, HeaderMode::Complete);
        header.set_entry_type(EntryType::Regular);
        header.set_size(meta.len());
        // The header says how many bytes follow, so exactly that many
        // must: a file that changes while it is read would break all
        // that comes after it.
        let mut read = 0;
        let mut exact = Exactly {
            from: bytes,
            left: meta.len(),
            read: &mut read,
        };
        (self.0.append_data(&mut header, path, &mut exact)).map_err(say)?;
        match read == meta.len() {
            true => Ok(()),
            false => Err("it changed while it was read".to_owned()),
        }
    }
}

/// Reads no more than `left` bytes, and fills up with nothing when there
/// are fewer, so that an archive stays whole; `read` says how many bytes
/// there were.
struct Exactly<'a> {
    from: &'a mut dyn Read,
    left: u64,
    read: &'a mut u64,
}

impl Read for Exactly<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let most = (into.len() as u64).min(self.left) as usize;
        if most == 0 {
            return Ok(0);
        }
        let n = match self.from.read(&mut into[..most])? {
            0 => {
                into[..most].fill(0);
                most
            }
            n => {
                *self.read += n as u64;
                n
            }
        };
        self.left -= n as u64;
        Ok(n)
    }
}

/// Carries out `edit` on the tape archive `file`, packed with `pack`.
/// False when it was asked to stop: then the archive is as it was.
pub(super) fn edit(
    file: &Path,
    pack: Option<Pack>,
    edit: &Edit,
    progress: &Progress,
) -> Result<bool, String> {
    let mut plan = Plan::new(edit, progress)?;
    in_place(file, |made| {
        let old = BufReader::new(fs::File::open(file).map_err(say)?);
        let old: Box<dyn Read> = match pack {
            Some(pack) => unpacked(old, pack)?,
            None => Box::new(old),
        };
        let mut old = ::tar::Archive::new(old);
        let mut new = Builder::new(packer(made, pack)?);
        for entry in old.entries().map_err(say)? {
            if progress.stopped() {
                return Ok(false);
            }
            let mut entry = entry.map_err(say)?;
            let kind = entry.header().entry_type();
            // A note for the entries that follow says nothing once they
            // are written anew.
            if kind.is_pax_global_extensions() {
                continue;
            }
            let mut header = entry.header().clone();
            let path = entry.path().ok();
            // A name that cannot be read as a path stays as it is.
            let Some(path) = path.and_then(|p| clean(&p.to_string_lossy(), false)) else {
                new.append(&header, &mut entry).map_err(say)?;
                continue;
            };
            let Some(to) = plan.stays(&path, kind.is_dir()) else {
                continue;
            };
            let name = match kind.is_dir() {
                true => folder_name(&to),
                false => to,
            };
            if kind.is_symlink() || kind.is_hard_link() {
                let target = entry.link_name().map_err(say)?.unwrap_or_default();
                // Another name of a file in the archive follows the file.
                let target = match kind.is_hard_link() {
                    true => (clean(&target.to_string_lossy(), false))
                        .and_then(|at| plan.renamed(&at))
                        .map_or(target.clone().into_owned(), Into::into),
                    false => target.into_owned(),
                };
                new.append_link(&mut header, name, target).map_err(say)?;
                continue;
            }
            // A file with holes is read as the whole file it stands for.
            if kind.is_gnu_sparse() {
                header.set_entry_type(EntryType::Regular);
            }
            header.set_size(entry.size());
            new.append_data(&mut header, name, &mut entry)
                .map_err(say)?;
        }
        let mut writing = Writing(new);
        if !bring_in(&mut plan, &mut writing, progress)? {
            return Ok(false);
        }
        let mut new = writing.0;
        new.finish().map_err(say)?;
        new.into_inner().and_then(Packer::done).map_err(say)?;
        Ok(true)
    })
}
