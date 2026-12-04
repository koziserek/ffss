//! Two fingers moved sideways on a touchpad, as a way back and forward:
//! the view follows the fingers, the one before or after it comes in
//! from the side, and past a point it is gone to when the fingers lift.
//!
//! A swipe with Ctrl held (⌘ on a Mac) is a swipe of its own: the view
//! says where each of the two leads, and is told which one it was.
//!
//! The window library hands a touchpad on as scrolling, so this reads
//! the scroll events itself, and what it can tell differs by system:
//!
//! - **macOS and Wayland** say when the fingers go down and when they
//!   lift. The slide follows them, and the decision is made when they
//!   lift. The coasting that macOS adds after that is left out.
//! - **X11 and Windows** say neither. Only small steps count, which a
//!   touchpad sends and a mouse's tilting wheel does not, and the fingers
//!   are taken to be lifted after a short pause.
//!
//! A scroll that starts upright stays a scroll, and nothing counts while
//! another modifier key is held, so Shift with the wheel still scrolls
//! sideways. Ctrl with the wheel zooms, but only upright: see `ui_zoom`.
//!
//! A view calls [`track`] each frame before it draws, moves what it draws
//! by [`Slide::offset`], and draws the view that comes in beside it.
//! [`Slide::edge`] is where the two meet, for a view that marks it.

use egui::{Event, Id, MouseWheelSource, MouseWheelUnit, Rect, TouchPhase, Ui, Vec2};

/// Which way a swipe went, once the fingers lifted past the point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Went {
    Back,
    Forward,
}

/// Whether there is somewhere to go each way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ways {
    pub back: bool,
    pub forward: bool,
}

/// What a view does this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slide {
    /// How far to the right to draw the view, in points: below zero it
    /// is to the left. The view going back comes in at `offset - width`,
    /// and the one going forward at `offset + width`.
    pub offset: f32,
    /// Set in the one frame a swipe went somewhere. The view goes there
    /// in that frame, and the offset already says where its new content
    /// is: it settles from the side it came in from.
    pub went: Option<Went>,
    /// How far the swipe is on its way, from 0 to 1: 1 at the point past
    /// which lifting the fingers goes there, and while the view gone to
    /// settles. A view can show it, as a mark on what is moving.
    pub progress: f32,
    /// Ctrl (⌘ on a Mac) was held when the swipe began. It stays as it
    /// was until the slide is over, whatever the key does meanwhile.
    pub held: bool,
    /// The view went there, and what is beside it now is the view it
    /// left, on its way out.
    pub left: bool,
}

impl Slide {
    /// The view to draw beside this one, if any shows.
    pub fn beside(&self) -> Option<Went> {
        match self.offset {
            o if o > 0.5 => Some(Went::Back),
            o if o < -0.5 => Some(Went::Forward),
            _ => None,
        }
    }

    /// Where the view and the one beside it meet, in a room `area`.
    pub fn edge(&self, area: Rect) -> Option<f32> {
        Some(match self.beside()? {
            Went::Back => area.left() + self.offset,
            Went::Forward => area.right() + self.offset,
        })
    }
}

/// Sideways movement counts once the fingers went this far…
const DECIDE: f32 = 10.0;
/// …and only when it is this many times the upright movement.
const SIDEWAYS: f32 = 2.0;
/// Where the fingers are taken to be lifted on a system that does not
/// say, in seconds without a step.
const PAUSE: f64 = 0.12;
/// Where they are taken to be lifted where the system says but a word
/// went missing, as when the pointer left the window.
const LOST: f64 = 1.0;
/// How fast a slide settles: the part of the way left after a second is
/// `exp(-SETTLE)`.
const SETTLE: f32 = 14.0;
/// How far a slide goes where there is nowhere to go: a hint of a pull.
const PULL: f32 = 24.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Phase {
    /// No fingers, or a slide settling.
    #[default]
    Idle,
    /// Fingers moving, not yet far enough to say which way.
    Deciding(Vec2),
    /// A sideways swipe; `pulled` is how far the fingers went.
    Sliding { pulled: f32 },
    /// A scroll that is not a swipe, until the fingers lift.
    Scrolling,
}

#[derive(Debug, Clone, Copy, Default)]
struct State {
    phase: Phase,
    offset: f32,
    /// When the last step came.
    last: f64,
    /// The system said when the fingers went down: it will say when they
    /// lift.
    told: bool,
    /// Ctrl was held when the swipe began.
    held: bool,
    /// The view went there, and the slide is settling.
    left: bool,
}

/// Follows a swipe over `area`, the view's room. `plain` says whether
/// there is somewhere to go each way, and `held` the same for a swipe
/// with Ctrl held. `id` is the view's, the same in each frame.
pub fn track(ui: &Ui, id: Id, area: Rect, plain: Ways, held: Ways) -> Slide {
    let id = id.with("swipe");
    let mut s: State = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let line = ui.ctx().options(|o| o.input_options.line_scroll_speed);
    // A finger slid on the screen scrolls, and is no swipe.
    let finger = crate::touch::sliding(ui.ctx());
    let (now, dt, over, steps) = ui.input(|i| {
        let over = i.pointer.hover_pos().is_some_and(|p| area.contains(p));
        let steps: Vec<Step> = match finger {
            true => Vec::new(),
            false => i.events.iter().filter_map(step).collect(),
        };
        (i.time, i.stable_dt.min(0.1), over, steps)
    });
    let width = area.width().max(1.0);
    let ways = |with_key: bool| if with_key { held } else { plain };
    let mut went = None;
    let mut lifted = false;
    for step in steps {
        let delta = match step.unit {
            MouseWheelUnit::Point => step.delta,
            MouseWheelUnit::Line => step.delta * line,
            MouseWheelUnit::Page => continue,
        };
        match (step.phase, s.phase) {
            (TouchPhase::End | TouchPhase::Cancel, _) => {
                lifted = true;
                continue;
            }
            (TouchPhase::Start, _) => {
                // A new touch: whatever was going on is over.
                if let Phase::Sliding { pulled } = s.phase {
                    let open = ways(s.held);
                    went = went.or(lift(&mut s, pulled, open, width));
                }
                s.phase = match over {
                    true => Phase::Deciding(Vec2::ZERO),
                    false => Phase::Scrolling,
                };
                s.told = true;
            }
            (_, Phase::Idle) => {
                // Where the system does not say when fingers go down, a
                // tilting wheel's whole steps are not a touch.
                let whole = step.unit == MouseWheelUnit::Line
                    && step.delta.x.fract() == 0.0
                    && step.delta.y.fract() == 0.0;
                if !over || whole || s.told && now - s.last < LOST {
                    s.last = now;
                    continue;
                }
                s.phase = Phase::Deciding(Vec2::ZERO);
                s.told = false;
            }
            _ => {}
        }
        s.last = now;
        s.phase = match s.phase {
            Phase::Deciding(so_far) => {
                let so_far = so_far + delta;
                match so_far.length() < DECIDE {
                    true => Phase::Deciding(so_far),
                    false if so_far.x.abs() > SIDEWAYS * so_far.y.abs() => {
                        // From here on it is this swipe, with the key or
                        // without, whatever the key does.
                        s.held = step.held;
                        s.left = false;
                        Phase::Sliding { pulled: so_far.x }
                    }
                    false => Phase::Scrolling,
                }
            }
            Phase::Sliding { pulled } => Phase::Sliding {
                pulled: (pulled + delta.x).clamp(-width, width),
            },
            other => other,
        };
        if let Phase::Sliding { pulled } = s.phase {
            s.offset = shown(pulled, ways(s.held), width);
        }
    }
    let quiet = now - s.last;
    if !lifted && s.phase != Phase::Idle && quiet > if s.told { LOST } else { PAUSE } {
        lifted = true;
    }
    if lifted {
        if let Phase::Sliding { pulled } = s.phase {
            let open = ways(s.held);
            went = went.or(lift(&mut s, pulled, open, width));
        }
        s.phase = Phase::Idle;
    }
    match s.phase {
        Phase::Idle if s.offset != 0.0 => {
            s.offset *= (-SETTLE * dt).exp();
            if s.offset.abs() < 0.5 {
                s.offset = 0.0;
                s.left = false;
            }
            ui.ctx().request_repaint();
        }
        Phase::Sliding { .. } => {
            // The list under the fingers does not scroll while it slides.
            ui.ctx().input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
        _ => {}
    }
    if !s.told && matches!(s.phase, Phase::Deciding(_) | Phase::Sliding { .. }) {
        // To see the pause that says the fingers lifted.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(PAUSE));
    }
    ui.data_mut(|d| d.insert_temp(id, s));
    Slide {
        offset: s.offset,
        went,
        progress: (s.offset.abs() / far(width)).min(1.0),
        held: s.held,
        left: s.left,
    }
}

/// The fingers lifted after going `pulled` sideways: the view goes back
/// or forward when they went far enough and it can, and the slide goes
/// on from where its new content was.
fn lift(s: &mut State, pulled: f32, ways: Ways, width: f32) -> Option<Went> {
    let far = far(width);
    s.offset = shown(pulled, ways, width);
    s.phase = Phase::Idle;
    let went = if pulled > far && ways.back {
        s.offset -= width;
        Some(Went::Back)
    } else if pulled < -far && ways.forward {
        s.offset += width;
        Some(Went::Forward)
    } else {
        None
    };
    s.left = went.is_some();
    went
}

/// How far the fingers have to go in a view `width` across.
fn far(width: f32) -> f32 {
    (width * 0.3).clamp(40.0, 150.0)
}

/// Where the view is drawn when the fingers went `pulled`: with them,
/// or only a little where there is nowhere to go.
fn shown(pulled: f32, ways: Ways, width: f32) -> f32 {
    let open = if pulled > 0.0 {
        ways.back
    } else {
        ways.forward
    };
    match open {
        true => pulled.clamp(-width, width),
        false => pulled.signum() * PULL * (1.0 - (-pulled.abs() / (2.0 * PULL)).exp()),
    }
}

struct Step {
    unit: MouseWheelUnit,
    delta: Vec2,
    phase: TouchPhase,
    /// Ctrl (⌘ on a Mac) is held, and no other key.
    held: bool,
}

/// A scroll event that could be fingers on a touchpad.
fn step(e: &Event) -> Option<Step> {
    match e {
        Event::MouseWheel {
            unit,
            delta,
            phase,
            source,
            modifiers,
        } if (!modifiers.any() || modifiers.command_only())
            && !matches!(source, MouseWheelSource::Wheel | MouseWheelSource::Momentum) =>
        {
            Some(Step {
                unit: *unit,
                delta: *delta,
                phase: *phase,
                held: modifiers.command_only(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Modifiers, RawInput, pos2, vec2};

    /// A window with a view of 400 points across, and the pointer on it.
    struct View {
        ctx: Context,
        time: f64,
        back: bool,
        forward: bool,
        /// Where a swipe with Ctrl held can go.
        held: Ways,
    }

    impl View {
        fn new() -> Self {
            View {
                ctx: Context::default(),
                time: 0.0,
                back: true,
                forward: true,
                held: Ways {
                    back: false,
                    forward: false,
                },
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> Slide {
            self.time += 1.0 / 60.0;
            let mut events = events;
            events.insert(0, Event::PointerMoved(pos2(200.0, 200.0)));
            let input = RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0))),
                events,
                ..Default::default()
            };
            let mut slide = None;
            let (back, forward) = (self.back, self.forward);
            let held = self.held;
            let mut output = self.ctx.run_ui(input, |ui| {
                let area = ui.max_rect();
                let plain = Ways { back, forward };
                slide = Some(track(ui, Id::unique("view"), area, plain, held));
            });
            output.textures_delta.clear();
            slide.unwrap()
        }

        fn wait(&mut self, seconds: f64) -> Slide {
            let mut last = self.frame(vec![]);
            let end = self.time + seconds;
            while self.time < end {
                last = self.frame(vec![]);
            }
            last
        }
    }

    fn wheel(unit: MouseWheelUnit, x: f32, y: f32, phase: TouchPhase) -> Event {
        Event::MouseWheel {
            unit,
            delta: vec2(x, y),
            phase,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        }
    }

    fn fingers(x: f32, phase: TouchPhase) -> Event {
        wheel(MouseWheelUnit::Point, x, 0.0, phase)
    }

    #[test]
    fn the_view_follows_the_fingers_and_goes_back_when_they_lift_far_enough() {
        let mut v = View::new();
        v.frame(vec![fingers(5.0, TouchPhase::Start)]);
        let mut slide = v.frame(vec![fingers(30.0, TouchPhase::Move)]);
        for _ in 0..5 {
            slide = v.frame(vec![fingers(30.0, TouchPhase::Move)]);
            assert_eq!(slide.went, None);
        }
        assert_eq!(slide.offset, 185.0);
        assert_eq!(slide.progress, 1.0);
        assert_eq!(slide.beside(), Some(Went::Back));
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0));
        assert_eq!(slide.edge(area), Some(185.0));
        assert!(!slide.left);
        let lifted = v.frame(vec![fingers(0.0, TouchPhase::End)]);
        assert_eq!(lifted.went, Some(Went::Back));
        // What is beside it now is the view it left.
        assert!(lifted.left);
        assert_eq!(lifted.beside(), Some(Went::Forward));
        // The folder gone back to was on the left, and settles from there.
        assert!(
            (185.0 - 400.0..-100.0).contains(&lifted.offset),
            "{lifted:?}"
        );
        let settled = v.wait(1.0);
        assert_eq!(settled.offset, 0.0);
        assert!(!settled.left);
    }

    #[test]
    fn a_swipe_with_ctrl_held_is_a_swipe_of_its_own() {
        let ctrl = |x, phase| Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(x, 0.0),
            phase,
            source: MouseWheelSource::Trackpad,
            modifiers: Modifiers::COMMAND,
        };
        let mut v = View::new();
        // Without the key there is a way back, with it only forward.
        v.forward = false;
        v.held = Ways {
            back: false,
            forward: true,
        };
        v.frame(vec![ctrl(-20.0, TouchPhase::Start)]);
        let mut slide = v.frame(vec![ctrl(-30.0, TouchPhase::Move)]);
        for _ in 0..5 {
            // The key is let go of: the swipe stays what it was.
            slide = v.frame(vec![fingers(-30.0, TouchPhase::Move)]);
        }
        assert!(slide.held);
        assert_eq!(slide.offset, -200.0);
        let lifted = v.frame(vec![fingers(0.0, TouchPhase::End)]);
        assert_eq!(lifted.went, Some(Went::Forward));
        assert!(lifted.held);
        // The next one without the key is not held.
        v.wait(1.0);
        v.frame(vec![fingers(20.0, TouchPhase::Start)]);
        let slide = v.frame(vec![fingers(30.0, TouchPhase::Move)]);
        assert!(!slide.held);
        assert_eq!(slide.offset, 50.0);
    }

    #[test]
    fn a_short_swipe_goes_nowhere_and_settles_back() {
        let mut v = View::new();
        v.frame(vec![fingers(-20.0, TouchPhase::Start)]);
        v.frame(vec![fingers(-20.0, TouchPhase::Move)]);
        let lifted = v.frame(vec![fingers(0.0, TouchPhase::End)]);
        assert_eq!(lifted.went, None);
        assert!(lifted.offset < 0.0);
        assert_eq!(
            v.wait(1.0),
            Slide {
                offset: 0.0,
                went: None,
                progress: 0.0,
                held: false,
                left: false,
            }
        );
    }

    #[test]
    fn with_nowhere_to_go_the_view_only_gives_a_little() {
        let mut v = View::new();
        v.forward = false;
        v.frame(vec![fingers(-50.0, TouchPhase::Start)]);
        let slide = v.frame(vec![fingers(-300.0, TouchPhase::Move)]);
        assert!(slide.offset < 0.0 && slide.offset > -PULL, "{slide:?}");
        assert_eq!(v.frame(vec![fingers(0.0, TouchPhase::End)]).went, None);
    }

    #[test]
    fn an_upright_scroll_is_not_a_swipe() {
        let mut v = View::new();
        v.frame(vec![wheel(
            MouseWheelUnit::Point,
            2.0,
            -20.0,
            TouchPhase::Start,
        )]);
        let slide = v.frame(vec![fingers(300.0, TouchPhase::Move)]);
        assert_eq!(slide.offset, 0.0);
        assert_eq!(v.frame(vec![fingers(0.0, TouchPhase::End)]).went, None);
    }

    #[test]
    fn where_the_system_does_not_say_a_pause_is_the_lift() {
        let mut v = View::new();
        // X11 and Windows: steps of part of a line, all of them "moved".
        for _ in 0..8 {
            let slide = v.frame(vec![wheel(
                MouseWheelUnit::Line,
                -0.75,
                0.0,
                TouchPhase::Move,
            )]);
            assert_eq!(slide.went, None);
        }
        let mut went = None;
        for _ in 0..30 {
            went = went.or(v.frame(vec![]).went);
        }
        assert_eq!(went, Some(Went::Forward));
    }

    #[test]
    fn a_tilting_wheel_and_a_held_key_do_not_swipe() {
        let mut v = View::new();
        for _ in 0..20 {
            let slide = v.frame(vec![wheel(
                MouseWheelUnit::Line,
                1.0,
                0.0,
                TouchPhase::Move,
            )]);
            assert_eq!(slide.offset, 0.0);
        }
        let shifted = Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(300.0, 0.0),
            phase: TouchPhase::Start,
            source: MouseWheelSource::Trackpad,
            modifiers: Modifiers::SHIFT,
        };
        assert_eq!(v.frame(vec![shifted]).offset, 0.0);
    }

    #[test]
    fn the_coasting_after_the_fingers_lift_is_left_out() {
        let mut v = View::new();
        v.frame(vec![fingers(-20.0, TouchPhase::Start)]);
        v.frame(vec![fingers(-20.0, TouchPhase::Move)]);
        v.frame(vec![fingers(0.0, TouchPhase::End)]);
        let coast = |phase| Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(-200.0, 0.0),
            phase,
            source: MouseWheelSource::Momentum,
            modifiers: Modifiers::NONE,
        };
        v.frame(vec![coast(TouchPhase::Start)]);
        let slide = v.frame(vec![coast(TouchPhase::Move)]);
        assert_eq!(v.frame(vec![coast(TouchPhase::End)]).went, None);
        assert!(slide.offset > -40.0, "{slide:?}");
    }
}
