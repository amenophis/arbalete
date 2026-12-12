//! The import assistant on //chrome (decision 0020, section 22): the CEF build's
//! (app/src/shell/import_ui.rs), over the window's room. Other browsers' Spaces, tabs, Easels and
//! Arc's Boosts come into the sidebar's model; their history, their cookies, their saved passwords
//! and the extensions the user picks among those found into Chrome's.
//!
//! The welcome flow (welcome.rs) runs the same import.

use crate::engine::{self, Window};
use crate::ui;
use arbalete_core::boosts::Boost;
use arbalete_core::favicon;
use arbalete_core::import::{
    self, Choice, arc_boosts, arc_easels, browsers, browsers::Family, safe_storage, secrets,
};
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
    /// Whether the import running is the welcome flow's, which tells what came, rather than the
    /// assistant's.
    static FOR_WELCOME: Cell<bool> = const { Cell::new(false) };
}

/// The user's home, whose browsers are imported: `ARBALETE_HOME` overrides it, as in the CEF
/// build, so that tests import their own data, never the machine's.
fn user_home() -> PathBuf {
    std::env::var_os("ARBALETE_HOME")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// Reads a browser's key in the user's keychain, by its service: macOS asks the user. Tests,
/// whose `ARBALETE_HOME` holds browsers of their own, give their key in
/// `ARBALETE_TEST_SAFE_STORAGE` instead: they never read the keychain.
fn browser_key(service: &str) -> Result<Option<Vec<u8>>, ()> {
    if std::env::var_os("ARBALETE_HOME").is_some() {
        return Ok(std::env::var("ARBALETE_TEST_SAFE_STORAGE")
            .ok()
            .map(String::into_bytes));
    }
    crate::keychain::read_browser_key(service)
}

/// Shows the assistant over the window's room, with the browsers found now; not while an import
/// runs, whose window shows it.
pub fn show(window: Window) {
    if IMPORTING.get() {
        return;
    }
    detect();
    if place(window) {
        send_sources(window);
    }
}

/// Finds the browsers to import from anew, but while an import reads those found before.
pub fn detect() {
    if !IMPORTING.get() {
        SOURCES.set(browsers::detect(&user_home()));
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
    ui::send_surface(window, "import", "arbalete:sources", &sources().to_string());
}

/// The browsers found and the profiles to merge them into, as the assistant and the welcome flow
/// list them.
pub fn sources() -> serde_json::Value {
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
                        "cookies": safe_storage::service(browser.name).is_some(),
                    "profiles": profiles.collect::<Vec<_>>(),
                })
            })
            .collect()
    });
    json!({ "browsers": browsers, "profiles": profiles })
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
    FOR_WELCOME.set(crate::welcome::shown());
    let browsers = SOURCES.take();
    std::thread::spawn(move || {
        // Data a reader cannot make sense of imports nothing, rather than leave the assistant
        // waiting forever.
        let read = std::panic::catch_unwind(|| {
            let keys = secrets::read_keys(&browsers, &choices, browser_key);
            // The browsers' keys go once read: what they decrypted is all the import needs.
            Read {
                sources: import::read(&browsers, &choices),
                boosts: read_arc_boosts(&browsers, &choices),
                found: import::importable_extensions(&browsers, &choices),
                cookies: secrets::read_cookies(&browsers, &choices, &keys),
                passwords: secrets::read_passwords(&browsers, &choices, &keys),
            }
        });
        let read = read.unwrap_or_default();
        engine::post(move || apply(window, read));
    });
}

/// What the import's thread read, for the main one.
#[derive(Default)]
struct Read {
    sources: Vec<import::Source>,
    boosts: ArcBoosts,
    found: import::Found,
    cookies: secrets::Cookies,
    passwords: secrets::Passwords,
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
fn apply(window: Window, read: Read) {
    let Read {
        sources,
        mut boosts,
        found,
        mut cookies,
        mut passwords,
    } = read;
    IMPORTING.set(false);
    for window in crate::tabs::windows() {
        ui::place(window, "import", None);
    }
    // The window closed meanwhile: another takes the import, without the extensions' step, as its
    // assistant never opened.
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
        let spaces: Vec<_> = new.spaces()[before..]
            .iter()
            .map(|space| space.id)
            .collect();
        if let Some(&space) = spaces.first() {
            let _ = new.display(space);
            if let Some(tab) = new.next_tab(space, true) {
                let _ = new.select(space, tab);
            }
        }
        // Nothing was imported into an empty sidebar: it keeps the default one.
        if !new.spaces().is_empty() {
            *sidebar = new;
        }
        (imported, spaces)
    });
    let Some((imported, spaces)) = imported else {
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
    // The cookies and passwords go to the profile each browser profile was imported into: in one
    // call each for each profile, the first browser's winning when two have the same.
    let mut secrets: HashMap<ProfileId, (Vec<_>, Vec<_>)> = HashMap::new();
    let mut errors = Vec::new();
    for (choice, profile) in &imported.targets {
        let key = (choice.browser, choice.profile);
        if let Some(list) = boosts.remove(&key) {
            crate::boosts::import(*profile, list);
        }
        let into = secrets.entry(*profile).or_default();
        match cookies.remove(&key) {
            Some(Ok(list)) => into.0.extend(list),
            Some(Err(error)) => errors.push(error),
            None => {}
        }
        match passwords.remove(&key) {
            Some(Ok(list)) => into.1.extend(list),
            Some(Err(error)) => errors.push(error),
            None => {}
        }
    }
    let (mut all_cookies, mut all_passwords) = (0, 0);
    for (profile, (cookies, passwords)) in secrets {
        let name = chrome_name(profile);
        if !cookies.is_empty() {
            engine::import_cookies(&name, &cookies);
        }
        if !passwords.is_empty() {
            engine::import_passwords(&name, &passwords);
        }
        all_cookies += cookies.len();
        all_passwords += passwords.len();
    }
    let offered = offered_extensions(&imported.targets, &found);
    let for_welcome = FOR_WELCOME.take();
    if for_welcome {
        // The welcome flow tells it all in its own steps, the extensions among them.
        let pages = imported
            .histories
            .iter()
            .map(|(_, entries)| entries.len())
            .sum();
        let secrets = (all_cookies, all_passwords);
        crate::welcome::imported(&spaces, pages, &offered, secrets, &errors);
    } else {
        tell(window, all_cookies, all_passwords, &errors);
    }
    // The assistant goes on with the extensions found, to add or not.
    if still_open && !for_welcome && !offered.is_empty() && place(window) {
        let detail = json!({ "extensions": offered });
        ui::send_surface(window, "import", "arbalete:extensions", &detail.to_string());
    }
    // Each into its profile's. A large one takes long to list: on a thread of its own, as the
    // engine parses it.
    let histories: Vec<_> = (imported.histories.into_iter())
        .map(|(profile, entries)| (chrome_name(profile), entries))
        .collect();
    std::thread::spawn(move || {
        for (name, entries) in histories {
            let json = engine::history_json(&entries);
            engine::post(move || engine::import_history(&name, &json));
        }
    });
}

/// The profile's folder in Chrome's data folder.
fn chrome_name(profile: ProfileId) -> String {
    crate::tabs::with_sidebar(|sidebar| crate::profiles::chrome_name(sidebar, profile))
}

/// The extensions to offer once an import is done: those found in each browser profile imported,
/// once for each profile, but not yet in the profile it was imported into, with the icon in the
/// other browser's folder.
fn offered_extensions(
    targets: &[(Choice, ProfileId)],
    found: &import::Found,
) -> Vec<serde_json::Value> {
    let mut seen = HashSet::new();
    let mut offered = Vec::new();
    for (choice, profile) in targets {
        let list = found.get(&(choice.browser, choice.profile)).into_iter();
        for extension in list.flatten() {
            if !engine::has_extension(&chrome_name(*profile), &extension.id)
                && seen.insert((profile, &extension.id))
            {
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

/// Tells how the cookies and passwords went, as the CEF build does: the first browser whose
/// cookies or passwords were not imported, or how many were.
fn tell(window: Window, cookies: usize, passwords: usize, errors: &[String]) {
    let text = match (errors.first(), cookies, passwords) {
        (Some(error), _, _) => error.clone(),
        (None, 0, 0) => return,
        (None, cookies, 0) => format!("{cookies} cookies imported: you stay signed in"),
        (None, 0, passwords) => format!("{passwords} passwords imported"),
        (None, cookies, passwords) => {
            format!("{cookies} cookies and {passwords} passwords imported: you stay signed in")
        }
    };
    let toast = json!({ "text": text, "icon": "key" });
    ui::send_surface(window, "toast", "show", &toast.to_string());
}
