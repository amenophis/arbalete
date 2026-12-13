//! Profiles on //chrome (decision 0020, section 38): each profile's pages in a Chrome profile of
//! its own, which its browser in each window shows; its download folder; and the commands that
//! create, delete and pick profiles, as in the CEF build.

use crate::command::Command;
use crate::engine::{self, Window};
use crate::tabs::{change_sidebar, profile_dir, settings, with_sidebar};
use crate::ui;
use arbalete_core::sidebar::{DownloadLocation, ProfileId, Sidebar};
use std::cell::RefCell;
use std::collections::HashSet;

thread_local! {
    /// The profiles whose pages opened since launch, which have the settings (`seen`).
    static SEEN: RefCell<HashSet<ProfileId>> = RefCell::new(HashSet::new());
}

/// The profile's folder in Chrome's data folder: the first profile, the Default one, which cannot
/// be deleted, has Chrome's own first one.
pub fn chrome_name(sidebar: &Sidebar, profile: ProfileId) -> String {
    if sidebar.profiles().first().is_some_and(|p| p.id == profile) {
        return "Default".to_string();
    }
    let id = serde_json::to_string(&profile).unwrap_or_default();
    format!("Profile {id}")
}

/// The profile of Chrome's folder `name`, if the sidebar has it.
pub fn named(sidebar: &Sidebar, name: &str) -> Option<ProfileId> {
    let profiles = sidebar.profiles().iter();
    profiles
        .map(|p| p.id)
        .find(|id| chrome_name(sidebar, *id) == name)
}

/// A page of `profile` opened: the first one since launch gives Chrome, which keeps them per
/// profile, its download folder and the sites kept awake. Chrome loads a profile only once a page
/// needs it.
pub fn seen(profile: ProfileId) {
    if SEEN.with_borrow_mut(|seen| seen.insert(profile)) {
        apply_to(profile);
    }
}

/// Gives Chrome the profile's settings, if it loaded the profile: else they come with its first
/// page (`seen`).
fn apply_to(profile: ProfileId) {
    let (name, location) = with_sidebar(|sidebar| {
        let location = sidebar.profiles().iter().find(|p| p.id == profile);
        let location = location.map(|p| p.download_location.clone());
        (chrome_name(sidebar, profile), location.unwrap_or_default())
    });
    // Like Arc's: the Downloads folder unless the profile has another one.
    let (folder, ask) = match location {
        DownloadLocation::Downloads => (String::new(), false),
        DownloadLocation::Folder(folder) => (folder, false),
        DownloadLocation::Ask => (String::new(), true),
    };
    engine::set_download_folder(&name, std::path::Path::new(&folder), ask);
    for site in settings().awake_sites {
        engine::keep_awake(&name, &site, true);
    }
}

/// Runs `command`, one of the profiles', from `window`'s interface. Like a folder, an unknown
/// profile or a blank name from the UI is ignored.
pub fn command(window: Window, command: Command) {
    match command {
        Command::NewProfile => ui::send(window, "arbalete:new-profile", "null"),
        // A Space it takes shows its tabs again in it (tabs::sync).
        Command::CreateProfile { name, spaces } => {
            if let Ok(profile) = change_sidebar(|sidebar| sidebar.create_profile(&name, &spaces)) {
                apply_to(profile);
            }
        }
        Command::DeleteProfile(id) => delete(id),
        Command::SetDownloadLocation(id, location) => {
            if change_sidebar(|sidebar| sidebar.set_download_location(id, location)).is_ok() {
                apply_to(id);
            }
        }
        // Its tabs show again in their new profile (tabs::sync).
        Command::SetSpaceProfile(id, profile) => {
            let _ = change_sidebar(|sidebar| sidebar.set_space_profile(id, profile));
        }
        _ => return,
    }
    crate::settings_ui::send();
}

/// Keeps the pages of `site` loaded in every profile, or no longer: in those Chrome loaded, the
/// others taking it with their first page (`seen`).
pub fn keep_awake(site: &str, on: bool) {
    let names: Vec<String> = with_sidebar(|sidebar| {
        let profiles = sidebar.profiles().iter();
        profiles.map(|p| chrome_name(sidebar, p.id)).collect()
    });
    for name in names {
        engine::keep_awake(&name, site, on);
    }
}

/// Deletes a profile no Space uses, like Arc's, with its web data and the app's files for it:
/// never the Default one.
fn delete(profile: ProfileId) {
    let name = with_sidebar(|sidebar| chrome_name(sidebar, profile));
    if change_sidebar(|sidebar| sidebar.delete_profile(profile)).is_err() {
        return;
    }
    // Once its favorites' pages closed (tabs::sync).
    engine::post(move || engine::delete_profile(&name));
    if let Some(dir) = profile_dir(profile)
        && let Err(error) = std::fs::remove_dir_all(&dir)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("cannot delete the profile's data: {error}");
    }
}
