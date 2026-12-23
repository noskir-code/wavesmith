//! Native top-level windows used as parents for plug-in editors.
//!
//! Wavesmith's own window is managed by winit/egui (eframe); VST2/VST3 editors need a
//! raw native handle to embed into, so we create simple top-level windows
//! with the platform API:
//! * Linux/BSD: X11 window id (works under Wayland through XWayland),
//! * Windows: `HWND`,
//! * macOS: `NSView*` (content view of an `NSWindow`).
//!
//! All functions must be called from the UI (main) thread.

use std::ffi::c_void;

/// A parent window for a plug-in editor.
pub struct ParentWindow {
    /// Identifier used for resize/destroy/close notifications.
    pub id: u64,
    /// Native handle passed to the plug-in (X11 window id, HWND or NSView*).
    pub handle: *mut c_void,
}

/// VST3 platform type string for this OS.
pub fn vst3_platform_type() -> *const std::ffi::c_char {
    if cfg!(windows) {
        c"HWND".as_ptr()
    } else if cfg!(target_os = "macos") {
        c"NSView".as_ptr()
    } else {
        c"X11EmbedWindowID".as_ptr()
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn description() -> &'static str {
    if imp::available() { "X11 available" } else { "X11 display not available" }
}

#[cfg(windows)]
pub fn description() -> &'static str {
    "Win32 windows"
}

#[cfg(target_os = "macos")]
pub fn description() -> &'static str {
    "Cocoa windows"
}

pub fn create_window(title: &str, width: u32, height: u32) -> Result<ParentWindow, String> {
    imp::create_window(title, width.max(50), height.max(50))
}

pub fn resize_window(id: u64, width: u32, height: u32) {
    imp::resize_window(id, width.max(50), height.max(50))
}

pub fn destroy_window(id: u64) {
    imp::destroy_window(id)
}

/// Processes window events; returns windows whose close button was pressed.
pub fn pump_events() -> Vec<u64> {
    imp::pump_events()
}

// ---------------------------------------------------------------------------
// X11 (Linux, BSD)
// ---------------------------------------------------------------------------

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::ParentWindow;
    use std::ffi::CString;
    use std::sync::OnceLock;

    use parking_lot::Mutex;
    use x11_dl::xlib;

    struct XState {
        xlib: xlib::Xlib,
        display: *mut xlib::Display,
        wm_delete: xlib::Atom,
        wm_protocols: xlib::Atom,
    }

    // The display pointer is only ever used from the UI thread under the mutex.
    unsafe impl Send for XState {}

    static X: OnceLock<Option<Mutex<XState>>> = OnceLock::new();

    fn state() -> Option<&'static Mutex<XState>> {
        X.get_or_init(|| unsafe {
            let xlib = xlib::Xlib::open().ok()?;
            let display = (xlib.XOpenDisplay)(std::ptr::null());
            if display.is_null() {
                return None;
            }
            let wm_delete = (xlib.XInternAtom)(display, c"WM_DELETE_WINDOW".as_ptr(), 0);
            let wm_protocols = (xlib.XInternAtom)(display, c"WM_PROTOCOLS".as_ptr(), 0);
            Some(Mutex::new(XState { xlib, display, wm_delete, wm_protocols }))
        })
        .as_ref()
    }

    pub fn available() -> bool {
        state().is_some()
    }

    /// Creates and maps a new top-level window; returns its X11 window id.
    pub fn create_window(title: &str, width: u32, height: u32) -> Result<ParentWindow, String> {
        let st = state().ok_or("Cannot connect to the X11 display (is XWayland running?)")?;
        let st = st.lock();
        unsafe {
            let x = &st.xlib;
            let screen = (x.XDefaultScreen)(st.display);
            let root = (x.XDefaultRootWindow)(st.display);
            let black = (x.XBlackPixel)(st.display, screen);
            let win = (x.XCreateSimpleWindow)(st.display, root, 100, 100, width.max(50), height.max(50), 0, black, black);
            if win == 0 {
                return Err("XCreateSimpleWindow failed".into());
            }
            let title = CString::new(title).unwrap_or_default();
            (x.XStoreName)(st.display, win, title.as_ptr());
            let mut protocols = [st.wm_delete];
            (x.XSetWMProtocols)(st.display, win, protocols.as_mut_ptr(), 1);
            (x.XSelectInput)(st.display, win, xlib::StructureNotifyMask);
            (x.XMapWindow)(st.display, win);
            (x.XFlush)(st.display);
            Ok(ParentWindow { id: win as u64, handle: win as usize as *mut std::ffi::c_void })
        }
    }

    pub fn resize_window(win: u64, width: u32, height: u32) {
        if let Some(st) = state() {
            let st = st.lock();
            unsafe {
                (st.xlib.XResizeWindow)(st.display, win as _, width, height);
                (st.xlib.XFlush)(st.display);
            }
        }
    }

    pub fn destroy_window(win: u64) {
        if let Some(st) = state() {
            let st = st.lock();
            unsafe {
                (st.xlib.XDestroyWindow)(st.display, win as _);
                (st.xlib.XFlush)(st.display);
            }
        }
    }

    /// Processes pending events on our connection. Returns windows whose close
    /// button was pressed.
    pub fn pump_events() -> Vec<u64> {
        let mut closed = Vec::new();
        let Some(st) = X.get().and_then(|s| s.as_ref()) else { return closed };
        let st = st.lock();
        unsafe {
            while (st.xlib.XPending)(st.display) > 0 {
                let mut ev: xlib::XEvent = std::mem::zeroed();
                (st.xlib.XNextEvent)(st.display, &mut ev);
                if ev.get_type() == xlib::ClientMessage {
                    let cm = ev.client_message;
                    if cm.message_type == st.wm_protocols && cm.data.get_long(0) as xlib::Atom == st.wm_delete {
                        closed.push(cm.window as u64);
                    }
                }
            }
        }
        closed
    }
}

// ---------------------------------------------------------------------------
// Win32
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod imp {
    use super::ParentWindow;
    use parking_lot::Mutex;
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static CLOSED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    static CLASS: OnceLock<Vec<u16>> = OnceLock::new();

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    const STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_CLOSE {
            // The editor must be detached by its owner before the window goes away.
            CLOSED.lock().push(hwnd as usize as u64);
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    fn class_name() -> *const u16 {
        CLASS
            .get_or_init(|| {
                let name = wide("WavesmithPluginEditor");
                unsafe {
                    let wc = WNDCLASSW {
                        style: CS_HREDRAW | CS_VREDRAW,
                        lpfnWndProc: Some(wndproc),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: GetModuleHandleW(std::ptr::null()),
                        hIcon: std::ptr::null_mut(),
                        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                        hbrBackground: GetStockObject(BLACK_BRUSH) as _,
                        lpszMenuName: std::ptr::null(),
                        lpszClassName: name.as_ptr(),
                    };
                    RegisterClassW(&wc);
                }
                name
            })
            .as_ptr()
    }

    fn outer_size(width: u32, height: u32) -> (i32, i32) {
        let mut r = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
        unsafe { AdjustWindowRectEx(&mut r, STYLE, 0, 0) };
        (r.right - r.left, r.bottom - r.top)
    }

    pub fn create_window(title: &str, width: u32, height: u32) -> Result<ParentWindow, String> {
        let class = class_name();
        let title = wide(title);
        let (w, h) = outer_size(width, height);
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class,
                title.as_ptr(),
                STYLE | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("CreateWindowExW failed".into());
        }
        Ok(ParentWindow { id: hwnd as usize as u64, handle: hwnd as _ })
    }

    pub fn resize_window(id: u64, width: u32, height: u32) {
        let (w, h) = outer_size(width, height);
        unsafe {
            SetWindowPos(id as usize as HWND, std::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    pub fn destroy_window(id: u64) {
        unsafe {
            DestroyWindow(id as usize as HWND);
        }
    }

    /// Messages are dispatched by winit's event loop (same thread); we only
    /// report close requests.
    pub fn pump_events() -> Vec<u64> {
        std::mem::take(&mut *CLOSED.lock())
    }
}

// ---------------------------------------------------------------------------
// Cocoa (macOS)
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod imp {
    use super::ParentWindow;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static WINDOWS: RefCell<HashMap<u64, Retained<NSWindow>>> = RefCell::new(HashMap::new());
    }

    pub fn create_window(title: &str, width: u32, height: u32) -> Result<ParentWindow, String> {
        let mtm = MainThreadMarker::new().ok_or("plug-in editors must be opened on the main thread")?;
        let rect = NSRect::new(NSPoint::new(200.0, 200.0), NSSize::new(width as f64, height as f64));
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc::<NSWindow>(),
                rect,
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // We own the window; closing it only hides it until we destroy it.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str(title));
        window.center();
        window.makeKeyAndOrderFront(None);
        let view = window.contentView().ok_or("window has no content view")?;
        let handle = Retained::as_ptr(&view) as *mut std::ffi::c_void;
        let id = Retained::as_ptr(&window) as usize as u64;
        WINDOWS.with(|w| w.borrow_mut().insert(id, window));
        Ok(ParentWindow { id, handle })
    }

    pub fn resize_window(id: u64, width: u32, height: u32) {
        WINDOWS.with(|w| {
            if let Some(win) = w.borrow().get(&id) {
                win.setContentSize(NSSize::new(width as f64, height as f64));
            }
        });
    }

    pub fn destroy_window(id: u64) {
        if let Some(win) = WINDOWS.with(|w| w.borrow_mut().remove(&id)) {
            win.close();
        }
    }

    /// Windows closed by the user become invisible; report them.
    pub fn pump_events() -> Vec<u64> {
        WINDOWS.with(|w| w.borrow().iter().filter(|(_, win)| !win.isVisible()).map(|(id, _)| *id).collect())
    }
}
