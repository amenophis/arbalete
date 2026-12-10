// The native interface (app/build.rs) is linked through the package's library: Cargo gives
// it, not the binaries, the build script's libraries.
extern crate arbalete as _;

mod closed;
mod command;
mod command_bar;
mod downloads;
mod engine;
mod extensions;
#[cfg(target_os = "macos")]
mod files;
mod javascript;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(target_os = "macos")]
mod links;
#[cfg(target_os = "macos")]
mod mac;
mod menu;
mod motion;
#[cfg(target_os = "macos")]
mod native;
mod permissions;
#[cfg(target_os = "macos")]
mod popup_menu;
mod settings;
mod shell;
mod sidebar_mode;
mod sidebar_state;
mod spaces;
mod strings;
#[cfg(target_os = "macos")]
mod swipe;

use std::path::PathBuf;

fn main() {
    let engine = engine::load();
    #[cfg(target_os = "macos")]
    mac::setup_application();
    if engine.run_subprocess() {
        return;
    }

    let root = data_dir();
    #[cfg(target_os = "macos")]
    mac::ensure_keychain_access(&root);
    // Like Arc's, Chromium's own menus, pages and dialogs speak the system's language.
    #[cfg(target_os = "macos")]
    let locale = Some(mac::chromium_locale());
    #[cfg(not(target_os = "macos"))]
    let locale = None;
    engine.run(&root, locale.as_deref(), || {
        #[cfg(target_os = "macos")]
        {
            mac::setup_menu();
            mac::watch_events();
            mac::watch_low_power();
            mac::watch_dialogs();
        }
    });
}

/// Where Arbalete keeps its data, resolved because CEF compares paths after resolving symlinks.
/// `ARBALETE_DATA_DIR` overrides it, to run the app on another session (benchmarks, tests).
/// A development bundle keeps its own, "Arbalete Dev", away from an installed Arbalete's.
fn data_dir() -> PathBuf {
    let dir = std::env::var_os("ARBALETE_DATA_DIR").map_or_else(default_data_dir, PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn default_data_dir() -> PathBuf {
    let home = home();
    // Decided by what runs, like the keychain (mac::mock_keychain): only a bundle under a release
    // identifier reads an installed Arbalete's data, never a development one or a bare binary.
    #[cfg(target_os = "macos")]
    let dev = !mac::release_bundle();
    #[cfg(not(target_os = "macos"))]
    let dev = cfg!(debug_assertions);
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
            .join(if dev { "Arbalete Dev" } else { "Arbalete" })
    } else if cfg!(target_os = "windows") {
        PathBuf::from(std::env::var_os("APPDATA").unwrap()).join(if dev {
            "Arbalete Dev"
        } else {
            "Arbalete"
        })
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map_or_else(|| home.join(".local/share"), PathBuf::from)
            .join(if dev { "arbalete-dev" } else { "arbalete" })
    }
}

/// The user's home directory: its browsers are imported, and its Downloads folder receives the
/// downloads. `ARBALETE_HOME` overrides it, so that tests import their own data and download into
/// their own folder, never the machine's.
fn user_home() -> PathBuf {
    std::env::var_os("ARBALETE_HOME").map_or_else(home, PathBuf::from)
}

fn home() -> PathBuf {
    PathBuf::from(
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .unwrap(),
    )
}
