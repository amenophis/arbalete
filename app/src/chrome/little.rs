//! Little Arbalete on //chrome (decision 0020, step 4), like Arc's Little Arc: Chrome's popup
//! windows, a page's or the app's, with the CEF build's bar (app/macos/Little.swift) over their
//! toolbar (app/macos/ChromeLittle.swift). The bar shows the page's domain, copies its address,
//! edits it in a Command Bar of its own, and moves the page into a Space, which closes the window.
//! Links from other apps open where URL Routing sends them: a Little Arbalete window, or a tab.
//!
//! Chrome's own window, it is a window to the extensions, its tab their active one while it has
//! the focus. Not ported yet: opening the page again in another profile and the extensions' menu.

use crate::command::{Command, LittleAction};
use crate::engine::{self, Page, Window};
use crate::ui;
use arbalete_core::url_routing::Destination;
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

/// What a Little Arbalete window shows: its page, once Chrome tells it, its address and title.
#[derive(Default)]
struct Little {
    page: Option<Page>,
    url: String,
    title: String,
}

thread_local! {
    static LITTLES: RefCell<HashMap<Window, Little>> = RefCell::new(HashMap::new());
}

/// A Little Arbalete window opened, its bar in `bar`, an `NSView` that lives as long as the window.
pub fn opened(window: Window, bar: *mut c_void) {
    LITTLES.with_borrow_mut(|littles| littles.insert(window, Little::default()));
    ui::attach_little(window, bar);
}

/// The window shows `page`, at `url`, titled `title`.
pub fn changed(window: Window, page: Page, url: String, title: String) {
    let known = LITTLES.with_borrow_mut(|littles| {
        let little = littles.get_mut(&window)?;
        *little = Little {
            page: Some(page),
            url,
            title,
        };
        Some(())
    });
    if known.is_some() {
        send(window);
    }
}

pub fn closed(window: Window) {
    LITTLES.with_borrow_mut(|littles| littles.remove(&window));
    crate::permission_prompt::closed(window);
    ui::little_closed(window);
}

/// The Little Arbalete window showing `page`, if any.
pub fn window_of(page: Page) -> Option<Window> {
    LITTLES.with_borrow(|littles| {
        littles
            .iter()
            .find(|(_, little)| little.page == Some(page))
            .map(|(&window, _)| window)
    })
}

/// Whether `window` is a Little Arbalete window, whose commands are this module's.
pub fn is_little(window: Window) -> bool {
    LITTLES.with_borrow(|littles| littles.contains_key(&window))
}

/// What the window's keys ask (engine::Window's keys): its address edited, or its page moved
/// into the displayed Space.
pub fn window_command(window: Window, name: &str) -> bool {
    match name {
        "edit-url" => ui::send_little(window, "arbalete:edit", "null"),
        "open-little-in-space" => {
            engine::post(move || command(window, Command::OpenLittleInSpace));
        }
        _ => return false,
    }
    true
}

/// What the window's bar asks.
pub fn command(window: Window, command: Command) {
    match command {
        Command::Little(_, LittleAction::Ready) => {
            send(window);
            crate::permission_prompt::sync(window);
        }
        Command::AnswerPermission(id, allow) => crate::permission_prompt::answer(id, allow),
        Command::PermissionPromptHeight(height) => {
            crate::permission_prompt::height(window, height);
        }
        Command::Little(_, LittleAction::Navigate(url)) => {
            if let Some(page) = page(window) {
                page.load(&url);
            }
        }
        Command::Little(_, LittleAction::OpenInSpace(space)) => open_in_space(window, space),
        Command::OpenLittleInSpace => open_in_space(window, None),
        Command::SearchLittle(text) => search(window, "command", &text),
        // Chrome tells the extensions which window has the focus; another profile is not ported.
        _ => {}
    }
}

/// Opens a Little Arbalete window on `url`, in `window`'s profile.
pub fn open(window: Window, url: &str) {
    engine::open_little(window, url);
}

/// Opens a link another app asked to open, or a page the Command Bar opening a Little Arbalete
/// window picked, where URL Routing sends it.
pub fn open_link(url: &str) {
    match crate::tabs::destination(url) {
        Destination::Little => {
            if let Some(window) = crate::tabs::focused_window() {
                open(window, url);
            }
        }
        Destination::MostRecentSpace => crate::tabs::open_from_app(None, url),
        Destination::Space(space) => crate::tabs::open_from_app(Some(space), url),
    }
}

/// Gives a Command Bar opening a Little Arbalete window, or editing one's address, its results
/// for `text`: what it opens it makes of the text itself, with no tab to switch to.
pub fn search(window: Window, surface: &str, text: &str) {
    let detail = json!({ "text": text, "tabs": [], "pages": [] });
    let name = "arbalete:results";
    if surface == "command" {
        ui::send_little(window, name, &detail.to_string());
    } else {
        ui::send_surface(window, surface, name, &detail.to_string());
    }
}

fn page(window: Window) -> Option<Page> {
    LITTLES.with_borrow(|littles| littles.get(&window)?.page)
}

/// Moves the window's page into `space`, the displayed one without, as Little Arc's "Open in":
/// the page keeps its state, and the window, empty, closes.
fn open_in_space(window: Window, space: Option<arbalete_core::sidebar::SpaceId>) {
    let found = LITTLES.with_borrow(|littles| {
        let little = littles.get(&window)?;
        Some((little.page?, little.url.clone(), little.title.clone()))
    });
    let Some((page, url, title)) = found.filter(|(_, url, _)| !url.is_empty()) else {
        return;
    };
    if crate::tabs::take_little(page, &url, &title, space)
        && let Some(main) = crate::tabs::focused_window()
    {
        ui::activate(main);
    }
}

/// Sends the window's bar its page's address and title, the Space its page would move into,
/// and the others its chevron offers.
fn send(window: Window) {
    let Some((url, title)) = LITTLES.with_borrow(|littles| {
        let little = littles.get(&window)?;
        Some((little.url.clone(), little.title.clone()))
    }) else {
        return;
    };
    // Without a window to move the page into, its bar still shows the page.
    let spaces = crate::tabs::little_spaces().unwrap_or_else(|| {
        let engine = arbalete_core::search::SearchEngine::default();
        (
            json!({ "title": "" }),
            json!([]),
            json!({ "name": engine.name(), "url": engine.url() }),
        )
    });
    let detail = json!({
        "url": url,
        "title": title,
        "space": spaces.0,
        "spaces": spaces.1,
        "search": spaces.2,
    });
    ui::send_little(window, "arbalete:little", &detail.to_string());
}
