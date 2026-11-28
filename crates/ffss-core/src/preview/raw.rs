//! The picture a camera puts into a raw file beside what its sensor
//! saw: a JPEG, made by the camera, of what it took. A preview shows
//! that one. What the sensor saw is not made into a picture here.
//!
//! Most raw files are TIFF files: lists of numbered fields (CR2, NEF,
//! ARW, DNG, PEF, ORF, RW2 and more). The JPEG is where one of a few
//! fields says, in the first list or in one that hangs off it. A RAF file
//! says where it is near its start, and a CR3 file has it in a box.

use std::io::{Read, Seek, SeekFrom};

/// A JPEG longer than this is not taken for the picture in a raw file.
const MOST: u64 = 64 << 20;

/// The kinds of raw file a picture is looked for in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Raw {
    Tiff,
    Raf,
    Cr3,
}

/// What file names of raw files that are TIFF files end with. The
/// start of such a file is the same as that of a TIFF picture.
pub(super) const TIFF_NAMES: &[&str] = &[
    "3fr", "arw", "cr2", "dcr", "dng", "erf", "iiq", "k25", "kdc", "mef", "mos", "nef", "nrw",
    "orf", "pef", "rw2", "rwl", "sr2", "srf", "srw",
];

/// Where the JPEGs in a file are, each as where it starts and how long
/// it is, and how the file says the picture is turned (as Exif counts
/// it, 1 to 8), where it says.
type Found = (Vec<(u64, u64)>, Option<u8>);

/// Where the JPEGs in a raw file are, the longest first. The longest
/// may not be a picture after all: [`read_jpeg`] and a decoder tell.
pub(super) fn jpegs(file: &mut (impl Read + Seek), raw: Raw) -> Found {
    match raw {
        Raw::Tiff => in_tiff(file).unwrap_or_default(),
        Raw::Raf => {
            let mut at = [0; 8];
            if file.seek(SeekFrom::Start(84)).is_err() || file.read_exact(&mut at).is_err() {
                return Default::default();
            }
            let number = |b: &[u8]| u64::from(u32::from_be_bytes(b.try_into().expect("four")));
            (vec![(number(&at[..4]), number(&at[4..]))], None)
        }
        Raw::Cr3 => (in_cr3(file).into_iter().collect(), None),
    }
}

/// The bytes at a place, if a JPEG starts there.
pub(super) fn read_jpeg(
    file: &mut (impl Read + Seek),
    (offset, length): (u64, u64),
) -> Option<Vec<u8>> {
    if !(4..=MOST).contains(&length) {
        return None;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == length && bytes.starts_with(&[0xff, 0xd8])).then_some(bytes)
}

/// Where the JPEGs in a TIFF file are, the longest first, and how the
/// picture is turned.
fn in_tiff(file: &mut (impl Read + Seek)) -> Option<Found> {
    let mut start = [0; 8];
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(&mut start).ok()?;
    let low_first = match &start[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let number = |b: &[u8]| -> u64 {
        let folded = |bytes: &mut dyn Iterator<Item = &u8>| {
            bytes.fold(0u64, |sum, b| sum << 8 | u64::from(*b))
        };
        match low_first {
            true => folded(&mut b.iter().rev()),
            false => folded(&mut b.iter()),
        }
    };
    let mut lists = vec![number(&start[4..8])];
    let mut seen = Vec::new();
    let mut found: Vec<(u64, u64)> = Vec::new();
    let mut turned = None;
    while let Some(list) = lists.pop() {
        // A file that is not what it says may go round in circles.
        if list == 0 || seen.contains(&list) || seen.len() >= 64 {
            continue;
        }
        seen.push(list);
        let first = seen.len() == 1;
        let mut count = [0; 2];
        if file.seek(SeekFrom::Start(list)).is_err() || file.read_exact(&mut count).is_err() {
            continue;
        }
        let mut fields = vec![0; number(&count) as usize * 12 + 4];
        if file.read_exact(&mut fields).is_err() {
            continue;
        }
        let (fields, next) = fields.split_at(fields.len() - 4);
        lists.push(number(next));
        // What this list says of a JPEG: where it starts and how long
        // it is, by the fields for that or as the one strip of a picture
        // that is packed as JPEG.
        let (mut jpeg, mut strip) = ((None, None), (None, None));
        let mut packed = 0;
        for field in fields.as_chunks::<12>().0 {
            let (tag, kind) = (number(&field[..2]), number(&field[2..4]));
            let many = number(&field[4..8]);
            // A short number is in the first two of the four bytes.
            let value = match kind {
                3 => number(&field[8..10]),
                _ => number(&field[8..12]),
            };
            match tag {
                0x0103 => packed = value,
                0x0111 if many == 1 => strip.0 = Some(value),
                0x0117 if many == 1 => strip.1 = Some(value),
                0x0201 => jpeg.0 = Some(value),
                0x0202 => jpeg.1 = Some(value),
                0x0112 if first => turned = u8::try_from(value).ok(),
                // The JPEG itself, in a file of a Panasonic camera.
                0x002e if kind == 7 => found.push((value, many)),
                // Lists that hang off this one: one, or several at
                // the place named.
                0x8769 => lists.push(value),
                0x014a if many == 1 => lists.push(value),
                0x014a if many <= 16 => {
                    let mut more = vec![0; many as usize * 4];
                    if file.seek(SeekFrom::Start(value)).is_ok()
                        && file.read_exact(&mut more).is_ok()
                    {
                        lists.extend(more.as_chunks::<4>().0.iter().map(|four| number(four)));
                    }
                }
                _ => {}
            }
        }
        if let (Some(offset), Some(length)) = jpeg {
            found.push((offset, length));
        }
        if let (Some(offset), Some(length), 6 | 7) = (strip.0, strip.1, packed) {
            found.push((offset, length));
        }
    }
    // A strip packed as JPEG may be what the sensor saw, which starts
    // as a JPEG does but is of a kind that is no picture: so all of them
    // are handed on, for a decoder to try.
    found.sort_by_key(|(_, length)| std::cmp::Reverse(*length));
    found.dedup();
    Some((found, turned))
}

/// Where the JPEG in the preview box of a CR3 file is: the box `PRVW`,
/// in one of the boxes at the top of the file that are named by a long
/// number.
fn in_cr3(file: &mut (impl Read + Seek)) -> Option<(u64, u64)> {
    let mut at = 0;
    for _ in 0..64 {
        let mut head = [0; 16];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut head).ok()?;
        let size = u64::from(u32::from_be_bytes(head[..4].try_into().expect("four")));
        let (size, head_len) = match size {
            0 => return None,
            1 => (u64::from_be_bytes(head[8..].try_into().expect("eight")), 16),
            size => (size, 8),
        };
        if &head[4..8] == b"uuid" && size <= MOST {
            let mut inside = Vec::new();
            file.seek(SeekFrom::Start(at + head_len)).ok()?;
            file.take(size.checked_sub(head_len)?)
                .read_to_end(&mut inside)
                .ok()?;
            let find =
                |bytes: &[u8], what: &[u8]| bytes.windows(what.len()).position(|w| w == what);
            if let Some(prvw) = find(&inside, b"PRVW").filter(|prvw| *prvw >= 4)
                && let Some(start) = find(&inside[prvw..], &[0xff, 0xd8, 0xff])
            {
                // The box ends where the JPEG does.
                let length = u32::from_be_bytes(inside[prvw - 4..prvw].try_into().ok()?) as usize;
                let end = (prvw - 4 + length).min(inside.len());
                let start = prvw + start;
                let from = at + head_len + start as u64;
                return Some((from, end.checked_sub(start)? as u64));
            }
        }
        at = at.checked_add(size)?;
    }
    None
}
