//! The Command Bar, like Arc's, as both engines show it: where it sits in its window, and the
//! open tabs it lists for a text.

use arbalete_core::sidebar::{NodeId, ProfileId, Sidebar, Tab};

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

/// The open tabs the Command Bar shows for a text, at most.
pub const OVERLAY_TABS: usize = 3;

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
}
