//! What AppleScript's `execute` gets back from a page (app/macos/Scripting.swift, decision
//! 0017), on either engine: the answer to its Runtime.evaluate, given to the script that asked.

use std::ffi::{CString, c_char, c_void};

/// What takes a script's result: its value as text, none for `undefined`, or why it failed.
pub type ScriptDone = Box<dyn FnOnce(Result<Option<String>, String>)>;

/// Gives a script's result to the interface's `done`, with its `context`: the result as text,
/// null for none, or why it failed, and whether it ran.
pub fn reply(
    done: extern "C" fn(*mut c_void, *const c_char, bool),
    context: *mut c_void,
) -> ScriptDone {
    Box::new(move |result| {
        let (text, ok) = match result {
            Ok(text) => (text, true),
            Err(error) => (Some(error), false),
        };
        let text = text.and_then(|text| CString::new(text.replace('\0', "")).ok());
        done(
            context,
            text.as_ref().map_or(std::ptr::null(), |text| text.as_ptr()),
            ok,
        );
    })
}

/// A script's result, from the answer to its Runtime.evaluate: a string as itself, another value
/// in JSON.
pub fn script_result(answer: &serde_json::Value) -> Result<Option<String>, String> {
    if let Some(error) = answer["error"]["message"].as_str() {
        return Err(error.to_string());
    }
    let result = &answer["result"];
    if let Some(exception) = result.get("exceptionDetails") {
        let text = exception["exception"]["description"]
            .as_str()
            .or(exception["text"].as_str())
            .unwrap_or("The script failed.");
        return Err(text.to_string());
    }
    Ok(match &result["result"]["value"] {
        serde_json::Value::Null if result["result"]["subtype"] != "null" => None,
        serde_json::Value::String(text) => Some(text.clone()),
        value => Some(value.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn gives_a_string_as_itself_and_other_values_in_json() {
        let answer = |value| json!({ "result": { "result": value } });
        assert_eq!(
            script_result(&answer(json!({ "type": "string", "value": "Hi" }))),
            Ok(Some("Hi".into()))
        );
        assert_eq!(
            script_result(&answer(json!({ "type": "number", "value": 2 }))),
            Ok(Some("2".into()))
        );
        assert_eq!(
            script_result(&answer(
                json!({ "type": "object", "subtype": "null", "value": null })
            )),
            Ok(Some("null".into()))
        );
        assert_eq!(
            script_result(&answer(json!({ "type": "undefined" }))),
            Ok(None)
        );
    }

    #[test]
    fn tells_why_a_script_failed() {
        let answer = json!({ "result": {
            "result": { "type": "object" },
            "exceptionDetails": { "text": "Uncaught", "exception": { "description": "ReferenceError: x is not defined" } },
        } });
        assert_eq!(
            script_result(&answer),
            Err("ReferenceError: x is not defined".into())
        );
    }
}
