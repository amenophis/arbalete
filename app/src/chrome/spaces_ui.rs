//! Creating Spaces, and their names, icons and themes, on //chrome (decision 0020, section 36):
//! the CEF build's form in the sidebar (app/macos/SpaceDraft.swift) and its theme picker beside it
//! (app/macos/ThemePicker.swift).

use crate::command::Command;
use crate::engine::{self, Window};
use crate::tabs::{change_sidebar, profile_dir, with_sidebar};
use crate::{spaces, ui};
use arbalete_core::favicon;
use arbalete_core::sidebar::SpaceId;
use serde_json::json;

/// Runs `command`, one of a Space's, from `window`'s interface. Like a folder, an unknown Space
/// or a blank title from the UI is ignored.
pub fn command(window: Window, command: Command) {
    match command {
        Command::CreateSpace {
            title,
            emoji,
            color,
            tabs,
        } => {
            let _ = change_sidebar(|sidebar| spaces::create(sidebar, &title, &emoji, color, &tabs));
        }
        Command::RenameSpace(id, title) => {
            let _ = change_sidebar(|sidebar| sidebar.rename_space(id, &title));
        }
        Command::SetSpaceEmoji(id, emoji) => {
            let _ = change_sidebar(|sidebar| sidebar.set_space_emoji(id, &emoji));
        }
        Command::SetSpaceSite(id, address) => set_site(window, id, &address),
        Command::SetSpaceImage(id, png) => set_image(id, &png),
        Command::SetSpaceTheme(id, theme) => {
            let _ = change_sidebar(|sidebar| sidebar.set_space_theme(id, theme));
        }
        Command::HideFavoritesHint(id) => {
            let _ = change_sidebar(|sidebar| sidebar.hide_favorites_hint(id));
        }
        Command::ShowThemePicker(id, beside) => show_theme_picker(window, id, beside),
        Command::HideThemePicker => ui::place(window, "theme", None),
        _ => {}
    }
}

/// Gives a Space the icon of the site at `address`, a tab's or the one Chrome found for its pages.
/// An address without one leaves the Space's as it is.
fn set_site(window: Window, space: SpaceId, address: &str) {
    let Some(url) = spaces::site_url(address) else {
        return;
    };
    // As a command, so that ⌘Z undoes it even once Chrome answered.
    let set = move |icon| crate::tabs::command(window, Command::SetSpaceEmoji(space, icon));
    if let Some(icon) = with_sidebar(|sidebar| spaces::tab_icon(sidebar, space, &url)) {
        return set(icon);
    }
    let dir = with_sidebar(|sidebar| sidebar.profile_of_space(space)).and_then(profile_dir);
    let Some(dir) = dir else { return };
    // Only for the directory of Chrome's data.
    engine::find_history(window, &url.clone(), move |chromium, _| {
        if let Some(icon) = spaces::page_icon(&dir, chromium, &url) {
            set(icon);
        }
    });
}

/// Gives a Space an image as its icon, kept in its profile's directory. The file of the image it
/// showed before goes at the next launch (favicon::sweep).
fn set_image(space: SpaceId, png: &[u8]) {
    let dir = with_sidebar(|sidebar| sidebar.profile_of_space(space)).and_then(profile_dir);
    let Some(dir) = dir else { return };
    match favicon::write_image(&dir, png) {
        Ok(source) => {
            let _ = change_sidebar(|sidebar| sidebar.set_space_emoji(space, &source));
        }
        Err(error) => eprintln!("could not keep a Space's image: {error}"),
    }
}

/// Shows a Space's theme picker, with its theme to edit, beside the sidebar or the Space's column
/// in the library.
fn show_theme_picker(window: Window, id: SpaceId, beside: Option<(i32, i32)>) {
    let theme = with_sidebar(|sidebar| {
        let space = sidebar.spaces().iter().find(|space| space.id == id)?;
        Some(space.theme.clone())
    });
    let (Some(theme), Some(room)) = (theme, ui::size(window)) else {
        return;
    };
    let detail = json!({ "space": id, "theme": theme });
    ui::send_surface(window, "theme", "arbalete:theme", &detail.to_string());
    let at = crate::popup_menu::pointer_y();
    let frame = spaces::theme_frame((room.width, room.height), room.left, beside, at);
    ui::place(window, "theme", Some(frame));
}
