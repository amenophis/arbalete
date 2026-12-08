//! The native interface (app/macos) in Chrome's window: the real sidebar, over the column Chrome
//! keeps for its vertical tabs (app/macos/ChromeSidebar.swift). It gets the app's events and
//! sends its commands as the CEF build's does (app/src/native.rs).

use crate::command::Command;
use crate::engine::{self, Window};
use crate::sidebar_state::{UI_ORIGIN, favicon_file};
use std::ffi::{CStr, CString, c_char, c_void};

unsafe extern "C" {
    fn arbalete_ui_chrome_sidebar(
        window: i32,
        view: *mut c_void,
        send: extern "C" fn(window: u32, command: *const c_char),
    );
    fn arbalete_ui_chrome_event(window: i32, name: *const c_char, detail: *const c_char);
    fn arbalete_ui_chrome_sidebar_closed(window: i32);
}

/// Fills the window's sidebar view, an `NSView` that lives as long as the window.
pub fn attach(window: Window, view: *mut c_void) {
    unsafe { arbalete_ui_chrome_sidebar(window.id(), view, send_command) };
}

pub fn closed(window: Window) {
    unsafe { arbalete_ui_chrome_sidebar_closed(window.id()) };
}

/// Sends the window's sidebar an event, by its name and its JSON detail.
pub fn send(window: Window, name: &str, detail: &str) {
    let (Ok(name), Ok(detail)) = (CString::new(name), CString::new(detail)) else {
        return;
    };
    unsafe { arbalete_ui_chrome_event(window.id(), name.as_ptr(), detail.as_ptr()) };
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
    engine::post(move || crate::tabs::command(window, command));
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
// the windows here, and the Little Arbalete and Picture in Picture ones are not ported yet:
// there is nothing to tell.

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
