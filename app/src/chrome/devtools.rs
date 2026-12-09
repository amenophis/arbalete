//! The app's DevTools session in each page on //chrome (decision 0020, section 18): messages by
//! an id of the app's own, their answers handed to whoever asked, and the domains' events to the
//! features that listen.

use crate::engine::Page;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// What to do with an answer, from the page asked.
type Answer = (Page, Box<dyn FnOnce(&serde_json::Value)>);

thread_local! {
    /// The id of the next message sent: each has its own, whatever its page.
    static NEXT: Cell<i64> = const { Cell::new(1) };
    /// What to do with the answers waited for, by their message's id.
    static WAITING: RefCell<HashMap<i64, Answer>> = RefCell::default();
}

/// Sends `page` a message, and gives its id, which its answer has.
pub fn send(page: Page, method: &str, params: serde_json::Value) -> i64 {
    send_in(page, None, method, params)
}

/// Sends a message to `page`, or to one of its frames that runs apart, by its `session`.
pub fn send_in(page: Page, session: Option<&str>, method: &str, params: serde_json::Value) -> i64 {
    let id = NEXT.get();
    NEXT.set(id + 1);
    let mut message = json!({ "id": id, "method": method, "params": params });
    if let Some(session) = session {
        message["sessionId"] = json!(session);
    }
    page.send_devtools(&message.to_string());
    id
}

/// Sends `page` a message, and hands its answer, the whole message, to `answer` once it comes.
pub fn ask(
    page: Page,
    method: &str,
    params: serde_json::Value,
    answer: impl FnOnce(&serde_json::Value) + 'static,
) {
    let id = send(page, method, params);
    WAITING.with_borrow_mut(|waiting| waiting.insert(id, (page, Box::new(answer))));
}

/// Forgets the answers a page closing, or its session going, will not give.
pub fn page_closed(page: Page) {
    WAITING.with_borrow_mut(|waiting| waiting.retain(|_, (asked, _)| *asked != page));
}

/// A message of `page`'s session: an answer, to whoever waits for it, or else an answer or an
/// event for the features that listen.
pub fn message(page: Page, message: &serde_json::Value) {
    let waiting = message["id"]
        .as_i64()
        .and_then(|id| WAITING.with_borrow_mut(|waiting| waiting.remove(&id)));
    match waiting {
        Some((_, answer)) => answer(message),
        // Chromium let the session go: the next one starts from nothing.
        // Chromium let the page's session go; a frame's going is not the page's.
        None if message["method"] == "Inspector.detached" && message["sessionId"].is_null() => {
            page_closed(page);
            crate::boosts::page_ready(page);
            crate::media::page_ready(page);
        }
        None => {
            crate::boosts::devtools_message(page, message);
            crate::media::message(page, message);
        }
    }
}
