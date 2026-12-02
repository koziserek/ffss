//! A PDF file as a picture of one of its pages, drawn by `hayro`, which
//! is all in Rust.
//!
//! A page is drawn from what it says, not made smaller from a picture
//! of it: each size it is asked for is drawn anew, so that a closer look
//! at a page has letters as sharp as at any other size. Its full size is
//! [`SCALE`] pixels for each point (a 72nd of an inch).
//!
//! `hayro` is young, and a file it cannot cope with may make it panic.
//! That is caught here, and the file is then shown as the bytes it is,
//! as a picture that cannot be read is. While a page is drawn,
//! [`drawing`] says so, for whatever reports panics to leave this one
//! alone.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use super::{Page, Picture};

/// How many pixels a page has at its full size for each of its points:
/// 288 to an inch, as fine as a printer.
const SCALE: f64 = 4.0;

/// How many bytes into the file its first line may be: some programs
/// put a little before it.
const SEEK: usize = 1024;

/// The longest side `hayro` draws, in pixels.
const LONGEST: u32 = u16::MAX as u32;

/// Why a page could not be drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Unread {
    /// The file is locked with a password.
    Locked,
    Other(String),
}

impl Unread {
    pub(super) fn said(self) -> String {
        match self {
            Unread::Locked => "The PDF is locked with a password".to_owned(),
            Unread::Other(why) => why,
        }
    }
}

thread_local! {
    static DRAWING: Cell<bool> = const { Cell::new(false) };
}

/// Whether this thread is drawing a page now: a panic then is caught,
/// and is no fault of the app's.
pub fn drawing() -> bool {
    DRAWING.with(Cell::get)
}

/// Whether a file that starts with `head` is a PDF file.
pub(super) fn is_pdf(head: &[u8]) -> bool {
    memchr::memmem::find(&head[..head.len().min(SEEK)], b"%PDF-").is_some()
}

/// Page `at` of the PDF file at `path`, counted from 0 (the last one
/// where it has fewer), drawn with at most `most` pixels and no side
/// longer than `side`.
pub(super) fn page(path: &Path, at: usize, most: u64, side: u32) -> Result<Picture, Unread> {
    let data = std::fs::read(path).map_err(|e| Unread::Other(e.to_string()))?;
    DRAWING.with(|d| d.set(true));
    let drawn = catch_unwind(AssertUnwindSafe(|| draw(data, at, most, side)));
    DRAWING.with(|d| d.set(false));
    drawn.unwrap_or_else(|_| Err(Unread::Other("the PDF could not be drawn".into())))
}

fn draw(data: Vec<u8>, at: usize, most: u64, side: u32) -> Result<Picture, Unread> {
    let pdf = Pdf::new(data).map_err(|e| match e {
        LoadPdfError::Decryption(_) => Unread::Locked,
        LoadPdfError::Invalid => Unread::Other("it is not a PDF that can be read".into()),
    })?;
    let pages = pdf.pages();
    let Some(last) = pages.len().checked_sub(1) else {
        return Err(Unread::Other("the PDF has no pages".into()));
    };
    let at = at.min(last);
    let page = &pages[at];
    // In points, turned as the page says it is to be read.
    let (wide, high) = page.render_dimensions();
    let (wide, high) = (f64::from(wide), f64::from(high));
    if !(wide >= 1.0 && high >= 1.0) {
        return Err(Unread::Other("the page has no size".into()));
    }
    let pixels = |points: f64| (points * SCALE).round().max(1.0) as u32;
    let full = (pixels(wide), pixels(high));
    let (w, h) = super::small(full, most, side.min(LONGEST));
    let settings = PixmapSettings {
        x_scale: (f64::from(w) / wide) as f32,
        y_scale: (f64::from(h) / high) as f32,
        bg_color: WHITE,
    };
    let drawn = hayro::render(
        page,
        &RenderCache::new(),
        &Default::default(),
        &RenderSettings::default(),
        &settings,
    );
    let (w, h) = (u32::from(drawn.width()), u32::from(drawn.height()));
    if w == 0 || h == 0 {
        return Err(Unread::Other("the page has no size".into()));
    }
    let mm = |points: f64| (points * 25.4 / 72.0).round() as u32;
    Ok(Picture {
        width: w,
        height: h,
        rgba: drawn.take_rgba8(ImageAlphaType::Alpha).into(),
        id: super::next_id(),
        full,
        kind: "PDF",
        page: Some(Page {
            at,
            of: pages.len(),
            mm: (mm(wide), mm(high)),
        }),
    })
}
