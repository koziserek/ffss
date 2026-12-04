//! A finger on the screen: sliding it scrolls, holding it still first
//! and then moving drags, and holding it still and lifting opens the
//! menu.
//!
//! The windowing library hands a finger on to egui as a mouse whose left
//! button is down from the moment the finger touches. A finger slid over
//! a Files pane then drags the file under it, and a text box selects,
//! where a list is expected to scroll as on any phone or tablet. So the
//! finger's button is kept back until it is clear what the finger does:
//!
//! - **Lifted soon, without moving:** a click where it touched, so a
//!   tap puts the cursor on a row and two taps open it.
//! - **Moved before it was held:** the list, the page or the picture
//!   under it scrolls with the finger, as a touchpad scrolls it, and goes
//!   on for a while when the finger is flicked off.
//! - **Held still for half a second, then moved:** the left button goes
//!   down where the finger first touched, and the move drags: a file to
//!   another pane, a pane's edge, a column, the text in a box.
//! - **Held still for half a second, then lifted:** a right click, which
//!   opens the menu of what is under the finger.
//!
//! A second finger before the first did any of that makes none of them
//! the pointer, so a pinch only zooms. Egui's own touch events go on
//! unchanged.
//!
//! Only the Android build uses this, where every pointer the windowing
//! library passes on is a finger: a pen and a mouse arrive by `pen`,
//! after this has run. The tests of any system build it too.

use egui::{
    Event, Id, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, TouchId,
    TouchPhase, Vec2,
};

/// How far a finger may wander, in points, and still be held still.
pub const SLOP: f32 = 10.0;
/// How long a finger is held still before it drags or opens a menu, in
/// seconds.
pub const HOLD: f64 = 0.5;
/// How fast a flick has to be, in points a second, to go on after the
/// finger lifted.
const COAST_FROM: f32 = 200.0;
/// How fast a coasting scroll may start.
const COAST_AT_MOST: f32 = 8000.0;
/// How quickly a coasting scroll slows down: its speed falls to about a
/// third in a second over this.
const FRICTION: f32 = 2.5;
/// Below this speed a coasting scroll stops.
const COAST_UNTIL: f32 = 30.0;
/// A finger that rested longer than this before it lifted did not flick.
const RESTED: f64 = 0.06;

/// What the finger is doing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum State {
    /// No finger, or one whose doings were passed on as they were.
    #[default]
    Idle,
    /// A finger touched and has not yet shown what it does.
    Waiting { id: TouchId, at: Pos2, since: f64 },
    /// A finger was held still: moving drags, lifting opens the menu.
    Held { id: TouchId, at: Pos2 },
    /// A finger slides and scrolls.
    Sliding {
        id: TouchId,
        last: Pos2,
        /// When the speed was last worked out, and what moved since.
        measured: f64,
        moved: Vec2,
        /// When the finger last moved.
        moved_at: f64,
        velocity: Vec2,
    },
    /// A finger that was held now drags: what it does goes on to egui.
    Dragging { id: TouchId, last: Pos2 },
    /// The finger lifted after a flick, and the scroll goes on, slowing.
    Coasting { velocity: Vec2, since: f64 },
    /// More than one finger is down: none is the pointer until all lift.
    Several,
}

/// What a finger did so far, kept between frames.
#[derive(Debug, Clone, Default)]
pub struct Fingers {
    state: State,
    /// The fingers on the screen.
    down: Vec<TouchId>,
    /// The windowing library's pointer events stand for a finger and are
    /// kept back, until its pointer is gone.
    keep: bool,
    /// Events for the next frame: the button lifted after a tap, a frame
    /// after it went down, so that egui sees it held.
    next: Vec<Event>,
    /// Scroll events went to egui this frame.
    scrolled: bool,
}

fn wheel(delta: Vec2, phase: TouchPhase, source: MouseWheelSource) -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta,
        phase,
        source,
        modifiers: Modifiers::NONE,
    }
}

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl Fingers {
    /// Turns the windowing library's events of one frame into what egui
    /// is told, at `now` in seconds.
    pub fn events(&mut self, input: Vec<Event>, now: f64) -> Vec<Event> {
        let mut out = std::mem::take(&mut self.next);
        self.scrolled = false;
        self.before(now, &mut out);
        for event in input {
            match event {
                Event::Touch { id, phase, pos, .. } => {
                    out.push(event.clone());
                    self.touch(id, phase, pos, now, &mut out);
                }
                Event::PointerMoved(_) if self.keep => {
                    // The pointer follows the finger, so that what it is
                    // over shows, but not while a slide scrolls: the
                    // scroll goes to what the finger first touched.
                    let held_back = matches!(
                        self.state,
                        State::Sliding { .. } | State::Coasting { .. } | State::Dragging { .. }
                    );
                    if !held_back {
                        out.push(event);
                    }
                }
                Event::PointerButton { .. } if self.keep => {}
                Event::PointerGone if self.keep => {
                    self.keep = false;
                }
                other => out.push(other),
            }
        }
        self.after(now);
        if let State::Dragging { .. } = self.state {
            self.keep = false;
        }
        self.scrolled |= out.iter().any(|e| matches!(e, Event::MouseWheel { .. }));
        out
    }

    /// What time alone changes: a finger held long enough, a coasting
    /// scroll going on.
    fn before(&mut self, now: f64, out: &mut Vec<Event>) {
        match self.state {
            State::Waiting { id, at, since } if now - since >= HOLD => {
                self.state = State::Held { id, at };
            }
            State::Coasting { velocity, since } => {
                let dt = (now - since).max(0.0) as f32;
                let velocity = velocity * (-FRICTION * dt).exp();
                if velocity.length() < COAST_UNTIL {
                    out.push(wheel(
                        Vec2::ZERO,
                        TouchPhase::End,
                        MouseWheelSource::Momentum,
                    ));
                    out.push(Event::PointerGone);
                    self.state = State::Idle;
                } else {
                    let delta = velocity * dt;
                    out.push(wheel(delta, TouchPhase::Move, MouseWheelSource::Momentum));
                    self.state = State::Coasting {
                        velocity,
                        since: now,
                    };
                }
            }
            _ => {}
        }
    }

    /// The speed of a slide, from what moved since it was last measured.
    fn after(&mut self, now: f64) {
        if let State::Sliding {
            measured,
            moved,
            velocity,
            ..
        } = &mut self.state
            && now > *measured
        {
            let dt = (now - *measured) as f32;
            *velocity = *velocity * 0.4 + (*moved / dt) * 0.6;
            *moved = Vec2::ZERO;
            *measured = now;
        }
    }

    fn touch(&mut self, id: TouchId, phase: TouchPhase, pos: Pos2, now: f64, out: &mut Vec<Event>) {
        match phase {
            TouchPhase::Start => {
                if !self.down.contains(&id) {
                    self.down.push(id);
                }
                self.started(id, pos, now, out);
            }
            TouchPhase::Move => self.moved(id, pos, now, out),
            TouchPhase::End => {
                self.down.retain(|d| *d != id);
                self.lifted(id, pos, now, out);
            }
            TouchPhase::Cancel => {
                self.down.retain(|d| *d != id);
                self.called_off(id, out);
            }
        }
    }

    fn started(&mut self, id: TouchId, at: Pos2, now: f64, out: &mut Vec<Event>) {
        if let State::Coasting { .. } = self.state {
            // A finger on a coasting list stops it.
            out.push(wheel(
                Vec2::ZERO,
                TouchPhase::End,
                MouseWheelSource::Momentum,
            ));
            self.state = State::Idle;
        }
        match self.state {
            State::Idle if self.down.len() == 1 => {
                self.keep = true;
                self.state = State::Waiting { id, at, since: now };
            }
            State::Waiting { .. } | State::Held { .. } => self.state = State::Several,
            State::Sliding { .. } => {
                out.push(wheel(
                    Vec2::ZERO,
                    TouchPhase::End,
                    MouseWheelSource::Trackpad,
                ));
                self.state = State::Several;
            }
            // A drag goes on with its first finger.
            _ => {}
        }
    }

    fn moved(&mut self, id: TouchId, pos: Pos2, now: f64, out: &mut Vec<Event>) {
        match &mut self.state {
            State::Waiting { id: own, at, .. } if *own == id && at.distance(pos) > SLOP => {
                // The content moves with the finger from where it
                // touched, the first few points too.
                out.push(Event::PointerMoved(*at));
                out.push(wheel(
                    Vec2::ZERO,
                    TouchPhase::Start,
                    MouseWheelSource::Trackpad,
                ));
                let delta = pos - *at;
                out.push(wheel(delta, TouchPhase::Move, MouseWheelSource::Trackpad));
                self.state = State::Sliding {
                    id,
                    last: pos,
                    measured: now,
                    moved: Vec2::ZERO,
                    moved_at: now,
                    velocity: Vec2::ZERO,
                };
            }
            State::Held { id: own, at } if *own == id && at.distance(pos) > SLOP => {
                // The button goes down where the finger touched, so that
                // the drag takes what is there. Egui looks for what is
                // pressed where the pointer is at the end of the frame,
                // so the finger's move waits for the next one, and from
                // then on the windowing library's own events go on.
                out.push(Event::PointerMoved(*at));
                out.push(button(*at, PointerButton::Primary, true));
                self.next.push(Event::PointerMoved(pos));
                self.state = State::Dragging { id, last: pos };
            }
            State::Sliding {
                id: own,
                last,
                moved,
                moved_at,
                ..
            } if *own == id => {
                let delta = pos - *last;
                if delta != Vec2::ZERO {
                    out.push(wheel(delta, TouchPhase::Move, MouseWheelSource::Trackpad));
                    *last = pos;
                    *moved += delta;
                    *moved_at = now;
                }
            }
            State::Dragging { id: own, last } if *own == id => *last = pos,
            _ => {}
        }
    }

    fn lifted(&mut self, id: TouchId, pos: Pos2, now: f64, out: &mut Vec<Event>) {
        match self.state {
            State::Waiting { id: own, at, .. } if own == id => {
                // A tap: a click where the finger touched.
                out.push(Event::PointerMoved(at));
                out.push(button(at, PointerButton::Primary, true));
                self.next.push(button(at, PointerButton::Primary, false));
                self.next.push(Event::PointerGone);
                self.state = State::Idle;
            }
            State::Held { id: own, at } if own == id => {
                // Held and lifted: the menu of what is under the finger.
                out.push(Event::PointerMoved(at));
                out.push(button(at, PointerButton::Secondary, true));
                self.next.push(button(at, PointerButton::Secondary, false));
                self.next.push(Event::PointerGone);
                self.state = State::Idle;
            }
            State::Sliding {
                id: own,
                last,
                moved_at,
                velocity,
                ..
            } if own == id => {
                let moved = pos - last;
                if moved != Vec2::ZERO {
                    out.push(wheel(moved, TouchPhase::Move, MouseWheelSource::Trackpad));
                }
                out.push(wheel(
                    Vec2::ZERO,
                    TouchPhase::End,
                    MouseWheelSource::Trackpad,
                ));
                let flicked = now - moved_at <= RESTED && velocity.length() >= COAST_FROM;
                if flicked {
                    let speed = velocity.length();
                    let velocity = velocity * (COAST_AT_MOST / speed).min(1.0);
                    out.push(wheel(
                        Vec2::ZERO,
                        TouchPhase::Start,
                        MouseWheelSource::Momentum,
                    ));
                    self.state = State::Coasting {
                        velocity,
                        since: now,
                    };
                } else {
                    out.push(Event::PointerGone);
                    self.state = State::Idle;
                }
            }
            State::Dragging { id: own, .. } if own == id => {
                // The windowing library lifts the button itself.
                self.state = State::Idle;
            }
            State::Several if self.down.is_empty() => {
                out.push(Event::PointerGone);
                self.state = State::Idle;
            }
            _ => {}
        }
    }

    fn called_off(&mut self, id: TouchId, out: &mut Vec<Event>) {
        match self.state {
            State::Sliding { id: own, .. } if own == id => {
                out.push(wheel(
                    Vec2::ZERO,
                    TouchPhase::Cancel,
                    MouseWheelSource::Trackpad,
                ));
            }
            State::Dragging { id: own, last } if own == id => {
                // The windowing library does not lift the button when a
                // touch is called off: lift it here, and keep back what
                // it says after.
                out.push(button(last, PointerButton::Primary, false));
                self.keep = true;
            }
            _ => {}
        }
        if !matches!(self.state, State::Idle | State::Coasting { .. }) {
            out.push(Event::PointerGone);
            self.state = match self.down.is_empty() {
                true => State::Idle,
                false => State::Several,
            };
        }
    }

    /// How soon a frame is needed with no input: when a held finger
    /// starts to count as held, or at once while a scroll coasts or a
    /// tap's button is still to be lifted.
    pub fn wanted_in(&self, now: f64) -> Option<f64> {
        if !self.next.is_empty() || matches!(self.state, State::Coasting { .. }) {
            return Some(0.0);
        }
        match self.state {
            State::Waiting { since, .. } => Some((since + HOLD - now).max(0.0)),
            _ => None,
        }
    }
}

fn id() -> Id {
    Id::unique("ffss-ui-touch")
}

/// Turns what fingers did since the last frame into what egui is told.
/// Call from the app's `raw_input_hook`, before anything that is not a
/// finger is added to the input.
pub fn take_into(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    let now = raw_input.time.unwrap_or_else(|| ctx.input(|i| i.time));
    let mut fingers: Fingers = ctx.data(|d| d.get_temp(id())).unwrap_or_default();
    raw_input.events = fingers.events(std::mem::take(&mut raw_input.events), now);
    if let Some(wait) = fingers.wanted_in(now) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    }
    ctx.data_mut(|d| d.insert_temp(id(), fingers));
}

/// Whether this frame's scrolling came from a finger on the screen, and
/// not from a touchpad: a swipe of a touchpad's fingers leaves it alone.
pub fn sliding(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Fingers>(id()))
        .is_some_and(|f| f.scrolled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{TouchDeviceId, pos2, vec2};

    /// What the windowing library sends for a finger, as egui-winit makes
    /// it: the touch, and the pointer as a mouse.
    fn finger(id: u64, phase: TouchPhase, pos: Pos2, first: bool) -> Vec<Event> {
        let mut events = vec![Event::Touch {
            device_id: TouchDeviceId(0),
            id: TouchId(id),
            phase,
            pos,
            force: None,
        }];
        if first {
            match phase {
                TouchPhase::Start => {
                    events.push(Event::PointerMoved(pos));
                    events.push(button(pos, PointerButton::Primary, true));
                }
                TouchPhase::Move => events.push(Event::PointerMoved(pos)),
                TouchPhase::End => {
                    events.push(button(pos, PointerButton::Primary, false));
                    events.push(Event::PointerGone);
                }
                TouchPhase::Cancel => events.push(Event::PointerGone),
            }
        }
        events
    }

    fn one(phase: TouchPhase, pos: Pos2) -> Vec<Event> {
        finger(1, phase, pos, true)
    }

    /// The events egui is told, without the touches themselves.
    fn told(events: &[Event]) -> Vec<Event> {
        (events.iter())
            .filter(|e| !matches!(e, Event::Touch { .. }))
            .cloned()
            .collect()
    }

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

    fn scrolled(events: &[Event]) -> Vec2 {
        (events.iter())
            .filter_map(|e| match e {
                Event::MouseWheel { delta, .. } => Some(*delta),
                _ => None,
            })
            .fold(Vec2::ZERO, |a, b| a + b)
    }

    #[test]
    fn a_tap_is_a_click_where_the_finger_touched() {
        let mut f = Fingers::default();
        let at = pos2(50.0, 60.0);
        let down = f.events(one(TouchPhase::Start, at), 0.0);
        assert!(presses(&down).is_empty(), "nothing is pressed yet");
        let wiggle = f.events(one(TouchPhase::Move, at + vec2(3.0, 2.0)), 0.05);
        assert!(presses(&wiggle).is_empty());
        let up = f.events(one(TouchPhase::End, at + vec2(3.0, 2.0)), 0.1);
        assert_eq!(presses(&up), vec![(PointerButton::Primary, true)]);
        assert!(!up.iter().any(|e| matches!(e, Event::PointerGone)));
        assert!(
            f.wanted_in(0.1).is_some(),
            "the button is lifted in a frame of its own"
        );
        let after = f.events(Vec::new(), 0.12);
        assert_eq!(presses(&after), vec![(PointerButton::Primary, false)]);
        assert!(matches!(after.last(), Some(Event::PointerGone)));
        assert_eq!(f.events(Vec::new(), 0.2), Vec::new());
    }

    #[test]
    fn a_slide_scrolls_with_the_finger_and_presses_nothing() {
        let mut f = Fingers::default();
        let at = pos2(50.0, 200.0);
        f.events(one(TouchPhase::Start, at), 0.0);
        let first = f.events(one(TouchPhase::Move, at + vec2(0.0, -30.0)), 0.016);
        assert_eq!(scrolled(&first), vec2(0.0, -30.0));
        assert!(f.scrolled);
        // The pointer stays where the finger touched, so the scroll goes
        // to what is there.
        let moved: Vec<_> = (first.iter())
            .filter(|e| matches!(e, Event::PointerMoved(_)))
            .collect();
        assert_eq!(moved, vec![&Event::PointerMoved(at)]);
        let second = f.events(one(TouchPhase::Move, at + vec2(0.0, -50.0)), 0.032);
        assert_eq!(scrolled(&second), vec2(0.0, -20.0));
        assert!(
            !told(&second)
                .iter()
                .any(|e| matches!(e, Event::PointerMoved(_)))
        );
        // Lifted after resting: no coasting.
        f.events(one(TouchPhase::Move, at + vec2(0.0, -50.0)), 0.3);
        let up = f.events(one(TouchPhase::End, at + vec2(0.0, -50.0)), 0.5);
        let all: Vec<Event> = [first, second, up.clone()].concat();
        assert!(presses(&all).is_empty());
        assert!(matches!(up.last(), Some(Event::PointerGone)));
        assert_eq!(f.wanted_in(0.5), None);
        assert_eq!(f.state, State::Idle);
    }

    #[test]
    fn a_flick_goes_on_and_slows_down() {
        let mut f = Fingers::default();
        let mut y = 400.0;
        let mut t = 0.0;
        f.events(one(TouchPhase::Start, pos2(10.0, y)), t);
        for _ in 0..5 {
            y -= 40.0;
            t += 0.016;
            f.events(one(TouchPhase::Move, pos2(10.0, y)), t);
        }
        t += 0.016;
        let up = f.events(one(TouchPhase::End, pos2(10.0, y)), t);
        assert!(!up.iter().any(|e| matches!(e, Event::PointerGone)));
        let mut steps = Vec::new();
        for _ in 0..600 {
            t += 0.016;
            let frame = f.events(Vec::new(), t);
            if f.wanted_in(t).is_none() {
                assert!(matches!(frame.last(), Some(Event::PointerGone)));
                break;
            }
            steps.push(scrolled(&frame).y);
        }
        assert!(steps.len() > 10, "it coasts for a while: {steps:?}");
        assert!(steps.iter().all(|s| *s < 0.0), "the same way as the flick");
        assert!(
            steps.windows(2).all(|w| w[1].abs() <= w[0].abs()),
            "slower and slower"
        );
        assert_eq!(f.state, State::Idle);
    }

    #[test]
    fn a_finger_on_a_coasting_list_stops_it() {
        let mut f = Fingers {
            state: State::Coasting {
                velocity: vec2(0.0, 2000.0),
                since: 0.0,
            },
            ..Default::default()
        };
        let down = f.events(one(TouchPhase::Start, pos2(5.0, 5.0)), 0.016);
        let ended = (down.iter()).any(|e| {
            matches!(
                e,
                Event::MouseWheel {
                    phase: TouchPhase::End,
                    ..
                }
            )
        });
        assert!(ended);
        assert!(matches!(f.state, State::Waiting { .. }));
    }

    #[test]
    fn held_then_moved_drags_from_where_the_finger_touched() {
        let mut f = Fingers::default();
        let at = pos2(40.0, 40.0);
        f.events(one(TouchPhase::Start, at), 0.0);
        assert_eq!(f.wanted_in(0.1), Some(HOLD - 0.1));
        let held = f.events(Vec::new(), HOLD + 0.01);
        assert!(held.is_empty());
        // The finger's move comes in the next frame, after the press.
        let moved = f.events(one(TouchPhase::Move, at + vec2(0.0, 30.0)), 0.6);
        assert_eq!(
            told(&moved),
            vec![
                Event::PointerMoved(at),
                button(at, PointerButton::Primary, true)
            ]
        );
        assert_eq!(f.wanted_in(0.6), Some(0.0));
        assert_eq!(scrolled(&moved), Vec2::ZERO);
        // From here on the windowing library's events go on as they are.
        let on = f.events(one(TouchPhase::Move, at + vec2(0.0, 60.0)), 0.62);
        assert_eq!(
            told(&on),
            vec![
                Event::PointerMoved(at + vec2(0.0, 30.0)),
                Event::PointerMoved(at + vec2(0.0, 60.0))
            ]
        );
        let up = f.events(one(TouchPhase::End, at + vec2(0.0, 60.0)), 0.7);
        assert_eq!(presses(&up), vec![(PointerButton::Primary, false)]);
        assert!(matches!(up.last(), Some(Event::PointerGone)));
        assert_eq!(f.state, State::Idle);
        assert!(!f.keep);
    }

    #[test]
    fn held_then_lifted_is_a_right_click() {
        let mut f = Fingers::default();
        let at = pos2(40.0, 40.0);
        f.events(one(TouchPhase::Start, at), 0.0);
        f.events(one(TouchPhase::Move, at + vec2(2.0, 0.0)), 0.3);
        f.events(Vec::new(), 0.55);
        let up = f.events(one(TouchPhase::End, at + vec2(2.0, 0.0)), 0.8);
        assert_eq!(presses(&up), vec![(PointerButton::Secondary, true)]);
        let after = f.events(Vec::new(), 0.82);
        assert_eq!(presses(&after), vec![(PointerButton::Secondary, false)]);
    }

    #[test]
    fn two_fingers_press_nothing_and_their_touches_go_on() {
        let mut f = Fingers::default();
        let mut all = f.events(one(TouchPhase::Start, pos2(10.0, 10.0)), 0.0);
        all.extend(f.events(finger(2, TouchPhase::Start, pos2(90.0, 10.0), false), 0.02));
        all.extend(f.events(one(TouchPhase::Move, pos2(0.0, 10.0)), 0.04));
        all.extend(f.events(finger(2, TouchPhase::Move, pos2(120.0, 10.0), false), 0.06));
        all.extend(f.events(finger(2, TouchPhase::End, pos2(120.0, 10.0), false), 0.08));
        all.extend(f.events(one(TouchPhase::End, pos2(0.0, 10.0)), 0.9));
        assert!(presses(&all).is_empty());
        assert_eq!(scrolled(&all), Vec2::ZERO);
        let touches = all.iter().filter(|e| matches!(e, Event::Touch { .. }));
        assert_eq!(touches.count(), 6);
        assert_eq!(f.state, State::Idle);
        assert!(!f.keep, "the pointer is free again");
    }

    #[test]
    fn a_called_off_drag_lifts_the_button() {
        let mut f = Fingers::default();
        let at = pos2(40.0, 40.0);
        f.events(one(TouchPhase::Start, at), 0.0);
        f.events(Vec::new(), 0.6);
        f.events(one(TouchPhase::Move, at + vec2(30.0, 0.0)), 0.7);
        let off = f.events(one(TouchPhase::Cancel, at + vec2(30.0, 0.0)), 0.8);
        assert_eq!(presses(&off), vec![(PointerButton::Primary, false)]);
        assert_eq!(
            told(&off)
                .iter()
                .filter(|e| matches!(e, Event::PointerGone))
                .count(),
            1
        );
        assert_eq!(f.state, State::Idle);
        assert!(!f.keep);
    }

    #[test]
    fn what_is_not_a_finger_goes_on_as_it_is() {
        let mut f = Fingers::default();
        let events = vec![
            Event::PointerMoved(pos2(1.0, 1.0)),
            button(pos2(1.0, 1.0), PointerButton::Primary, true),
            Event::PointerMoved(pos2(50.0, 1.0)),
            button(pos2(50.0, 1.0), PointerButton::Primary, false),
        ];
        assert_eq!(f.events(events.clone(), 0.0), events);
    }

    #[test]
    fn the_context_keeps_the_fingers_between_frames() {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput {
            time: Some(0.0),
            events: one(TouchPhase::Start, pos2(10.0, 10.0)),
            ..Default::default()
        };
        take_into(&ctx, &mut raw);
        assert!(presses(&raw.events).is_empty());
        let mut raw = egui::RawInput {
            time: Some(0.02),
            events: one(TouchPhase::Move, pos2(10.0, 60.0)),
            ..Default::default()
        };
        take_into(&ctx, &mut raw);
        assert_eq!(scrolled(&raw.events), vec2(0.0, 50.0));
        assert!(sliding(&ctx));
    }

    /// A window with a list of rows that can be clicked and dragged, as
    /// the rows of a Files pane are, and a finger on it.
    struct List {
        ctx: egui::Context,
        time: f64,
        offset: f32,
        clicked: Vec<usize>,
        menu: Vec<usize>,
        dragged: Vec<usize>,
    }

    impl List {
        fn new() -> Self {
            List {
                ctx: egui::Context::default(),
                time: 0.0,
                offset: 0.0,
                clicked: Vec::new(),
                menu: Vec::new(),
                dragged: Vec::new(),
            }
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let mut input = egui::RawInput {
                time: Some(self.time),
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(300.0, 300.0))),
                events,
                ..Default::default()
            };
            take_into(&self.ctx, &mut input);
            let mut offset = 0.0;
            let (mut clicked, mut menu, mut dragged) = (Vec::new(), Vec::new(), Vec::new());
            let mut output = self.ctx.run_ui(input, |ui| {
                let out = egui::ScrollArea::vertical().show(ui, |ui| {
                    for i in 0..100 {
                        let (_, r) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 20.0),
                            egui::Sense::click_and_drag(),
                        );
                        if r.clicked() {
                            clicked.push(i);
                        }
                        if r.secondary_clicked() {
                            menu.push(i);
                        }
                        if r.drag_started() {
                            dragged.push(i);
                        }
                    }
                });
                offset = out.state.clamped_offset().y;
            });
            output.textures_delta.clear();
            self.offset = offset;
            self.clicked.extend(clicked);
            self.menu.extend(menu);
            self.dragged.extend(dragged);
        }

        fn wait(&mut self, seconds: f64) {
            let end = self.time + seconds;
            while self.time < end {
                self.frame(Vec::new());
            }
        }
    }

    #[test]
    fn in_a_list_a_slide_scrolls_and_drags_no_row() {
        let mut list = List::new();
        list.frame(Vec::new());
        list.frame(one(TouchPhase::Start, pos2(100.0, 250.0)));
        for step in 1..=10 {
            list.frame(one(
                TouchPhase::Move,
                pos2(100.0, 250.0 - 20.0 * step as f32),
            ));
        }
        list.wait(0.2);
        list.frame(one(TouchPhase::End, pos2(100.0, 50.0)));
        list.wait(0.1);
        assert!(
            (list.offset - 200.0).abs() < 1.0,
            "scrolled {}",
            list.offset
        );
        assert!(list.dragged.is_empty() && list.clicked.is_empty() && list.menu.is_empty());
    }

    #[test]
    fn in_a_list_a_tap_clicks_a_hold_opens_the_menu_and_drags() {
        let mut list = List::new();
        list.frame(Vec::new());
        // Each row is 20 points high with 3 between: row 3 is from 69 to 89.
        list.frame(one(TouchPhase::Start, pos2(100.0, 75.0)));
        list.frame(one(TouchPhase::End, pos2(100.0, 75.0)));
        list.wait(0.1);
        assert_eq!(list.clicked, vec![3]);

        list.wait(0.5);
        list.frame(one(TouchPhase::Start, pos2(100.0, 110.0)));
        list.wait(0.6);
        list.frame(one(TouchPhase::End, pos2(100.0, 110.0)));
        list.wait(0.1);
        assert_eq!(list.menu, vec![4]);
        assert_eq!(list.clicked, vec![3], "no click beside the menu");

        list.wait(0.5);
        list.frame(one(TouchPhase::Start, pos2(100.0, 150.0)));
        list.wait(0.6);
        for step in 1..=5 {
            list.frame(one(
                TouchPhase::Move,
                pos2(100.0, 150.0 + 10.0 * step as f32),
            ));
        }
        list.frame(one(TouchPhase::End, pos2(100.0, 200.0)));
        list.wait(0.1);
        assert_eq!(list.dragged, vec![6]);
        assert_eq!(list.offset, 0.0, "a drag does not scroll");
    }
}
