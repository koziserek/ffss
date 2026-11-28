//! Zooming the whole interface: everything is drawn larger or smaller.
//!
//! - Ctrl (⌘ on a Mac) + wheel zooms a step for each notch, wherever the
//!   pointer is. Only a turn that is more upright than sideways counts:
//!   two fingers moved sideways with Ctrl held are a swipe (see `swipe`).
//! - Zoom in, zoom out and reset zoom are commands, with the usual keys
//!   for them: they are under View, in the command search
//!   and in Keyboard shortcuts. egui's own keys for zooming are turned
//!   off, so every way to zoom comes through [`apply`].
//! - With Terminus the zoom stays at 100 %: its bitmaps are sharp only at
//!   their own sizes, and a zoomed interface asks for sizes in between.
//!   A try to zoom changes nothing and says so in the status line.
//!
//! The zoom is egui's `zoom_factor`, which eframe keeps between runs.

use egui::{Context, Event, Id, MouseWheelUnit};

use crate::fonts;

/// The furthest out and the closest in the interface zooms.
pub const MIN: f32 = 0.5;
pub const MAX: f32 = 3.0;
/// How much one step changes the zoom.
const STEP: f32 = 0.1;
/// A turn of the wheel later than this many seconds after the last one
/// starts a new notch.
const PAUSE: f64 = 0.4;

/// What a try to zoom with Terminus says.
pub const TERMINUS_WARNING: &str = "Terminus is sharp only at its own sizes, so the zoom stays \
                                    at 100 %. To zoom, choose View > Font > Default (smooth) first.";

/// One change of the zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    In,
    Out,
    Reset,
}

/// The zoom after `step` from `factor`: a tenth more or less, on a whole
/// tenth, within the limits.
pub fn next(factor: f32, step: Step) -> f32 {
    let to = match step {
        Step::In => factor + STEP,
        Step::Out => factor - STEP,
        Step::Reset => 1.0,
    };
    ((to * 10.0).round() / 10.0).clamp(MIN, MAX)
}

/// Call every frame. Leaves zooming to this module, since egui's own
/// keys for it would zoom with Terminus as well. And keeps the zoom at
/// 100 % while Terminus is the font, also a zoom set before Terminus was
/// chosen.
pub fn frame(ctx: &Context) {
    if ctx.options(|o| o.zoom_with_keyboard) {
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
    }
    if fonts::is_terminus(ctx) && ctx.zoom_factor() != 1.0 {
        ctx.set_zoom_factor(1.0);
    }
}

/// What of the wheel has not made a whole notch yet.
#[derive(Clone, Copy, Default)]
struct Wheel {
    notches: f32,
    /// When the wheel last turned.
    at: f64,
    /// The frame it was last looked at in, which may be drawn twice.
    frame: u64,
}

/// The step that this frame's turns of the wheel with Ctrl ask for, if
/// any. Call once a frame in each window.
pub fn wheel(ctx: &Context) -> Option<Step> {
    let (zoom_modifier, line) = ctx.options(|o| {
        (
            o.input_options.zoom_modifier,
            o.input_options.line_scroll_speed,
        )
    });
    // A mouse sends whole lines; a touchpad points.
    let (turned, now) = ctx.input(|i| {
        let turned: f32 = (i.events.iter())
            .filter_map(|e| match e {
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if modifiers.matches_any(zoom_modifier) && delta.y.abs() >= delta.x.abs() => {
                    Some(match unit {
                        MouseWheelUnit::Point => (delta.x + delta.y) / line,
                        MouseWheelUnit::Line => delta.x + delta.y,
                        MouseWheelUnit::Page => (delta.x + delta.y).signum(),
                    })
                }
                _ => None,
            })
            .sum();
        (turned, i.time)
    });
    if turned == 0.0 {
        return None;
    }
    let id = Id::unique(("ui::ui_zoom::wheel", ctx.viewport_id()));
    let mut wheel: Wheel = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let frame = ctx.cumulative_frame_nr();
    if wheel.frame == frame && wheel.at == now {
        return None;
    }
    if now - wheel.at > PAUSE || wheel.notches * turned < 0.0 {
        wheel.notches = 0.0;
    }
    wheel.notches += turned;
    wheel.at = now;
    wheel.frame = frame;
    // One step however far a notch is said to be: a mouse calls it
    // one line or three, a touchpad some points.
    let step = (wheel.notches.abs() >= 1.0).then(|| {
        let step = if wheel.notches > 0.0 {
            Step::In
        } else {
            Step::Out
        };
        wheel.notches = 0.0;
        step
    });
    ctx.data_mut(|d| d.insert_temp(id, wheel));
    step
}

/// Zooms by `steps`. Returns what to say in the status line: how far it
/// zoomed, or as an error why it did not.
pub fn apply(ctx: &Context, steps: Vec<Step>) -> Option<Result<String, String>> {
    if steps.is_empty() {
        return None;
    }
    if fonts::is_terminus(ctx) {
        return Some(Err(TERMINUS_WARNING.to_owned()));
    }
    let mut factor = ctx.zoom_factor();
    for step in steps {
        factor = next(factor, step);
    }
    ctx.set_zoom_factor(factor);
    Some(Ok(format!("Zoom {} %", (factor * 100.0).round())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_whole_tenths_within_the_limits() {
        assert_eq!(next(1.0, Step::In), 1.1);
        assert_eq!(next(1.1, Step::Out), 1.0);
        // A zoom from elsewhere lands on a tenth.
        assert_eq!(next(1.234, Step::In), 1.3);
        assert_eq!(next(2.5, Step::Reset), 1.0);
        let mut f = 1.0;
        for _ in 0..100 {
            f = next(f, Step::In);
        }
        assert_eq!(f, MAX);
        for _ in 0..100 {
            f = next(f, Step::Out);
        }
        assert_eq!(f, MIN);
    }

    #[test]
    fn ctrl_with_the_wheel_zooms_but_not_two_fingers_moved_sideways() {
        let turned = |x: f32, y: f32| {
            let ctx = Context::default();
            let mut step = None;
            let input = egui::RawInput {
                time: Some(1.0),
                events: vec![Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: egui::vec2(x, y),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: egui::Modifiers::COMMAND,
                }],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| step = wheel(ui.ctx()));
            output.textures_delta.clear();
            step
        };
        assert_eq!(turned(0.0, 1.0), Some(Step::In));
        assert_eq!(turned(0.0, -1.0), Some(Step::Out));
        assert_eq!(turned(3.0, 0.5), None);
    }
}
