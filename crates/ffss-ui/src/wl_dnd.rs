//! Files dragged between the app and other programs on Wayland.
//!
//! The window library (winit) passes on neither a drop from another
//! program nor the start of a drag to one there. So this speaks that
//! part of Wayland itself, on the connection the window already has: it
//! listens to the seat's data device for what is dragged over the main
//! window, and can hand a drag that began in the window over to the
//! compositor, which then carries it to any program.
//!
//! The app hands a drag of files over as soon as it starts, not when it
//! leaves the window: the window may fill the screen, or the program the
//! files are for may lie over it, and then the pointer never leaves it.
//! A drop back on the window comes in as one from outside, marked as the
//! window's own.
//!
//! What is dragged is a list of paths, offered as `text/uri-list` (what
//! file managers take) and as plain text (what editors and terminals
//! take). Who receives a move does the moving: the program that started
//! the drag only offers the paths.
//!
//! On every other system [`Dnd::connect`] gives `None`, and the window
//! library's own drops are used.

use std::path::PathBuf;

/// What happened to files in the air, for the window to act on.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Files came over the window; `own` when they are the ones this
    /// window is dragging.
    Enter { paths: Vec<PathBuf>, own: bool },
    /// Where they are now, in the window's own points before zoom.
    Motion(f32, f32),
    /// They left the window again.
    Leave,
    /// They were dropped on the window; `moving` when they are to be
    /// moved, not copied.
    Drop { moving: bool },
    /// A drag this window started is over, wherever it ended.
    Done,
}

/// `file://` and the path, with what a URI cannot hold written as `%XX`.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn to_uri(path: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                uri.push(b as char)
            }
            _ => uri.push_str(&format!("%{b:02X}")),
        }
    }
    uri
}

/// The path of a `file://` URI of this machine, with its `%XX` read:
/// `file:///home/a%20b` is `/home/a b`. A host may stand before the
/// path (`file://localhost/home`). None for any other URI, and for one
/// that is not well written.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
pub fn path_of_file_uri(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let rest = uri.strip_prefix("file://")?;
    let rest = &rest[rest.find('/')?..];
    let mut bytes = Vec::with_capacity(rest.len());
    let mut left = rest.bytes();
    while let Some(b) = left.next() {
        if b == b'%' {
            let hex = [left.next()?, left.next()?];
            let hex = std::str::from_utf8(&hex).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// The paths in a `text/uri-list`: one URI to a line, `#` starts a
/// comment, and only files of this machine count.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn from_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(path_of_file_uri)
        .collect()
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
mod imp {
    use super::*;

    /// Nothing here: this system's window library does it all.
    pub struct Dnd;

    impl Dnd {
        pub fn connect<W>(_window: &W, _wake: impl Fn() + Send + 'static) -> Option<Dnd> {
            None
        }

        pub fn events(&self) -> Vec<Event> {
            Vec::new()
        }

        pub fn start_drag(&self, _paths: Vec<PathBuf>) -> bool {
            false
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::os::fd::AsFd;
    use std::sync::{Arc, Mutex};

    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use wayland_backend::client::{Backend, ObjectId};
    use wayland_client::protocol::wl_buffer::WlBuffer;
    use wayland_client::protocol::wl_compositor::WlCompositor;
    use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
    use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
    use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
    use wayland_client::protocol::wl_data_source::{self, WlDataSource};
    use wayland_client::protocol::wl_pointer::{self, WlPointer};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_seat::{self, WlSeat};
    use wayland_client::protocol::wl_shm::{self, WlShm};
    use wayland_client::protocol::wl_shm_pool::WlShmPool;
    use wayland_client::protocol::wl_surface::WlSurface;
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

    const URI_LIST: &str = "text/uri-list";
    const PLAIN: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

    /// What the window's thread and the listening thread both see.
    #[derive(Default)]
    struct Shared {
        events: Vec<Event>,
        /// The serial of the last press of a mouse button on the main
        /// window: the compositor asks for it when a drag starts, to know
        /// it is that press. A press on another of the app's windows
        /// cannot start one from the main window.
        press: Option<u32>,
        /// The paths of the drag this window started, while it lasts.
        own: Option<Vec<PathBuf>>,
        /// The picture that goes along with that drag.
        icon: Option<(WlSurface, WlBuffer)>,
    }

    type Wake = Arc<dyn Fn() + Send + Sync>;

    /// The connection to the compositor's drag and drop.
    pub struct Dnd {
        conn: Connection,
        handle: QueueHandle<State>,
        manager: WlDataDeviceManager,
        device: WlDataDevice,
        surface: WlSurface,
        /// What a picture for the drag is made with, where there is it.
        paint: Option<(WlCompositor, WlShm)>,
        shared: Arc<Mutex<Shared>>,
    }

    /// What an offer of dragged data holds.
    #[derive(Default)]
    struct Offered {
        kinds: Vec<String>,
        /// Whether the compositor settled on a move.
        moving: bool,
    }

    struct State {
        shared: Arc<Mutex<Shared>>,
        wake: Wake,
        /// The main window: only what is dragged over it counts.
        surface: WlSurface,
        seat: Option<WlSeat>,
        manager: Option<WlDataDeviceManager>,
        compositor: Option<WlCompositor>,
        shm: Option<WlShm>,
        pointer: Option<WlPointer>,
        /// Whether the pointer is over the main window.
        on_main: bool,
        offers: HashMap<ObjectId, Offered>,
        /// The offer that is over the window now.
        over: Option<WlDataOffer>,
    }

    impl State {
        fn say(&self, event: Event) {
            if let Ok(mut shared) = self.shared.lock() {
                shared.events.push(event);
            }
            (self.wake)();
        }
    }

    impl Dnd {
        /// Joins the Wayland connection of `window`. `None` when the
        /// window is not on Wayland, or the compositor has no drag and
        /// drop. `wake` is called when there is something in
        /// [`Self::events`].
        #[allow(unsafe_code)]
        pub fn connect<W>(window: &W, wake: impl Fn() + Send + Sync + 'static) -> Option<Dnd>
        where
            W: HasDisplayHandle + HasWindowHandle,
        {
            let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
                return None;
            };
            let RawWindowHandle::Wayland(surface) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            // SAFETY: the pointer is the display of the window that is
            // open, and it stays open for as long as the app runs.
            let conn = Connection::from_backend(unsafe {
                Backend::from_foreign_display(display.display.as_ptr().cast())
            });
            // SAFETY: the pointer is the surface of that window, on that
            // display, and lives as long as the window does.
            let surface = unsafe {
                ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()).ok()?
            };
            let surface = WlSurface::from_id(&conn, surface).ok()?;

            // A queue of its own, so that the window's events stay the
            // window library's.
            let mut queue = conn.new_event_queue::<State>();
            let handle = queue.handle();
            let shared = Arc::new(Mutex::new(Shared::default()));
            let mut state = State {
                shared: shared.clone(),
                wake: Arc::new(wake),
                surface: surface.clone(),
                seat: None,
                manager: None,
                compositor: None,
                shm: None,
                pointer: None,
                on_main: false,
                offers: HashMap::new(),
                over: None,
            };
            let _registry = conn.display().get_registry(&handle, ());
            // Once for what the compositor has, once more for what the
            // seat has.
            queue.roundtrip(&mut state).ok()?;
            queue.roundtrip(&mut state).ok()?;
            let manager = state.manager.clone()?;
            let device = manager.get_data_device(state.seat.as_ref()?, &handle, ());
            let paint = state.compositor.clone().zip(state.shm.clone());
            conn.flush().ok()?;

            std::thread::Builder::new()
                .name("wayland drag and drop".into())
                .spawn(move || {
                    // Until the window, and with it the connection, is gone.
                    while queue.blocking_dispatch(&mut state).is_ok() {}
                })
                .ok()?;
            Some(Dnd {
                conn,
                handle,
                manager,
                device,
                surface,
                paint,
                shared,
            })
        }

        /// What happened since the last call.
        pub fn events(&self) -> Vec<Event> {
            match self.shared.lock() {
                Ok(mut shared) => std::mem::take(&mut shared.events),
                Err(_) => Vec::new(),
            }
        }

        /// Hands a drag that began in the window with a mouse button
        /// held over to the compositor, which carries `paths` to
        /// whatever they are dropped on. False when there is no press to
        /// start it from.
        pub fn start_drag(&self, paths: Vec<PathBuf>) -> bool {
            let Ok(mut shared) = self.shared.lock() else {
                return false;
            };
            let Some(press) = shared.press else {
                return false;
            };
            let source = self.manager.create_data_source(&self.handle, ());
            source.offer(URI_LIST.into());
            for kind in PLAIN {
                source.offer(kind.into());
            }
            if self.manager.version() >= 3 {
                source.set_actions(DndAction::Copy | DndAction::Move);
            }
            let icon = self.icon(paths.len() > 1);
            let picture = icon.as_ref().map(|(surface, _)| surface);
            (self.device).start_drag(Some(&source), &self.surface, picture, press);
            if let Some((surface, buffer)) = &icon {
                // Its place is by the pointer, not under it.
                surface.attach(Some(buffer), 8, 8);
                surface.damage(0, 0, ICON.0, ICON.1);
                surface.commit();
            }
            shared.own = Some(paths);
            shared.icon = icon;
            self.conn.flush().is_ok()
        }

        /// A small sheet of paper to go along with the pointer, or two
        /// for `several` files. `None` where it cannot be made: the
        /// drag does without then.
        fn icon(&self, several: bool) -> Option<(WlSurface, WlBuffer)> {
            let (compositor, shm) = self.paint.as_ref()?;
            let (w, h) = ICON;
            let pixels = sheets(several);
            // The compositor reads the picture from a file that has no
            // name any more.
            let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
            let path = PathBuf::from(dir).join(format!("ffss-drag-{}", std::process::id()));
            let mut file = (std::fs::OpenOptions::new().read(true).write(true))
                .create_new(true)
                .open(&path)
                .ok()?;
            let _ = std::fs::remove_file(&path);
            file.write_all(&pixels).ok()?;
            let pool = shm.create_pool(file.as_fd(), pixels.len() as i32, &self.handle, ());
            let buffer =
                pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.handle, ());
            pool.destroy();
            let surface = compositor.create_surface(&self.handle, ());
            Some((surface, buffer))
        }
    }

    /// The size of the picture that goes along with a drag.
    const ICON: (i32, i32) = (30, 36);

    /// The picture: a sheet of paper with a folded corner, and a second
    /// one behind it for `several`. Four bytes to a dot: blue, green,
    /// red, and how solid it is.
    fn sheets(several: bool) -> Vec<u8> {
        let (w, h) = ICON;
        const PAPER: [u8; 4] = [0xee, 0xee, 0xee, 0xff];
        const EDGE: [u8; 4] = [0x50, 0x50, 0x50, 0xff];
        const FOLD: i32 = 7;
        // One sheet is 6 smaller each way than the picture.
        let (sw, sh) = (w - 6, h - 6);
        let sheet = |x: i32, y: i32| -> Option<[u8; 4]> {
            if x < 0 || y < 0 || x >= sw || y >= sh {
                return None;
            }
            // The corner at the top right is folded down.
            let into = x - (sw - 1 - FOLD) - y;
            if into > 0 {
                return None;
            }
            let fold = x >= sw - 1 - FOLD && y <= FOLD && (x == sw - 1 - FOLD || y == FOLD);
            let edge = x == 0 || y == 0 || x == sw - 1 || y == sh - 1 || into == 0 || fold;
            Some(if edge { EDGE } else { PAPER })
        };
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let front = sheet(x, y - 6);
                let back = several.then(|| sheet(x - 6, y)).flatten();
                pixels.extend(front.or(back).unwrap_or([0; 4]));
            }
        }
        pixels
    }

    impl Dispatch<WlRegistry, ()> for State {
        fn event(
            state: &mut Self,
            registry: &WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            handle: &QueueHandle<Self>,
        ) {
            let wl_registry::Event::Global {
                name,
                interface,
                version,
            } = event
            else {
                return;
            };
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind(name, version.min(5), handle, ()));
                }
                "wl_compositor" => {
                    state.compositor = Some(registry.bind(name, version.min(4), handle, ()));
                }
                "wl_shm" => state.shm = Some(registry.bind(name, 1, handle, ())),
                "wl_data_device_manager" => {
                    state.manager = Some(registry.bind(name, version.min(3), handle, ()));
                }
                _ => {}
            }
        }
    }

    impl Dispatch<WlSeat, ()> for State {
        fn event(
            state: &mut Self,
            seat: &WlSeat,
            event: wl_seat::Event,
            _: &(),
            _: &Connection,
            handle: &QueueHandle<Self>,
        ) {
            // A pointer of its own, only to learn the serial of a press.
            // It goes and comes with the mouse: one that is plugged in
            // later needs a new one.
            let wl_seat::Event::Capabilities {
                capabilities: WEnum::Value(has),
            } = event
            else {
                return;
            };
            match (has.contains(wl_seat::Capability::Pointer), &state.pointer) {
                (true, None) => state.pointer = Some(seat.get_pointer(handle, ())),
                (false, Some(pointer)) => {
                    if pointer.version() >= 3 {
                        pointer.release();
                    }
                    state.pointer = None;
                    if let Ok(mut shared) = state.shared.lock() {
                        shared.press = None;
                    }
                }
                _ => {}
            }
        }
    }

    impl Dispatch<WlPointer, ()> for State {
        fn event(
            state: &mut Self,
            _: &WlPointer,
            event: wl_pointer::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_pointer::Event::Enter { surface, .. } => {
                    state.on_main = surface == state.surface
                }
                wl_pointer::Event::Leave { .. } => state.on_main = false,
                wl_pointer::Event::Button {
                    serial,
                    state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                    ..
                } => {
                    if let Ok(mut shared) = state.shared.lock() {
                        shared.press = state.on_main.then_some(serial);
                    }
                }
                _ => {}
            }
        }
    }

    // These say nothing that matters here.
    wayland_client::delegate_noop!(State: ignore WlCompositor);
    wayland_client::delegate_noop!(State: ignore WlShm);
    wayland_client::delegate_noop!(State: ignore WlShmPool);
    wayland_client::delegate_noop!(State: ignore WlBuffer);
    wayland_client::delegate_noop!(State: ignore WlSurface);

    impl Dispatch<WlDataDeviceManager, ()> for State {
        fn event(
            _: &mut Self,
            _: &WlDataDeviceManager,
            _: <WlDataDeviceManager as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<WlDataDevice, ()> for State {
        fn event(
            state: &mut Self,
            _: &WlDataDevice,
            event: wl_data_device::Event,
            _: &(),
            conn: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_data_device::Event::DataOffer { id } => {
                    state.offers.insert(id.id(), Offered::default());
                }
                wl_data_device::Event::Enter {
                    serial,
                    surface,
                    x,
                    y,
                    id,
                } => {
                    let Some(offer) = id else { return };
                    let files = (state.offers.get(&offer.id()))
                        .is_some_and(|o| o.kinds.iter().any(|k| k == URI_LIST));
                    if surface != state.surface || !files {
                        // Not for the main window, or not files.
                        offer.accept(serial, None);
                        return;
                    }
                    offer.accept(serial, Some(URI_LIST.into()));
                    let own = state.shared.lock().ok().and_then(|s| s.own.clone());
                    if offer.version() >= 3 {
                        // What the window itself dragged out and back is
                        // moved, as inside the window. From another
                        // program a copy is the careful choice.
                        let prefer = match own {
                            Some(_) => DndAction::Move,
                            None => DndAction::Copy,
                        };
                        offer.set_actions(DndAction::Copy | DndAction::Move, prefer);
                    }
                    state.over = Some(offer.clone());
                    let mine = own.is_some();
                    let paths = match own {
                        Some(paths) => paths,
                        None => {
                            // The paths are asked for right away, so that
                            // the window can say what a drop would do.
                            // This thread waits for them: the window's
                            // does not.
                            let Ok((mut read, write)) = std::io::pipe() else {
                                return;
                            };
                            offer.receive(URI_LIST.into(), write.as_fd());
                            let _ = conn.flush();
                            drop(write);
                            let mut text = String::new();
                            let _ = read.read_to_string(&mut text);
                            from_uri_list(&text)
                        }
                    };
                    state.say(Event::Enter { paths, own: mine });
                    state.say(Event::Motion(x as f32, y as f32));
                }
                wl_data_device::Event::Motion { x, y, .. } if state.over.is_some() => {
                    state.say(Event::Motion(x as f32, y as f32));
                }
                wl_data_device::Event::Leave => {
                    if let Some(offer) = state.over.take() {
                        state.offers.remove(&offer.id());
                        offer.destroy();
                        state.say(Event::Leave);
                    }
                }
                wl_data_device::Event::Drop => {
                    if let Some(offer) = state.over.take() {
                        let moving = state.offers.remove(&offer.id()).is_some_and(|o| o.moving);
                        if offer.version() >= 3 {
                            offer.finish();
                        }
                        offer.destroy();
                        state.say(Event::Drop { moving });
                    }
                }
                // What is copied to the clipboard comes the same way,
                // and is not used here.
                wl_data_device::Event::Selection { id: Some(offer) } => {
                    state.offers.remove(&offer.id());
                    offer.destroy();
                }
                _ => {}
            }
            let _ = conn.flush();
        }

        wayland_client::event_created_child!(State, WlDataDevice, [
            wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
        ]);
    }

    impl Dispatch<WlDataOffer, ()> for State {
        fn event(
            state: &mut Self,
            offer: &WlDataOffer,
            event: wl_data_offer::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            let Some(offered) = state.offers.get_mut(&offer.id()) else {
                return;
            };
            match event {
                wl_data_offer::Event::Offer { mime_type } => offered.kinds.push(mime_type),
                wl_data_offer::Event::Action {
                    dnd_action: WEnum::Value(action),
                } => offered.moving = action == DndAction::Move,
                _ => {}
            }
        }
    }

    impl Dispatch<WlDataSource, ()> for State {
        fn event(
            state: &mut Self,
            source: &WlDataSource,
            event: wl_data_source::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_data_source::Event::Send { mime_type, fd } => {
                    let paths = (state.shared.lock().ok())
                        .and_then(|s| s.own.clone())
                        .unwrap_or_default();
                    let text: String = match mime_type.as_str() {
                        URI_LIST => paths.iter().map(|p| to_uri(p) + "\r\n").collect(),
                        _ => {
                            let lines: Vec<String> =
                                paths.iter().map(|p| p.display().to_string()).collect();
                            lines.join("\n")
                        }
                    };
                    // On a thread: the reader may take its time.
                    std::thread::spawn(move || {
                        let mut to = std::fs::File::from(fd);
                        let _ = to.write_all(text.as_bytes());
                    });
                }
                // Dropped on nothing that takes it, or taken and done.
                // Some compositors say both, one after the other.
                wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished
                    if source.is_alive() =>
                {
                    source.destroy();
                    if let Ok(mut shared) = state.shared.lock() {
                        shared.own = None;
                        if let Some((surface, buffer)) = shared.icon.take() {
                            surface.destroy();
                            buffer.destroy();
                        }
                    }
                    state.say(Event::Done);
                }
                _ => {}
            }
        }
    }
}

pub use imp::Dnd;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_path_is_written_as_a_uri_and_read_back() {
        let path = Path::new("/home/anna/My files/über 100%.txt");
        let uri = to_uri(path);
        assert_eq!(uri, "file:///home/anna/My%20files/%C3%BCber%20100%25.txt");
        assert_eq!(from_uri_list(&uri), [path]);
    }

    #[test]
    fn a_uri_list_holds_one_file_to_a_line() {
        let text = "# from a file manager\r\nfile:///tmp/a.txt\r\nfile://localhost/tmp/b%20c\r\n\
                    https://example.org/x\r\n\r\n";
        assert_eq!(
            from_uri_list(text),
            [Path::new("/tmp/a.txt"), Path::new("/tmp/b c")]
        );
        assert!(from_uri_list("").is_empty());
        // A broken escape is left out, not guessed at.
        assert!(from_uri_list("file:///tmp/a%2").is_empty());
    }
}
