//! The settings on //chrome (decision 0020, section 33): the CEF build's window
//! (app/macos/Settings.swift), without what this engine does not apply yet. Chrome applies the
//! warning before quitting and the Memory Saver itself (engine::apply_settings, engine::keep_awake).

use crate::command::Command;
use crate::engine::{self, Window};
use crate::tabs::{change_settings, change_sidebar, data_dir, settings, with_sidebar};
use crate::ui;
use serde_json::json;
use std::cell::Cell;

thread_local! {
    /// ⌥⌘N is another app's, though the settings ask for it.
    static HOTKEY_TAKEN: Cell<bool> = const { Cell::new(false) };
}

/// Gives Chrome the settings it applies itself as `window` opens, with the sites kept awake, and
/// registers ⌥⌘N as the app's first one does.
pub fn window_opened(window: Window, first: bool) {
    apply();
    // Once the engine knows the window.
    engine::post(move || {
        for site in settings().awake_sites {
            engine::keep_awake(window, &site, true);
        }
    });
    if first {
        apply_little_hotkey();
    }
}

/// Gives Chrome the settings it applies itself.
fn apply() {
    let settings = settings();
    engine::apply_settings(settings.warn_before_quit, settings.suspend_tabs);
}

/// Registers ⌥⌘N as the settings in the data directory say: not without one, as in a scratch copy.
fn apply_little_hotkey() {
    let on = data_dir().is_some() && settings().little_hotkey;
    HOTKEY_TAKEN.set(!ui::little_hotkey(on));
}

/// Sends the settings window the settings, if it was ever made.
pub fn send() {
    let mut detail = with_sidebar(|sidebar| settings().detail(sidebar));
    detail["littleHotkeyTaken"] = json!(HOTKEY_TAKEN.get());
    // The shortcuts come with the app's menu.
    detail["shortcutDefaults"] = json!({});
    detail["shortcutPriorities"] = json!({});
    ui::send_settings(&detail.to_string());
}

/// Runs what the settings window asks, and what opens it, from `window`'s.
pub fn command(window: Window, command: Command) {
    match command {
        Command::ShowSettings(pane) => {
            ui::show_settings(window, pane.as_deref());
        }
        Command::HideSettings => return ui::hide_settings(),
        Command::SetSetting(setting, on) => {
            change_settings(|settings| settings.set(setting, on));
            apply();
            apply_little_hotkey();
        }
        Command::KeepAwake(site, on) => {
            engine::keep_awake(window, &site, on);
            change_settings(|settings| settings.keep_awake(site, on));
        }
        Command::SetSiteSearches(sites) => {
            change_settings(|settings| settings.site_searches = sites);
        }
        Command::RemoveSiteSearch(shortcut) => {
            change_settings(|settings| settings.site_searches.retain(|s| s.shortcut != shortcut));
        }
        // Like the CEF build's, an unknown profile or a blank name is ignored.
        Command::RenameProfile(id, name) => {
            change_sidebar(|sidebar| sidebar.rename_profile(id, &name).is_ok());
        }
        Command::SetArchiveAfter(id, after) => {
            change_sidebar(|sidebar| sidebar.set_archive_after(id, after).is_ok());
        }
        Command::SetSearchEngine(id, engine) => {
            change_sidebar(|sidebar| sidebar.set_search_engine(id, engine).is_ok());
        }
        Command::SetUrlRouting(routing) => {
            change_sidebar(|sidebar| sidebar.set_url_routing(routing));
        }
        // Every profile's pages are the one Chrome profile's.
        Command::ProfilePage(_, url) => {
            if url.starts_with("chrome://") {
                ui::hide_settings();
                crate::tabs::command(window, Command::Open(url));
                ui::activate(window);
            }
            return;
        }
        _ => {}
    }
    send();
}
