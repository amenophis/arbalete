//! Peek on //chrome (decision 0020, step 4), like Arc's: a link shown over the window in a card,
//! which its controls close or keep in a tab or a split. The engine shows the page, outside the
//! window's tabs, and places the card; the CEF build's card, bar and controls go around it
//! (app/macos/Peek.swift, ChromeSidebar.swift). A link clicked with ⇧, or one from a pinned tab
//! or a favorite to another site, shows in Peek, as in the CEF build (app/src/shell/content.rs).

use crate::command::Command;
use crate::engine::{self, Page, Window};
use crate::ui;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Each window's Peek, while it shows, by its page's address.
    static PEEKS: RefCell<HashMap<Window, String>> = RefCell::new(HashMap::new());
}

/// Whether `page`'s link to `url` shows in Peek, which then opens, rather than where the page
/// opens it: clicked with ⇧ (`shift`), or followed to another site.
pub fn link(page: Page, url: String, shift: bool) -> bool {
    let Some(window) = crate::tabs::peek_window(page, shift) else {
        return false;
    };
    engine::post(move || engine::open_peek(window, &url));
    true
}

/// Peek's card shows at `card`, or it went.
pub fn placed(window: Window, card: Option<[f64; 4]>) {
    PEEKS.with_borrow_mut(|peeks| match card {
        Some(_) => {
            peeks.entry(window).or_default();
        }
        None => {
            peeks.remove(&window);
        }
    });
    ui::peek(window, card);
}

/// Peek's page is at `url`, and can go back, forward, and loads.
pub fn changed(window: Window, url: String, state: [bool; 3]) {
    ui::peek_bar(window, &url, state);
    PEEKS.with_borrow_mut(|peeks| peeks.insert(window, url));
}

/// What Peek's bar and controls ask, and the app's links shown in it.
pub fn command(window: Window, command: Command) {
    match command {
        Command::Peek(url) => engine::open_peek(window, &url),
        Command::ClosePeek => engine::close_peek(window),
        Command::PeekPage(action) => engine::peek_page(window, action),
        _ => {}
    }
}

/// Closes `window`'s Peek, giving its page's address to open elsewhere, if it showed one.
pub fn take(window: Window) -> Option<String> {
    let url = PEEKS.with_borrow(|peeks| peeks.get(&window).cloned());
    engine::close_peek(window);
    url.filter(|url| !url.is_empty())
}
