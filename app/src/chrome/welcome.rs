//! The welcome flow on //chrome (decision 0020, section 25): the CEF build's window
//! (app/macos/Onboarding.swift, decision 0007), run by the model of the window it shows over, in
//! front of it. Shown at the first launch, or again by hand.

use crate::engine::Window;
use crate::ui;
use arbalete_core::sidebar::{Color, Sidebar, SpaceId};
use serde_json::json;
use std::cell::Cell;

thread_local! {
    /// The window the flow shows over, while it shows.
    static SHOWN: Cell<Option<Window>> = const { Cell::new(None) };
    /// Whether the flow shows at this launch, once the first window is ready: as the session
    /// loaded, untouched, with no settings saying it ended.
    static AT_LAUNCH: Cell<bool> = const { Cell::new(false) };
}

/// The session loaded: the flow shows at the very first launch, with no Arbalete data, never to
/// users who changed their sidebar. Not without a data directory, as in a scratch copy, where it
/// would show at every launch.
pub fn loaded(sidebar: &Sidebar) {
    let first = *sidebar == Sidebar::default() && !crate::tabs::settings().onboarded;
    AT_LAUNCH.set(first && crate::tabs::data_dir().is_some());
}

/// The first window is ready: the flow shows over it if it does at this launch.
pub fn ready(window: Window) {
    if AT_LAUNCH.replace(false) {
        show(window);
    }
}

/// Opens the flow's window in front of `window`, which waits behind it; brings it to the front
/// when it shows already.
pub fn show(window: Window) {
    if let Some(shown) = SHOWN.get() {
        event(shown, "arbalete:show", &json!({}));
        return;
    }
    SHOWN.set(Some(window));
    event(window, "arbalete:show", &json!({}));
    send(window);
}

/// Sends the flow the browsers found, as the import assistant lists them: again as it comes back
/// to the front, Full Disk Access given to read Safari's.
pub fn send(window: Window) {
    crate::import::detect();
    event(window, "arbalete:onboarding", &crate::import::sources());
}

/// Whether the flow shows.
pub fn shown() -> bool {
    SHOWN.get().is_some()
}

/// Tells the flow what an import made: its Spaces, how many pages of history, the extensions
/// found, how many cookies and passwords came, and which browsers' did not.
pub fn imported(
    spaces: &[SpaceId],
    pages: usize,
    extensions: &[serde_json::Value],
    (cookies, passwords): (usize, usize),
    errors: &[String],
) {
    if let Some(window) = SHOWN.get() {
        let detail = json!({
            "spaces": spaces,
            "pages": pages,
            "extensions": extensions,
            "cookies": cookies,
            "passwords": passwords,
            "errors": errors,
        });
        event(window, "arbalete:imported", &detail);
    }
}

/// Adds a Space for work in a profile of its own, so that work logins, cookies and history stay
/// apart.
pub fn add_work_space(window: Window) {
    crate::tabs::import(window, |sidebar| {
        let profile = sidebar.add_profile("Work");
        let space = sidebar.add_space("Work", profile)?;
        sidebar.set_space_emoji(space, "💼")?;
        sidebar.set_space_theme(space, Color::Blue.into())
    });
}

/// Ends the flow: it no longer shows at launch, and the browser takes over.
pub fn finish(window: Window) {
    crate::tabs::change_settings(|settings| settings.onboarded = true);
    close(window);
    let toast = json!({ "text": "You’re all set", "icon": "checkmark", "keys": "⌘T", "trailing": "opens a page" });
    ui::send_surface(window, "toast", "show", &toast.to_string());
}

/// The window the flow shows over closed: the flow closes with it, and shows again at the next
/// launch.
pub fn window_closed(window: Window) {
    if SHOWN.get() == Some(window) {
        SHOWN.set(None);
    }
}

/// Closes the flow's window and brings the one it showed over to the front.
pub fn close(window: Window) {
    let window = SHOWN.take().unwrap_or(window);
    event(window, "arbalete:hide", &json!({}));
}

fn event(window: Window, name: &str, detail: &serde_json::Value) {
    ui::send_surface(window, "onboarding", name, &detail.to_string());
}
