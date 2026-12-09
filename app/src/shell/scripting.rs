//! What AppleScript asks of the pages (app/macos/Scripting.swift, decision 0017): a script run in
//! a tab's page, whose result goes back to the script that asked.

use super::*;

pub use crate::javascript::ScriptDone;
use crate::javascript::script_result;

thread_local! {
    /// The scripts sent and not answered yet, by the id of their DevTools message, with the
    /// observer of their page's answers, which goes with them.
    static RUNNING: RefCell<HashMap<i32, (ScriptDone, Option<engine::DevToolsObserver>)>> = RefCell::default();
    /// The observers of the scripts answered, which go once CEF is done calling them: dropped
    /// while it calls one, CEF reads it freed.
    static ANSWERED: RefCell<Vec<Option<engine::DevToolsObserver>>> = const { RefCell::new(Vec::new()) };
}

/// Runs `script` in the main frame of a tab's page, in the page's world, awaiting a promise it
/// gives; `done` then takes its result. False if the tab has no live page: unloaded, or never
/// shown since it opened.
pub fn execute_javascript(tab: NodeId, script: &str, done: ScriptDone) -> bool {
    let Some(host) = PAGES.with_borrow(|pages| Some(pages.get(&tab)?.browser)) else {
        return false;
    };
    let id = unanswered_id();
    let registration = host.observe_devtools(move |message| script_message(id, message));
    RUNNING.with_borrow_mut(|running| running.insert(id, (done, registration)));
    let params = json!({
        "expression": script,
        "returnByValue": true,
        "awaitPromise": true,
        "userGesture": true,
    });
    let message = json!({ "id": id, "method": "Runtime.evaluate", "params": params });
    host.send_devtools(&message.to_string());
    true
}

/// Gives the script `id` its result once its page answers.
fn script_message(id: i32, message: &[u8]) -> bool {
    let Ok(answer) = serde_json::from_slice::<serde_json::Value>(message) else {
        return false;
    };
    if answer["id"] != id {
        return false;
    }
    if let Some((done, registration)) = RUNNING.with_borrow_mut(|running| running.remove(&id)) {
        ANSWERED.with_borrow_mut(|answered| answered.push(registration));
        engine::post(move || ANSWERED.with_borrow_mut(Vec::clear));
        done(script_result(&answer));
    }
    false
}
