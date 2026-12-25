//! The picture in an AVIF file: which of the file's items it is made
//! of, their pixels as the AV1 decoder gives them, and those as colours.
//!
//! An AVIF file is a list of boxes, as an MP4 file is. Its `meta` box
//! names the items, where their bytes are, and what is known of each: its
//! size, how it is turned, and what its numbers mean as colours. The
//! picture is one item coded with AV1, or a grid of such items. How
//! opaque it is, where it says so, is a second picture that goes with it.
//!
//! Only this file names the AV1 decoder (`rav1d`, the decoder dav1d as
//! Rust). It is built without its assembly, so that no C compiler and no
//! assembler is needed, and it is called the way dav1d is from C.
//!
//! Being made to be called from C, the decoder ends the whole program
//! where it stumbles over a damaged file, and nothing can catch that. So
//! ffss starts itself a second time to read such a file ([`serve`]), and
//! what ends then is only that. A program that does not say it can be
//! started so ([`apart`]), as a test, and Android, where a program cannot
//! start itself, read the file themselves.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr::NonNull;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;

use image::{GrayImage, RgbaImage};
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib as dav1d;

/// The most pixels a picture may have to be decoded.
const MOST_PIXELS: u64 = 1 << 28;

/// The word the program is started with to read one AVIF file and end.
const FLAG: &str = "--read-avif";

/// How long the second program has for a file.
const LONGEST: Duration = Duration::from_secs(120);

/// The program that reads a file apart from this one.
static APART: OnceLock<PathBuf> = OnceLock::new();

/// Says that this program, started once more, asks [`serve`] what to do:
/// from now on AVIF files are read there.
pub fn apart() {
    if cfg!(target_os = "android") {
        return;
    }
    // On Linux this names the program that runs also after an update put
    // another one in its place.
    let me = match cfg!(target_os = "linux") {
        true => Ok(PathBuf::from("/proc/self/exe")),
        false => std::env::current_exe(),
    };
    if let Ok(me) = me {
        apart_by(me);
    }
}

/// As [`apart`], with the program named.
pub fn apart_by(program: PathBuf) {
    let _ = APART.set(program);
}

/// Reads the file that comes in, when `args` say that the program was
/// started for that, and gives the code to end with. The picture goes
/// out as its width, its height and its pixels, or as a width of 0 and
/// why there is none.
pub fn serve(args: &[OsString]) -> Option<i32> {
    if args.first()? != FLAG {
        return None;
    }
    let mut file = Vec::new();
    let read = (std::io::stdin().lock().read_to_end(&mut file))
        .map_err(|e| e.to_string())
        .and_then(|_| decode_here(&file));
    let mut out = std::io::stdout().lock();
    let wrote = match &read {
        Ok(picture) => (out.write_all(&picture.width().to_le_bytes()))
            .and_then(|()| out.write_all(&picture.height().to_le_bytes()))
            .and_then(|()| out.write_all(picture.as_raw())),
        Err(why) => (out.write_all(&[0; 8])).and_then(|()| out.write_all(why.as_bytes())),
    };
    Some(i32::from(wrote.and_then(|()| out.flush()).is_err()))
}

/// The picture in the AVIF file whose bytes are `file`.
pub(super) fn decode(file: &[u8]) -> Result<RgbaImage, String> {
    match APART.get() {
        Some(program) => decode_by(program, file),
        None => decode_here(file),
    }
}

/// Has `program` read `file`: see [`serve`].
fn decode_by(program: &std::path::Path, file: &[u8]) -> Result<RgbaImage, String> {
    let failed = |e: std::io::Error| format!("it could not be read apart from ffss: {e}");
    let mut command = Command::new(program);
    (command.arg(FLAG))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // No window of a terminal.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(failed)?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let child = Mutex::new(child);
    let end = || {
        if let Ok(mut child) = child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    };
    let answer = std::thread::scope(|scope| {
        let (over, wait) = mpsc::channel::<()>();
        let end = &end;
        scope.spawn(move || {
            if wait.recv_timeout(LONGEST) == Err(mpsc::RecvTimeoutError::Timeout) {
                end();
            }
        });
        scope.spawn(move || {
            // One that ended before it took all has said why.
            let _ = stdin.map(|mut stdin| stdin.write_all(file));
        });
        let mut answer = Vec::new();
        let most = MOST_PIXELS * 4 + 8;
        let read = stdout.map(|stdout| stdout.take(most).read_to_end(&mut answer));
        drop(over);
        match read {
            Some(Err(e)) => Err(failed(e)),
            _ => Ok(answer),
        }
    });
    end();
    let mut answer = answer?;
    let number = |at: usize| Some(u32::from_le_bytes(answer.get(at..at + 4)?.try_into().ok()?));
    // One that ended without a word stumbled over the file.
    let (width, height) = number(0).zip(number(4)).ok_or("it is damaged")?;
    let rest = answer.split_off(8);
    match width {
        0 => Err(String::from_utf8_lossy(&rest).into_owned()),
        _ => RgbaImage::from_raw(width, height, rest).ok_or_else(|| "it is damaged".into()),
    }
}

/// [`decode`], in this program.
fn decode_here(file: &[u8]) -> Result<RgbaImage, String> {
    let meta = Meta::read(file).ok_or("its list of items cannot be read")?;
    let item = meta
        .primary
        .ok_or("it does not say which item is the picture")?;
    let mut picture = meta.colours(file, item, 0)?;
    // The picture that says how opaque each pixel is, if there is one.
    let alpha = meta.refs.iter().find(|r| {
        r.kind == *b"auxl" && r.to.contains(&item) && meta.props_of(r.from).any(Prop::is_alpha)
    });
    if let Some(alpha) = alpha {
        let alpha = meta.greys(file, alpha.from)?;
        if alpha.dimensions() == picture.dimensions() {
            for (pixel, a) in picture.pixels_mut().zip(alpha.pixels()) {
                pixel.0[3] = a.0[0];
            }
        }
    }
    for prop in meta.props_of(item) {
        picture = match *prop {
            // Quarter turns against the clock.
            Prop::Turn(1) => image::imageops::rotate270(&picture),
            Prop::Turn(2) => image::imageops::rotate180(&picture),
            Prop::Turn(3) => image::imageops::rotate90(&picture),
            // Top and bottom change places, or left and right.
            Prop::Mirror(0) => image::imageops::flip_vertical(&picture),
            Prop::Mirror(_) => image::imageops::flip_horizontal(&picture),
            _ => picture,
        };
    }
    Ok(picture)
}

/// What an item is said to be.
#[derive(Debug, Clone, PartialEq)]
enum Prop {
    /// How the numbers of its pixels are colours: which matrix makes
    /// them red, green and blue, and whether they use their whole range.
    Colour {
        matrix: u16,
        full: bool,
    },
    Turn(u8),
    Mirror(u8),
    /// What an item that goes with another is for.
    Aux(Vec<u8>),
    Other,
}

impl Prop {
    fn is_alpha(&self) -> bool {
        const ALPHA: &[&[u8]] = &[
            b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha",
            b"urn:mpeg:hevc:2015:auxid:1",
        ];
        matches!(self, Prop::Aux(urn) if ALPHA.contains(&urn.as_slice()))
    }
}

/// An item that refers to others: a grid to its tiles (`dimg`), or the
/// picture of how opaque another is to that one (`auxl`).
struct Ref {
    kind: [u8; 4],
    from: u32,
    to: Vec<u32>,
}

/// Where the bytes of an item are.
struct Place {
    /// In the `idat` box and not in the file.
    in_idat: bool,
    base: u64,
    /// Each part: how far from the base, and how long.
    extents: Vec<(u64, u64)>,
}

/// What the `meta` box says.
#[derive(Default)]
struct Meta {
    primary: Option<u32>,
    places: HashMap<u32, Place>,
    kinds: HashMap<u32, [u8; 4]>,
    props: Vec<Prop>,
    /// The properties of each item, as places in `props` counted from 1.
    of_item: HashMap<u32, Vec<usize>>,
    refs: Vec<Ref>,
    idat: Vec<u8>,
}

/// Bytes read from the start on. Reading past the end gives None.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    /// A number of `n` bytes, the high byte first.
    fn number(&mut self, n: usize) -> Option<u64> {
        let bytes = self.take(n)?;
        Some(bytes.iter().fold(0, |sum, b| sum << 8 | u64::from(*b)))
    }

    fn u8(&mut self) -> Option<u8> {
        self.number(1).map(|n| n as u8)
    }

    fn u16(&mut self) -> Option<u16> {
        self.number(2).map(|n| n as u16)
    }

    fn u32(&mut self) -> Option<u32> {
        self.number(4).map(|n| n as u32)
    }

    /// The next box: its kind and what is in it.
    fn a_box(&mut self) -> Option<([u8; 4], Bytes<'a>)> {
        let size = self.u32()?;
        let kind: [u8; 4] = self.take(4)?.try_into().ok()?;
        let inside = match size {
            // To the end of what holds it.
            0 => self.take(self.0.len())?,
            1 => {
                let size = self.number(8)?;
                self.take(usize::try_from(size.checked_sub(16)?).ok()?)?
            }
            size => self.take(usize::try_from(size.checked_sub(8)?).ok()?)?,
        };
        Some((kind, Bytes(inside)))
    }

    /// The version and the flags that many boxes start with.
    fn version(&mut self) -> Option<(u8, u32)> {
        let both = self.u32()?;
        Some(((both >> 24) as u8, both & 0xff_ffff))
    }
}

impl Meta {
    fn read(file: &[u8]) -> Option<Meta> {
        let mut boxes = Bytes(file);
        let mut inside = loop {
            let (kind, inside) = boxes.a_box()?;
            if kind == *b"meta" {
                break inside;
            }
        };
        inside.version()?;
        let mut meta = Meta::default();
        while let Some((kind, mut b)) = inside.a_box() {
            match &kind {
                b"pitm" => {
                    let (version, _) = b.version()?;
                    meta.primary = Some(b.number(if version == 0 { 2 } else { 4 })? as u32);
                }
                b"iloc" => meta.read_places(b)?,
                b"iinf" => {
                    let (version, _) = b.version()?;
                    b.number(if version == 0 { 2 } else { 4 })?;
                    while let Some((kind, mut b)) = b.a_box() {
                        let (version, _) = b.version()?;
                        if kind != *b"infe" || version < 2 {
                            continue;
                        }
                        let id = b.number(if version == 2 { 2 } else { 4 })? as u32;
                        b.u16()?;
                        meta.kinds.insert(id, b.take(4)?.try_into().ok()?);
                    }
                }
                b"iprp" => {
                    while let Some((kind, b)) = b.a_box() {
                        match &kind {
                            b"ipco" => meta.read_props(b),
                            b"ipma" => meta.read_which_props(b)?,
                            _ => {}
                        }
                    }
                }
                b"iref" => {
                    let (version, _) = b.version()?;
                    let id = if version == 0 { 2 } else { 4 };
                    while let Some((kind, mut b)) = b.a_box() {
                        let from = b.number(id)? as u32;
                        let count = b.u16()?;
                        let to = (0..count).map(|_| b.number(id).map(|n| n as u32));
                        let to = to.collect::<Option<Vec<u32>>>()?;
                        meta.refs.push(Ref { kind, from, to });
                    }
                }
                b"idat" => meta.idat = b.0.to_vec(),
                _ => {}
            }
        }
        Some(meta)
    }

    fn read_places(&mut self, mut b: Bytes) -> Option<()> {
        let (version, _) = b.version()?;
        let sizes = b.u16()?;
        let size = |shift: u16| usize::from(sizes >> shift & 0xf);
        let (offset, length, base, index) = (size(12), size(8), size(4), size(0));
        let count = b.number(if version < 2 { 2 } else { 4 })?;
        for _ in 0..count {
            let id = b.number(if version < 2 { 2 } else { 4 })? as u32;
            let in_idat = match version {
                0 => false,
                _ => b.u16()? & 0xf == 1,
            };
            b.u16()?;
            let base = b.number(base)?;
            let mut extents = Vec::new();
            for _ in 0..b.u16()? {
                if version > 0 {
                    b.number(index)?;
                }
                extents.push((b.number(offset)?, b.number(length)?));
            }
            let place = Place {
                in_idat,
                base,
                extents,
            };
            self.places.insert(id, place);
        }
        Some(())
    }

    fn read_props(&mut self, mut b: Bytes) {
        while let Some((kind, mut b)) = b.a_box() {
            let prop = match &kind {
                b"colr" => (|| {
                    if b.take(4)? != b"nclx" {
                        return None;
                    }
                    b.u32()?;
                    Some(Prop::Colour {
                        matrix: b.u16()?,
                        full: b.u8()? & 0x80 != 0,
                    })
                })(),
                b"irot" => b.u8().map(|turns| Prop::Turn(turns & 3)),
                b"imir" => b.u8().map(|axis| Prop::Mirror(axis & 1)),
                b"auxC" => (|| {
                    b.version()?;
                    let end = b.0.iter().position(|c| *c == 0).unwrap_or(b.0.len());
                    Some(Prop::Aux(b.0[..end].to_vec()))
                })(),
                _ => None,
            };
            self.props.push(prop.unwrap_or(Prop::Other));
        }
    }

    fn read_which_props(&mut self, mut b: Bytes) -> Option<()> {
        let (version, flags) = b.version()?;
        for _ in 0..b.u32()? {
            let id = b.number(if version == 0 { 2 } else { 4 })? as u32;
            let mut props = Vec::new();
            for _ in 0..b.u8()? {
                // The high bit says that the property must be understood.
                props.push(match flags & 1 {
                    0 => usize::from(b.u8()? & 0x7f),
                    _ => usize::from(b.u16()? & 0x7fff),
                });
            }
            self.of_item.entry(id).or_default().extend(props);
        }
        Some(())
    }

    /// The properties of an item, in the order the file gives them.
    fn props_of(&self, item: u32) -> impl Iterator<Item = &Prop> {
        let places = self.of_item.get(&item).map(Vec::as_slice).unwrap_or(&[]);
        (places.iter()).filter_map(|n| self.props.get(n.checked_sub(1)?))
    }

    /// The bytes of an item.
    fn bytes(&self, file: &[u8], item: u32) -> Result<Vec<u8>, String> {
        let missing = || "the bytes of an item are not where it says".to_owned();
        let place = self.places.get(&item).ok_or_else(missing)?;
        let from = if place.in_idat { &self.idat } else { file };
        let mut bytes = Vec::new();
        for (offset, length) in &place.extents {
            let start = usize::try_from(place.base + offset).map_err(|_| missing())?;
            let end = match *length {
                0 => from.len(),
                length => start.saturating_add(length as usize),
            };
            bytes.extend_from_slice(from.get(start..end).ok_or_else(missing)?);
        }
        Ok(bytes)
    }

    /// The rows and columns of a grid, its width and height, and its
    /// tiles, when `item` is one.
    fn grid(&self, file: &[u8], item: u32) -> Result<Option<Grid>, String> {
        if self.kinds.get(&item) != Some(b"grid") {
            return Ok(None);
        }
        let bytes = self.bytes(file, item)?;
        let mut b = Bytes(&bytes);
        let read = (|| {
            b.u8()?;
            let wide = if b.u8()? & 1 == 0 { 2 } else { 4 };
            let rows = u32::from(b.u8()?) + 1;
            let columns = u32::from(b.u8()?) + 1;
            Some((rows, columns, b.number(wide)?, b.number(wide)?))
        })();
        let (rows, columns, width, height) = read.ok_or("its grid cannot be read")?;
        let tiles = (self.refs.iter())
            .find(|r| r.kind == *b"dimg" && r.from == item)
            .map(|r| r.to.clone())
            .unwrap_or_default();
        if tiles.len() != (rows * columns) as usize || width * height > MOST_PIXELS {
            return Err("its grid cannot be read".into());
        }
        Ok(Some(Grid {
            columns,
            size: (width as u32, height as u32),
            tiles,
        }))
    }

    /// The decoded planes of an item, with what the file says of its
    /// colours in place of what the AV1 data says.
    fn planes(&self, file: &[u8], item: u32) -> Result<Planes, String> {
        if self.kinds.get(&item).is_some_and(|kind| kind != b"av01") {
            return Err("its picture is not coded with AV1".into());
        }
        let mut planes = planes(&self.bytes(file, item)?)?;
        for prop in self.props_of(item) {
            if let Prop::Colour { matrix, full } = prop {
                (planes.matrix, planes.full) = (u32::from(*matrix), *full);
            }
        }
        Ok(planes)
    }

    /// The colours of an item: of the one picture it is, or of the grid.
    fn colours(&self, file: &[u8], item: u32, depth: u8) -> Result<RgbaImage, String> {
        let Some(grid) = self.grid(file, item)? else {
            return Ok(self.planes(file, item)?.colours());
        };
        if depth > 0 {
            return Err("its grid is made of grids".into());
        }
        let mut whole = RgbaImage::new(grid.size.0, grid.size.1);
        let mut at = (0, 0);
        for (n, tile) in grid.tiles.iter().enumerate() {
            let tile = self.colours(file, *tile, depth + 1)?;
            image::imageops::replace(&mut whole, &tile, at.0, at.1);
            at.0 += i64::from(tile.width());
            if (n + 1) % grid.columns as usize == 0 {
                at = (0, at.1 + i64::from(tile.height()));
            }
        }
        Ok(whole)
    }

    /// The brightness of an item alone: what a picture of how opaque
    /// another one is holds.
    fn greys(&self, file: &[u8], item: u32) -> Result<GrayImage, String> {
        let Some(grid) = self.grid(file, item)? else {
            return Ok(self.planes(file, item)?.greys());
        };
        let mut whole = GrayImage::new(grid.size.0, grid.size.1);
        let mut at = (0, 0);
        for (n, tile) in grid.tiles.iter().enumerate() {
            let tile = self.planes(file, *tile)?.greys();
            image::imageops::replace(&mut whole, &tile, at.0, at.1);
            at.0 += i64::from(tile.width());
            if (n + 1) % grid.columns as usize == 0 {
                at = (0, at.1 + i64::from(tile.height()));
            }
        }
        Ok(whole)
    }
}

struct Grid {
    columns: u32,
    size: (u32, u32),
    tiles: Vec<u32>,
}

/// A decoded picture: brightness and two planes of colour, which may
/// have half as many columns, or rows too.
struct Planes {
    width: usize,
    height: usize,
    /// The samples of each plane, row after row. Empty for the colour
    /// planes of a grey picture.
    y: Vec<u16>,
    u: Vec<u16>,
    v: Vec<u16>,
    /// How many times fewer columns and rows the colour planes have, as
    /// a shift.
    sub: (u32, u32),
    /// How many bits a sample has.
    bits: u32,
    matrix: u32,
    full: bool,
}

impl Planes {
    /// A brightness sample as a number from 0 to 1.
    fn luma(&self, at: usize) -> f32 {
        let max = ((1u32 << self.bits) - 1) as f32;
        let y = f32::from(self.y[at]);
        match self.full {
            true => y / max,
            // 16 to 235 of 255, at any number of bits.
            false => (y / max * 255.0 - 16.0) / 219.0,
        }
    }

    fn greys(&self) -> GrayImage {
        let grey = |at| (self.luma(at).clamp(0.0, 1.0) * 255.0).round() as u8;
        let greys = (0..self.width * self.height).map(grey).collect();
        GrayImage::from_raw(self.width as u32, self.height as u32, greys).expect("as many as asked")
    }

    fn colours(&self) -> RgbaImage {
        let max = ((1u32 << self.bits) - 1) as f32;
        // How much red and blue count in the brightness: the rest is green.
        let (kr, kb) = match self.matrix {
            1 => (0.2126, 0.0722),
            9 | 10 => (0.2627, 0.0593),
            _ => (0.299, 0.114),
        };
        let kg = 1.0 - kr - kb;
        let chroma_wide = self.width.div_ceil(1 << self.sub.0);
        let mut rgba = Vec::with_capacity(self.width * self.height * 4);
        for row in 0..self.height {
            for column in 0..self.width {
                let at = row * self.width + column;
                let y = self.luma(at);
                let rgb = if self.u.is_empty() {
                    [y, y, y]
                } else {
                    let at = (row >> self.sub.1) * chroma_wide + (column >> self.sub.0);
                    let (u, v) = (f32::from(self.u[at]), f32::from(self.v[at]));
                    if self.matrix == 0 {
                        // No matrix: the planes are green, blue and red.
                        let g = f32::from(self.y[row * self.width + column]);
                        [v / max, g / max, u / max]
                    } else {
                        // The middle of the range is no colour.
                        let centred = |c: f32| match self.full {
                            true => c / max - 0.5,
                            false => (c / max * 255.0 - 128.0) / 224.0,
                        };
                        let (cb, cr) = (centred(u), centred(v));
                        let r = y + 2.0 * (1.0 - kr) * cr;
                        let b = y + 2.0 * (1.0 - kb) * cb;
                        [r, (y - kr * r - kb * b) / kg, b]
                    }
                };
                rgba.extend(rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
                rgba.push(255);
            }
        }
        RgbaImage::from_raw(self.width as u32, self.height as u32, rgba).expect("as many as asked")
    }
}

/// Closes the decoder and lets go of what it handed out, however the
/// decoding ends.
struct Decoder {
    context: Option<Dav1dContext>,
    data: Dav1dData,
    picture: Dav1dPicture,
}

impl Drop for Decoder {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: each of the three is one that the decoder filled in,
        // or still as it was made, which the decoder takes as empty.
        unsafe {
            dav1d::dav1d_picture_unref(Some(NonNull::from(&mut self.picture)));
            dav1d::dav1d_data_unref(Some(NonNull::from(&mut self.data)));
            if self.context.is_some() {
                dav1d::dav1d_close(Some(NonNull::from(&mut self.context)));
            }
        }
    }
}

/// The planes of the first picture in the AV1 data `obus`.
#[allow(unsafe_code)]
fn planes(obus: &[u8]) -> Result<Planes, String> {
    let failed = || "its AV1 data cannot be decoded".to_owned();
    let mut settings = std::mem::MaybeUninit::<Dav1dSettings>::uninit();
    // SAFETY: the settings are written whole by the call.
    let mut settings = unsafe {
        dav1d::dav1d_default_settings(NonNull::from(&mut settings).cast());
        settings.assume_init()
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    settings.n_threads = threads.min(8) as i32;
    // A picture is handed out as soon as it is decoded: there is one.
    settings.max_frame_delay = 1;
    settings.frame_size_limit = MOST_PIXELS as u32;
    let mut decoder = Decoder {
        context: None,
        data: Dav1dData::default(),
        picture: Dav1dPicture::default(),
    };
    // SAFETY: both are places the call may read and write.
    let opened = unsafe {
        dav1d::dav1d_open(
            Some(NonNull::from(&mut decoder.context)),
            Some(NonNull::from(&mut settings)),
        )
    };
    if opened.0 != 0 || decoder.context.is_none() {
        return Err(failed());
    }
    // SAFETY: the decoder makes room of that length, and `obus` is
    // copied into just that room.
    unsafe {
        let room = dav1d::dav1d_data_create(Some(NonNull::from(&mut decoder.data)), obus.len());
        if room.is_null() {
            return Err(failed());
        }
        std::ptr::copy_nonoverlapping(obus.as_ptr(), room, obus.len());
    }
    // The decoder takes the data in as far as it has room, and has a
    // picture once it took enough. When it takes no more and has none,
    // there is none.
    let mut got = false;
    let mut idle = 0;
    while !got && idle < 4 {
        let left = decoder.data.sz;
        // SAFETY: the context is open, and the data and the picture are
        // the decoder's own or empty.
        let had = unsafe {
            if left > 0 {
                let data = Some(NonNull::from(&mut decoder.data));
                dav1d::dav1d_send_data(decoder.context, data);
            }
            let picture = Some(NonNull::from(&mut decoder.picture));
            dav1d::dav1d_get_picture(decoder.context, picture)
        };
        got = had.0 == 0;
        if decoder.data.sz == left {
            idle += 1;
        }
    }
    if !got {
        return Err(failed());
    }
    let picture = &decoder.picture;
    let (width, height) = (picture.p.w as usize, picture.p.h as usize);
    let bits = picture.p.bpc as u32;
    if width == 0 || height == 0 || !(8..=16).contains(&bits) {
        return Err(failed());
    }
    let sub = match picture.p.layout {
        DAV1D_PIXEL_LAYOUT_I420 => (1, 1),
        DAV1D_PIXEL_LAYOUT_I422 => (1, 0),
        _ => (0, 0),
    };
    let grey = picture.p.layout == DAV1D_PIXEL_LAYOUT_I400;
    // The rows of a plane, without what pads each to the stride.
    let plane = |n: usize, width: usize, height: usize| -> Result<Vec<u16>, String> {
        let stride = picture.stride[n.min(1)];
        let start = picture.data[n].ok_or_else(failed)?.as_ptr() as *const u8;
        let wide = if bits > 8 { 2 } else { 1 };
        if stride < (width * wide) as isize {
            return Err(failed());
        }
        let mut samples = Vec::with_capacity(width * height);
        for row in 0..height {
            // SAFETY: a plane the decoder handed out has `height` rows,
            // `stride` bytes apart, each at least as long as its samples.
            let bytes = unsafe {
                std::slice::from_raw_parts(start.offset(row as isize * stride), width * wide)
            };
            match wide {
                1 => samples.extend(bytes.iter().map(|b| u16::from(*b))),
                _ => samples.extend(
                    bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|two| u16::from_ne_bytes(*two)),
                ),
            }
        }
        Ok(samples)
    };
    let chroma = (width.div_ceil(1 << sub.0), height.div_ceil(1 << sub.1));
    let (matrix, full) = match picture.seq_hdr {
        // SAFETY: a picture the decoder handed out has its sequence
        // header for as long as it is held.
        Some(header) => unsafe {
            let header = header.as_ref();
            (header.mtrx, header.color_range != 0)
        },
        None => (2, false),
    };
    Ok(Planes {
        width,
        height,
        y: plane(0, width, height)?,
        u: if grey {
            Vec::new()
        } else {
            plane(1, chroma.0, chroma.1)?
        },
        v: if grey {
            Vec::new()
        } else {
            plane(2, chroma.0, chroma.1)?
        },
        sub,
        bits,
        matrix,
        full,
    })
}
