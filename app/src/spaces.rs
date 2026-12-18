//! What both engines do with Spaces: creating one to fill in, finding a site's icon for one, and
//! placing the picker of a Space's theme.

use arbalete_core::favicon;
use arbalete_core::sidebar::{Color, Error, NodeId, Sidebar, SpaceId};
use std::path::Path;

/// Creates a Space in the displayed Space's profile and shows it, with `tabs`, or folders, moved
/// into it, the first tab selected. Like a rename, a blank title from the UI is ignored, and like
/// a selection, unknown tabs.
pub fn create(
    sidebar: &mut Sidebar,
    title: &str,
    emoji: &str,
    color: Color,
    tabs: &[NodeId],
) -> Result<(), Error> {
    let displayed = sidebar.displayed();
    let (profile, current) = (displayed.profile, displayed.id);
    let space = sidebar.create_draft_space(title, profile)?;
    // Like Arc's, right after the Space it was created from.
    if let Some(index) = sidebar.spaces().iter().position(|s| s.id == current) {
        sidebar.move_space(space, index + 1)?;
    }
    sidebar.set_space_emoji(space, emoji)?;
    sidebar.set_space_theme(space, color.into())?;
    // Like Arc's, pinned tabs stay pinned there. The first tab moved is selected; a folder
    // is not a tab to select.
    if let Ok(moved) = sidebar.move_all_to_space(tabs, space) {
        let _ = moved
            .into_iter()
            .any(|id| sidebar.select(space, id).is_ok());
    }
    Ok(())
}

/// The page whose icon an address typed for a Space's icon names; none for a blank one.
pub fn site_url(address: &str) -> Option<String> {
    let address = address.trim();
    if address.is_empty() {
        None
    } else if address.contains("://") {
        Some(address.to_string())
    } else {
        Some(format!("https://{address}"))
    }
}

/// The icon for a Space of the site at `url`, as its emoji: the one of a tab of its profile at that
/// address.
pub fn tab_icon(sidebar: &Sidebar, space: SpaceId, url: &str) -> Option<String> {
    let profile = sidebar.profile_of_space(space);
    let (_, tab) = sidebar
        .tabs()
        .find(|&(id, tab)| tab.url == url && sidebar.profile_of(id) == profile)?;
    tab.favicon.as_ref().map(|source| format!("site:{source}"))
}

/// The same, the one Chromium, whose data is in `chromium`, found for the page or its site, cached
/// in the profile's directory `dir`.
pub fn page_icon(dir: &Path, chromium: &Path, url: &str) -> Option<String> {
    let source = favicon::of_page(dir, &favicon::chromium(chromium)?, url)?;
    Some(format!("site:{source}"))
}

/// How far the theme picker shows from the Space's column it opened from, like Arc's, from the
/// page's left edge, and from the window's, the CEF build's CARD_MARGIN.
const GAP: i32 = 13;
const PAGE_GAP: i32 = 6;
const MARGIN: i32 = 10;

/// The theme picker's size, like Arc's.
const WIDTH: i32 = 365;
const HEIGHT: i32 = 520;

/// Where the theme picker shows, as x, y, width and height, in a window of `size`, its width and
/// height, in points: just right of the sidebar, over the page, which starts at `page`, or like
/// Arc's `beside` the Space's column it opened from, between its left and right edges, right of it
/// unless there is no room; centered on where the pointer was, `at`, or else above the window's
/// bottom edge; within the window.
pub fn theme_frame(
    (window, window_height): (i32, i32),
    page: i32,
    beside: Option<(i32, i32)>,
    at: Option<i32>,
) -> [i32; 4] {
    let height = HEIGHT.min(window_height - 2 * MARGIN);
    let lowest = (window_height - height - 2 * MARGIN).max(MARGIN);
    let y = at.map_or(lowest, |at| (at - height / 2).clamp(MARGIN, lowest));
    let x = match beside {
        Some((_, right)) if right + GAP + WIDTH <= window - MARGIN => right + GAP,
        Some((left, _)) => (left - GAP - WIDTH).max(MARGIN),
        None => page + PAGE_GAP,
    };
    [x, y, WIDTH, height]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_space_after_the_displayed_one_with_the_tabs_moved() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.displayed().id;
        let profile = sidebar.displayed().profile;
        sidebar.add_space("Last", profile).unwrap();
        let tab = sidebar.open_tab(home, "https://example.com/").unwrap();
        create(&mut sidebar, "New", "🌱", Color::Blue, &[tab]).unwrap();
        let titles: Vec<_> = sidebar.spaces().iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, [sidebar.spaces()[0].title.as_str(), "New", "Last"]);
        let space = sidebar.displayed();
        assert_eq!(space.title, "New");
        assert_eq!(space.emoji.as_deref(), Some("🌱"));
        assert_eq!(space.selected, Some(tab));
    }

    #[test]
    fn reads_an_address_typed_without_its_scheme() {
        assert_eq!(site_url(" "), None);
        let site = Some("https://example.com".to_string());
        assert_eq!(site_url(" example.com "), site);
        assert_eq!(site_url("https://example.com"), site);
    }

    #[test]
    fn places_the_theme_picker_within_the_window() {
        let size = (1200, 800);
        assert_eq!(theme_frame(size, 240, None, None), [246, 260, 365, 520]);
        assert_eq!(
            theme_frame(size, 240, None, Some(400)),
            [246, 140, 365, 520]
        );
        assert_eq!(theme_frame(size, 240, None, Some(10)), [246, 10, 365, 520]);
        // Beside a Space's column: right of it, else left of it.
        assert_eq!(theme_frame(size, 0, Some((100, 300)), None)[0], 313);
        assert_eq!(theme_frame(size, 0, Some((900, 1100)), None)[0], 522);
        // Shorter than the picker.
        assert_eq!(
            theme_frame((400, 300), 0, None, Some(150)),
            [6, 10, 365, 280]
        );
    }
}
