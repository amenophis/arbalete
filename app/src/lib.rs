//! Arbalete on //chrome (decision 0020, step 4): the app as a library Chromium loads
//! (`engine/README.md`), built with `--no-default-features --features chrome`. It holds what is
//! ported so far; the CEF build, `main.rs`, leaves it empty.
#![cfg(feature = "chrome")]

#[path = "chrome/boosts.rs"]
mod boosts;
mod closed;
// The commands of the whole interface, of which this engine runs a few so far.
#[allow(dead_code)]
mod command;
mod command_bar;
#[path = "chrome/devtools.rs"]
mod devtools;
// The downloads list, of which this engine uses what Chrome's download core does not do.
#[allow(dead_code)]
mod downloads;
#[path = "chrome/downloads_ui.rs"]
mod downloads_ui;
#[path = "chrome/easels.rs"]
mod easels;
#[path = "engine_chrome/mod.rs"]
mod engine;
mod files;
mod javascript;
// The sidebar's menus, of which this engine runs the items its commands do.
#[path = "chrome/import.rs"]
mod import;
mod keychain;
mod links;
#[path = "chrome/little.rs"]
mod little;
#[path = "chrome/media.rs"]
mod media;
#[allow(dead_code)]
mod menu;
#[path = "chrome/overlay.rs"]
mod overlay;
#[path = "chrome/peek.rs"]
mod peek;
#[path = "chrome/permission_prompt.rs"]
mod permission_prompt;
#[path = "chrome/picture.rs"]
mod picture;
// What sites ask for, of which Chrome's prompt asks for all but the screen, which its picker does.
#[allow(dead_code)]
mod permissions;
mod popup_menu;
// The settings, which only the commands name so far.
#[path = "chrome/profiles.rs"]
mod profiles;
#[path = "chrome/scripting.rs"]
mod scripting;
#[allow(dead_code)]
mod settings;
#[path = "chrome/settings_ui.rs"]
mod settings_ui;
mod sidebar_mode;
mod sidebar_state;
mod spaces;
#[path = "chrome/spaces_ui.rs"]
mod spaces_ui;
#[path = "chrome/tabs.rs"]
mod tabs;
#[path = "chrome/ui.rs"]
mod ui;
#[path = "chrome/welcome.rs"]
mod welcome;
