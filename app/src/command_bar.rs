//! The Command Bar, like Arc's, as both engines show it: where it sits in its window, and the
//! open tabs and pages it lists for a text.

use crate::sidebar_state::favicon_url;
use arbalete_core::history::Entry;
use arbalete_core::search::{self, Site};
use arbalete_core::sidebar::{NodeId, ProfileId, Sidebar, Tab};
use serde_json::{Value, json};
use std::collections::HashSet;

/// The Command Bar's width, at most, its search row's height, which its results add to, and
/// the height its box keeps at most, centered in the window, like Arc's.
pub const OVERLAY_WIDTH: i32 = 766;
pub const OVERLAY_ROW: i32 = 50;
const OVERLAY_BOX: i32 = 338;

/// Editing the address, the Command Bar sits over the docked sidebar's url bar instead, at
/// least as wide as this and at most as `URL_EDIT_MAX`, like Arc's: its left edge and top are
/// the url bar's.
const URL_EDIT_WIDTH: i32 = 350;
const URL_EDIT_MAX: i32 = 720;
const URL_BAR_LEFT: i32 = 8;
const URL_BAR_TOP: i32 = 44;

/// The open tabs, then the history pages, the Command Bar shows for a text, at most.
const OVERLAY_TABS: usize = 3;
const OVERLAY_PAGES: usize = 5;

/// Where the Command Bar sits, `height` tall, in a window `width` by `window_height` points, as
/// x, y, width and height from its top left corner: over the url bar of a docked sidebar
/// `sidebar` wide, or centered.
pub fn frame(width: i32, window_height: i32, height: i32, sidebar: Option<i32>) -> [i32; 4] {
    if let Some(sidebar) = sidebar {
        let bar = URL_EDIT_WIDTH.max(sidebar - 2 * URL_BAR_LEFT);
        let bar = bar.min(URL_EDIT_MAX).min(width - URL_BAR_LEFT - 80);
        [URL_BAR_LEFT, URL_BAR_TOP, bar, height]
    } else {
        // Inset 160 points from the window's sides, or 20 in a narrow window.
        let margin = if width >= OVERLAY_WIDTH { 160 } else { 20 };
        let bar = OVERLAY_WIDTH.min(width - margin);
        let y = ((window_height - OVERLAY_BOX) / 2).max(24);
        [(width - bar) / 2, y, bar, height]
    }
}

/// The open tabs, in every Space the displayed one reaches and the favorites, whose address or
/// title holds `text`, with their profiles; none for a blank text.
pub fn open_tabs(sidebar: &Sidebar, text: &str) -> Vec<(NodeId, Tab, ProfileId)> {
    let wanted = text.trim().to_lowercase();
    if wanted.is_empty() {
        return Vec::new();
    }
    let shown = sidebar.displayed().id;
    sidebar
        .tabs()
        // A favorite belongs to no Space: an incognito window has none.
        .filter(|(id, _)| {
            sidebar
                .space_of(*id)
                .map_or(!sidebar.is_incognito(shown), |space| {
                    sidebar.reaches(shown, space)
                })
        })
        .filter(|(_, tab)| {
            tab.label().to_lowercase().contains(&wanted) || tab.url.to_lowercase().contains(&wanted)
        })
        .take(OVERLAY_TABS)
        .filter_map(|(id, tab)| Some((id, tab.clone(), sidebar.profile_of(id)?)))
        .collect()
}

/// How many of the history's best pages `results` picks from: more with nothing typed, as it then
/// keeps one of each site.
pub fn page_candidates(text: &str) -> usize {
    let each = if text.trim().is_empty() { 8 } else { 1 };
    each * (OVERLAY_PAGES + OVERLAY_TABS)
}

/// What the Command Bar lists for `text`: the open tabs `tabs`; the best of `pages`, the best
/// first, that are not one of them, or with nothing typed, like Arc's, the sites visited most, one
/// page each; and the site it names, which Tab searches, with every site, which its chip's menu
/// changes to: `sites`, then the search engines. `shown` tells the address the user sees for
/// another, and `icon` where a page's icon is.
pub fn results(
    text: &str,
    tabs: &[(NodeId, Tab, ProfileId)],
    pages: Vec<Entry>,
    sites: &[Site],
    shown: impl Fn(&str) -> String,
    icon: impl Fn(&str) -> Option<String>,
) -> Value {
    let typed = !text.trim().is_empty();
    let mut seen = HashSet::new();
    let pages: Vec<_> = pages
        .into_iter()
        .filter(|page| typed || seen.insert(site(&page.url).trim_start_matches("www.").to_string()))
        .filter(|page| tabs.iter().all(|(_, tab, _)| tab.url != page.url))
        .take(OVERLAY_PAGES)
        .map(|page| json!({ "url": shown(&page.url), "title": page.title, "favicon": icon(&page.url) }))
        .collect();
    let tabs: Vec<_> = tabs
        .iter()
        .map(|(id, tab, profile)| {
            let favicon = favicon_url(*profile, tab);
            json!({ "id": id, "url": shown(&tab.url), "title": tab.label(), "favicon": favicon })
        })
        .collect();
    let engines = search::engine_sites();
    let named = search::find(&engines, text).or_else(|| search::find(sites, text));
    json!({ "text": text, "tabs": tabs, "pages": pages, "site": named, "sites": sites, "engines": engines })
}

/// The site of a url: its host and port, or the url itself when it has no host, like about:blank.
pub fn site(url: &str) -> &str {
    url.split_once("://")
        .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
        .unwrap_or(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_the_bar_or_puts_it_over_the_url_bar() {
        assert_eq!(frame(1200, 800, 50, None), [217, 231, 766, 50]);
        assert_eq!(frame(600, 300, 50, None), [10, 24, 580, 50]);
        assert_eq!(frame(1200, 800, 50, Some(260)), [8, 44, 350, 50]);
        assert_eq!(frame(1200, 800, 50, Some(500)), [8, 44, 484, 50]);
    }

    #[test]
    fn lists_the_open_tabs_whose_title_or_address_holds_the_text() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].id;
        let a = sidebar.open_tab(home, "https://a.example/").unwrap();
        sidebar.open_tab(home, "https://b.example/").unwrap();
        let found: Vec<_> = open_tabs(&sidebar, " A.EX")
            .into_iter()
            .map(|t| t.0)
            .collect();
        assert_eq!(found, [a]);
        assert!(open_tabs(&sidebar, " ").is_empty());
    }

    #[test]
    fn lists_the_pages_not_open_and_one_of_each_site_with_nothing_typed() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].id;
        sidebar.open_tab(home, "https://a.example/1").unwrap();
        let page = |url: &str| Entry {
            url: url.into(),
            title: String::new(),
            visit_count: 1,
            last_visit: 0,
        };
        let urls = |text: &str| {
            let pages = [
                "https://a.example/1",
                "https://www.a.example/2",
                "https://b.example/",
            ];
            let tabs = open_tabs(&sidebar, text);
            let found = results(
                text,
                &tabs,
                pages.map(page).into(),
                &[],
                str::to_string,
                |_| None,
            );
            let pages = found["pages"].as_array().unwrap().iter();
            pages
                .map(|page| page["url"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            urls("example"),
            ["https://www.a.example/2", "https://b.example/"]
        );
        assert_eq!(urls(""), ["https://a.example/1", "https://b.example/"]);
    }
}
