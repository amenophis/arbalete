//! The permission prompt on //chrome (decision 0020, step 4): the CEF build's
//! (app/src/shell/permission_prompt.rs), at the top left of the page, in place of Chrome's bubble.
//! Chrome asks it for the requests of each tab that shows, and takes them back as the tab hides,
//! so a window shows the prompt of the tab it shows. Chrome keeps the user's decisions.
//!
//! A Little Arbalete window shows its page's below its bar.
//!
//! Not ported yet: asking before a page opens another app, and the prompts of a split's pages.

use crate::engine::{self, Page, Window};
use crate::permissions::{Permission, capability};
use crate::ui;
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;

/// The prompt's width, and how far inside the page's top left corner it shows, as the CEF
/// build's.
const WIDTH: i32 = 300;
const INSET: i32 = 10;

/// A prompt Chrome shows: what a page asks, from its site.
struct Prompt {
    id: u32,
    /// The window its tab was in as it came, which shows it.
    window: Window,
    site: String,
    asks: Vec<Permission>,
}

thread_local! {
    static PROMPTS: RefCell<Vec<Prompt>> = const { RefCell::new(Vec::new()) };
    /// The height each window's prompt takes, as its interface measures it.
    static HEIGHTS: RefCell<HashMap<Window, i32>> = RefCell::new(HashMap::new());
}

/// `page`, from `site`, asks for `asks`, Chromium's names for permissions separated by commas
/// (engine::permission_asked). What the app cannot name is turned down, rather than allowed
/// unseen, and so is a page in a window the app does not drive, which would wait for an answer
/// forever.
pub fn asked(page: Page, id: u32, site: String, asks: &str) {
    let named: Option<Vec<_>> = asks.split(',').map(Permission::from_key).collect();
    let window = crate::tabs::window_of(page).or_else(|| crate::little::window_of(page));
    let (Some(asks), Some(window)) = (named, window) else {
        // Once Chrome is done making the prompt.
        engine::post(move || engine::answer_permission(id, false));
        return;
    };
    let prompt = Prompt {
        id,
        window,
        site,
        asks,
    };
    PROMPTS.with_borrow_mut(|prompts| prompts.push(prompt));
    sync(window);
}

/// The prompt went, answered or taken back.
pub fn gone(id: u32) {
    let window = PROMPTS.with_borrow_mut(|prompts| {
        let index = prompts.iter().position(|prompt| prompt.id == id)?;
        Some(prompts.remove(index).window)
    });
    if let Some(window) = window {
        sync(window);
    }
}

/// The window closed: its prompts went with its tabs.
pub fn closed(window: Window) {
    HEIGHTS.with_borrow_mut(|heights| heights.remove(&window));
}

/// Gives the site the user's answer to the prompt `id`, from the prompt.
pub fn answer(id: u64, allow: bool) {
    if let Ok(id) = u32::try_from(id) {
        engine::answer_permission(id, allow);
    }
}

/// The window's prompt takes `height`, as its interface measures it.
pub fn height(window: Window, height: i32) {
    HEIGHTS.with_borrow_mut(|heights| heights.insert(window, height));
    sync(window);
}

/// Shows the window the last prompt of a page it shows, or hides it.
pub fn sync(window: Window) {
    let shown = PROMPTS.with_borrow(|prompts| {
        let prompt = prompts
            .iter()
            .rev()
            .find(|prompt| prompt.window == window)?;
        let asks: Vec<_> = prompt
            .asks
            .iter()
            .map(|ask| capability(*ask))
            .map(|ask| json!({ "text": ask.asks, "symbol": ask.symbol }))
            .collect();
        let site = Some(prompt.site.as_str()).filter(|site| !site.is_empty());
        Some(json!({ "id": prompt.id, "site": site.unwrap_or("A page"), "asks": asks }))
    });
    let detail = shown.clone().unwrap_or_default();
    ui::send_surface(
        window,
        "permission",
        "arbalete:permission",
        &detail.to_string(),
    );
    let frame = shown.and_then(|_| {
        let room = ui::size(window)?;
        let height = HEIGHTS.with_borrow(|heights| heights.get(&window).copied());
        Some([
            room.left + INSET,
            room.top + INSET,
            WIDTH,
            height.unwrap_or_default(),
        ])
    });
    ui::place(window, "permission", frame);
}
