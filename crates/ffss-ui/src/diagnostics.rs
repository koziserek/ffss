//! Diagnostics: where the time of a frame goes, and what the app holds.
//!
//! The window is drawn again whenever something asks for it, and all that
//! a pane does to draw itself is done again each time. Work that belongs
//! in the background, or that should be done once and kept, shows as a
//! window that is slow, a fan that runs, or memory that grows, and never
//! as an error. This is for finding it on the machine and with the folders
//! where it happens.
//!
//! Off, which it is unless asked for, it costs a check of one flag per
//! pane and frame and two counters that are added to. On (View >
//! Diagnostics, or the app's name in capitals and `_DIAGNOSTICS=1` when
//! the app starts: `EDITOR_DIAGNOSTICS=1` for an app called editor) it takes the
//! time of every frame and of every pane in it, and once a second it
//! writes a line to a log file and shows the same in a corner of the
//! window: how many frames were drawn and what asked for them, the
//! slowest parts, the reads in the background, and the threads, file
//! descriptors, memory and kept rows of the app. It is not saved between
//! runs, so it is never on by accident.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

// The clock of a browser where the app is a page, the system's elsewhere.
use web_time::{Duration, Instant};

/// Reads of sources that were asked for, since the app started.
static READS: AtomicU64 = AtomicU64::new(0);
/// Other work that was started in the background, since the app started.
static BACKGROUND: AtomicU64 = AtomicU64::new(0);

/// A read of a source was asked for.
pub fn count_read() {
    READS.fetch_add(1, Relaxed);
}

/// Work other than the read of a source was started in the background.
pub fn count_background() {
    BACKGROUND.fetch_add(1, Relaxed);
}

/// How long a second of the log is.
const SECOND: Duration = Duration::from_secs(1);

/// How many parts a line names: the ones that took longest.
const PARTS_SHOWN: usize = 5;

/// How many askers of a frame a line names: the ones that asked most.
const ASKERS_SHOWN: usize = 4;

/// What the app holds, as [`crate::state::AppState`] counts it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Held {
    /// Reads of sources that wait their turn, and that are being made.
    pub waiting: usize,
    pub reading: usize,
    /// What is kept to not be worked out again: what, and how many.
    pub kept: Vec<(&'static str, usize)>,
}

/// The time of one part over a second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Took {
    times: u32,
    sum: Duration,
    longest: Duration,
}

impl Took {
    fn add(&mut self, time: Duration) {
        self.times += 1;
        self.sum += time;
        self.longest = self.longest.max(time);
    }

    fn average(&self) -> Duration {
        self.sum / self.times.max(1)
    }
}

/// What a second of frames came to: one line of the log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    /// How long it was: a second, or more when no frame was drawn for a
    /// while.
    lasted: Duration,
    frames: Took,
    /// The whole frame as eframe measured it, drawing included, where it
    /// says.
    with_painting: Took,
    /// The parts of the frames, the slowest first.
    parts: Vec<(String, Took)>,
    /// What asked for the frames, the most frequent first.
    askers: Vec<(String, u32)>,
    reads: u64,
    background: u64,
    held: Held,
    process: Process,
}

/// What the system says of the app. `None` where it cannot be asked.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Process {
    threads: Option<usize>,
    descriptors: Option<usize>,
    memory_mb: Option<usize>,
}

impl Process {
    #[cfg(target_arch = "wasm32")]
    fn now() -> Process {
        Process::default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn now() -> Process {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let field = |name: &str| {
            let line = status.lines().find(|l| l.starts_with(name))?;
            line[name.len()..].split_whitespace().next()?.parse().ok()
        };
        // Linux lists them in /proc, macOS and the BSDs in /dev/fd.
        let descriptors = ["/proc/self/fd", "/dev/fd"]
            .iter()
            .find_map(|dir| std::fs::read_dir(dir).ok())
            // The listing itself holds one.
            .map(|dir| dir.count().saturating_sub(1));
        Process {
            threads: field("Threads:"),
            descriptors,
            memory_mb: field("VmRSS:").map(|kb: usize| kb / 1024),
        }
    }
}

fn ms(time: Duration) -> String {
    format!("{:.1}", time.as_secs_f64() * 1000.0)
}

impl Summary {
    /// How much of the second went into frames, in percent.
    fn busy(&self) -> f64 {
        let lasted = self.lasted.as_secs_f64().max(f64::EPSILON);
        100.0 * self.frames.sum.as_secs_f64() / lasted
    }

    fn frames_text(&self) -> String {
        let mut text = format!(
            "frames {} in {:.1} s, avg {} ms, max {} ms, busy {:.0}%",
            self.frames.times,
            self.lasted.as_secs_f64(),
            ms(self.frames.average()),
            ms(self.frames.longest),
            self.busy(),
        );
        if self.with_painting.times > 0 {
            text += &format!(
                ", with painting avg {} ms max {} ms",
                ms(self.with_painting.average()),
                ms(self.with_painting.longest)
            );
        }
        text
    }

    fn parts_text(&self) -> Vec<String> {
        (self.parts.iter().take(PARTS_SHOWN))
            .map(|(name, took)| {
                format!(
                    "{name}: avg {} ms, max {} ms",
                    ms(took.average()),
                    ms(took.longest)
                )
            })
            .collect()
    }

    fn askers_text(&self) -> Vec<String> {
        (self.askers.iter().take(ASKERS_SHOWN))
            .map(|(who, times)| format!("{who} ×{times}"))
            .collect()
    }

    fn reads_text(&self) -> String {
        format!(
            "source reads asked {}, waiting {}, reading {}; other background work started {}",
            self.reads, self.held.waiting, self.held.reading, self.background
        )
    }

    fn process_text(&self) -> String {
        let say = |n: Option<usize>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
        format!(
            "threads {}, descriptors {}, memory {} MB",
            say(self.process.threads),
            say(self.process.descriptors),
            say(self.process.memory_mb)
        )
    }

    fn kept_text(&self) -> String {
        let kept: Vec<String> = (self.held.kept.iter())
            .map(|(what, n)| format!("{what} {n}"))
            .collect();
        format!("kept: {}", kept.join(", "))
    }

    /// The line of the log.
    fn line(&self) -> String {
        [
            self.frames_text(),
            format!("slowest: {}", self.parts_text().join("; ")),
            format!("asked by: {}", self.askers_text().join(", ")),
            self.reads_text(),
            self.process_text(),
            self.kept_text(),
        ]
        .join(" | ")
    }
}

/// The second that is being counted.
#[derive(Default)]
struct Counting {
    since: Option<Instant>,
    frames: Took,
    with_painting: Took,
    parts: BTreeMap<String, Took>,
    askers: BTreeMap<String, u32>,
    reads_before: u64,
    background_before: u64,
}

#[derive(Default)]
pub struct Diagnostics {
    on: bool,
    /// When the frame being drawn began.
    frame: Option<Instant>,
    /// The parts of the frame being drawn that have been timed.
    parts: Vec<(String, Duration)>,
    counting: Counting,
    /// The last second, for the corner of the window.
    last: Option<Summary>,
    /// The last frame, for the same.
    last_frame: Duration,
    /// The log, where there are files.
    log: Option<(PathBuf, std::fs::File)>,
    /// Why there is no log, to say so.
    no_log: Option<String>,
}

impl Diagnostics {
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The log file being written.
    pub fn log_path(&self) -> Option<&Path> {
        self.log.as_ref().map(|(path, _)| path.as_path())
    }

    /// Whether the environment asks for diagnostics from the start: by
    /// the variable named after the app ([`Self::variable`]).
    pub fn asked_for() -> bool {
        std::env::var(Self::variable()).is_ok_and(|v| !matches!(v.trim(), "" | "0"))
    }

    /// The variable of the environment that turns the diagnostics on:
    /// the app's name in capitals, then `_DIAGNOSTICS`.
    pub fn variable() -> String {
        format!("{}_DIAGNOSTICS", crate::app::name().to_uppercase())
    }

    /// Turns the diagnostics on, with a new log file in the app's own
    /// folder, or off.
    pub fn set(&mut self, on: bool) {
        #[cfg(not(target_arch = "wasm32"))]
        let dir = crate::folders::own()
            .unwrap_or_else(std::env::temp_dir)
            .join("diagnostics");
        // A page in a browser has no folder: nothing is written there.
        #[cfg(target_arch = "wasm32")]
        let dir = PathBuf::new();
        self.set_in(on, &dir);
    }

    /// [`Self::set`] with the folder of the log.
    pub fn set_in(&mut self, on: bool, dir: &Path) {
        if on == self.on {
            return;
        }
        *self = Diagnostics::default();
        self.on = on;
        if !on {
            return;
        }
        self.counting.reads_before = READS.load(Relaxed);
        self.counting.background_before = BACKGROUND.load(Relaxed);
        if cfg!(target_arch = "wasm32") {
            self.no_log = Some("a page in a browser writes no log file".into());
            return;
        }
        match open_log(dir) {
            Ok(log) => self.log = Some(log),
            Err(e) => self.no_log = Some(format!("no log file: {e}")),
        }
    }

    /// A frame begins.
    pub fn begin_frame(&mut self) {
        if self.on {
            self.frame = Some(Instant::now());
            self.parts.clear();
        }
    }

    /// The start of a part of the frame, to hand to [`Self::stop`].
    /// `None` when the diagnostics are off: nothing is timed then.
    pub fn start(&self) -> Option<Instant> {
        self.on.then(Instant::now)
    }

    /// A part of the frame that began at `started` has ended. Its name
    /// is asked for only when it is timed.
    pub fn stop(&mut self, started: Option<Instant>, name: impl FnOnce() -> String) {
        if let Some(started) = started {
            self.parts.push((name(), started.elapsed()));
        }
    }

    /// The frame has ended. `painted` is what eframe says the frame
    /// before took, drawing included, in seconds; `held` is asked for
    /// once a second.
    pub fn end_frame(
        &mut self,
        ctx: &egui::Context,
        painted: Option<f32>,
        held: impl FnOnce() -> Held,
    ) {
        let Some(began) = self.frame.take() else {
            return;
        };
        let now = Instant::now();
        let took = now - began;
        self.last_frame = took;
        let c = &mut self.counting;
        let since = *c.since.get_or_insert(began);
        c.frames.add(took);
        if let Some(seconds) = painted.filter(|s| s.is_finite() && *s >= 0.0) {
            c.with_painting.add(Duration::from_secs_f32(seconds));
        }
        let mut timed = Duration::ZERO;
        for (name, time) in self.parts.drain(..) {
            timed += time;
            c.parts.entry(name).or_default().add(time);
        }
        let rest = c.parts.entry("everything else".into()).or_default();
        rest.add(took.saturating_sub(timed));
        for cause in ctx.repaint_causes() {
            *c.askers.entry(asker(&cause)).or_default() += 1;
        }
        if now - since >= SECOND {
            self.finish_second(now - since, held());
            // The numbers in the corner move while the window is left
            // alone only if something else draws it; that is the point.
        }
    }

    /// Ends the second being counted: writes its line and shows it.
    fn finish_second(&mut self, lasted: Duration, held: Held) {
        let c = std::mem::take(&mut self.counting);
        let (reads, background) = (READS.load(Relaxed), BACKGROUND.load(Relaxed));
        let mut parts: Vec<(String, Took)> = c.parts.into_iter().collect();
        parts.sort_by(|a, b| b.1.sum.cmp(&a.1.sum).then_with(|| a.0.cmp(&b.0)));
        let mut askers: Vec<(String, u32)> = c.askers.into_iter().collect();
        askers.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let summary = Summary {
            lasted,
            frames: c.frames,
            with_painting: c.with_painting,
            parts,
            askers,
            reads: reads - c.reads_before,
            background: background - c.background_before,
            held,
            process: Process::now(),
        };
        self.counting.reads_before = reads;
        self.counting.background_before = background;
        if let Some((path, file)) = &mut self.log {
            use std::io::Write;
            let at = chrono::Local::now().format("%H:%M:%S");
            if let Err(e) = writeln!(file, "{at} | {}", summary.line()) {
                self.no_log = Some(format!("{}: {e}", path.display()));
                self.log = None;
            }
        }
        self.last = Some(summary);
    }

    /// The corner of the window that says what the last second came to.
    pub fn show(&self, ctx: &egui::Context) {
        if !self.on {
            return;
        }
        egui::Area::new(egui::Id::unique("diagnostics"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -36.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.strong("Diagnostics");
                    ui.label(format!("this frame {} ms", ms(self.last_frame)));
                    let Some(s) = &self.last else {
                        ui.weak("The first second is being counted…");
                        return;
                    };
                    ui.label(s.frames_text());
                    for part in s.parts_text() {
                        ui.label(format!("  {part}"));
                    }
                    if !s.askers.is_empty() {
                        ui.label(format!("asked by: {}", s.askers_text().join(", ")));
                    }
                    ui.label(s.reads_text());
                    ui.label(s.process_text());
                    ui.label(s.kept_text());
                    match (&self.log, &self.no_log) {
                        (Some((path, _)), _) => ui.weak(format!("log: {}", path.display())),
                        (None, Some(why)) => ui.weak(why),
                        (None, None) => ui.weak(""),
                    };
                });
            });
    }
}

/// Who asked for a frame, as the log names it: the place in the code,
/// without the folders in front of the crate, and the reason where one
/// was given.
fn asker(cause: &egui::RepaintCause) -> String {
    let file = cause.file.replace('\\', "/");
    let file = match file.rfind("/src/") {
        // `…/egui-0.37.0/src/context.rs` is `egui-0.37.0/src/context.rs`.
        Some(src) => match file[..src].rfind('/') {
            Some(before) => &file[before + 1..],
            None => &file,
        },
        None => &file,
    };
    match cause.reason.is_empty() {
        true => format!("{file}:{}", cause.line),
        false => format!("{file}:{} ({})", cause.line, cause.reason),
    }
}

/// A new log file in `dir`, with what it is at its head.
fn open_log(dir: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    let now = chrono::Local::now();
    let path = dir.join(format!(
        "{}-diagnostics-{}.log",
        crate::app::name(),
        now.format("%Y%m%d-%H%M%S")
    ));
    let mut file = std::fs::File::create(&path)?;
    writeln!(
        file,
        "The app {} diagnostics, {} {}, started {}\n\
         One line for each second in which the window was drawn. In it:\n\
         - frames: how many, how long the app took for one (without the painting), \
         and how much of the second that was.\n\
         - slowest: the parts of a frame that took longest, panes by kind and name.\n\
         - asked by: where in the code a frame was asked for, and how often.\n\
         - source reads and background work started in that second.\n\
         - threads, file descriptors and memory of the app at the end of it.\n\
         - kept: how many of each thing the app holds to not work it out again.",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        now.format("%Y-%m-%d %H:%M:%S"),
    )?;
    Ok((path, file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_timed_while_it_is_off() {
        let mut d = Diagnostics::default();
        d.begin_frame();
        let started = d.start();
        assert!(started.is_none());
        d.stop(started, || {
            unreachable!("no name is made for a part not timed")
        });
        d.end_frame(&egui::Context::default(), None, || {
            unreachable!("nothing is counted")
        });
        assert!(d.last.is_none() && d.log_path().is_none());
    }

    #[test]
    fn a_second_of_frames_is_one_line_of_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = Diagnostics::default();
        d.set_in(true, dir.path());
        let ctx = egui::Context::default();
        count_read();
        count_read();
        count_background();
        for _ in 0..3 {
            d.begin_frame();
            let started = d.start();
            std::thread::sleep(Duration::from_millis(2));
            d.stop(started, || "Files · home".into());
            let started = d.start();
            d.stop(started, || "Preview".into());
            d.end_frame(&ctx, Some(0.004), Held::default);
        }
        // No second has passed, so nothing was written.
        assert!(d.last.is_none());
        let held = Held {
            waiting: 7,
            reading: 8,
            kept: vec![("listings", 12), ("previews", 3)],
        };
        d.finish_second(SECOND, held);
        let s = d.last.clone().unwrap();
        assert_eq!(s.frames.times, 3);
        assert_eq!(s.parts[0].0, "Files · home");
        assert!(s.parts[0].1.longest >= Duration::from_millis(2));
        let names: Vec<&str> = s.parts.iter().map(|p| p.0.as_str()).collect();
        assert!(names.contains(&"Preview") && names.contains(&"everything else"));
        // Other tests count too, so these are at least what was counted here.
        assert!(s.reads >= 2 && s.background >= 1);

        let log = std::fs::read_to_string(d.log_path().unwrap()).unwrap();
        let line = log.lines().last().unwrap();
        assert!(line.contains("frames 3 in 1.0 s"), "{line}");
        assert!(line.contains("slowest: Files · home: avg "), "{line}");
        assert!(line.contains("waiting 7, reading 8"), "{line}");
        assert!(line.contains("kept: listings 12, previews 3"), "{line}");
        assert!(line.contains("with painting avg 4.0 ms"), "{line}");
        // The next second starts from nothing.
        assert_eq!(d.counting.frames.times, 0);

        // Off, the log is closed and nothing is shown.
        d.set_in(false, dir.path());
        assert!(!d.is_on() && d.log_path().is_none() && d.last.is_none());
    }

    #[test]
    fn an_asker_is_named_by_its_place_in_the_code() {
        let cause = |file: &'static str, reason: &'static str| egui::RepaintCause {
            file,
            line: 485,
            reason: reason.into(),
        };
        assert_eq!(
            asker(&cause("crates/ffss-app/src/lib.rs", "")),
            "ffss-app/src/lib.rs:485"
        );
        assert_eq!(
            asker(&cause(
                "/home/x/.cargo/registry/src/index/egui-0.37.0/src/context.rs",
                "animation"
            )),
            "egui-0.37.0/src/context.rs:485 (animation)"
        );
    }
}
