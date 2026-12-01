//! Reading a XAR archive, the kind macOS packages (`.pkg`) are.
//!
//! It starts with a short header, then a table of contents as packed
//! XML, then the bytes of the files one after another. The table says
//! for each file where its bytes are and how they are packed.
//!
//! Written from the description of the format: the library for it reads
//! the files of the `xar` program wrongly.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// One file or folder of the archive.
pub(super) struct Record {
    pub path: String,
    pub folder: bool,
    pub link: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Its Unix permissions, written in octal (`0755`).
    pub mode: Option<u32>,
    /// Where its bytes are after the table, how many, and how packed.
    data: Option<(u64, u64, String)>,
}

pub(super) struct Xar {
    file: File,
    /// Where the bytes of the files start.
    heap: u64,
}

fn bad(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

/// The largest table of contents that is read.
const MOST_TABLE: u64 = 256 << 20;

impl Xar {
    /// Opens the archive and reads what is in it.
    pub fn open(mut file: File) -> io::Result<(Xar, Vec<Record>)> {
        let mut head = [0u8; 28];
        file.read_exact(&mut head)?;
        if &head[..4] != b"xar!" {
            return Err(bad("it is not a XAR archive"));
        }
        let header = u64::from(u16::from_be_bytes([head[4], head[5]]));
        let packed = u64::from_be_bytes(head[8..16].try_into().expect("eight bytes"));
        let unpacked = u64::from_be_bytes(head[16..24].try_into().expect("eight bytes"));
        if packed > MOST_TABLE || unpacked > MOST_TABLE {
            return Err(bad("its table of contents is too long to be one"));
        }
        file.seek(SeekFrom::Start(header))?;
        let mut table = String::new();
        flate2::read::ZlibDecoder::new((&mut file).take(packed)).read_to_string(&mut table)?;
        let xml = roxmltree::Document::parse(&table).map_err(|e| bad(e.to_string()))?;
        let toc = (xml.root_element().children())
            .find(|n| n.has_tag_name("toc"))
            .ok_or_else(|| bad("it has no table of contents"))?;
        let mut all = Vec::new();
        files(toc, "", 0, &mut all);
        let heap = header + packed;
        Ok((Xar { file, heap }, all))
    }

    /// Reads the bytes of `record` into `to`, a piece at a time.
    pub fn read(
        &mut self,
        record: &Record,
        to: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        // A file with nothing in it has no bytes in the archive.
        let Some((offset, length, packed)) = &record.data else {
            return Ok(());
        };
        self.file.seek(SeekFrom::Start(self.heap + offset))?;
        let raw = (&mut self.file).take(*length);
        let mut from: Box<dyn Read + '_> = match packed.as_str() {
            "application/octet-stream" | "" => Box::new(raw),
            "application/x-gzip" | "application/zlib" => {
                Box::new(flate2::read::ZlibDecoder::new(raw))
            }
            "application/x-bzip2" => Box::new(bzip2::read::BzDecoder::new(raw)),
            "application/x-xz" => Box::new(lzma_rust2::XzReader::new(raw, false)),
            "application/x-lzma" => Box::new(
                lzma_rust2::LzmaReader::new_mem_limit(raw, u32::MAX, None)
                    .map_err(|e| bad(e.to_string()))?,
            ),
            other => {
                return Err(bad(format!(
                    "it is packed as {other}, which ffss cannot unpack"
                )));
            }
        };
        let mut piece = vec![0u8; 256 * 1024];
        loop {
            match from.read(&mut piece) {
                Ok(0) => return Ok(()),
                Ok(n) => to(&piece[..n])?,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// Lists the `<file>` entries in `node`, each folder before what is in
/// it.
fn files(node: roxmltree::Node, path: &str, deep: usize, all: &mut Vec<Record>) {
    if deep > 256 {
        return;
    }
    for file in node.children().filter(|n| n.has_tag_name("file")) {
        let child = |name: &str| file.children().find(|n| n.has_tag_name(name));
        let text = |name: &str| child(name).and_then(|n| n.text()).unwrap_or_default();
        let name = text("name");
        if name.is_empty() {
            continue;
        }
        let full = match path.is_empty() {
            true => name.to_owned(),
            false => format!("{path}/{name}"),
        };
        let data = child("data").and_then(|data| {
            let part = |name: &str| data.children().find(|n| n.has_tag_name(name));
            let number = |name: &str| part(name)?.text()?.trim().parse::<u64>().ok();
            let packed = part("encoding").and_then(|e| e.attribute("style"));
            Some((
                number("offset")?,
                number("length")?,
                number("size")?,
                packed.unwrap_or_default().to_owned(),
            ))
        });
        // `2026-03-04T05:06:08Z`
        let modified = chrono::DateTime::parse_from_rfc3339(text("mtime").trim())
            .ok()
            .and_then(|at| u64::try_from(at.timestamp()).ok())
            .filter(|s| *s > 0)
            .map(|s| UNIX_EPOCH + Duration::from_secs(s));
        let mode = u32::from_str_radix(text("mode").trim(), 8).ok();
        let kind = text("type");
        all.push(Record {
            path: full.clone(),
            folder: kind == "directory",
            link: kind == "symlink" || kind == "hardlink",
            size: data.as_ref().map_or(0, |d| d.2),
            modified,
            mode,
            data: data.map(|d| (d.0, d.1, d.3)),
        });
        files(file, &full, deep + 1, all);
    }
}
