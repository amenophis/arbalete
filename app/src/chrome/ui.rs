//! The native interface (app/macos) in Chrome's window: the real sidebar, over the column Chrome
//! keeps for its vertical tabs, and the Command Bar above the page (app/macos/ChromeSidebar.swift).
//! It gets the app's events and sends its commands as the CEF build's does (app/src/native.rs).

use crate::command::Command;
use crate::engine::{self, Window};
use crate::sidebar_mode::SidebarMode;
use crate::sidebar_state::{UI_ORIGIN, favicon_file};
use arbalete_core::sidebar::NodeId;
use std::ffi::{CStr, CString, c_char, c_void};

unsafe extern "C" {
    fn arbalete_ui_chrome_sidebar(
        window: i32,
        view: *mut c_void,
        send: extern "C" fn(window: u32, command: *const c_char),
    );
    fn arbalete_ui_chrome_event(
        window: i32,
        surface: *const c_char,
        name: *const c_char,
        detail: *const c_char,
    );
    fn arbalete_ui_chrome_surface(
        window: i32,
        name: *const c_char,
        shown: bool,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    );
    fn arbalete_ui_chrome_size(
        window: i32,
        width: *mut f64,
        height: *mut f64,
        left: *mut f64,
        top: *mut f64,
    ) -> bool;
    fn arbalete_ui_chrome_sidebar_closed(window: i32);
    fn arbalete_ui_chrome_float_sidebar(window: i32, docked: bool, floating: bool, revealed: bool);
    fn arbalete_ui_chrome_activate(window: i32);
    fn arbalete_ui_chrome_little(
        window: i32,
        view: *mut c_void,
        send: extern "C" fn(window: u32, command: *const c_char),
    );
    fn arbalete_ui_chrome_little_event(window: i32, name: *const c_char, detail: *const c_char);
    fn arbalete_ui_chrome_little_closed(window: i32);
    fn arbalete_ui_chrome_little_bar(search: *const c_char);
    fn arbalete_ui_chrome_watch_links(open: extern "C" fn(url: *const c_char) -> bool);
    fn arbalete_ui_little_hotkey(on: bool) -> bool;
    fn arbalete_ui_chrome_settings(window: i32, pane: *const c_char);
    fn arbalete_ui_chrome_settings_detail(detail: *const c_char);
    fn arbalete_ui_settings(shown: bool, pane: *const c_char);
    fn arbalete_ui_chrome_peek(window: i32, shown: bool, x: f64, y: f64, width: f64, height: f64);
    fn arbalete_ui_chrome_easel(window: i32, tab: i64, easel: *const c_char);
    fn arbalete_ui_chrome_easel_closed(tab: i64);
    fn arbalete_ui_chrome_captured(
        window: i32,
        base64: *const c_char,
        mode: u32,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        blocks: *const c_char,
    );
    fn arbalete_ui_chrome_peek_bar(
        window: i32,
        url: *const c_char,
        back: bool,
        forward: bool,
        loading: bool,
    );
}

/// Shows Peek's card, its bar and controls, at `card`, `[x, y, width, height]` in the window's
/// points from its top left corner, around the engine's page; or takes them away.
pub fn peek(window: Window, card: Option<[f64; 4]>) {
    let [x, y, width, height] = card.unwrap_or_default();
    unsafe { arbalete_ui_chrome_peek(window.id(), card.is_some(), x, y, width, height) };
}

/// Gives Peek's bar its page's address, and whether it can go back or forward and loads.
pub fn peek_bar(window: Window, url: &str, [back, forward, loading]: [bool; 3]) {
    let Ok(url) = CString::new(url) else { return };
    unsafe { arbalete_ui_chrome_peek_bar(window.id(), url.as_ptr(), back, forward, loading) };
}

/// A tab's number, as the interface knows it.
fn tab_number(tab: NodeId) -> i64 {
    serde_json::to_value(tab)
        .ok()
        .and_then(|number| number.as_i64())
        .unwrap_or(-1)
}

/// Shows the board of the Easel tab `tab` over the window's room, made from `board` (JSON,
/// EaselShown) the first time, or else the board the interface holds; or none.
pub fn easel(window: Window, tab: Option<NodeId>, board: Option<&serde_json::Value>) {
    let board = board.map_or_else(|| "null".to_string(), ToString::to_string);
    let Ok(board) = CString::new(board) else {
        return;
    };
    let tab = tab.map_or(0, tab_number);
    unsafe { arbalete_ui_chrome_easel(window.id(), tab, board.as_ptr()) };
}

/// Takes away the board of the tab `tab`, which closed or left its Easel's address.
pub fn easel_closed(tab: NodeId) {
    unsafe { arbalete_ui_chrome_easel_closed(tab_number(tab)) };
}

/// Gives the window's interface a capture of its page, a PNG in base64, at `frame`, x, y, width
/// and height in points from the window's top left corner, with its blocks as JSON.
pub fn captured(window: Window, base64: &str, mode: u32, frame: [i32; 4], blocks: &str) {
    let (Ok(base64), Ok(blocks)) = (CString::new(base64), CString::new(blocks)) else {
        return;
    };
    let [x, y, width, height] = frame.map(f64::from);
    unsafe {
        arbalete_ui_chrome_captured(
            window.id(),
            base64.as_ptr(),
            mode,
            x,
            y,
            width,
            height,
            blocks.as_ptr(),
        );
    };
}

/// Fills the window's sidebar view, an `NSView` that lives as long as the window.
pub fn attach(window: Window, view: *mut c_void) {
    unsafe { arbalete_ui_chrome_sidebar(window.id(), view, send_command) };
}

pub fn closed(window: Window) {
    unsafe { arbalete_ui_chrome_sidebar_closed(window.id()) };
}

/// Brings the window to the front, with the keyboard.
pub fn activate(window: Window) {
    unsafe { arbalete_ui_chrome_activate(window.id()) };
}

/// Fills a Little Arbalete window's bar view, an `NSView` that lives as long as the window.
pub fn attach_little(window: Window, view: *mut c_void) {
    unsafe { arbalete_ui_chrome_little(window.id(), view, send_command) };
}

pub fn little_closed(window: Window) {
    unsafe { arbalete_ui_chrome_little_closed(window.id()) };
}

/// Sends a Little Arbalete window's bar an event, by its name and its JSON detail.
pub fn send_little(window: Window, name: &str, detail: &str) {
    let (Ok(name), Ok(detail)) = (CString::new(name), CString::new(detail)) else {
        return;
    };
    unsafe { arbalete_ui_chrome_little_event(window.id(), name.as_ptr(), detail.as_ptr()) };
}

/// Shows the Command Bar that opens a Little Arbalete window, searching with `search`, a search
/// engine's name and url as JSON.
pub fn show_little_bar(search: &str) {
    if let Ok(search) = CString::new(search) {
        unsafe { arbalete_ui_chrome_little_bar(search.as_ptr()) };
    }
}

/// Registers ⌥⌘N to open Little Arbalete from any app, or unregisters it; false if another app has
/// it.
pub fn little_hotkey(on: bool) -> bool {
    unsafe { arbalete_ui_little_hotkey(on) }
}

/// Opens the settings window, whose commands come from `window`, on the pane titled `pane` if any.
pub fn show_settings(window: Window, pane: Option<&str>) {
    let pane = pane.and_then(|pane| CString::new(pane).ok());
    let pane = pane.as_ref().map_or(std::ptr::null(), |pane| pane.as_ptr());
    unsafe { arbalete_ui_chrome_settings(window.id(), pane) };
}

pub fn hide_settings() {
    unsafe { arbalete_ui_settings(false, std::ptr::null()) };
}

/// Sends the settings window the settings, as JSON (Settings::detail).
pub fn send_settings(detail: &str) {
    if let Ok(detail) = CString::new(detail) {
        unsafe { arbalete_ui_chrome_settings_detail(detail.as_ptr()) };
    }
}

/// Takes the links other apps ask to open, which Chrome would open in a tab of its last window:
/// they open where URL Routing sends them (little::open_link), Chrome's way while the app has no
/// window.
pub fn watch_links() {
    unsafe { arbalete_ui_chrome_watch_links(open_link) };
}

/// Opens a link from another app; false leaves it to Chrome, which opens a window for it.
extern "C" fn open_link(url: *const c_char) -> bool {
    if crate::tabs::focused_window().is_none() {
        return false;
    }
    let url = unsafe { CStr::from_ptr(url) }
        .to_string_lossy()
        .into_owned();
    if crate::links::opens_from_another_app(&url) {
        engine::post(move || crate::little::open_link(&url));
    }
    true
}

/// Sends the window's sidebar an event, by its name and its JSON detail.
pub fn send(window: Window, name: &str, detail: &str) {
    send_surface(window, "sidebar", name, detail);
}

/// Sends a view of the window's interface an event: "sidebar", or a panel's name like
/// "overlay", the Command Bar's.
pub fn send_surface(window: Window, surface: &str, name: &str, detail: &str) {
    let (Ok(surface), Ok(name), Ok(detail)) = (
        CString::new(surface),
        CString::new(name),
        CString::new(detail),
    ) else {
        return;
    };
    unsafe {
        arbalete_ui_chrome_event(
            window.id(),
            surface.as_ptr(),
            name.as_ptr(),
            detail.as_ptr(),
        );
    };
}

/// Shows a panel of the window's interface, like "overlay", at `frame`, x, y, width and height
/// in points from the window's top left corner; or hides it.
pub fn place(window: Window, surface: &str, frame: Option<[i32; 4]>) {
    let Ok(surface) = CString::new(surface) else {
        return;
    };
    let [x, y, width, height] = frame.unwrap_or_default().map(f64::from);
    unsafe {
        arbalete_ui_chrome_surface(
            window.id(),
            surface.as_ptr(),
            frame.is_some(),
            x,
            y,
            width,
            height,
        );
    };
}

/// Shows the window's sidebar above its page, or the strip that reveals it along the window's left
/// edge, once the engine hid or showed the one beside the page (engine::show_sidebar).
pub fn float_sidebar(window: Window, mode: SidebarMode) {
    let revealed = mode == SidebarMode::Revealed;
    let floating = revealed || mode == SidebarMode::Floating;
    let docked = mode == SidebarMode::Shown;
    unsafe { arbalete_ui_chrome_float_sidebar(window.id(), docked, floating, revealed) };
}

/// The window's size, and where its page starts: after its sidebar, 0 while hidden, and below a
/// Little Arbalete window's bar; in points.
pub fn size(window: Window) -> Option<Room> {
    let (mut width, mut height, mut left, mut top) = (0.0, 0.0, 0.0, 0.0);
    let known = unsafe {
        arbalete_ui_chrome_size(window.id(), &mut width, &mut height, &mut left, &mut top)
    };
    #[allow(clippy::cast_possible_truncation)]
    known.then_some(Room {
        width: width as i32,
        height: height as i32,
        left: left as i32,
        top: top as i32,
    })
}

/// A window's size, and where its page starts, in points (size).
pub struct Room {
    pub width: i32,
    pub height: i32,
    pub left: i32,
    pub top: i32,
}

/// A command from a window's sidebar, as JSON (app/src/command.rs). Run once the interface's
/// event is done, as the CEF build runs them.
extern "C" fn send_command(window: u32, command: *const c_char) {
    let json = unsafe { CStr::from_ptr(command) }.to_string_lossy();
    let command: Command = match serde_json::from_str(&json) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("unknown command {json}: {error}");
            return;
        }
    };
    let window = Window::of(window.cast_signed());
    engine::post(move || {
        if crate::little::is_little(window) {
            crate::little::command(window, command);
        } else {
            crate::tabs::command(window, command);
        }
    });
}

/// The file behind a url of the app's UI, a tab's cached icon, for the interface to load; null
/// for none. The caller frees it with arbalete_free_string.
#[unsafe(no_mangle)]
pub extern "C" fn arbalete_ui_file(url: *const c_char) -> *mut c_char {
    // SAFETY: the interface passes a string that lives during the call.
    let url = unsafe { CStr::from_ptr(url) };
    url.to_str()
        .ok()
        .and_then(|url| url.strip_prefix(UI_ORIGIN))
        // Without a data directory, there is no cached icon.
        .filter(|_| crate::tabs::data_dir().is_some())
        .and_then(|path| {
            favicon_file(path, |profile| {
                crate::tabs::profile_dir(profile).unwrap_or_default()
            })
        })
        .filter(|file| file.is_file())
        .and_then(|path| CString::new(path.to_str()?).ok())
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Frees a string this side gave the interface.
#[unsafe(no_mangle)]
pub extern "C" fn arbalete_free_string(string: *mut c_char) {
    if !string.is_null() {
        // SAFETY: made by CString::into_raw in arbalete_ui_file.
        drop(unsafe { CString::from_raw(string) });
    }
}

// What the interface tells of the windows it makes itself (app/macos/Bridge.h). Chrome makes
// the windows here, Little Arbalete's included, and the Picture in Picture ones are not ported
// yet: there is nothing to tell.

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_window_resized(_window: u32) {}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_window_activated(_window: u32, _active: bool) {}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_window_visible(_window: u32, _visible: bool, _away: bool) {}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_window_should_close(_window: u32) -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_window_closed(_window: u32) {}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_little_should_close(_id: u32) -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_picture_should_close(_id: u32) -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_picture_back(_id: u32) {}
