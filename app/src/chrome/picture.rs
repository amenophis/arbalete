//! Picture in Picture on //chrome (decision 0020, section 21): Chrome's own video and Document
//! Picture in Picture windows, and, as in the CEF build, a tab left while its video plays with
//! sound goes on in the floating video window, which closes as the tab shows again.

use crate::engine::{self, Page};
use serde_json::json;

/// The CEF build's scripts (app/src/shell/picture.rs says what each does).
const PICTURE_STEPS: &str = include_str!("../shell/picture-steps.js");
const ENTER_PICTURE: &str = include_str!("../shell/enter-picture.js");

/// Floats the video of a page just hidden, once the app is done laying out, unless the user
/// turned it off, or off for its site. A call's window waits for this engine to know which pages
/// hold a call.
pub fn page_hidden(page: Page) {
    engine::post(move || {
        // A page hidden by one window's layout may show in the next one's.
        if !crate::media::hidden(page) {
            return;
        }
        let Some(url) = crate::tabs::page_url(page) else {
            return;
        };
        let settings = crate::tabs::settings();
        if !settings.picture_in_picture || settings.no_picture_sites.iter().any(|s| s == site(&url))
        {
            return;
        }
        let expression = format!("{PICTURE_STEPS}{}", ENTER_PICTURE.replace("CALL", "false"));
        let params = json!({
            "expression": expression, "userGesture": true, "awaitPromise": true,
            "returnByValue": true,
        });
        crate::devtools::ask(page, "Runtime.evaluate", params, move |answer| {
            let result = &answer["result"]["result"]["value"];
            eprintln!("picture: {url}: {}", result.as_str().unwrap_or("no answer"));
        });
    });
}

/// A site, as the settings name the ones whose videos stay in their tab.
fn site(url: &str) -> &str {
    url.split_once("://")
        .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
        .unwrap_or(url)
}
