//! The UI font: egui's default, Iosevka, IBM Plex, or Terminus without
//! anti-aliasing. Whichever it is, egui's fonts stand behind it for the
//! signs it lacks (emoji, and the arrows of egui's monospace font).
//!
//! Text is drawn in one of three kinds: the interface (egui's
//! proportional family), text that needs columns (egui's monospace
//! family), and the lists of files ([`list_font`]). Most choices use one
//! font for all three. IBM Plex is Plex Sans for the interface and Plex
//! Mono for the other two.
//!
//! Iosevka is a trimmed build (see `assets/fonts/README.md`): it has no
//! ligatures, so `->` in a file name stays two signs. The Plex fonts are
//! unmodified, as their licence reserves the name for unmodified files.
//!
//! egui draws every font from its outlines, anti-aliased. Terminus TTF
//! (bundled unmodified, SIL Open Font License, see `assets/fonts/`) also
//! carries the original Terminus bitmaps at 12, 14, 16, 18, 20, 22, 24, 28
//! and 32 pixels. A glyph rasterizer hands egui those bitmaps instead, so
//! every pixel is fully on or off. Its outlines are only used for line
//! metrics, and for text drawn at a size with no bitmap (for example on a
//! screen scaled by 150 %), which then looks soft.
//!
//! The Terminal pane has a family of its own ([`terminal_font`]): the
//! monospace one, with the Nerd Font symbols right behind its letters,
//! and without egui's one-colour emoji. Programs in a terminal write the
//! icons of Nerd Fonts, which are in the Private Use Area, where egui's
//! Ubuntu and emoji fonts have signs of their own: without the symbols
//! font in front of them, an icon came out as some other sign. Emoji come
//! from the system's fonts there, in colour (Noto Color Emoji, Apple
//! Color Emoji, Segoe UI Emoji), and egui's one-colour ones only stand in
//! when the system has none, as in a sandbox that sees no fonts.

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
static IOSEVKA: &[u8] = include_bytes!("../assets/fonts/Iosevka-Trimmed.ttf");
static PLEX_SANS: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf");
static PLEX_MONO: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf");
static NERD_SYMBOLS: &[u8] = include_bytes!("../assets/fonts/SymbolsNerdFontMono-Regular.ttf");

/// egui's emoji fonts, drawn in one colour.
const MONOCHROME_EMOJI: [&str; 2] = ["NotoEmoji-Regular", "emoji-icon-font"];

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
    /// Iosevka for everything, anti-aliased.
    Iosevka,
    /// IBM Plex Sans for the interface and IBM Plex Mono for the lists
    /// of files and for text in columns, anti-aliased.
    Plex,
}

impl FontChoice {
    pub fn label(self) -> String {
        match self {
            FontChoice::Default => "Default (smooth)".into(),
            FontChoice::Terminus(px) => format!("Terminus {px}"),
            FontChoice::Iosevka => "Iosevka".into(),
            FontChoice::Plex => "IBM Plex (Sans, lists in Mono)".into(),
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
///
/// An app with a Terminal pane calls [`apply_with_terminal`] in place of
/// this. What the pane's family takes (the Nerd Font symbols, which are
/// most of the fonts' size, and a look through the system's fonts for
/// its colour emoji) is then no part of an app that has no such pane.
pub fn apply(ctx: &egui::Context, choice: FontChoice) {
    install(ctx, choice, None);
}

/// [`apply`], and the family of the Terminal pane with it
/// ([`terminal_font`]).
pub fn apply_with_terminal(ctx: &egui::Context, choice: FontChoice) {
    // Once for the context: the providers are kept through a change of
    // the fonts, and asked after the system's (added by eframe first).
    let id = terminal_id();
    if !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
        ctx.data_mut(|d| d.insert_temp(id, true));
        ctx.add_font_provider(Arc::new(TerminalEmoji::new()));
    }
    install(ctx, choice, Some(add_terminal_family));
}

/// Where a context keeps that it has the family of the Terminal pane.
fn terminal_id() -> egui::Id {
    egui::Id::unique("ui::terminal_emoji")
}

/// What [`apply`] and [`apply_with_terminal`] do: `more` adds families
/// of its own to the fonts before they are set.
fn install(ctx: &egui::Context, choice: FontChoice, more: Option<fn(&mut FontDefinitions)>) {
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
    let front = |defs: &mut FontDefinitions, name: &str, data: &'static [u8], of: &[FontFamily]| {
        defs.font_data
            .insert(name.into(), Arc::new(FontData::from_static(data)));
        for family in of {
            defs.families
                .entry(family.clone())
                .or_default()
                .insert(0, name.into());
        }
    };
    let both = [FontFamily::Proportional, FontFamily::Monospace];
    match choice {
        FontChoice::Default | FontChoice::Iosevka | FontChoice::Plex => {
            match choice {
                FontChoice::Iosevka => front(&mut defs, "Iosevka", IOSEVKA, &both),
                FontChoice::Plex => {
                    front(&mut defs, "IBM Plex Sans", PLEX_SANS, &both[..1]);
                    front(&mut defs, "IBM Plex Mono", PLEX_MONO, &both[1..]);
                }
                _ => {}
            }
            if let Some(more) = more {
                more(&mut defs);
            }
            ctx.set_fonts(defs);
            ctx.set_glyph_rasterizers(Vec::new());
            ctx.all_styles_mut(|s| {
                s.text_styles = defaults.text_styles.clone();
                let body = TextStyle::Body.resolve(s);
                let list = match choice {
                    FontChoice::Plex => egui::FontId::monospace(body.size),
                    _ => body,
                };
                s.text_styles.insert(list_style(), list);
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
            if let Some(more) = more {
                more(&mut defs);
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
                s.text_styles
                    .insert(list_style(), egui::FontId::proportional(size));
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

fn terminal_family() -> FontFamily {
    FontFamily::Name("terminal".into())
}

/// The font of the Terminal pane, as large as the monospace text style.
/// The monospace font itself until [`apply_with_terminal`] made the
/// pane's family.
pub fn terminal_font(ctx: &egui::Context, style: &egui::Style) -> egui::FontId {
    let mono = TextStyle::Monospace.resolve(style);
    match ctx.data(|d| d.get_temp::<bool>(terminal_id())) {
        Some(true) => egui::FontId::new(mono.size, terminal_family()),
        _ => mono,
    }
}

/// The family of the Terminal pane: the monospace family with the Nerd
/// Font symbols behind the fonts of letters, before any other font that
/// has signs of its own in the Private Use Area (Ubuntu, egui's icons),
/// and without egui's one-colour emoji: [`TerminalEmoji`] puts the
/// system's colour ones in their place.
fn add_terminal_family(defs: &mut FontDefinitions) {
    defs.font_data.insert(
        "Symbols Nerd Font Mono".into(),
        Arc::new(FontData::from_static(NERD_SYMBOLS)),
    );
    let mono = (defs.families.get(&FontFamily::Monospace).cloned()).unwrap_or_default();
    let mut family: Vec<String> = (mono.into_iter())
        .filter(|f| !MONOCHROME_EMOJI.contains(&f.as_str()))
        .collect();
    let letters = (family.iter().position(|f| f == "Hack")).map_or(family.len(), |at| at + 1);
    family.insert(letters, "Symbols Nerd Font Mono".into());
    defs.families.insert(terminal_family(), family);
}

/// The emoji of the Terminal pane. In front, after the fonts of the
/// family, the system's colour emoji font: before any font the system's
/// fallback finds for a sign, which may be a one-colour one (Unifont, or
/// DejaVu for a few) that would then also be asked first for the emoji
/// after it. Last, once the system has nothing, egui's one-colour emoji.
struct TerminalEmoji {
    monochrome: Vec<(String, Arc<FontData>)>,
}

impl TerminalEmoji {
    fn new() -> Self {
        // Looking through the system's fonts takes a while: it starts
        // now, and the first Terminal pane waits for what is left of it.
        // A page in a browser has no threads and sees no fonts of the
        // system: it is asked nothing.
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(|| COLOR_EMOJI.get_or_init(color_emoji));
        let mut all = FontDefinitions::default().font_data;
        let monochrome = (MONOCHROME_EMOJI.iter())
            .filter_map(|name| Some(((*name).to_owned(), all.remove(*name)?)))
            .collect();
        TerminalEmoji { monochrome }
    }
}

static COLOR_EMOJI: std::sync::OnceLock<Option<(String, FontData)>> = std::sync::OnceLock::new();

/// The system's emoji font that draws in colour: Noto Color Emoji, Apple
/// Color Emoji or Segoe UI Emoji. None if it has none (a sandbox that sees
/// none of the system's fonts).
fn color_emoji() -> Option<(String, FontData)> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    use fontique::{Collection, CollectionOptions, GenericFamily, QueryFamily, QueryStatus};
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let mut cache = fontique::SourceCache::default();
    let mut query = collection.query(&mut cache);
    query.set_families([QueryFamily::Generic(GenericFamily::Emoji)]);
    let mut found = None;
    query.matches_with(|font| {
        if has_color(font.blob.as_ref(), font.index) {
            found = Some(font.clone());
            QueryStatus::Stop
        } else {
            QueryStatus::Continue
        }
    });
    drop(query);
    let font = found?;
    let family = collection.family_name(font.family.0).unwrap_or("emoji");
    let (blob, _) = font.blob.into_raw_parts();
    Some((
        format!("system:{family}"),
        FontData::from_blob(blob, font.index),
    ))
}

/// Whether the font has glyphs in colour: layers (`COLR`) or pictures
/// (`CBDT`, `sbix`).
fn has_color(data: &[u8], index: u32) -> bool {
    use skrifa::raw::TableProvider as _;
    FontRef::from_index(data, index)
        .is_ok_and(|f| f.colr().is_ok() || f.cbdt().is_ok() || f.sbix().is_ok())
}

impl egui::FontProvider for TerminalEmoji {
    fn fonts_for_family(&self, family: &FontFamily) -> Vec<egui::FontInsert> {
        if *family != terminal_family() {
            return Vec::new();
        }
        let Some((name, data)) = COLOR_EMOJI.get_or_init(color_emoji) else {
            return Vec::new();
        };
        vec![egui::FontInsert::new(
            name,
            data.clone(),
            vec![egui::InsertFontFamily {
                family: terminal_family(),
                priority: FontPriority::Lowest,
            }],
        )]
    }

    fn font_for(&self, request: &egui::FallbackRequest<'_>) -> Option<egui::FontInsert> {
        if *request.family != terminal_family() {
            return None;
        }
        let c = request.cluster.chars().next()?;
        let (name, data) = self.monochrome.iter().find(|(_, data)| {
            FontRef::from_index((*data.font).as_ref(), data.index)
                .is_ok_and(|f| f.charmap().map(c).is_some())
        })?;
        Some(egui::FontInsert::new(name, (**data).clone(), Vec::new()))
    }
}

fn list_style() -> TextStyle {
    TextStyle::Name("list".into())
}

/// The font for the lists of files: their names, sizes and dates. It is
/// the font of the interface, except with a choice that has one of its
/// own for lists.
pub fn list_font(style: &egui::Style) -> egui::FontId {
    (style.text_styles.get(&list_style()).cloned())
        .unwrap_or_else(|| TextStyle::Body.resolve(style))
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
    fn the_terminal_asks_the_nerd_symbols_before_any_other_private_use_signs() {
        let mut defs = FontDefinitions::default();
        add_terminal_family(&mut defs);
        let family = &defs.families[&terminal_family()];
        let at = |name: &str| family.iter().position(|f| f == name);
        let nerd = at("Symbols Nerd Font Mono").expect("in the family");
        assert_eq!(at("Hack"), Some(nerd - 1), "behind the letters");
        // Ubuntu and egui's icons have signs of their own where Nerd
        // Fonts put icons: U+F001 is a logo in Ubuntu.
        assert!(nerd < at("Ubuntu-Light").expect("kept"));
        assert!(nerd < at("egui-icons").expect("kept"));
        for name in MONOCHROME_EMOJI {
            assert_eq!(at(name), None, "{name} comes after the system's emoji");
        }
        let symbols = FontRef::new(NERD_SYMBOLS).expect("a font");
        for c in ['\u{F07B}', '\u{F001}', '\u{E0B6}', '\u{F0219}'] {
            assert!(symbols.charmap().map(c).is_some(), "{c:?}");
        }
    }

    #[test]
    fn every_font_choice_has_the_terminal_family() {
        for choice in [
            FontChoice::Default,
            FontChoice::Terminus(16),
            FontChoice::Iosevka,
            FontChoice::Plex,
        ] {
            let ctx = egui::Context::default();
            apply_with_terminal(&ctx, choice);
            ctx.run_ui(Default::default(), |_| {})
                .textures_delta
                .clear();
            let font = terminal_font(&ctx, &ctx.global_style());
            assert_eq!(font.family, terminal_family());
            assert_eq!(
                font.size,
                TextStyle::Monospace.resolve(&ctx.global_style()).size
            );
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&font, "a\u{F07B}\u{E0B4}")),
                "{choice:?}"
            );
        }
    }

    #[test]
    fn an_app_without_a_terminal_has_no_family_for_one() {
        for choice in [FontChoice::Default, FontChoice::Terminus(16)] {
            let ctx = with(choice);
            let style = ctx.global_style();
            // Its font would be the monospace one, were it asked for.
            assert_eq!(
                terminal_font(&ctx, &style),
                TextStyle::Monospace.resolve(&style)
            );
            let symbols = egui::FontId::monospace(14.0);
            assert!(!ctx.fonts_mut(|f| f.has_glyphs(&symbols, "\u{F07B}")));
        }
    }

    #[test]
    fn before_a_font_is_chosen_the_terminal_draws_in_monospace() {
        let ctx = egui::Context::default();
        let style = ctx.global_style();
        assert_eq!(
            terminal_font(&ctx, &style),
            TextStyle::Monospace.resolve(&style)
        );
    }

    #[test]
    fn egui_stands_in_for_the_emoji_the_system_lacks() {
        let emoji = TerminalEmoji {
            monochrome: TerminalEmoji::new().monochrome,
        };
        let ask = |cluster: &str, family: &FontFamily| {
            egui::FontProvider::font_for(&emoji, &egui::FallbackRequest { cluster, family })
                .map(|f| f.name)
        };
        assert_eq!(
            ask("\u{1F4FA}", &terminal_family()).as_deref(),
            Some("NotoEmoji-Regular")
        );
        // Only for the terminal: the rest of the app has them up front.
        assert_eq!(ask("\u{1F4FA}", &FontFamily::Monospace), None);
        assert_eq!(ask("\u{10FFFD}", &terminal_family()), None);
    }

    #[test]
    fn colour_is_told_by_the_tables_of_a_font() {
        assert!(!has_color(NERD_SYMBOLS, 0));
        assert!(!has_color(TERMINUS, 0));
        assert!(!has_color(b"not a font", 0));
    }

    #[test]
    fn arrows_are_drawn_in_every_font() {
        for choice in [
            FontChoice::Default,
            FontChoice::Terminus(16),
            FontChoice::Iosevka,
            FontChoice::Plex,
        ] {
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

    /// How wide `text` is in `font`, after `choice` was applied.
    fn width(ctx: &egui::Context, font: egui::FontId, text: &str) -> f32 {
        let color = egui::Color32::WHITE;
        ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, color).size().x)
    }

    fn with(choice: FontChoice) -> egui::Context {
        let ctx = egui::Context::default();
        apply(&ctx, choice);
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        ctx
    }

    #[test]
    fn iosevka_is_one_font_with_columns_everywhere() {
        let ctx = with(FontChoice::Iosevka);
        let list = list_font(&ctx.global_style());
        assert_eq!(list.family, FontFamily::Proportional);
        for font in [
            egui::FontId::proportional(14.0),
            egui::FontId::monospace(14.0),
        ] {
            assert_eq!(
                width(&ctx, font.clone(), "iiii"),
                width(&ctx, font, "MMMM"),
                "every letter is as wide as another"
            );
        }
    }

    #[test]
    fn iosevka_draws_a_name_as_it_is_written() {
        let ctx = with(FontChoice::Iosevka);
        let font = egui::FontId::proportional(14.0);
        // A ligature would draw these as fewer signs.
        for name in ["a->b", "a!=b", "a==b", "www", "a<=>b"] {
            let galley = ctx.fonts_mut(|f| {
                f.layout_no_wrap(name.to_owned(), font.clone(), egui::Color32::WHITE)
            });
            let one = width(&ctx, font.clone(), "a");
            let signs = name.chars().count() as f32;
            assert!((galley.size().x - signs * one).abs() < 0.5, "{name}");
        }
    }

    #[test]
    fn plex_has_one_font_for_the_interface_and_one_for_lists() {
        let ctx = with(FontChoice::Plex);
        let style = ctx.global_style();
        let (body, list) = (TextStyle::Body.resolve(&style), list_font(&style));
        assert_eq!(body.family, FontFamily::Proportional);
        assert_eq!(list.family, FontFamily::Monospace);
        assert_eq!(list.size, body.size);
        assert_ne!(
            width(&ctx, body.clone(), "iiii"),
            width(&ctx, body, "MMMM"),
            "Plex Sans is proportional"
        );
        assert_eq!(
            width(&ctx, list.clone(), "iiii"),
            width(&ctx, list, "MMMM"),
            "Plex Mono has columns"
        );
    }

    #[test]
    fn lists_use_the_font_of_the_interface_in_the_other_choices() {
        for choice in [
            FontChoice::Default,
            FontChoice::Terminus(16),
            FontChoice::Iosevka,
        ] {
            let ctx = with(choice);
            let style = ctx.global_style();
            assert_eq!(
                list_font(&style),
                TextStyle::Body.resolve(&style),
                "{choice:?}"
            );
        }
        // Before any choice was applied, too.
        let style = egui::Style::default();
        assert_eq!(list_font(&style), TextStyle::Body.resolve(&style));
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
