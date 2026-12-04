//! A pen and a mouse on Android: hover, their buttons and the wheel.
//!
//! The windowing library passes on from Android only what a finger does:
//! down, move, up. A pen above the screen, the buttons on its side, a
//! mouse's right button and its wheel never arrive. So the Java activity
//! (`android/` at the root of the repository) keeps every event of a pen
//! or a mouse to itself and hands it to [`push`], and the app turns what
//! gathered into egui's pointer events before each frame ([`take_into`]).
//! A finger still goes the library's way, and `touch` makes its slide a
//! scroll.
//!
//! What the buttons do:
//!
//! - The pen's tip is the left button, and so is a mouse's.
//! - The pen's first side button, or a mouse's right one, is the right
//!   button: pressed above the screen it opens the menu of what the pen
//!   points at.
//! - The pen's second side button, or a mouse's middle one, is the middle
//!   button.
//! - The pen's third side button asks for the search over every command
//!   ([`take_top_press`]): with a pen and no keyboard it is the way to
//!   everything. A Wacom pen sends it as the bit a mouse sends for its
//!   middle button, so the two are told apart by the tool.
//! - A mouse's back and forward are egui's two extra buttons.
//!
//! The tip counts as the left button only when it comes down with no side
//! button held: a pen that is pressed on the screen to steady a right or
//! middle drag would otherwise drag with the left button as well.
//!
//! Only the Android build uses this; the tests of any system build it too.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use egui::{Event, PointerButton, Pos2};

/// Android's `MotionEvent` actions, as far as they are told apart here.
pub mod action {
    pub const DOWN: i32 = 0;
    pub const UP: i32 = 1;
    pub const CANCEL: i32 = 3;
    pub const SCROLL: i32 = 8;
    pub const HOVER_EXIT: i32 = 10;
}

/// Android's `MotionEvent.BUTTON_*` bits.
mod bit {
    pub const PRIMARY: i32 = 1;
    pub const SECONDARY: i32 = 2;
    pub const TERTIARY: i32 = 4;
    pub const BACK: i32 = 8;
    pub const FORWARD: i32 = 16;
    pub const STYLUS_PRIMARY: i32 = 32;
    pub const STYLUS_SECONDARY: i32 = 64;
    /// The buttons that are not the tip of a pen.
    pub const SIDE: i32 = SECONDARY | TERTIARY | STYLUS_PRIMARY | STYLUS_SECONDARY;
}

/// One event of a pen or a mouse, as Android tells it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Raw {
    /// `MotionEvent.getActionMasked()`.
    pub action: i32,
    /// Where, in the window's pixels.
    pub x: f32,
    pub y: f32,
    /// `MotionEvent.getButtonState()`.
    pub buttons: i32,
    /// Whether it is a mouse. A pen's tip is a button of its own; a
    /// mouse on the "screen" is only its left button, which the bits say.
    pub mouse: bool,
    /// The wheel, in notches: to the right and away from the hand.
    pub scroll_x: f32,
    pub scroll_y: f32,
}

static QUEUE: Mutex<Vec<Raw>> = Mutex::new(Vec::new());
/// The pen's third side button was pressed and nobody has asked yet.
static TOP_PRESSED: AtomicBool = AtomicBool::new(false);
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Takes one event from Android, on whatever thread it comes, and has
/// the window drawn again.
pub fn push(raw: Raw) {
    if let Ok(mut q) = QUEUE.lock() {
        q.push(raw);
    }
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// What egui has been told so far.
#[derive(Debug, Default)]
pub struct Told {
    /// The buttons that are down, in the order of [`BUTTONS`].
    down: [bool; 5],
    /// The pen's tip is on the screen and counts as the left button.
    tip: bool,
    /// The pen's third side button is down.
    top: bool,
    /// How often the pen's third side button went down.
    pub top_presses: u32,
}

const BUTTONS: [PointerButton; 5] = [
    PointerButton::Primary,
    PointerButton::Secondary,
    PointerButton::Middle,
    PointerButton::Extra1,
    PointerButton::Extra2,
];

impl Told {
    /// Which buttons are down after `raw`.
    fn down_after(&mut self, raw: &Raw) -> [bool; 5] {
        let b = raw.buttons;
        match raw.action {
            action::DOWN => self.tip = !raw.mouse && b & bit::SIDE == 0,
            action::UP | action::CANCEL | action::HOVER_EXIT => self.tip = false,
            _ => {}
        }
        if matches!(raw.action, action::CANCEL | action::HOVER_EXIT) {
            self.top = false;
            return [false; 5];
        }
        // A mouse's middle button, and a pen's third side button.
        let third = b & bit::TERTIARY != 0;
        let top = third && !raw.mouse;
        if top && !self.top {
            self.top_presses += 1;
        }
        self.top = top;
        [
            self.tip || b & bit::PRIMARY != 0,
            b & (bit::SECONDARY | bit::STYLUS_PRIMARY) != 0,
            (third && raw.mouse) || b & bit::STYLUS_SECONDARY != 0,
            b & bit::BACK != 0,
            b & bit::FORWARD != 0,
        ]
    }

    /// Turns Android's events into egui's. `pixels_per_point` is how many
    /// of the window's pixels one of egui's points is.
    pub fn events(
        &mut self,
        raws: &[Raw],
        pixels_per_point: f32,
        modifiers: egui::Modifiers,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        for raw in raws {
            let pos = Pos2::new(raw.x / pixels_per_point, raw.y / pixels_per_point);
            let gone = matches!(raw.action, action::CANCEL | action::HOVER_EXIT);
            if !gone {
                events.push(Event::PointerMoved(pos));
            }
            let now = self.down_after(raw);
            for (i, button) in BUTTONS.into_iter().enumerate() {
                if now[i] != self.down[i] {
                    events.push(Event::PointerButton {
                        pos,
                        button,
                        pressed: now[i],
                        modifiers,
                    });
                }
            }
            self.down = now;
            if raw.action == action::SCROLL && (raw.scroll_x != 0.0 || raw.scroll_y != 0.0) {
                events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    // Android counts a turn to the right as positive, egui the
                    // picture moving to the right, which is the other way.
                    delta: egui::vec2(-raw.scroll_x, raw.scroll_y),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers,
                });
            }
            if gone {
                events.push(Event::PointerGone);
            }
        }
        events
    }
}

/// Adds what came from Android since the last frame to the frame's input.
/// Call from the app's `raw_input_hook`.
pub fn take_into(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    static TOLD: Mutex<Told> = Mutex::new(Told {
        down: [false; 5],
        tip: false,
        top: false,
        top_presses: 0,
    });
    let _ = CTX.set(ctx.clone());
    let raws = match QUEUE.lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => return,
    };
    if raws.is_empty() {
        return;
    }
    if let Ok(mut told) = TOLD.lock() {
        // The keys held as of the last frame: the frame's own input does
        // not say, only its key events do.
        let modifiers = ctx.input(|i| i.modifiers);
        let events = told.events(&raws, ctx.pixels_per_point(), modifiers);
        raw_input.events.extend(events);
        if std::mem::take(&mut told.top_presses) > 0 {
            TOP_PRESSED.store(true, Ordering::Relaxed);
        }
    }
}

/// Whether the pen's third side button was pressed since the last call.
pub fn take_top_press() -> bool {
    TOP_PRESSED.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOVER_MOVE: i32 = 7;
    const MOVE: i32 = 2;

    fn pen(action: i32, x: f32, buttons: i32) -> Raw {
        Raw {
            action,
            x,
            y: 20.0,
            buttons,
            mouse: false,
            scroll_x: 0.0,
            scroll_y: 0.0,
        }
    }

    /// The button events among `events`, as (button, pressed).
    fn presses(events: &[Event]) -> Vec<(PointerButton, bool)> {
        (events.iter())
            .filter_map(|e| match e {
                Event::PointerButton {
                    button, pressed, ..
                } => Some((*button, *pressed)),
                _ => None,
            })
            .collect()
    }

    fn run(told: &mut Told, raws: &[Raw]) -> Vec<Event> {
        told.events(raws, 2.0, egui::Modifiers::NONE)
    }

    #[test]
    fn a_pen_above_the_screen_moves_the_pointer_and_presses_nothing() {
        let mut told = Told::default();
        let events = run(&mut told, &[pen(HOVER_MOVE, 100.0, 0)]);
        assert_eq!(events, [Event::PointerMoved(Pos2::new(50.0, 10.0))]);
    }

    #[test]
    fn the_tip_is_the_left_button() {
        let mut told = Told::default();
        let events = run(
            &mut told,
            &[
                pen(action::DOWN, 100.0, 0),
                pen(MOVE, 120.0, 0),
                pen(action::UP, 120.0, 0),
            ],
        );
        assert_eq!(
            presses(&events),
            [
                (PointerButton::Primary, true),
                (PointerButton::Primary, false)
            ]
        );
    }

    #[test]
    fn a_side_button_clicks_right_or_middle_above_the_screen() {
        let mut told = Told::default();
        let events = run(
            &mut told,
            &[
                pen(HOVER_MOVE, 100.0, bit::STYLUS_PRIMARY),
                pen(HOVER_MOVE, 100.0, 0),
                pen(HOVER_MOVE, 100.0, bit::STYLUS_SECONDARY),
                pen(HOVER_MOVE, 100.0, 0),
            ],
        );
        assert_eq!(
            presses(&events),
            [
                (PointerButton::Secondary, true),
                (PointerButton::Secondary, false),
                (PointerButton::Middle, true),
                (PointerButton::Middle, false),
            ]
        );
    }

    #[test]
    fn a_tip_that_comes_down_with_a_side_button_held_is_not_a_left_press() {
        let mut told = Told::default();
        let held = bit::STYLUS_SECONDARY;
        let events = run(
            &mut told,
            &[
                pen(HOVER_MOVE, 100.0, held),
                pen(action::DOWN, 100.0, held),
                pen(MOVE, 140.0, held),
                pen(action::UP, 140.0, held),
                pen(HOVER_MOVE, 140.0, 0),
            ],
        );
        assert_eq!(
            presses(&events),
            [
                (PointerButton::Middle, true),
                (PointerButton::Middle, false)
            ]
        );
    }

    #[test]
    fn a_mouse_has_its_buttons_and_its_wheel() {
        let mut told = Told::default();
        let mouse = |action, buttons, scroll_y| Raw {
            action,
            x: 10.0,
            y: 10.0,
            buttons,
            mouse: true,
            scroll_x: 0.0,
            scroll_y,
        };
        let events = run(
            &mut told,
            &[
                mouse(action::DOWN, bit::SECONDARY, 0.0),
                mouse(action::UP, 0, 0.0),
                mouse(action::DOWN, bit::PRIMARY, 0.0),
                mouse(action::UP, 0, 0.0),
                mouse(action::SCROLL, 0, -1.0),
            ],
        );
        assert_eq!(
            presses(&events),
            [
                (PointerButton::Secondary, true),
                (PointerButton::Secondary, false),
                (PointerButton::Primary, true),
                (PointerButton::Primary, false),
            ]
        );
        assert!(events.iter().any(|e| matches!(
            e,
            Event::MouseWheel { delta, .. } if *delta == egui::vec2(0.0, -1.0)
        )));
    }

    #[test]
    fn a_pens_third_button_is_counted_and_is_not_the_middle_button() {
        let mut told = Told::default();
        let events = run(
            &mut told,
            &[
                pen(HOVER_MOVE, 100.0, bit::TERTIARY),
                pen(HOVER_MOVE, 110.0, bit::TERTIARY),
                pen(HOVER_MOVE, 110.0, 0),
                pen(HOVER_MOVE, 110.0, bit::TERTIARY),
            ],
        );
        assert_eq!(presses(&events), []);
        assert_eq!(told.top_presses, 2);
    }

    #[test]
    fn a_mouses_middle_button_is_the_middle_button() {
        let mut told = Told::default();
        let mouse = Raw {
            mouse: true,
            ..pen(HOVER_MOVE, 100.0, bit::TERTIARY)
        };
        let events = run(&mut told, &[mouse]);
        assert_eq!(presses(&events), [(PointerButton::Middle, true)]);
        assert_eq!(told.top_presses, 0);
    }

    #[test]
    fn a_pen_that_leaves_lets_go_of_everything() {
        let mut told = Told::default();
        let events = run(
            &mut told,
            &[
                pen(HOVER_MOVE, 100.0, bit::STYLUS_PRIMARY),
                pen(action::HOVER_EXIT, 100.0, bit::STYLUS_PRIMARY),
            ],
        );
        assert_eq!(
            presses(&events),
            [
                (PointerButton::Secondary, true),
                (PointerButton::Secondary, false)
            ]
        );
        assert_eq!(events.last(), Some(&Event::PointerGone));
    }
}
