//! Arbalete on //chrome (decision 0020, step 4): the app as a library Chromium loads
//! (`engine/README.md`), built with `--no-default-features --features chrome`. It holds what is
//! ported so far; the CEF build, `main.rs`, leaves it empty.
#![cfg(feature = "chrome")]

#[path = "engine_chrome/mod.rs"]
mod engine;

use arbalete_core::sidebar::NodeKind;
use arbalete_core::store;
use engine::{ExtensionAction, Page, Window};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;

unsafe extern "C" {
    fn arbalete_ui_chrome_sidebar(
        window: i32,
        view: *mut c_void,
        run_action: extern "C" fn(window: i32, extension: *const c_char, y: i32),
    );
    fn arbalete_ui_chrome_tabs(window: i32, titles: *const c_char);
    fn arbalete_ui_chrome_actions(window: i32, ids: *const c_char, names: *const c_char);
    fn arbalete_ui_chrome_sidebar_closed(window: i32);
}

/// A tab as the sidebar lists it.
struct Tab {
    window: Window,
    title: String,
    url: String,
}

thread_local! {
    static TABS: RefCell<BTreeMap<Page, Tab>> = const { RefCell::new(BTreeMap::new()) };
    static RESTORED: Cell<bool> = const { Cell::new(false) };
}

fn window_opened(window: Window, sidebar: *mut c_void) {
    unsafe { arbalete_ui_chrome_sidebar(window.id(), sidebar, run_action) };
    // Once the first window is done opening.
    if !RESTORED.replace(true) {
        engine::post(move || restore_session(window));
    }
}

/// The sidebar's button for an extension's action, `y` points from the sidebar's top.
extern "C" fn run_action(window: i32, extension: *const c_char, y: i32) {
    let extension = unsafe { CStr::from_ptr(extension) }.to_string_lossy();
    engine::run_extension_action(Window::of(window), &extension, y);
}

/// Gives the window's sidebar a button per extension action.
fn extension_actions_changed(window: Window, actions: Vec<ExtensionAction>) {
    let lines = |field: fn(&ExtensionAction) -> &str| {
        let text = actions
            .iter()
            .map(|action| field(action).replace('\n', " "))
            .collect::<Vec<_>>()
            .join("\n");
        CString::new(text).unwrap_or_default()
    };
    let (ids, names) = (lines(|action| &action.id), lines(|action| &action.name));
    unsafe { arbalete_ui_chrome_actions(window.id(), ids.as_ptr(), names.as_ptr()) };
}

fn window_closed(window: Window) {
    unsafe { arbalete_ui_chrome_sidebar_closed(window.id()) };
}

/// Opens the tabs of the first Space's Today from the session in `ARBALETE_DATA_DIR`. Without it,
/// nothing: the real data stays the CEF build's until this one takes over.
fn restore_session(window: Window) {
    let Some(dir) = std::env::var_os("ARBALETE_DATA_DIR") else {
        return;
    };
    let session = match store::load(&PathBuf::from(dir).join(store::FILE_NAME)) {
        Ok(Some(session)) => session,
        Ok(None) => return,
        Err(error) => {
            eprintln!("cannot restore the session: {error:?}");
            return;
        }
    };
    let sidebar = &session.sidebar;
    let Some(today) = sidebar
        .spaces()
        .first()
        .and_then(|space| sidebar.node(space.today))
    else {
        return;
    };
    for &child in &today.children {
        if let Some(NodeKind::Tab(tab)) = sidebar.node(child).map(|node| &node.kind) {
            engine::open_page(window, &tab.url);
        }
    }
}

fn page_opened(window: Window, page: Page) {
    let moved_from = TABS.with_borrow_mut(|tabs| {
        let tab = tabs.entry(page).or_insert_with(|| Tab {
            window,
            title: String::new(),
            url: String::new(),
        });
        std::mem::replace(&mut tab.window, window)
    });
    show_tabs(moved_from);
    show_tabs(window);
}

fn title_changed(page: Page, title: String) {
    update(page, |tab| tab.title = title);
}

fn url_changed(page: Page, url: String) {
    update(page, |tab| tab.url = url);
}

fn page_closed(page: Page) {
    if let Some(tab) = TABS.with_borrow_mut(|tabs| tabs.remove(&page)) {
        show_tabs(tab.window);
    }
}

fn update(page: Page, change: impl FnOnce(&mut Tab)) {
    let window = TABS.with_borrow_mut(|tabs| {
        let tab = tabs.get_mut(&page)?;
        change(tab);
        Some(tab.window)
    });
    if let Some(window) = window {
        show_tabs(window);
    }
}

/// Gives the window's sidebar its tabs: a line each, the title, or the address before one.
fn show_tabs(window: Window) {
    let titles = TABS.with_borrow(|tabs| {
        tabs.values()
            .filter(|tab| tab.window == window)
            .map(|tab| {
                if tab.title.is_empty() {
                    &tab.url
                } else {
                    &tab.title
                }
            })
            .map(|title| title.replace('\n', " "))
            .collect::<Vec<_>>()
            .join("\n")
    });
    let titles = CString::new(titles).unwrap_or_default();
    unsafe { arbalete_ui_chrome_tabs(window.id(), titles.as_ptr()) };
}
