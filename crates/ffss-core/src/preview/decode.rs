//! Which kind of picture a file is, told by how it starts, and its
//! pixels. The kinds the `image` library reads go through it; JPEG XL,
//! HEIC and AVIF each have a decoder of their own, all in Rust; and of a
//! camera's raw file the picture is shown that the camera put in it
//! (`raw.rs`).
//!
//! A picture that says how it is turned (a photo taken with the camera
//! on its side) is turned that way.

use std::io::{BufRead, BufReader, Cursor, Seek};
use std::path::Path;

use image::{DynamicImage, ImageDecoder as _, ImageFormat, RgbaImage};

use super::raw::{self, Raw};

/// A kind of picture that can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// One that the `image` library reads.
    Usual(ImageFormat),
    Jxl,
    Heic,
    Avif,
    /// A file made the way HEIC and AVIF files are that does not say
    /// which of the two it is.
    Heif,
    Raw(Raw),
}

/// The kind of picture a file is that starts with `head`. The name
/// counts only where the start of the file does not tell.
pub(super) fn kind(head: &[u8], path: &Path) -> Option<Kind> {
    let ends_with = |names: &[&str]| {
        let name = path.extension().and_then(|e| e.to_str());
        name.is_some_and(|e| names.contains(&e.to_ascii_lowercase().as_str()))
    };
    // A JPEG XL file is the picture's data alone or that in boxes.
    const JXL_BOXES: &[u8] = b"\0\0\0\x0cJXL \r\n\x87\n";
    if head.starts_with(&[0xff, 0x0a]) || head.starts_with(JXL_BOXES) {
        return Some(Kind::Jxl);
    }
    if head.starts_with(b"FUJIFILMCCD-RAW") {
        return Some(Kind::Raw(Raw::Raf));
    }
    // The raw files of some cameras are TIFF files with a number of
    // their own where a TIFF file has 42.
    let own_tiff = [&b"IIRO"[..], b"IIRS", b"MMOR", b"IIU\0"];
    let tiff = [&b"II*\0"[..], b"MM\0*"];
    let starts = |with: &[&[u8]]| with.iter().any(|w| head.starts_with(w));
    if starts(&own_tiff) || (starts(&tiff) && ends_with(raw::TIFF_NAMES)) {
        return Some(Kind::Raw(Raw::Tiff));
    }
    // The first box of a file made of boxes names what it holds: one
    // name first, then others it can also be read as.
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        let size = u32::from_be_bytes(head[..4].try_into().expect("four")) as usize;
        let names = head.get(8..size.clamp(12, head.len()))?;
        // The second four bytes are a version, not a name.
        let named = |name: &[u8; 4]| {
            let mut names = names.as_chunks::<4>().0.iter().enumerate();
            names.any(|(n, has)| n != 1 && has == name)
        };
        let any = |of: &[&[u8; 4]]| of.iter().any(|name| named(name));
        return if any(&[b"avif", b"avis"]) {
            Some(Kind::Avif)
        } else if any(&[b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx"]) {
            Some(Kind::Heic)
        } else if any(&[b"mif1", b"msf1"]) {
            Some(Kind::Heif)
        } else if named(b"crx ") {
            Some(Kind::Raw(Raw::Cr3))
        } else {
            None
        };
    }
    match image::guess_format(head) {
        Ok(format) => Some(Kind::Usual(format)),
        // A TGA file starts with nothing that tells.
        Err(_) if ends_with(&["tga"]) => Some(Kind::Usual(ImageFormat::Tga)),
        Err(_) => None,
    }
}

/// What a kind of picture is called.
fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Jxl => "JPEG XL",
        Kind::Heic | Kind::Heif => "HEIC",
        Kind::Avif => "AVIF",
        Kind::Raw(_) => "the picture the camera put in its raw file",
        Kind::Usual(format) => match format {
            ImageFormat::Png => "PNG",
            ImageFormat::Jpeg => "JPEG",
            ImageFormat::Gif => "GIF",
            ImageFormat::WebP => "WebP",
            ImageFormat::Pnm => "PNM",
            ImageFormat::Tiff => "TIFF",
            ImageFormat::Tga => "TGA",
            ImageFormat::Dds => "DDS",
            ImageFormat::Bmp => "BMP",
            ImageFormat::Ico => "ICO",
            ImageFormat::Hdr => "Radiance HDR",
            ImageFormat::OpenExr => "OpenEXR",
            ImageFormat::Farbfeld => "farbfeld",
            ImageFormat::Qoi => "QOI",
            _ => "picture",
        },
    }
}

/// The pixels of the picture in the file at `path`, and what its kind
/// is called.
pub(super) fn decode(path: &Path, kind: Kind) -> Result<(RgbaImage, &'static str), String> {
    let open = || std::fs::File::open(path).map_err(|e| e.to_string());
    let whole = || std::fs::read(path).map_err(|e| e.to_string());
    let pixels = match kind {
        Kind::Usual(format) => usual(BufReader::new(open()?), format, None)?,
        Kind::Jxl => {
            let decoder = jxl_oxide::integration::JxlDecoder::new(BufReader::new(open()?));
            let decoder = decoder.map_err(|e| e.to_string())?;
            let picture = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
            picture.into_rgba8()
        }
        Kind::Heic => heic(&whole()?)?,
        Kind::Avif => super::avif::decode(&whole()?)?,
        Kind::Heif => {
            let file = whole()?;
            match heic(&file) {
                Ok(picture) => picture,
                Err(_) => return Ok((super::avif::decode(&file)?, name(Kind::Avif))),
            }
        }
        Kind::Raw(raw) => {
            let mut file = BufReader::new(open()?);
            let (places, turned) = raw::jpegs(&mut file, raw);
            // The longest that is a picture: the first few are tried.
            let mut pictures = places.into_iter().take(4).filter_map(|place| {
                let jpeg = raw::read_jpeg(&mut file, place)?;
                usual(Cursor::new(jpeg), ImageFormat::Jpeg, turned).ok()
            });
            (pictures.next()).ok_or("the camera put no picture in it that can be shown")?
        }
    };
    Ok((pixels, name(kind)))
}

/// A picture of a kind that the `image` library reads. It is turned as
/// it says itself, or as `turned` says where it says nothing: as Exif
/// counts it, from 1 to 8.
fn usual(
    from: impl BufRead + Seek,
    format: ImageFormat,
    turned: Option<u8>,
) -> Result<RgbaImage, String> {
    use image::metadata::Orientation;
    let read = || -> image::ImageResult<DynamicImage> {
        let mut decoder = image::ImageReader::with_format(from, format).into_decoder()?;
        let said = decoder.orientation()?;
        let turned = match said {
            Orientation::NoTransforms => turned.and_then(Orientation::from_exif),
            said => Some(said),
        };
        let mut picture = DynamicImage::from_decoder(decoder)?;
        if let Some(turned) = turned {
            picture.apply_orientation(turned);
        }
        Ok(picture)
    };
    read()
        .map(DynamicImage::into_rgba8)
        .map_err(|e| e.to_string())
}

/// The picture in the HEIC file whose bytes are `file`.
#[cfg(feature = "heic")]
fn heic(file: &[u8]) -> Result<RgbaImage, String> {
    let options = heic_rs::DecodeOptions {
        layout: heic_rs::PixelLayout::Rgba8,
        ..Default::default()
    };
    let picture = heic_rs::decode(file, &options).map_err(|e| e.to_string())?;
    RgbaImage::from_raw(picture.width, picture.height, picture.data)
        .ok_or_else(|| "it has not as many pixels as it says".to_owned())
}

#[cfg(not(feature = "heic"))]
fn heic(_: &[u8]) -> Result<RgbaImage, String> {
    Err("this build does not read HEIC pictures".into())
}
