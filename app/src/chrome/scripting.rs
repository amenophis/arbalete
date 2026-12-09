//! What AppleScript asks of the pages on //chrome (app/macos/Scripting.swift, decision 0020,
//! section 26): a script run in a tab's page through the app's DevTools session in it.

use arbalete_core::sidebar::NodeId;
use serde_json::json;
use std::ffi::{CStr, c_char, c_void};

/// Runs `script` in the main frame of the tab `tab`'s page, in the page's world, awaiting a
/// promise it gives: `done` then takes `context`, the script's result as text, null for none, or
/// why it failed, and whether it ran. False if the tab has no live page, unloaded or never shown,
/// without calling `done`.
#[unsafe(no_mangle)]
pub extern "C" fn arbalete_execute_javascript(
    tab: u64,
    script: *const c_char,
    done: extern "C" fn(*mut c_void, *const c_char, bool),
    context: *mut c_void,
) -> bool {
    // SAFETY: the interface passes a string that lives during the call.
    let script = unsafe { CStr::from_ptr(script) }.to_string_lossy();
    let Ok(tab) = serde_json::from_value::<NodeId>(json!(tab)) else {
        return false;
    };
    let Some(page) = crate::tabs::live_page(tab) else {
        return false;
    };
    let done = Unanswered(Some(crate::javascript::reply(done, context)));
    let params = json!({
        "expression": script,
        "returnByValue": true,
        "awaitPromise": true,
        "userGesture": true,
    });
    crate::devtools::ask(page, "Runtime.evaluate", params, move |answer| {
        let mut done = done;
        if let Some(done) = done.0.take() {
            done(crate::javascript::script_result(answer));
        }
    });
    true
}

/// A script's `done`, which fails if dropped unanswered, as its page closes or its session goes:
/// the script waiting for it then goes on.
struct Unanswered(Option<crate::javascript::ScriptDone>);

impl Drop for Unanswered {
    fn drop(&mut self) {
        if let Some(done) = self.0.take() {
            done(Err("The page went away before the script ended.".into()));
        }
    }
}
