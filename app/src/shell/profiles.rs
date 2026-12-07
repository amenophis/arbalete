//! Profiles and Spaces: creating and removing them, and each profile's web data.

use super::*;

/// A request context for a profile's web data, sharing its storage with the profile's pages.
pub(super) fn profile_context(profile: ProfileId) -> Option<engine::Context> {
    apply_download_folder(profile);
    engine::new_context(profile, &profile_dir(profile))
}

/// Makes Save Link As… and Save Image As… ask where from the profile's downloads folder, like
/// Arc's, rather than the home folder, in every view of the profile: they share its preferences.
pub(super) fn apply_download_folder(profile: ProfileId) {
    let (downloads, _) = download_folder(Some(profile));
    for name in ["savefile.default_directory", "download.default_directory"] {
        engine::set_preference(profile, name, &downloads.to_string_lossy());
    }
}

/// Gives a profile's web data the profile's name, which Chromium's pages show (chrome://settings),
/// rather than the "Person 1" Chromium makes up for it.
pub(super) fn name_web_data(profile: ProfileId) {
    let name = STATE.with_borrow(|state| {
        let profiles = state.sidebar.profiles();
        profiles
            .iter()
            .find(|p| p.id == profile)
            .map(|p| p.name.clone())
    });
    if let Some(name) = name.filter(|_| engine::profile_open(profile) == Some(true)) {
        engine::set_preference(profile, "profile.name", &name);
    }
}

/// Where a profile's downloads go, and whether they ask where each time, like Arc's: the
/// Downloads folder unless the profile has another one.
pub(super) fn download_folder(profile: Option<ProfileId>) -> (PathBuf, bool) {
    let location = STATE.with_borrow(|state| {
        let profiles = state.sidebar.profiles();
        let profile = profiles.iter().find(|p| Some(p.id) == profile);
        profile.map(|p| p.download_location.clone())
    });
    let downloads = crate::user_home().join("Downloads");
    match location.unwrap_or_default() {
        DownloadLocation::Downloads => (downloads, false),
        DownloadLocation::Folder(folder) => (PathBuf::from(folder), false),
        DownloadLocation::Ask => (downloads, true),
    }
}

/// Deletes a profile no Space uses, like Arc's, with its web data, history included: like a
/// rename, the Default profile or one in use from the UI is ignored.
pub(super) fn delete_profile(profile: ProfileId) {
    if update_sidebar(|sidebar| sidebar.delete_profile(profile)).is_err() {
        return;
    }
    engine::close_profile(profile);
    HISTORIES.with_borrow_mut(|histories| histories.remove(&profile));
    NEW_TITLES.with_borrow_mut(|titles| titles.retain(|(of, _), _| *of != profile));
    let dir = profile_dir(profile);
    if let Err(error) = std::fs::remove_dir_all(&dir)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("cannot delete the profile's data: {error}");
    }
    send_settings();
}

/// Creates a profile used by `spaces`, from Arc's Create a new Profile dialog, and shows the
/// displayed Space's page again when it changes profile. Like a rename, a blank or taken name from
/// the UI is ignored.
pub(super) fn create_profile(name: &str, spaces: &[SpaceId]) {
    let displayed = STATE.with_borrow(|state| state.sidebar.displayed().id);
    if update_sidebar(|sidebar| sidebar.create_profile(name, spaces)).is_ok() {
        send_settings();
        if spaces.contains(&displayed) {
            show_selected();
        }
    }
}

/// Creates a Space in the displayed Space's profile and shows it, with `tabs`, or folders, moved
/// into it, the first tab selected. Like a rename, a blank title from the UI is ignored, and like a selection,
/// unknown tabs.
pub(super) fn create_space(title: &str, emoji: &str, color: Color, tabs: &[NodeId]) {
    let created = update_sidebar(|sidebar| {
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
        Ok::<_, arbalete_core::sidebar::Error>(())
    });
    if created.is_ok() {
        show_selected();
    }
}

/// Gives a Space the icon of the site at `address`: the icon of a tab of its profile at that
/// address, else the one Chromium found for the page or its site, cached. An address without an
/// icon leaves the Space's as it is.
pub(super) fn set_space_site(space: SpaceId, address: &str) {
    let address = address.trim();
    if address.is_empty() {
        return;
    }
    let url = if address.contains("://") {
        address.to_string()
    } else {
        format!("https://{address}")
    };
    let Some((profile, tab_icon)) = STATE.with_borrow(|state| {
        let sidebar = &state.sidebar;
        let profile = sidebar.profile_of_space(space)?;
        let tab_icon = sidebar
            .tabs()
            .find(|&(id, tab)| tab.url == url && sidebar.profile_of(id) == Some(profile))
            .and_then(|(_, tab)| tab.favicon.clone());
        Some((profile, tab_icon))
    }) else {
        return;
    };
    let dir = profile_dir(profile);
    let Some(source) = tab_icon.or_else(|| favicon::of_page(&dir, &favicon::chromium(&dir)?, &url))
    else {
        return;
    };
    let _ = update_sidebar(|sidebar| sidebar.set_space_emoji(space, &format!("site:{source}")));
}

/// Gives a Space an image as its icon, cached in its profile. The file of the image it showed
/// before goes at the next launch's sweep (favicon::sweep).
pub(super) fn set_space_image(space: SpaceId, png: &[u8]) {
    let Some(profile) = STATE.with_borrow(|state| state.sidebar.profile_of_space(space)) else {
        return;
    };
    match favicon::write_image(&profile_dir(profile), png) {
        Ok(source) => {
            let _ = update_sidebar(|sidebar| sidebar.set_space_emoji(space, &source));
        }
        Err(error) => eprintln!("could not keep a Space's image: {error}"),
    }
}

/// Changes the Spaces, then shows the displayed Space's selected tab if the change displays
/// another Space or `space` itself, whose page may change. Like a selection, an unknown Space or
/// profile from the UI or a menu is ignored.
pub(super) fn update_spaces(
    space: SpaceId,
    change: impl FnOnce(&mut Sidebar) -> Result<(), arbalete_core::sidebar::Error>,
) {
    let displayed = STATE.with_borrow(|state| state.sidebar.displayed().id);
    let changed = update_sidebar(change).is_ok();
    let now = STATE.with_borrow(|state| state.sidebar.displayed().id);
    if changed && (now != displayed || now == space) {
        show_selected();
    }
}

/// Deletes a Space, at once, like Arc's, which tells it and lets ⌘Z put it back.
pub(super) fn delete_space(space: SpaceId) {
    remove_space(space, "Space deleted", |sidebar| {
        sidebar.delete_space(space)
    });
}

/// Turns a Space into a folder of another Space, like Arc's, which tells it and lets ⌘Z put it
/// back.
pub(super) fn space_to_folder(space: SpaceId, into: SpaceId) {
    remove_space(space, "Space turned into folder", |sidebar| {
        sidebar.space_to_folder(space, into)
    });
}

/// Removes a Space by `change`, then tells it as `what`, ⌘Z putting it back.
fn remove_space(
    space: SpaceId,
    what: &str,
    change: impl FnOnce(&mut Sidebar) -> Result<DeletedSpace, arbalete_core::sidebar::Error>,
) {
    let mut deleted = None;
    update_spaces(space, |sidebar| {
        deleted = Some(change(sidebar)?);
        Ok(())
    });
    let Some(deleted) = deleted else {
        return;
    };
    STATE.with_borrow_mut(|state| {
        state.deleted.push((SystemTime::now(), deleted));
        let over = state.deleted.len().saturating_sub(MAX_CLOSED);
        state.deleted.drain(..over);
    });
    tell_closed(what, 1);
}

/// Puts the Space deleted last back and shows it, if it was deleted after the tabs closed last.
/// Whether it did.
pub(super) fn restore_space() -> bool {
    let deleted = STATE.with_borrow_mut(|state| {
        let at = state.deleted.last()?.0;
        let last = state.closed.last().is_none_or(|closed| closed.at <= at);
        last.then(|| state.deleted.pop().expect("a last one").1)
    });
    let Some(deleted) = deleted else {
        return false;
    };
    if update_sidebar(|sidebar| sidebar.restore_space(deleted)).is_ok() {
        show_selected();
    }
    true
}

/// A profile's web data directory, once CEF has it open. None before, as for a profile just
/// imported: it is opened then, and extensions::profile_ready tells once it is.
pub fn opened_web_data(profile: ProfileId) -> Option<PathBuf> {
    match engine::profile_open(profile) {
        Some(true) => Some(profile_dir(profile)),
        Some(false) => None,
        None => {
            create_profile_context(profile);
            None
        }
    }
}

/// Opens a profile's web data in its own directory, `Profile <id>`: Chromium only accepts profile
/// directories directly in the root cache path. An incognito window's stays in memory, made of
/// the profile it was opened from, for its directory in that one's (open_incognito_window). CEF
/// needs it open before a browser can use it (profile_opened).
pub(super) fn create_profile_context(profile: ProfileId) {
    // An incognito window's profile is made of its profile's, which must be open first: its pages
    // show once both are (profile_opened).
    let of = extensions_profile(profile);
    if of != profile && opened_web_data(of).is_none() {
        return;
    }
    engine::open_profile(profile, &profile_dir(profile));
}

pub(super) fn profile_dir(profile: ProfileId) -> PathBuf {
    if let Some(dir) = INCOGNITO.with_borrow(|incognito| Some(incognito.get(&profile)?.dir.clone()))
    {
        return dir;
    }
    let id = serde_json::to_string(&profile).expect("an id");
    let dir = DATA_DIR.get().expect("set when the context is initialized");
    dir.join(format!("Profile {id}"))
}

/// Keeps going once a profile's web data is open: names it, reads its extensions, and shows the
/// selected tab if it waited for it.
pub(crate) fn profile_opened(profile: ProfileId) {
    // Like Arc's, an incognito window's pages show dark.
    if INCOGNITO.with_borrow(|incognito| incognito.contains_key(&profile)) {
        engine::set_dark(profile);
    }
    name_web_data(profile);
    apply_download_folder(profile);
    extensions::profile_ready(profile, &profile_dir(profile));
    refresh_github_folders();
    in_each_window(show_selected);
}
