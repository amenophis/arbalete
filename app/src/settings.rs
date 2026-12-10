//! The app's settings, the same for every profile, kept in a file of their own. A profile's own
//! settings, like its search engine, are kept with it in the sidebar.

use crate::command::Setting;
use arbalete_core::search::{SearchEngine, Site};
use arbalete_core::sidebar::{ArchiveAfter, Sidebar};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, fs, io, path::Path};

/// The settings' file name in the data directory.
pub const FILE_NAME: &str = "settings.json";

/// The sidebar's usual width, in points, Arc's: a new install's, and the one a double-click on
/// its edge gives back.
pub const SIDEBAR_WIDTH: i32 = 228;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// ⌘Q asks before quitting.
    pub warn_before_quit: bool,
    /// ⌥⌘N opens Little Arbalete from any app, like Arc's Little Arc.
    pub little_hotkey: bool,
    /// The "Today" tabs open at launch are those left open at the last quit; without, every
    /// Space starts with none, its pinned tabs and favorites kept.
    pub restore_session: bool,
    /// A bar above the page holds the navigation buttons and the address, which the sidebar no
    /// longer shows (View › Show Toolbar).
    pub show_toolbar: bool,
    /// The pages hidden for long are frozen, then unloaded, to save memory and energy.
    pub suspend_tabs: bool,
    /// A tab left while its video plays with sound goes on in Picture in Picture.
    pub picture_in_picture: bool,
    /// The sites never suspended, by host (and port), like `mail.google.com`.
    pub awake_sites: Vec<String>,
    /// The sites whose videos never go on in Picture in Picture, by host (and port).
    pub no_picture_sites: Vec<String>,
    /// The sidebar's width, in points, which dragging its edge changes.
    pub sidebar_width: i32,
    /// The toast telling that ⌘S shows and hides the sidebar showed, after a drag hid it.
    pub sidebar_hint_shown: bool,
    /// The sites turned in or out of developer mode, by host (and port), unlike their default
    /// (developer_mode in app/src/shell/settings_ui.rs).
    pub developer_sites: BTreeMap<String, bool>,
    /// ⌘9 goes to the sidebar's ninth item rather than to its last, like Arc's choice on ⌘9.
    pub ninth_sidebar_item: bool,
    /// ⌘1 to ⌘9 count the favorites before the Space's tabs.
    pub count_favorites: bool,
    /// The shortcuts changed in the settings, by menu action (mac::apply_shortcuts).
    pub shortcuts: BTreeMap<String, ShortcutOverride>,
    /// Where the recent items over the library's button come from, like Arc's "Show media from:":
    /// "documents", "desktop", "screenshots", "captures" and "downloads". The folders ask macOS
    /// for access, so only the app's own are on at first.
    pub media_sources: Vec<String>,
    /// The welcome flow ran to its end or was skipped: it no longer shows at launch.
    pub onboarded: bool,
    /// The sites the Command Bar searches once Tab follows their name, besides the search
    /// engines, like Arc's site search.
    pub site_searches: Vec<Site>,
}

/// A shortcut changed from its default, like Arc's: other keys, none, or who takes them first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutOverride {
    pub keys: Option<Keys>,
    pub priority: Option<Priority>,
}

/// A menu item's key equivalent and its modifiers, AppKit's mask; no key for none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    pub key: String,
    pub modifiers: u64,
}

/// A shortcut's priority unless the settings change it, as Arc's defaults: Arbalete's for the
/// shortcuts that open, close, copy and move between tabs and windows, like ⌘W and ⌘L, the page
/// then Arbalete on a second press for the sidebar, the toolbar, panes and developer tools, like
/// ⌘S, and the page's for the others, like ⌘F in a document editor.
pub fn default_priority(id: &str) -> Priority {
    match id.trim_end_matches("-alt") {
        "closeTab" | "newTab" | "newWindow" | "newIncognito" | "newLittle" | "reopenTab"
        | "openLocation" | "copyUrl" | "copyMarkdownUrl" | "back" | "forward" | "nextTab"
        | "previousTab" | "performClose" | "performMiniaturize" | "hide" | "terminate" => {
            Priority::App
        }
        "toggleSidebar" | "toggleToolbar" | "togglePin" | "print" | "toggleFullScreen"
        | "addPane" | "closePane" | "devTools" | "inspectElements" | "viewSource" => Priority::Both,
        _ => Priority::Websites,
    }
}

/// Who takes a shortcut a page wants too, like Arc's: the page, the page then Arbalete on a second
/// press, or Arbalete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    Websites,
    Both,
    #[default]
    App,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            warn_before_quit: false,
            little_hotkey: true,
            restore_session: true,
            show_toolbar: false,
            suspend_tabs: true,
            picture_in_picture: true,
            awake_sites: Vec::new(),
            no_picture_sites: Vec::new(),
            sidebar_width: SIDEBAR_WIDTH,
            sidebar_hint_shown: false,
            developer_sites: BTreeMap::new(),
            ninth_sidebar_item: false,
            count_favorites: true,
            shortcuts: BTreeMap::new(),
            media_sources: vec!["captures".into(), "downloads".into()],
            onboarded: false,
            site_searches: arbalete_core::search::default_sites(),
        }
    }
}

impl Settings {
    /// Turns a setting of the settings window on or off.
    pub fn set(&mut self, setting: Setting, on: bool) {
        *match setting {
            Setting::WarnBeforeQuit => &mut self.warn_before_quit,
            Setting::LittleHotkey => &mut self.little_hotkey,
            Setting::RestoreSession => &mut self.restore_session,
            Setting::SuspendTabs => &mut self.suspend_tabs,
            Setting::PictureInPicture => &mut self.picture_in_picture,
            Setting::NinthSidebarItem => &mut self.ninth_sidebar_item,
            Setting::CountFavorites => &mut self.count_favorites,
        } = on;
    }

    /// Keeps a site's pages from being suspended, or lets them be again.
    pub fn keep_awake(&mut self, site: String, on: bool) {
        self.awake_sites.retain(|awake| *awake != site);
        if on {
            self.awake_sites.push(site);
            self.awake_sites.sort();
        }
    }

    /// What the settings window shows (SettingsDetail in app/macos/Settings.swift): the settings,
    /// each profile's, the search engines and the Spaces. Each engine adds its shortcuts.
    pub fn detail(&self, sidebar: &Sidebar) -> serde_json::Value {
        let engines: Vec<_> = SearchEngine::ALL
            .iter()
            .map(|engine| json!({ "id": engine, "name": engine.name() }))
            .collect();
        let profiles: Vec<_> = sidebar
            .profiles()
            .iter()
            .map(|p| json!({ "id": p.id, "name": p.name, "color": p.color, "searchEngine": p.search_engine, "searchSuggestions": p.search_suggestions, "archiveAfter": p.archive_after, "downloadLocation": p.download_location }))
            .collect();
        let delays: Vec<_> = ArchiveAfter::ALL
            .iter()
            .map(|after| json!({ "id": after, "name": after.name() }))
            .collect();
        // URL Routing's destinations: every Space, named with its profile.
        let spaces: Vec<_> = sidebar
            .spaces()
            .iter()
            .map(|space| {
                let profile = sidebar.profiles().iter().find(|p| p.id == space.profile);
                json!({ "id": space.id, "title": space.title, "emoji": space.emoji, "profile": profile.map(|p| &p.name) })
            })
            .collect();
        json!({ "settings": self, "engines": engines, "delays": delays, "profiles": profiles, "spaces": spaces, "urlRouting": sidebar.url_routing() })
    }
}

/// Writes the settings atomically: a crash while saving leaves the previous file intact.
pub fn save(settings: &Settings, path: &Path) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(settings).map_err(io::Error::other)?;
    arbalete_core::store::write_atomically(path, &json)
}

/// Loads the settings, the default ones when there are none or they cannot be read, in which case
/// the file is set aside so the next save does not overwrite it.
pub fn load(path: &Path) -> Settings {
    if !path.exists() {
        return Settings::default();
    }
    let settings = fs::read(path)
        .ok()
        .and_then(|json| serde_json::from_slice(&json).ok());
    settings.unwrap_or_else(|| {
        keep_broken(path);
        Settings::default()
    })
}

/// Sets a data file that cannot be loaded aside, so starting over from defaults does not lose it.
pub fn keep_broken(path: &Path) {
    match arbalete_core::store::set_aside(path) {
        Ok(aside) => eprintln!("kept {} as {}", path.display(), aside.display()),
        Err(error) => eprintln!("cannot set {} aside: {error}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_site_awake_once_until_it_may_sleep_again() {
        let mut settings = Settings::default();
        for site in ["b.com", "a.com", "b.com"] {
            settings.keep_awake(site.into(), true);
        }
        assert_eq!(settings.awake_sites, ["a.com", "b.com"]);
        settings.keep_awake("a.com".into(), false);
        assert_eq!(settings.awake_sites, ["b.com"]);
    }

    #[test]
    fn gives_shortcuts_arcs_default_priorities() {
        assert_eq!(default_priority("openLocation"), Priority::App);
        assert_eq!(default_priority("toggleSidebar"), Priority::Both);
        assert_eq!(default_priority("devTools-alt"), Priority::Both);
        assert_eq!(default_priority("find"), Priority::Websites);
    }

    #[test]
    fn keeps_the_settings_and_defaults_what_is_missing() {
        let dir = std::env::temp_dir().join(format!("arbalete-settings-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        assert_eq!(load(&path), Settings::default());
        let settings = Settings {
            warn_before_quit: true,
            little_hotkey: false,
            restore_session: false,
            show_toolbar: true,
            suspend_tabs: false,
            picture_in_picture: false,
            awake_sites: vec!["mail.google.com".into()],
            no_picture_sites: vec!["www.youtube.com".into()],
            sidebar_width: 320,
            sidebar_hint_shown: true,
            developer_sites: BTreeMap::from([("example.com".into(), true)]),
            ninth_sidebar_item: true,
            count_favorites: false,
            media_sources: vec!["desktop".into()],
            onboarded: true,
            site_searches: Vec::new(),
            shortcuts: BTreeMap::from([(
                "newTab".into(),
                ShortcutOverride {
                    keys: Some(Keys {
                        key: "y".into(),
                        modifiers: 1 << 20,
                    }),
                    priority: Some(Priority::Websites),
                },
            )]),
        };
        save(&settings, &path).unwrap();
        assert_eq!(load(&path), settings);
        fs::write(&path, r#"{ "warnBeforeQuit": true }"#).unwrap();
        assert!(load(&path).restore_session && load(&path).suspend_tabs);
        assert!(load(&path).picture_in_picture);
        assert_eq!(load(&path).sidebar_width, SIDEBAR_WIDTH);
        assert!(!load(&path).ninth_sidebar_item && load(&path).count_favorites);
        fs::write(&path, "not json").unwrap();
        assert_eq!(load(&path), Settings::default());
        // The unreadable file is kept aside, so the next save does not overwrite it.
        assert!(!path.exists());
        let aside: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.to_string_lossy().contains("settings.broken-"))
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read(&aside[0]).unwrap(), b"not json");
        fs::remove_dir_all(dir).unwrap();
    }
}
