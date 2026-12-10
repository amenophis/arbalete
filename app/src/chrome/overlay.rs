//! The Command Bar on //chrome (decision 0020, step 4), above the page in Chrome's window
//! (app/macos/ChromeSidebar.swift): it opens an address or a search in a new tab, edits the shown
//! tab's address, and switches to an open tab, as the CEF build's does (app/src/shell/overlay.rs).
//! Chrome's keys for a new tab and for its address open it.
//!
//! Not ported yet: the search engine's suggestions and the tab switcher.

use crate::command_bar::{OVERLAY_ROW, frame, open_tabs, page_candidates, results};
use crate::engine::{self, Window};
use crate::sidebar_state::{favicon_url, page_icons};
use crate::ui;
use arbalete_core::history::rank;
use arbalete_core::sidebar::{NodeKind, Sidebar};
use serde_json::json;

/// The Command Bar while it shows: over the url bar, editing the shown tab's address, or
/// centered, opening a tab; and its height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlay {
    pub over_url_bar: bool,
    pub height: i32,
}

/// Shows the Command Bar in `window`, empty to open a tab, or holding the displayed Space's
/// selected tab's address to edit it.
pub fn show(window: Window, sidebar: &Sidebar, edit: bool) -> Overlay {
    let tab = edit
        .then(|| {
            let id = sidebar.displayed().selected?;
            let NodeKind::Tab(tab) = &sidebar.node(id)?.kind else {
                return None;
            };
            Some((tab.url.clone(), favicon_url(sidebar.profile_of(id)?, tab)))
        })
        .flatten();
    let profile = sidebar.displayed().profile;
    let engine = sidebar
        .profiles()
        .iter()
        .find(|p| p.id == profile)
        .map(|p| p.search_engine)
        .unwrap_or_default();
    let search = json!({ "name": engine.name(), "url": engine.url() });
    let overlay = Overlay {
        // The sidebar shows its url bar, which the bar covers.
        over_url_bar: tab.is_some(),
        height: OVERLAY_ROW,
    };
    let (url, favicon) = tab.unzip();
    let detail = json!({ "url": url, "favicon": favicon.flatten(), "search": search });
    ui::send_surface(window, "overlay", "arbalete:show", &detail.to_string());
    place(window, Some(overlay));
    overlay
}

/// Places the Command Bar, or hides it.
pub fn place(window: Window, overlay: Option<Overlay>) {
    let frame = overlay.and_then(|overlay| {
        let room = ui::size(window)?;
        let over = overlay.over_url_bar && room.left > 0;
        Some(frame(
            room.width,
            room.height,
            overlay.height,
            over.then_some(room.left),
        ))
    });
    ui::place(window, "overlay", frame);
}

/// Gives the Command Bar of `surface` its results for `text`: the pages of the history that answer
/// it best, and the open tabs for the main one. A bar that opens a Little Arbalete window, or
/// edits one's address, has no tab to switch to.
pub fn search(window: Window, surface: &'static str, text: &str) {
    let typed = text.to_string();
    // Before the history answers, as the app may view another window by then.
    let (tabs, profile) = crate::tabs::with_sidebar(|sidebar| {
        let tabs = (surface == "overlay").then(|| open_tabs(sidebar, text));
        (tabs.unwrap_or_default(), sidebar.displayed().profile)
    });
    engine::find_history(window, text.trim(), move |chromium, visited| {
        let limit = page_candidates(&typed);
        let pages = rank(visited, typed.trim(), limit, crate::tabs::now() as i64);
        let icon = page_icons(profile, crate::tabs::profile_dir(profile), chromium);
        let sites = crate::tabs::settings().site_searches;
        let detail = results(&typed, &tabs, pages, &sites, str::to_string, icon).to_string();
        if surface == "command" {
            ui::send_little(window, "arbalete:results", &detail);
        } else {
            ui::send_surface(window, surface, "arbalete:results", &detail);
        }
    });
}
