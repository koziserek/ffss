//! The edges of the screen that Android keeps for itself.
//!
//! An Android app draws on the whole screen, under the system's bar at
//! the top (the clock on its left, the battery on its right), under the
//! strip for gestures at the bottom, and under the keyboard on the screen
//! while it shows. What lies under them shows but cannot be clicked: the
//! system takes the pen there. The Java activity says how wide those
//! edges are ([`set`]), and the app keeps out of them:
//!
//! - The top edge would be a bare strip. The app's status line goes there
//!   instead, as text only, with [`SIDE`] left free at each end for the
//!   system's clock and icons. The strip and its text stay one size on
//!   the screen, whatever the app's zoom and font are, since the system's
//!   bar does not grow with them ([`text_size`], [`side`]).
//! - The other edges are left empty, as egui's "safe area" ([`keep_out`]).
//!
//! Only the Android build is told of edges; elsewhere they stay at 0 and
//! [`top_strip`] is `None`. The tests of any system build this too.

use std::sync::Mutex;

/// What is left free at each end of the top strip for the system's clock
/// and icons, in points at a zoom of 100%.
pub const SIDE: f32 = 100.0;

/// The height of the strip's text, as a part of the strip's height.
const TEXT: f32 = 0.6;

/// The edges in the window's pixels: top, bottom, left, right.
static EDGES: Mutex<[f32; 4]> = Mutex::new([0.0; 4]);

/// Takes the edges from Android, in the window's pixels.
pub fn set(top: f32, bottom: f32, left: f32, right: f32) {
    if let Ok(mut e) = EDGES.lock() {
        *e = [top, bottom, left, right].map(|px| px.max(0.0));
    }
}

fn edges() -> [f32; 4] {
    EDGES.lock().map(|e| *e).unwrap_or_default()
}

/// How high the strip under the system's bar is, in points. `None` when
/// the system keeps nothing at the top, as on a desktop.
pub fn top_strip(ctx: &egui::Context) -> Option<f32> {
    let top = edges()[0] / ctx.pixels_per_point();
    (top > 0.0).then_some(top)
}

/// The size of the text in a strip `height` points high: by the strip,
/// not by the app's font, which may be too large to fit.
pub fn text_size(height: f32) -> f32 {
    (height * TEXT).floor().max(1.0)
}

/// What is left free at each end of the strip, in points: [`SIDE`] on
/// the screen at any zoom.
pub fn side(ctx: &egui::Context) -> f32 {
    SIDE / ctx.zoom_factor()
}

/// Tells egui to keep out of the bottom, left and right edges. The top
/// one is not among them: the status line is drawn there. Call from the
/// app's `raw_input_hook`.
pub fn keep_out(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    let [_, bottom, left, right] = edges().map(|px| px / ctx.pixels_per_point());
    if bottom + left + right <= 0.0 {
        return;
    }
    raw_input.safe_area_insets = Some(egui::SafeAreaInsets(egui::epaint::MarginF32 {
        left,
        right,
        top: 0.0,
        bottom,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_and_its_text_keep_their_size_on_the_screen() {
        let ctx = egui::Context::default();
        assert_eq!(top_strip(&ctx), None);
        let mut raw = egui::RawInput::default();
        keep_out(&ctx, &mut raw);
        assert_eq!(raw.safe_area_insets, None);

        set(48.0, 32.0, 0.0, -4.0);
        let strip = top_strip(&ctx).unwrap();
        assert_eq!(strip, 48.0 / ctx.pixels_per_point());
        assert_eq!(text_size(40.0), 24.0);
        assert_eq!(text_size(0.5), 1.0);
        keep_out(&ctx, &mut raw);
        let kept = raw.safe_area_insets.unwrap().0;
        assert_eq!((kept.top, kept.left, kept.right), (0.0, 0.0, 0.0));
        assert_eq!(kept.bottom, 32.0 / ctx.pixels_per_point());

        assert_eq!(side(&ctx) * ctx.zoom_factor(), SIDE);
        set(0.0, 0.0, 0.0, 0.0);
    }
}
