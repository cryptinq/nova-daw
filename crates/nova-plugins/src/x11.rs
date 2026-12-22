//! The window that holds a plug-in's editor under Linux. Editors only know X11: under Wayland
//! it goes through XWayland.

use std::ffi::{c_int, c_void};
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering::*};

use xcb::{Xid, x};

type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
type SetHandler = unsafe extern "C" fn(Option<Handler>) -> Option<Handler>;

/// The handler that was there before, when it was not Xlib's own.
static PREVIOUS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_error(display: *mut c_void, event: *mut c_void) -> c_int {
    let previous = PREVIOUS.load(Acquire);
    if previous == 0 {
        return 0;
    }
    // SAFETY: only ever set to a handler that Xlib gave back.
    unsafe { std::mem::transmute::<usize, Handler>(previous)(display, event) }
}

/// Without a handler, Xlib ends the whole program at the first refused request of an editor,
/// such as one about a window that was just closed.
fn survive_errors() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: XSetErrorHandler has this signature and may be called at any time. The library
        // is never unloaded, so that the handler stays valid.
        unsafe {
            let Ok(lib) = libloading::Library::new("libX11.so.6") else { return };
            if let Ok(set) = lib.get::<SetHandler>(b"XSetErrorHandler\0") {
                let before = set(Some(on_error));
                set(None);
                let default = set(Some(on_error));
                if let Some(h) = before.filter(|h| default.is_none_or(|d| d as usize != *h as usize)) {
                    PREVIOUS.store(h as usize, Release);
                }
            }
            std::mem::forget(lib);
        }
    });
}

/// Key code of the space bar, the same on every layout.
const SPACE_KEY: u8 = 65;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Asked {
    pub close: bool,
    /// A key only comes up to this window when the editor inside does not take it.
    pub space: bool,
}

pub(crate) struct Window {
    connection: xcb::Connection,
    window: x::Window,
    root: x::Window,
    delete: x::Atom,
}

impl std::fmt::Debug for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "X11 window {}", self.window.resource_id())
    }
}

fn text(e: impl std::fmt::Display) -> String {
    format!("the editor's window could not be made: {e}")
}

impl Window {
    /// A hidden window: the editor is attached first, then the window takes its size.
    pub fn new(title: &str) -> Result<Window, String> {
        survive_errors();
        let (connection, screen) = xcb::Connection::connect(None).map_err(text)?;
        let atom = |name: &[u8]| {
            let ask = connection.send_request(&x::InternAtom { only_if_exists: false, name });
            connection.wait_for_reply(ask).map(|r| r.atom()).map_err(text)
        };
        let (protocols, delete) = (atom(b"WM_PROTOCOLS")?, atom(b"WM_DELETE_WINDOW")?);
        let (state, above) = (atom(b"_NET_WM_STATE")?, atom(b"_NET_WM_STATE_ABOVE")?);
        let (name, utf8) = (atom(b"_NET_WM_NAME")?, atom(b"UTF8_STRING")?);
        let screen = connection.get_setup().roots().nth(screen as usize).ok_or_else(|| text("no screen"))?;
        let (root, visual, black) = (screen.root(), screen.root_visual(), screen.black_pixel());
        let window = connection.generate_id();
        let create = x::CreateWindow {
            depth: x::COPY_FROM_PARENT as u8,
            wid: window,
            parent: root,
            x: 0,
            y: 0,
            width: 400,
            height: 300,
            border_width: 0,
            class: x::WindowClass::InputOutput,
            visual,
            value_list: &[
                x::Cw::BackPixel(black),
                x::Cw::EventMask(x::EventMask::STRUCTURE_NOTIFY | x::EventMask::KEY_PRESS),
            ],
        };
        connection.send_and_check_request(&create).map_err(text)?;
        let mode = x::PropMode::Replace;
        let title = title.as_bytes();
        connection.send_request(&x::ChangeProperty { mode, window, property: name, r#type: utf8, data: title });
        let (property, r#type) = (x::ATOM_WM_NAME, x::ATOM_STRING);
        connection.send_request(&x::ChangeProperty { mode, window, property, r#type, data: title });
        // Closing asks; and the window stays above Nova's.
        for (property, value) in [(protocols, delete), (state, above)] {
            let change = x::ChangeProperty { mode, window, property, r#type: x::ATOM_ATOM, data: &[value] };
            connection.send_and_check_request(&change).map_err(text)?;
        }
        connection.flush().map_err(text)?;
        Ok(Window { connection, window, root, delete })
    }

    pub fn id(&self) -> u32 {
        self.window.resource_id()
    }

    /// Size of the content, in pixels. The user cannot change it: the editor decides.
    pub fn resize(&self, width: i32, height: i32) {
        let (w, h) = (width.clamp(1, 16_384) as u32, height.clamp(1, 16_384) as u32);
        // Smallest and largest size (WM_NORMAL_HINTS).
        let mut hints = [0u32; 18];
        hints[0] = (1 << 4) | (1 << 5);
        [hints[5], hints[6], hints[7], hints[8]] = [w, h, w, h];
        self.connection.send_request(&x::ChangeProperty {
            mode: x::PropMode::Replace,
            window: self.window,
            property: x::ATOM_WM_NORMAL_HINTS,
            r#type: x::ATOM_WM_SIZE_HINTS,
            data: &hints,
        });
        let value_list = &[x::ConfigWindow::Width(w), x::ConfigWindow::Height(h)];
        self.connection.send_request(&x::ConfigureWindow { window: self.window, value_list });
        let _ = self.connection.flush();
    }

    pub fn show(&self, at: Option<(i32, i32)>) {
        self.connection.send_request(&x::MapWindow { window: self.window });
        // After mapping, or the window manager places it itself.
        if let Some((x, y)) = at {
            let value_list = &[x::ConfigWindow::X(x), x::ConfigWindow::Y(y)];
            self.connection.send_request(&x::ConfigureWindow { window: self.window, value_list });
        }
        let _ = self.connection.flush();
    }

    /// Top left corner of the content on the screen.
    pub fn position(&self) -> Option<(i32, i32)> {
        let ask = x::TranslateCoordinates { src_window: self.window, dst_window: self.root, src_x: 0, src_y: 0 };
        let r = self.connection.wait_for_reply(self.connection.send_request(&ask)).ok()?;
        Some((r.dst_x() as i32, r.dst_y() as i32))
    }

    /// Handles the waiting events; what the user asked for.
    pub fn events(&self) -> Asked {
        let mut asked = Asked::default();
        while let Ok(Some(event)) = self.connection.poll_for_event() {
            if let xcb::Event::X(x::Event::KeyPress(e)) = &event {
                asked.space |= e.detail() == SPACE_KEY && e.state().is_empty();
            }
            if let xcb::Event::X(x::Event::ClientMessage(e)) = event
                && let x::ClientMessageData::Data32([what, ..]) = e.data()
                && what == self.delete.resource_id()
            {
                asked.close = true;
            }
        }
        asked
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.connection.send_request(&x::DestroyWindow { window: self.window });
        let _ = self.connection.flush();
    }
}
