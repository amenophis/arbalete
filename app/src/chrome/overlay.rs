//! The Command Bar on //chrome (decision 0020, step 4), above the page in Chrome's window
//! (app/macos/ChromeSidebar.swift): it opens an address or a search in a new tab, edits the shown
//! tab's address, and switches to an open tab, as the CEF build's does (app/src/shell/overlay.rs).
//! Chrome's keys for a new tab and for its address open it.
//!
//! Not ported yet: history pages, the search engine's suggestions, the tab switcher and a Little
//! Arbalete window's bar.

use crate::command_bar::{OVERLAY_ROW, frame, open_tabs};
use crate::engine::Window;
use crate::sidebar_state::favicon_url;
use crate::ui;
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

/// Sends the Command Bar the open tabs whose address or title holds `text`.
pub fn search(window: Window, sidebar: &Sidebar, text: &str) {
    let tabs: Vec<_> = open_tabs(sidebar, text)
        .iter()
        .map(|(id, tab, profile)| {
            let favicon = favicon_url(*profile, tab);
            json!({ "id": id, "url": tab.url, "title": tab.label(), "favicon": favicon })
        })
        .collect();
    // The site the text names, which Tab searches, and every site, as in the CEF build.
    let sites = crate::tabs::settings().site_searches;
    let engines = arbalete_core::search::engine_sites();
    let site = arbalete_core::search::find(&engines, text)
        .or_else(|| arbalete_core::search::find(&sites, text));
    let detail = json!({ "text": text, "tabs": tabs, "pages": [], "site": site, "sites": sites, "engines": engines });
    ui::send_surface(window, "overlay", "arbalete:results", &detail.to_string());
}
