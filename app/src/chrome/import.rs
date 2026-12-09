//! The import assistant on //chrome (decision 0020, section 22): the CEF build's
//! (app/src/shell/import_ui.rs), over the window's room. Other browsers' Spaces, tabs, Easels and
//! Arc's Boosts come into the sidebar's model, their history into Chrome's, and the extensions
//! the user picks among those found into Chrome's.
//!
//! Not ported yet: the cookies and the passwords, and the welcome flow.

use crate::engine::{self, Window};
use crate::ui;
use arbalete_core::boosts::Boost;
use arbalete_core::favicon;
use arbalete_core::import::{self, Choice, arc_boosts, arc_easels, browsers, browsers::Family};
use arbalete_core::sidebar::{ProfileId, Sidebar};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// The assistant's size, at most, as the CEF build's (app/macos/Import.swift).
const WIDTH: i32 = 560;
const HEIGHT: i32 = 480;

thread_local! {
    /// The browsers found as the assistant opened, which an import reads.
    static SOURCES: RefCell<Vec<browsers::Browser>> = const { RefCell::new(Vec::new()) };
    static IMPORTING: Cell<bool> = const { Cell::new(false) };
}

/// The user's home, whose browsers are imported: `ARBALETE_HOME` overrides it, as in the CEF
/// build, so that tests import their own data, never the machine's.
fn user_home() -> PathBuf {
    std::env::var_os("ARBALETE_HOME")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// Shows the assistant over the window's room, with the browsers found now; not while an import
/// runs, whose window shows it.
pub fn show(window: Window) {
    if IMPORTING.get() {
        return;
    }
    SOURCES.set(browsers::detect(&user_home()));
    if place(window) {
        send_sources(window);
    }
}

/// Places the assistant in the middle of the window's room; false when the window is gone.
fn place(window: Window) -> bool {
    let Some(room) = ui::size(window) else {
        return false;
    };
    let (left, top) = (room.left, room.top);
    let (room_width, room_height) = (room.width - left, room.height - top);
    let (width, height) = (WIDTH.min(room_width), HEIGHT.min(room_height));
    let frame = [
        left + (room_width - width) / 2,
        top + (room_height - height) / 2,
        width,
        height,
    ];
    ui::place(window, "import", Some(frame));
    true
}

/// Sends the assistant the browsers to list and the profiles to merge them into: none on the
/// first launch, whose sidebar the import replaces.
pub fn send_sources(window: Window) {
    let profiles: Vec<_> = crate::tabs::with_sidebar(|sidebar| {
        let profiles = sidebar.profiles().iter();
        let profiles = profiles.map(|p| json!({ "id": p.id, "name": p.name }));
        if is_untouched(sidebar) {
            Vec::new()
        } else {
            profiles.collect()
        }
    });
    let browsers: Vec<_> = SOURCES.with_borrow(|browsers| {
        browsers
            .iter()
            .map(|browser| {
                let profiles = browser.profiles.iter().map(|profile| {
                    let denied = browser.family == Family::Safari
                        && import::safari::needs_full_disk_access(&profile.path);
                    json!({ "name": profile.name, "needsFullDiskAccess": denied })
                });
                json!({
                    "name": browser.name,
                    "arc": browser.family == Family::Arc,
                    // The cookies and passwords wait for their own port.
                    "cookies": false,
                    "profiles": profiles.collect::<Vec<_>>(),
                })
            })
            .collect()
    });
    let detail = json!({ "browsers": browsers, "profiles": profiles });
    ui::send_surface(window, "import", "arbalete:sources", &detail.to_string());
}

/// The first launch's sidebar, which nothing has changed yet: an import replaces it.
fn is_untouched(sidebar: &Sidebar) -> bool {
    *sidebar == Sidebar::default()
}

/// Closes the assistant, unless an import runs.
pub fn close(window: Window) {
    if !IMPORTING.get() {
        ui::place(window, "import", None);
    }
}

/// Opens the pane of System Settings that gives Full Disk Access, which Safari's data needs.
pub fn open_full_disk_access() {
    let pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";
    if let Err(error) = std::process::Command::new("open").arg(pane).status() {
        eprintln!("cannot open System Settings: {error}");
    }
}

/// Arc's Boosts of each chosen profile of Arc, by its browser's and its own index.
type ArcBoosts = HashMap<(usize, usize), Vec<Boost>>;

/// Imports the chosen browser profiles into the window's sidebar. Their data is read on a thread
/// of its own, as a large history takes long to read; a second import while one runs is ignored.
pub fn run(window: Window, choices: Vec<Choice>) {
    if IMPORTING.get() || SOURCES.with_borrow(Vec::is_empty) {
        return;
    }
    IMPORTING.set(true);
    let browsers = SOURCES.take();
    std::thread::spawn(move || {
        // Data a reader cannot make sense of imports nothing, rather than leave the assistant
        // waiting forever.
        let read = std::panic::catch_unwind(|| {
            let sources = import::read(&browsers, &choices);
            let found = import::importable_extensions(&browsers, &choices);
            (sources, read_arc_boosts(&browsers, &choices), found)
        });
        let (sources, boosts, found) = read.unwrap_or_default();
        engine::post(move || apply(window, sources, boosts, &found));
    });
}

fn read_arc_boosts(browsers: &[browsers::Browser], choices: &[Choice]) -> ArcBoosts {
    let found = choices.iter().filter_map(|choice| {
        let browser = browsers.get(choice.browser)?;
        let profile = browser.profiles.get(choice.profile)?;
        // Arc's data directory holds `User Data`, which holds its profiles.
        let dir = profile.path.parent()?.parent()?;
        let read = (browser.family == Family::Arc).then(|| arc_boosts::read_boosts(dir))?;
        let boosts = read.unwrap_or_else(|error| {
            eprintln!("cannot import Arc's Boosts: {error}");
            Vec::new()
        });
        Some(((choice.browser, choice.profile), boosts))
    });
    found.collect()
}

/// Adds the browser profiles read to the window's sidebar as it is now, and shows the first
/// Space imported with its first tab, as the CEF build does; their history goes to Chrome's.
fn apply(
    window: Window,
    sources: Vec<import::Source>,
    mut boosts: ArcBoosts,
    found: &import::Found,
) {
    IMPORTING.set(false);
    for window in crate::tabs::windows() {
        ui::place(window, "import", None);
    }
    // The window closed meanwhile: another takes the import, as one Chrome profile holds all,
    // without the extensions' step, as its assistant never opened.
    let windows = crate::tabs::windows();
    let still_open = windows.contains(&window);
    let Some(window) = still_open.then_some(window).or(windows.first().copied()) else {
        return;
    };
    let imported = crate::tabs::import(window, |sidebar| {
        let mut new = if is_untouched(sidebar) {
            Sidebar::empty()
        } else {
            sidebar.clone()
        };
        let before = new.spaces().len();
        // Before the sidebar changes: no tab, open or archived, shows these numbers.
        let first_easel = crate::easels::new_number(sidebar).unwrap_or(1);
        let imported = import::apply(&mut new, sources, first_easel);
        if let Some(space) = new.spaces().get(before).map(|space| space.id) {
            let _ = new.display(space);
            if let Some(tab) = new.next_tab(space, true) {
                let _ = new.select(space, tab);
            }
        }
        // Nothing was imported into an empty sidebar: it keeps the default one.
        if !new.spaces().is_empty() {
            *sidebar = new;
        }
        imported
    });
    let Some(imported) = imported else {
        return;
    };
    for error in &imported.errors {
        eprintln!("cannot import {error}");
    }
    for (profile, favicons) in &imported.favicons {
        let Some(dir) = crate::tabs::profile_dir(*profile) else {
            continue;
        };
        for (source, png) in favicons {
            if let Err(error) = favicon::write(&dir, source, png) {
                eprintln!("cannot cache the favicon: {error}");
            }
        }
    }
    for (number, exported) in &imported.easels {
        let Some(dir) = crate::easels::dir(*number) else {
            continue;
        };
        if let Err(error) = arc_easels::write(exported, &dir) {
            eprintln!("cannot import Arc's Easel: {error:?}");
        }
    }
    for (choice, profile) in &imported.targets {
        if let Some(list) = boosts.remove(&(choice.browser, choice.profile)) {
            crate::boosts::import(*profile, list);
        }
    }
    // The assistant goes on with the extensions found, to add or not.
    let offered = offered_extensions(window, &imported.targets, found);
    if still_open && !offered.is_empty() && place(window) {
        let detail = json!({ "extensions": offered });
        ui::send_surface(window, "import", "arbalete:extensions", &detail.to_string());
    }
    // One Chrome profile holds the history of every profile of the sidebar on this engine. A
    // large one takes long to list: on a thread of its own, as the engine parses it.
    let histories = imported.histories;
    std::thread::spawn(move || {
        for (_, entries) in histories {
            let json = engine::history_json(&entries);
            engine::post(move || engine::import_history(window, &json));
        }
    });
}

/// The extensions to offer once an import is done: those found in each browser profile imported,
/// once each, but not yet in Chrome's profile, which holds every profile of the sidebar's, with
/// the icon in the other browser's folder.
fn offered_extensions(
    window: Window,
    targets: &[(Choice, ProfileId)],
    found: &import::Found,
) -> Vec<serde_json::Value> {
    let mut seen = HashSet::new();
    let mut offered = Vec::new();
    for (choice, profile) in targets {
        let list = found.get(&(choice.browser, choice.profile)).into_iter();
        for extension in list.flatten() {
            if !engine::has_extension(window, &extension.id) && seen.insert(&extension.id) {
                offered.push(json!({
                    "profile": profile,
                    "id": extension.id,
                    "name": extension.name,
                    "icon": extension.icon,
                }));
            }
        }
    }
    offered
}
