//! The UI font: egui's default, or Terminus without anti-aliasing.
//! Either way egui's monospace font stands behind the proportional one,
//! for the arrows and other signs it lacks.
//!
//! egui draws every font from its outlines, anti-aliased. Terminus TTF
//! (bundled unmodified, SIL Open Font License, see `assets/fonts/`) also
//! carries the original Terminus bitmaps at 12, 14, 16, 18, 20, 22, 24, 28
//! and 32 pixels. A glyph rasterizer hands egui those bitmaps instead, so
//! every pixel is fully on or off. Its outlines are only used for line
//! metrics, and for text drawn at a size with no bitmap (for example on a
//! screen scaled by 150 %), which then looks soft.

use std::sync::Arc;

use egui::epaint::text::{
    FontData, FontDefinitions, FontTweak, GlyphBitmap, GlyphRasterizer, GlyphRasterizerRequest,
    RasterizedGlyph,
};
use egui::{FontFamily, FontPriority, TextStyle};
use serde::{Deserialize, Serialize};
use skrifa::bitmap::{BitmapData, BitmapStrikes};
use skrifa::{FontRef, MetadataProvider as _};

static TERMINUS: &[u8] = include_bytes!("../assets/fonts/TerminusTTF.ttf");

/// The pixel sizes Terminus has bitmaps for.
pub const TERMINUS_SIZES: [u8; 9] = [12, 14, 16, 18, 20, 22, 24, 28, 32];

/// The sizes View > Font offers. Headings and text painted on canvases
/// still use the other bitmap sizes.
pub const MENU_SIZES: [u8; 3] = [12, 16, 32];

/// The font the whole app is drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FontChoice {
    /// egui's own fonts, anti-aliased.
    #[default]
    Default,
    /// Terminus at this many pixels, one of [`MENU_SIZES`].
    Terminus(u8),
}

impl FontChoice {
    pub fn label(self) -> String {
        match self {
            FontChoice::Default => "Default (smooth)".into(),
            FontChoice::Terminus(px) => format!("Terminus {px}"),
        }
    }

    /// A saved size the menu does not offer becomes the nearest one it
    /// does, the larger one when two are as near.
    pub fn sanitized(self) -> Self {
        match self {
            FontChoice::Terminus(px) => FontChoice::Terminus(
                *MENU_SIZES
                    .iter()
                    .min_by_key(|s| (s.abs_diff(px), std::cmp::Reverse(**s)))
                    .expect("sizes are not empty"),
            ),
            d => d,
        }
    }
}

/// Installs `choice` as the font of every text style.
pub fn apply(ctx: &egui::Context, choice: FontChoice) {
    let choice = choice.sanitized();
    ctx.data_mut(|d| d.insert_temp(choice_id(), choice));
    let defaults = egui::Style::default();
    let mut defs = FontDefinitions::default();
    // Ubuntu, egui's proportional font, has no arrows (→, ⇒, ←), which
    // models write often; Hack, its monospace font, has them.
    if let Some(proportional) = defs.families.get_mut(&FontFamily::Proportional)
        && !proportional.iter().any(|f| f == "Hack")
    {
        proportional.push("Hack".into());
    }
    match choice {
        FontChoice::Default => {
            ctx.set_fonts(defs);
            ctx.set_glyph_rasterizers(Vec::new());
            ctx.all_styles_mut(|s| {
                s.text_styles = defaults.text_styles.clone();
                s.spacing.interact_size = defaults.spacing.interact_size;
            });
        }
        FontChoice::Terminus(px) => {
            let tweak = FontTweak {
                // Whole pixels only, also for the outline fallback.
                subpixel_binning: Some(false),
                ..Default::default()
            };
            defs.font_data.insert(
                "Terminus".into(),
                Arc::new(FontData::from_static(TERMINUS).tweak(tweak)),
            );
            // egui's fonts stay behind it for what Terminus lacks (emoji).
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                defs.families
                    .entry(family)
                    .or_default()
                    .insert(0, "Terminus".into());
            }
            ctx.set_fonts(defs);
            ctx.set_glyph_rasterizers(vec![bitmap_rasterizer()]);
            let size = f32::from(px);
            let heading = TERMINUS_SIZES
                .iter()
                .copied()
                .find(|s| *s >= px + 6)
                .unwrap_or(px);
            ctx.all_styles_mut(|s| {
                for (style, font) in s.text_styles.iter_mut() {
                    font.size = match style {
                        TextStyle::Heading => f32::from(heading),
                        _ => size,
                    };
                }
                // Room for the taller text in buttons and rows.
                s.spacing.interact_size = defaults.spacing.interact_size;
                s.spacing.interact_size.y = s.spacing.interact_size.y.max(size + 4.0);
            });
        }
    }
}

fn choice_id() -> egui::Id {
    egui::Id::unique("ui::font_choice")
}

/// Whether Terminus is the font the app is drawn with.
pub fn is_terminus(ctx: &egui::Context) -> bool {
    matches!(
        ctx.data(|d| d.get_temp::<FontChoice>(choice_id())),
        Some(FontChoice::Terminus(_))
    )
}

/// The size for text painted straight onto a canvas with a fixed layout:
/// `default` with egui's fonts. With Terminus, its size, but no more than
/// the `room` the layout has, and always one it has a bitmap for.
pub fn painted_size(ctx: &egui::Context, default: f32, room: u8) -> f32 {
    match ctx.data(|d| d.get_temp::<FontChoice>(choice_id())) {
        Some(FontChoice::Terminus(px)) => f32::from(
            TERMINUS_SIZES
                .iter()
                .copied()
                .filter(|s| *s <= px.min(room))
                .max()
                .unwrap_or(TERMINUS_SIZES[0]),
        ),
        _ => default,
    }
}

/// The size to draw text of about `wanted` points at, such as a heading
/// set larger than the text under it: `wanted` with egui's fonts, and with
/// Terminus the nearest size it has a bitmap for, so the text stays sharp.
pub fn nearest_size(ctx: &egui::Context, wanted: f32) -> f32 {
    match ctx.data(|d| d.get_temp::<FontChoice>(choice_id())) {
        Some(FontChoice::Terminus(_)) => f32::from(
            *TERMINUS_SIZES
                .iter()
                .min_by(|a, b| {
                    let far = |s: &u8| (f32::from(*s) - wanted).abs();
                    far(a).total_cmp(&far(b))
                })
                .expect("sizes are not empty"),
        ),
        _ => wanted.round(),
    }
}

/// Draws Terminus glyphs from the font's embedded bitmaps when one exists
/// for the requested pixel size.
fn bitmap_rasterizer() -> GlyphRasterizer {
    GlyphRasterizer::new("ui::terminus_bitmaps", terminus_bitmap)
        .with_priority(FontPriority::Highest)
}

fn terminus_bitmap(req: &GlyphRasterizerRequest<'_>) -> Option<RasterizedGlyph> {
    let mut chars = req.cluster.chars();
    let (c, None) = (chars.next()?, chars.next()) else {
        return None;
    };
    let px = req.font_size_px;
    if (px - px.round()).abs() > 0.01 {
        return None;
    }
    let font = FontRef::new(TERMINUS).ok()?;
    let glyph_id = font.charmap().map(c)?;
    let strike = BitmapStrikes::new(&font)
        .iter()
        .find(|s| s.ppem() == px.round())?;
    let glyph = strike.get(glyph_id)?;
    let advance = glyph.advance?;
    let (w, h) = (glyph.width, glyph.height);
    let image = match &glyph.data {
        BitmapData::Mask(mask) => {
            let alpha = mask.decode(w, h).ok()?;
            egui::ColorImage::new(
                [w as usize, h as usize],
                alpha
                    .into_iter()
                    .map(|a| egui::Color32::from_white_alpha(if a >= 128 { 255 } else { 0 }))
                    .collect(),
            )
        }
        _ => return None,
    };
    Some(RasterizedGlyph {
        bitmap: GlyphBitmap {
            image,
            // From the pen position on the baseline to the top-left pixel.
            offset_px: egui::vec2(glyph.inner_bearing_x, -glyph.inner_bearing_y),
            is_color: false,
        },
        advance_px: advance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(cluster: &str, px: f32) -> Option<RasterizedGlyph> {
        terminus_bitmap(&GlyphRasterizerRequest {
            cluster,
            family: &FontFamily::Proportional,
            font_size_px: px,
            subpixel_offset_px: 0.0,
        })
    }

    #[test]
    fn every_size_has_sharp_bitmaps() {
        for px in TERMINUS_SIZES {
            let g = request("A", f32::from(px)).expect("bitmap");
            // Terminus cells are about half as wide as tall, in whole pixels.
            let half = f32::from(px) / 2.0;
            assert!((g.advance_px - half).abs() <= 1.0, "{px}");
            assert_eq!(g.advance_px.fract(), 0.0);
            let img = &g.bitmap.image;
            assert!(img.size[1] > usize::from(px) / 2);
            assert!(
                img.pixels.iter().all(|p| p.a() == 0 || p.a() == 255),
                "{px}: only fully on or off pixels"
            );
            assert!(img.pixels.iter().any(|p| p.a() == 255));
        }
    }

    #[test]
    fn other_sizes_and_missing_glyphs_fall_back_to_outlines() {
        assert!(request("A", 15.0).is_none());
        assert!(request("A", 16.5).is_none());
        assert!(request("🔍", 16.0).is_none());
    }

    #[test]
    fn arrows_are_drawn_in_every_font() {
        for choice in [FontChoice::Default, FontChoice::Terminus(16)] {
            let ctx = egui::Context::default();
            apply(&ctx, choice);
            ctx.run_ui(Default::default(), |_| {})
                .textures_delta
                .clear();
            let font = egui::FontId::proportional(14.0);
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&font, "→ ← ⇒")),
                "{choice:?}"
            );
        }
    }

    #[test]
    fn saved_sizes_snap_to_a_bitmap_size() {
        assert_eq!(
            FontChoice::Terminus(17).sanitized(),
            FontChoice::Terminus(16)
        );
        // Sizes earlier versions offered move to the nearest one left.
        for (old, now) in [(14, 16), (18, 16), (20, 16), (22, 16), (24, 32), (28, 32)] {
            assert_eq!(
                FontChoice::Terminus(old).sanitized(),
                FontChoice::Terminus(now),
                "{old}"
            );
        }
        for px in MENU_SIZES {
            assert_eq!(
                FontChoice::Terminus(px).sanitized(),
                FontChoice::Terminus(px)
            );
        }
        assert_eq!(
            FontChoice::Terminus(40).sanitized(),
            FontChoice::Terminus(32)
        );
    }
}
