//! Reading the image of a CD or DVD (ISO 9660).
//!
//! A disc holds its folders as tables of records, each with a name, a
//! place on the disc and a length. The plain names are short and in
//! upper case; two additions hold the real ones, and both are read here:
//! Rock Ridge, from Unix, keeps them beside each record, and Joliet,
//! from Windows, keeps a second set of tables with names in Unicode.
//! Rock Ridge is taken when the disc has it, then Joliet, then the plain
//! names.
//!
//! Written from the standard (ECMA-119) and the Rock Ridge and Joliet
//! papers, since the libraries for it need a system library to build.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// One file or folder on a disc.
pub(super) struct Record {
    pub path: String,
    pub folder: bool,
    pub link: bool,
    pub modified: Option<SystemTime>,
    /// Its Unix permissions, which only Rock Ridge keeps.
    pub mode: Option<u32>,
    /// Where its bytes are: the block each run starts at, and its length
    /// in bytes. A file over 4 GB is in several runs.
    pub runs: Vec<(u64, u64)>,
}

impl Record {
    pub fn size(&self) -> u64 {
        self.runs.iter().map(|r| r.1).sum()
    }
}

pub(super) struct Disc {
    file: File,
    block: u64,
    /// The root folder: its block and length.
    root: (u64, u64),
    joliet: bool,
    rock_ridge: bool,
}

fn le32(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes([
        bytes[at],
        bytes[at + 1],
        bytes[at + 2],
        bytes[at + 3],
    ]))
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// The largest folder table that is read: a damaged disc may claim more.
const MOST_TABLE: u64 = 64 << 20;

impl Disc {
    pub fn open(mut file: File) -> io::Result<Disc> {
        let mut primary = None;
        let mut joliet = None;
        let mut sector = [0u8; 2048];
        // The descriptions of the disc start at its 16th sector.
        for n in 16..64u64 {
            file.seek(SeekFrom::Start(n * 2048))?;
            file.read_exact(&mut sector)?;
            if &sector[1..6] != b"CD001" {
                return Err(bad("it is not the image of a disc"));
            }
            let root = (le32(&sector, 156 + 2), le32(&sector, 156 + 10));
            let block = u64::from(u16::from_le_bytes([sector[128], sector[129]]));
            match sector[0] {
                1 => primary = Some((root, block)),
                // Joliet says so with one of three marks.
                2 if matches!(&sector[88..91], b"%/@" | b"%/C" | b"%/E") => {
                    joliet = Some((root, block))
                }
                255 => break,
                _ => {}
            }
        }
        let (root, block) = primary.ok_or_else(|| bad("it has no list of what is on it"))?;
        if block == 0 {
            return Err(bad("it says its blocks are empty"));
        }
        let mut disc = Disc {
            file,
            block,
            root,
            joliet: false,
            rock_ridge: false,
        };
        // Rock Ridge shows in the first record of the root folder.
        let table = disc.table(root)?;
        let first = table.first().map_or(0, |len| usize::from(*len));
        disc.rock_ridge = first >= 34
            && first <= table.len()
            && system_use(&table[..first])
                .windows(2)
                .any(|w| w == b"RR" || w == b"PX" || w == b"NM" || w == b"SP");
        if let (false, Some((root, block))) = (disc.rock_ridge, joliet) {
            disc.root = root;
            disc.block = block.max(1);
            disc.joliet = true;
        }
        Ok(disc)
    }

    fn table(&mut self, (at, len): (u64, u64)) -> io::Result<Vec<u8>> {
        if len > MOST_TABLE {
            return Err(bad("a folder on it is too long to be one"));
        }
        let mut table = vec![0u8; len as usize];
        self.file.seek(SeekFrom::Start(at * self.block))?;
        self.file.read_exact(&mut table)?;
        Ok(table)
    }

    /// Reads the bytes of `record` into `to`, a piece at a time.
    pub fn read(
        &mut self,
        record: &Record,
        to: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut piece = vec![0u8; 256 * 1024];
        for (at, len) in &record.runs {
            self.file.seek(SeekFrom::Start(at * self.block))?;
            let mut left = *len;
            while left > 0 {
                let n = left.min(piece.len() as u64) as usize;
                self.file.read_exact(&mut piece[..n])?;
                to(&piece[..n])?;
                left -= n as u64;
            }
        }
        Ok(())
    }

    /// Everything on the disc, each folder before what is in it.
    pub fn records(&mut self) -> io::Result<Vec<Record>> {
        let mut all = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let root = self.root;
        self.folder(root, "", 0, &mut all, &mut seen)?;
        Ok(all)
    }

    fn folder(
        &mut self,
        table_at: (u64, u64),
        path: &str,
        deep: usize,
        all: &mut Vec<Record>,
        seen: &mut std::collections::HashSet<u64>,
    ) -> io::Result<()> {
        // A damaged disc may list a folder inside itself.
        if deep > 64 || !seen.insert(table_at.0) {
            return Ok(());
        }
        let table = self.table(table_at)?;
        let mut folders = Vec::new();
        let mut at = 0;
        // A file in several runs is several records in a row.
        let mut open: Option<Record> = None;
        while at < table.len() {
            let len = usize::from(table[at]);
            if len == 0 {
                // The rest of this block is empty: records do not cross
                // from one block to the next.
                at = (at / self.block as usize + 1) * self.block as usize;
                continue;
            }
            if len < 34 || at + len > table.len() {
                break;
            }
            let record = &table[at..at + len];
            at += len;
            let name_len = usize::from(record[32]);
            if 33 + name_len > record.len() {
                break;
            }
            let raw = &record[33..33 + name_len];
            // The folder itself and the one it is in.
            if raw == [0] || raw == [1] {
                continue;
            }
            let flags = record[25];
            let mut folder = flags & 0x02 != 0;
            let mut run = (le32(record, 2), le32(record, 10));
            let mut name = match self.joliet {
                true => {
                    let units: Vec<u16> = (raw.as_chunks::<2>().0.iter())
                        .map(|c| u16::from_be_bytes(*c))
                        .collect();
                    String::from_utf16_lossy(&units)
                }
                false => String::from_utf8_lossy(raw).into_owned(),
            };
            let mut link = false;
            let mut mode = None;
            let mut plain = true;
            if self.rock_ridge {
                let extra = self.rock_ridge_of(record)?;
                // A folder that was moved to keep the disc shallow is
                // listed where it was moved to as well: not there.
                if extra.moved_here {
                    continue;
                }
                if let Some(real) = extra.name {
                    name = real;
                    plain = false;
                }
                if let Some(child) = extra.child {
                    // It is a folder, kept elsewhere: its own first
                    // record says how long it is.
                    let mut head = [0u8; 34];
                    self.file.seek(SeekFrom::Start(child * self.block))?;
                    self.file.read_exact(&mut head)?;
                    run = (child, le32(&head, 10));
                    folder = true;
                }
                link = extra.link;
                mode = extra.mode;
            }
            if plain {
                // `NAME.TXT;1`: the number is a version, not the name.
                if let Some((stem, version)) = name.rsplit_once(';')
                    && version.chars().all(|c| c.is_ascii_digit())
                {
                    name = stem.to_owned();
                }
                if !self.joliet {
                    name = name.trim_end_matches('.').to_owned();
                }
            }
            if name.is_empty() || name.contains('/') {
                continue;
            }
            let full = match path.is_empty() {
                true => name,
                false => format!("{path}/{name}"),
            };
            let more = flags & 0x80 != 0;
            match open.take() {
                Some(mut file) if file.path == full => {
                    file.runs.push(run);
                    match more {
                        true => open = Some(file),
                        false => all.push(file),
                    }
                    continue;
                }
                Some(file) => all.push(file),
                None => {}
            }
            let made = Record {
                path: full.clone(),
                folder,
                link,
                modified: recorded(&record[18..25]),
                mode,
                runs: match folder || link {
                    true => Vec::new(),
                    false => vec![run],
                },
            };
            if folder {
                folders.push((run, full));
            }
            match more && !folder {
                true => open = Some(made),
                false => all.push(made),
            }
        }
        all.extend(open);
        for (run, full) in folders {
            self.folder(run, &full, deep + 1, all, seen)?;
        }
        Ok(())
    }

    /// What Rock Ridge adds to a record.
    fn rock_ridge_of(&mut self, record: &[u8]) -> io::Result<RockRidge> {
        let mut found = RockRidge::default();
        let mut area = system_use(record).to_vec();
        let mut name = Vec::new();
        // The notes may go on in other blocks, a few times at most.
        for _ in 0..8 {
            let mut on = None;
            let mut at = 0;
            while at + 4 <= area.len() {
                let len = usize::from(area[at + 2]);
                if len < 4 || at + len > area.len() {
                    break;
                }
                let data = &area[at + 4..at + len];
                match &area[at..at + 2] {
                    b"NM" if !data.is_empty() => name.extend_from_slice(&data[1..]),
                    b"SL" => found.link = true,
                    b"PX" if data.len() >= 4 => found.mode = u32::try_from(le32(data, 0)).ok(),
                    b"CL" if data.len() >= 4 => found.child = Some(le32(data, 0)),
                    b"RE" => found.moved_here = true,
                    b"CE" if data.len() >= 24 => {
                        on = Some((le32(data, 0), le32(data, 8), le32(data, 16)))
                    }
                    _ => {}
                }
                at += len;
            }
            let Some((block, offset, len)) = on else {
                break;
            };
            if len > MOST_TABLE {
                break;
            }
            area = vec![0u8; len as usize];
            (self.file).seek(SeekFrom::Start(block * self.block + offset))?;
            self.file.read_exact(&mut area)?;
        }
        if !name.is_empty() {
            found.name = Some(String::from_utf8_lossy(&name).into_owned());
        }
        Ok(found)
    }
}

#[derive(Default)]
struct RockRidge {
    name: Option<String>,
    link: bool,
    mode: Option<u32>,
    /// The block of a folder that is kept elsewhere.
    child: Option<u64>,
    moved_here: bool,
}

/// The part of a record after its name, where additions keep their notes.
fn system_use(record: &[u8]) -> &[u8] {
    let name_len = usize::from(record[32]);
    // The name is padded to an even place.
    let from = 33 + name_len + usize::from(name_len % 2 == 0);
    record.get(from..).unwrap_or(&[])
}

/// When a record was written: seven bytes, the year counted from 1900
/// and the last one the distance from Greenwich in quarters of an hour.
fn recorded(at: &[u8]) -> Option<SystemTime> {
    let date = chrono::NaiveDate::from_ymd_opt(1900 + i32::from(at[0]), at[1].into(), at[2].into());
    let time = date?.and_hms_opt(at[3].into(), at[4].into(), u32::from(at[5]).min(59))?;
    let seconds = time.and_utc().timestamp() - i64::from(at[6] as i8) * 15 * 60;
    let seconds = u64::try_from(seconds).ok().filter(|s| *s > 0)?;
    Some(UNIX_EPOCH + Duration::from_secs(seconds))
}
