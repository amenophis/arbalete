//! Tabs and Spaces on //chrome (decision 0020, step 4). The model, core's sidebar, drives the tabs
//! of the windows' tab strips: each of its tabs with a page is a tab there, the selected one
//! active, favorites and pinned tabs pinned. What the tab strips do on their own comes back to
//! the model: titles, addresses, icons and loading, the tabs pages and extensions open or close,
//! the tab they activate.
//!
//! Each window shows its own view of the model, as in the CEF build: its displayed Space and
//! each Space's selected tab. The window the user acts in, through its sidebar or its keys,
//! takes the page it shows from another window. Every tab of the model is a tab in one window: the
//! first window holds those no window shows, a tab whose page is not loaded, as after a relaunch,
//! being a discarded tab (decision 0004), which extensions see as such and showing loads. A tab
//! Chrome or an extension discards shows as not loaded too. The session, with the view of the
//! window that had the focus, is saved soon after each change, in `ARBALETE_DATA_DIR` only.
//!
//! Every change is applied once the current work is done (`changed`), never while Chromium is
//! calling the app: what the app asks Chromium calls it back at once.

use crate::closed::{self, Closed};
use crate::command::{Command, MediaAction};
use crate::engine::{self, ExtensionAction, Page, Window};
use crate::menu::{self, Action};
use crate::overlay::{self, Overlay};
use crate::sidebar_mode::SidebarMode;
use crate::sidebar_state::{Tree, favicon_url, page_icons};
use crate::ui;
use arbalete_core::boosts;
use arbalete_core::easel;
use arbalete_core::favicon;
use arbalete_core::sidebar::{Error, NodeId, NodeKind, ProfileId, Sidebar, SpaceId, Tab, View};
use arbalete_core::store;
use arbalete_core::undo::Edits;
use arbalete_core::url_routing::Destination;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct App {
    sidebar: Sidebar,
    /// What the session keeps of the CEF build's windows, which this one does not show yet.
    place: Option<store::Place>,
    windows: Vec<store::Window>,
    /// The windows the app drives, in the order they opened: the first holds the tabs no window
    /// shows.
    open: Vec<Shown>,
    /// The window whose view the sidebar, `front` and `overlay` hold.
    viewing: Option<Window>,
    /// The window the user acts in, through its sidebar or its keys, the last one opened at
    /// first: it takes the page it shows from another window.
    focused: Option<Window>,
    /// Each page's window.
    located: HashMap<Page, Window>,
    /// Each tab's page, while it has one, and each such page's tab.
    pages: HashMap<NodeId, Page>,
    tabs: HashMap<Page, NodeId>,
    /// The profile each page is in, as it opened: a tab now another profile's opens again in it.
    profiles: HashMap<Page, ProfileId>,
    /// The pages of tabs not loaded: discarded tabs.
    discarded: HashSet<Page>,
    /// Pages outside the model, which the tab strip opened on its own, with their address once
    /// one commits: a page's or an extension's new tab joins the model with its first address
    /// past a blank one, and a blank one shows while the displayed Space shows no tab, since
    /// Chrome keeps a tab active in a window and closes the window with its last tab.
    strays: HashMap<Page, String>,
    /// The viewed window's active page, when it is one of the strays.
    front: Option<Page>,
    /// Pages to close: their tabs no longer have one.
    closing: Vec<Page>,
    loading: HashSet<Page>,
    extensions: Vec<ExtensionAction>,
    /// The viewed window's Command Bar, while it shows.
    overlay: Option<Overlay>,
    /// The tabs closed, the last one at the end, until the app quits.
    closed: Vec<Closed>,
    /// The user's sidebar edits, which ⌘Z undoes and ⇧⌘Z redoes.
    edits: Edits,
}

/// A window the app drives, and what it shows while another one has the focus.
struct Shown {
    window: Window,
    view: View,
    front: Option<Page>,
    overlay: Option<Overlay>,
    sidebar: SidebarMode,
}

/// What `open` is opening, or `take_little` moving, which the page is claimed for.
enum Opening {
    Tab(NodeId),
    Stray,
    /// A Little Arbalete window's page, on its address and with its title, which joins a Space,
    /// the displayed one without.
    Little(Option<SpaceId>, String, String),
}

thread_local! {
    /// How many tabs the archive last sent held, and when its last and first ones joined it.
    static ARCHIVE_SENT: Cell<(usize, [Option<u64>; 2])> = const { Cell::new((0, [None; 2])) };
    static APP: RefCell<App> = RefCell::default();
    static OPENING: Cell<Option<Opening>> = const { Cell::new(None) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
    static STATE_PENDING: Cell<bool> = const { Cell::new(false) };
    static LOADED: Cell<bool> = const { Cell::new(false) };
    static SAVE_POSTED: Cell<bool> = const { Cell::new(false) };
    /// Whether a command of the user runs, which those it runs are a part of (command).
    static EDITING: Cell<bool> = const { Cell::new(false) };
    /// Whether the last command changed a Space's theme.
    static THEMING: Cell<bool> = const { Cell::new(false) };
}

fn with<R>(f: impl FnOnce(&App) -> R) -> R {
    APP.with_borrow(f)
}

fn with_mut<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with_borrow_mut(f)
}

/// Changes the model, then applies it once the current work is done.
fn update<R>(f: impl FnOnce(&mut App) -> R) -> R {
    let result = with_mut(f);
    changed();
    result
}

/// Applies the model to the tab strip and the sidebar once the current work is done, once for
/// all the changes until then.
fn changed() {
    if !PENDING.replace(true) {
        engine::post(|| {
            PENDING.set(false);
            sync();
            send_state();
            send_changed_archive();
            crate::boosts::send_changed();
            save_later();
            crate::boosts::check_editor();
            let easels = with(|app| {
                let tabs = app.sidebar.tabs();
                tabs.filter(|(_, tab)| easel::number(&tab.url).is_some())
                    .map(|(id, _)| id)
                    .collect()
            });
            crate::easels::prune(&easels);
        });
    }
}

/// Sends the archive to every window once tabs joined or left it, as the library names the one to
/// restore by its rank.
fn send_changed_archive() {
    let latest = with(|app| {
        let archive = app.sidebar.archive();
        let ends = [archive.first(), archive.last()];
        (archive.len(), ends.map(|tab| Some(tab?.archived_at)))
    });
    if ARCHIVE_SENT.replace(latest) != latest {
        windows().into_iter().for_each(send_archive);
    }
}

/// Sends the window's library the archived tabs.
fn send_archive(window: Window) {
    let archive = with(|app| crate::sidebar_state::archive(&app.sidebar, str::to_string));
    ui::send(window, "arbalete:archive", &archive.to_string());
}

/// How long a change waits to be saved, at most, as in the CEF build: a page changing its title
/// many times a second saves the session once a second.
const SAVE_DELAY_MS: i64 = 1000;

fn save_later() {
    if !SAVE_POSTED.replace(true) {
        engine::post_delayed(SAVE_DELAY_MS, save);
    }
}

/// Saves the session, once it is loaded.
fn save() {
    SAVE_POSTED.set(false);
    let Some(dir) = data_dir().filter(|_| LOADED.get()) else {
        return;
    };
    // The focused window's view.
    with_mut(|app| app.focused.is_some_and(|window| app.view(window)));
    let session = with(|app| store::Session {
        sidebar: app.sidebar.clone(),
        place: app.place.clone(),
        windows: app.windows.clone(),
    });
    if let Err(error) = store::save(&session, &dir.join(store::FILE_NAME)) {
        eprintln!("cannot save the session: {error}");
    }
}

/// Where the session is, in `ARBALETE_DATA_DIR` only: the real data stays the CEF build's until
/// this one takes over.
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("ARBALETE_DATA_DIR").map(PathBuf::from)
}

/// Where a profile keeps its data, as the CEF build does.
pub fn profile_dir(profile: ProfileId) -> Option<PathBuf> {
    let id = serde_json::to_string(&profile).ok()?;
    Some(data_dir()?.join(format!("Profile {id}")))
}

pub fn window_opened(window: Window, sidebar: *mut c_void) {
    if !LOADED.replace(true) {
        engine::post(check_archive);
        let session = load_session();
        with_mut(|app| {
            app.sidebar = session.sidebar;
            // Without restoring the session, every Space starts without "Today" tabs.
            if !settings().restore_session {
                let spaces: Vec<_> = app.sidebar.spaces().iter().map(|s| s.id).collect();
                for space in spaces {
                    let _ = app.sidebar.clear_today(space);
                }
            }
            app.place = session.place;
            app.windows = session.windows;
        });
        with_sidebar(crate::welcome::loaded);
    }
    // Like the CEF build's, another window shows the displayed Space without a tab, on the
    // Command Bar.
    let first = with_mut(|app| {
        let view = if app.open.is_empty() {
            app.sidebar.view()
        } else {
            app.sidebar.new_window_view()
        };
        app.open.push(Shown {
            window,
            view,
            front: None,
            overlay: None,
            sidebar: SidebarMode::Shown,
        });
        app.view(window);
        app.focused = Some(window);
        app.open.len() == 1
    });
    ui::attach(window, sidebar);
    crate::settings_ui::window_opened(first);
    if first {
        ui::watch_links();
    }
    // Nor does the first one show a tab when the settings restore none.
    let empty = with(|app| app.sidebar.displayed().selected.is_none());
    if !first || (empty && !settings().restore_session) {
        show_overlay(window, false);
    }
    changed();
}

/// How often the "Today" tabs left unshown are archived, as in the CEF build.
const ARCHIVE_CHECK_MS: i64 = 60_000;

/// Archives the "Today" tabs left unshown longer than their profile allows, which a toast tells,
/// then again every minute. The tabs the windows show count as shown now.
fn check_archive() {
    let now = now();
    let archived = with_mut(|app| {
        app.touch_shown(now);
        app.sidebar.archive_due(now)
    });
    if archived > 0 {
        changed();
        if let Some(window) = focused_window() {
            let tabs = if archived == 1 { "tab" } else { "tabs" };
            let text = format!("Auto archived {archived} {tabs}");
            toast(window, &json!({ "text": text, "icon": "archivebox" }));
        }
    }
    engine::post_delayed(ARCHIVE_CHECK_MS, check_archive);
}

/// Changes the sidebar's model, for a setting kept with it, and saves the change.
pub fn change_sidebar<R>(change: impl FnOnce(&mut Sidebar) -> R) -> R {
    update(|app| change(&mut app.sidebar))
}

/// Reads the sidebar's model.
pub fn with_sidebar<R>(read: impl FnOnce(&Sidebar) -> R) -> R {
    with(|app| read(&app.sidebar))
}

/// Changes the sidebar's model as `window` views it, for an import, and shows the change. An
/// import replaces the first launch's sidebar: the other windows then show what a new one would.
pub fn import<R>(window: Window, change: impl FnOnce(&mut Sidebar) -> R) -> Option<R> {
    update(|app| {
        if !app.view(window) {
            return None;
        }
        let untouched = app.sidebar == Sidebar::default();
        let changed = change(&mut app.sidebar);
        if untouched && app.sidebar != Sidebar::default() {
            let fresh = app.sidebar.new_window_view();
            for shown in app.open.iter_mut().filter(|shown| shown.window != window) {
                shown.view = fresh.clone();
            }
        }
        Some(changed)
    })
}

/// The settings in the data directory, as the CEF build saves them, read once (change_settings).
pub fn settings() -> crate::settings::Settings {
    SETTINGS.with_borrow(Clone::clone)
}

thread_local! {
    static SETTINGS: RefCell<crate::settings::Settings> = RefCell::new(
        data_dir().map_or_else(Default::default, |dir| {
            crate::settings::load(&dir.join(crate::settings::FILE_NAME))
        }),
    );
}

/// Changes the settings and saves them in the data directory, when there is one.
pub fn change_settings(change: impl FnOnce(&mut crate::settings::Settings)) {
    let settings = SETTINGS.with_borrow_mut(|settings| {
        change(settings);
        settings.clone()
    });
    if let Some(dir) = data_dir()
        && let Err(error) = crate::settings::save(&settings, &dir.join(crate::settings::FILE_NAME))
    {
        eprintln!("cannot save the settings: {error}");
    }
}

/// The saved session, or a new one; a file that cannot be read is set aside, so that the next
/// save does not overwrite it, and its icons are kept.
fn load_session() -> store::Session {
    let Some(dir) = data_dir() else {
        return store::Session::default();
    };
    let path = dir.join(store::FILE_NAME);
    match store::load(&path) {
        Ok(session) => {
            let mut session = session.unwrap_or_default();
            favicon::sweep(&mut session.sidebar, |id| {
                profile_dir(id).unwrap_or_default()
            });
            session
        }
        Err(error) => {
            eprintln!("cannot restore the session: {error:?}");
            crate::settings::keep_broken(&path);
            store::Session::default()
        }
    }
}

/// The user clicked in `page`: a page of the split its window shows becomes the selected one,
/// once the click is done.
pub fn page_clicked(page: Page) {
    let Some(window) = window_of(page) else {
        return;
    };
    let tab = with_mut(|app| {
        if !app.view(window) {
            return None;
        }
        let tab = *app.tabs.get(&page)?;
        let selected = app.sidebar.displayed().selected?;
        let row = app.sidebar.row_of(tab);
        (tab != selected && row != tab && app.sidebar.row_of(selected) == row).then_some(tab)
    });
    if let Some(tab) = tab {
        engine::post(move || command(window, Command::Select(tab)));
    }
}

/// The window `page`'s tab is in.
pub fn window_of(page: Page) -> Option<Window> {
    with(|app| app.located.get(&page).copied())
}

/// The address `page` shows, the model's for a tab of it.
pub fn page_url(page: Page) -> Option<String> {
    with(|app| {
        let node = app.tabs.get(&page).and_then(|&tab| app.sidebar.node(tab));
        match node.map(|node| &node.kind) {
            Some(NodeKind::Tab(tab)) => Some(tab.url.clone()),
            _ => app.strays.get(&page).cloned(),
        }
    })
}

/// The title a page's tab shows.
pub fn page_title(page: Page) -> Option<String> {
    with(|app| match &app.sidebar.node(*app.tabs.get(&page)?)?.kind {
        NodeKind::Tab(tab) => Some(tab.label().to_string()),
        _ => None,
    })
}

/// Reads the app as `window` views it, without leaving the view it was in; none for a window the
/// app does not drive.
fn viewed<R>(window: Window, read: impl FnOnce(&App) -> R) -> Option<R> {
    with_mut(|app| {
        let viewing = app.viewing;
        let found = app.view(window).then(|| read(app));
        if let Some(viewing) = viewing {
            app.view(viewing);
        }
        found
    })
}

/// The profile of the Space `window` shows.
pub fn shown_profile(window: Window) -> ProfileId {
    viewed(window, |app| app.sidebar.displayed().profile).unwrap_or_else(|| page_profile(None))
}

/// The page of `tab`, while it has one loaded: not discarded.
pub fn live_page(tab: NodeId) -> Option<Page> {
    with(|app| {
        let page = *app.pages.get(&tab)?;
        (!app.discarded.contains(&page)).then_some(page)
    })
}

/// The page `window` shows: its displayed Space's selected tab's, or a stray in front.
pub fn shown_page(window: Window) -> Option<Page> {
    viewed(window, App::shown).flatten()
}

/// Whether `page` is a tab not loaded, which showing loads.
pub fn is_discarded(page: Page) -> bool {
    with(|app| app.discarded.contains(&page))
}

/// The windows the app drives.
pub fn windows() -> Vec<Window> {
    with(|app| app.open.iter().map(|shown| shown.window).collect())
}

/// The profile of `page`'s tab, or else of the focused window's displayed Space.
pub fn page_profile(page: Option<Page>) -> ProfileId {
    with_mut(|app| {
        let tab = page.and_then(|page| app.tabs.get(&page).copied());
        if let Some(profile) = tab.and_then(|tab| app.sidebar.profile_of(tab)) {
            return profile;
        }
        if let Some(window) = app.focused {
            app.view(window);
        }
        app.sidebar.displayed().profile
    })
}

pub fn window_closed(window: Window) {
    crate::welcome::window_closed(window);
    crate::permission_prompt::closed(window);
    crate::media::window_closed(window);
    if !with(|app| app.drives(window)) {
        return;
    }
    ui::closed(window);
    // The window's tabs closed with it untold: the model keeps them, which the first window left
    // then holds; the last window's, as at quitting, the session.
    let last = with(|app| app.open.len() == 1);
    with_mut(|app| {
        app.view(window);
        app.sidebar.drop_draft();
    });
    if last {
        save();
    }
    with_mut(|app| {
        app.open.retain(|shown| shown.window != window);
        if app.viewing == Some(window) {
            app.viewing = None;
            app.front = None;
            app.overlay = None;
        }
        let gone: Vec<Page> = app
            .located
            .iter()
            .filter(|&(_, &w)| w == window)
            .map(|(&page, _)| page)
            .collect();
        for page in gone {
            app.forget(page);
        }
        // Until the user acts in a window, none takes a page from another.
        if app.focused == Some(window) {
            app.focused = None;
        }
        if let Some(next) = app.open.first().map(|shown| shown.window) {
            app.view(next);
        }
    });
    if !last {
        changed();
    }
}

pub fn page_opened(window: Window, page: Page, _opener: Option<Page>, profile: &str) {
    let claimed = OPENING.take();
    if !with(|app| app.drives(window)) {
        return;
    }
    let profile = with(|app| crate::profiles::named(&app.sidebar, profile));
    if let Some(profile) = profile {
        crate::profiles::seen(profile);
    }
    update(|app| {
        // Moved from another window.
        if app.located.insert(page, window).is_some() {
            return;
        }
        crate::boosts::page_ready(page);
        crate::media::page_ready(page);
        // A page in a profile its tab's Space does not have opens again in the right one
        // (`sync`).
        let profile = profile.unwrap_or_else(|| app.shown_profile(window));
        app.profiles.insert(page, profile);
        match claimed {
            Some(Opening::Tab(tab)) => {
                app.pages.insert(tab, page);
                app.tabs.insert(page, tab);
            }
            Some(Opening::Little(space, url, title)) => {
                // A new tab of the Space, shown, as the CEF build's, in the view of the window
                // Chrome moved the page into.
                app.view(window);
                let space = space.unwrap_or(app.sidebar.displayed().id);
                let Ok(tab) = app.sidebar.open_tab(space, &url) else {
                    app.strays.insert(page, url);
                    return;
                };
                if let Some(tab) = app.sidebar.tab_mut(tab) {
                    tab.title = title;
                }
                app.pages.insert(tab, page);
                app.tabs.insert(page, tab);
                app.front = None;
                app.select(tab);
            }
            Some(Opening::Stray) | None => {
                app.strays.insert(page, String::new());
            }
        }
    });
    engine::post(move || mute(page));
}

/// Mutes a page as its tab says: Chrome's new contents for a tab come with their sound.
fn mute(page: Page) {
    let muted = with(|app| match &app.sidebar.node(*app.tabs.get(&page)?)?.kind {
        NodeKind::Tab(tab) => Some(tab.muted),
        _ => None,
    });
    if let Some(muted) = muted {
        page.set_muted(muted);
    }
}

/// Moves a Little Arbalete window's page, on `url`, into the focused window, as a tab of
/// `space`, the displayed one without, shown: Chrome then closes the Little Arbalete window it
/// leaves. False if no window takes it.
pub fn take_little(page: Page, url: &str, title: &str, space: Option<SpaceId>) -> bool {
    let Some(window) = focused_window() else {
        return false;
    };
    let opening = Opening::Little(space, url.to_string(), title.to_string());
    OPENING.set(Some(opening));
    engine::move_page(page, window);
    // Unclaimed if Chrome kept the page where it was, in another profile, say.
    OPENING.take().is_none()
}

/// The window to show a link from `page` in Peek: one clicked with ⇧ (`shift`) from any page of
/// the app's windows, or else one from a pinned tab or a favorite, as Arc's.
pub fn peek_window(page: Page, shift: bool) -> Option<Window> {
    with(|app| {
        let window = *app.located.get(&page)?;
        let anchored = app
            .tabs
            .get(&page)
            .is_some_and(|&tab| app.sidebar.is_pinned(tab) || app.sidebar.is_favorite(tab));
        (shift || anchored).then_some(window)
    })
}

/// The window the user acts in, or else the first the app drives.
pub fn focused_window() -> Option<Window> {
    with(|app| {
        app.focused
            .or_else(|| app.open.first().map(|shown| shown.window))
    })
}

/// What a Little Arbalete window's bar names: the focused window's displayed Space, which "Open
/// in" moves its page into, the Spaces its chevron offers, and the search engine of the displayed
/// Space's profile; none without a window.
pub fn little_spaces() -> Option<(serde_json::Value, serde_json::Value, serde_json::Value)> {
    let window = focused_window()?;
    viewed(window, |app| {
        let sidebar = &app.sidebar;
        let space = sidebar.displayed();
        let spaces: Vec<_> = sidebar
            .spaces()
            .iter()
            .map(|s| json!({ "id": s.id, "title": s.title, "emoji": s.emoji }))
            .collect();
        let engine = sidebar
            .profiles()
            .iter()
            .find(|p| p.id == space.profile)
            .map(|p| p.search_engine)
            .unwrap_or_default();
        (
            json!({ "title": space.title, "emoji": space.emoji }),
            json!(spaces),
            json!({ "name": engine.name(), "url": engine.url() }),
        )
    })
}

/// Where URL Routing sends a link from another app.
pub fn destination(url: &str) -> Destination {
    with(|app| app.sidebar.url_routing().destination(url))
}

/// Opens a link from another app in a new tab of the focused window, in `space` or the Space it
/// shows, and brings the window to the front.
pub fn open_from_app(space: Option<SpaceId>, url: &str) {
    let Some(window) = focused_window() else {
        return;
    };
    if let Some(space) = space {
        command(window, Command::ShowSpace(space));
    }
    command(window, Command::Open(url.to_string()));
    ui::activate(window);
}

pub fn page_activated(window: Window, page: Page) {
    if !with(|app| app.drives(window)) {
        return;
    }
    update(|app| {
        app.view(window);
        // Showing a discarded tab loads it.
        app.discarded.remove(&page);
        if app.strays.contains_key(&page) {
            app.front = Some(page);
            return;
        }
        app.front = None;
        let Some(&tab) = app.tabs.get(&page) else {
            return;
        };
        // The tab strip shows another tab, as an extension asked or as the active one closed.
        let sidebar = &mut app.sidebar;
        if sidebar.displayed().selected != Some(tab) {
            let space = sidebar.space_of(tab).unwrap_or(sidebar.displayed().id);
            let _ = sidebar
                .select(space, tab)
                .and_then(|()| sidebar.display(space));
        }
    });
}

pub fn title_changed(page: Page, title: String) {
    update(|app| {
        // An Easel's blank page names nothing.
        if let Some(tab) = app
            .tab_mut(page)
            .filter(|tab| easel::number(&tab.url).is_none())
        {
            tab.title = title;
        }
    });
}

pub fn url_changed(page: Page, url: String) {
    update(|app| {
        if let Some(tab) = app.tab_mut(page) {
            // An Easel's board shows over a blank page, which leaves it as it loads another.
            if !(is_blank(&url) && easel::number(&tab.url).is_some()) {
                tab.url = url;
            }
        } else if app.strays.contains_key(&page) {
            app.view_page(page);
            let Some(address) = app.strays.get_mut(&page) else {
                return;
            };
            address.clone_from(&url);
            if !is_blank(&url) {
                app.adopt(page, &url);
            }
        }
    });
}

pub fn page_loading(page: Page, loading: bool) {
    update(|app| {
        if loading {
            // A discarded tab an extension reloads, say, loads in the background.
            app.discarded.remove(&page);
            app.loading.insert(page);
        } else {
            app.loading.remove(&page);
        }
    });
}

/// Chrome or an extension unloaded the page, as decision 0004 unloads a tab: the sidebar shows
/// its tab as not loaded.
pub fn page_discarded(page: Page) {
    // Its contents may be new ones, with a new DevTools session: the old one answers no more.
    crate::devtools::page_closed(page);
    crate::boosts::page_ready(page);
    crate::media::page_ready(page);
    engine::post(move || mute(page));
    update(|app| {
        app.loading.remove(&page);
        app.discarded.insert(page);
    });
}

/// Keeps the page's icon where the sidebar loads it from, as the CEF build does.
pub fn favicon_changed(page: Page, url: &str, png: &[u8]) {
    let Some(tab) = with(|app| app.tabs.get(&page).copied()) else {
        return;
    };
    let Some(dir) = with(|app| app.sidebar.profile_of(tab)).and_then(profile_dir) else {
        return;
    };
    if let Err(error) = favicon::write(&dir, url, png) {
        eprintln!("cannot keep a tab's icon: {error}");
        return;
    }
    update(|app| {
        if let Some(tab) = app.sidebar.tab_mut(tab) {
            tab.favicon = Some(url.to_string());
        }
    });
}

pub fn page_closed(page: Page) {
    crate::boosts::page_closed(page);
    crate::media::page_closed(page);
    crate::devtools::page_closed(page);
    update(|app| {
        app.view_page(page);
        app.located.remove(&page);
        app.loading.remove(&page);
        app.discarded.remove(&page);
        app.profiles.remove(&page);
        if app.strays.remove(&page).is_some() {
            if app.front == Some(page) {
                app.front = None;
            }
            return;
        }
        let Some(tab) = app.tabs.remove(&page) else {
            return;
        };
        app.pages.remove(&tab);
        // Closed by a page, an extension or Chrome's menu: like a tab closed in the sidebar, a
        // favorite or a pinned tab stays, back on its saved address.
        let sidebar = &mut app.sidebar;
        let selected = sidebar.displayed().selected == Some(tab);
        let next = if sidebar.is_favorite(tab) || sidebar.is_pinned(tab) {
            let space = sidebar.displayed().id;
            sidebar.close_in_place(space, tab).ok().flatten()
        } else {
            app.remove(tab)
        };
        if selected {
            app.show_next(next);
        }
    });
}

pub fn extension_actions_changed(window: Window, actions: Vec<ExtensionAction>) {
    update(|app| {
        if app.drives(window) {
            app.extensions = actions;
        }
    });
}

/// What `window`'s keys ask, a command by its name (engine::Window's keys); false if the app
/// does not drive the window.
pub fn window_command(window: Window, name: &str) -> bool {
    if crate::little::is_little(window) {
        return crate::little::window_command(window, name);
    }
    if !with(|app| app.drives(window)) {
        return false;
    }
    // Chrome's key for opening a file keeps Peek's page in a tab.
    let command = match name {
        "keep-peek" => Ok(Command::KeepPeek { split: false }),
        "reopen" => Ok(Command::Reopen(0)),
        _ => serde_json::from_value(json!({ "name": name })),
    };
    match command {
        Ok(command) => engine::post(move || self::command(window, command)),
        Err(error) => eprintln!("unknown command {name}: {error}"),
    }
    true
}

/// What the interface asks, from `window`'s. Like the CEF build's, each of the user's sidebar
/// edits may be undone.
pub fn command(window: Window, command: Command) {
    // Nothing to paint here, and it comes between the changes of a theme.
    if matches!(command, Command::WindowColors { .. }) {
        return;
    }
    let undoing = matches!(command, Command::Undo | Command::Redo);
    if undoing {
        THEMING.set(false);
    }
    if undoing || EDITING.replace(true) {
        return run_command(window, command);
    }
    // As the window views it: undoing shows it so.
    let before = with_mut(|app| {
        app.view(window);
        app.sidebar.clone()
    });
    let at = now();
    // A theme changes at each move of the picker's dots, which undoes as one.
    let theme = matches!(command, Command::SetSpaceTheme(..));
    let continued = THEMING.replace(theme) && theme;
    run_command(window, command);
    with_mut(|app| app.edits.record(before, &app.sidebar, at, continued));
    EDITING.set(false);
}

/// Now, in milliseconds since the Unix epoch.
pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis().try_into().unwrap_or_default())
}

fn run_command(window: Window, command: Command) {
    // What the interface tells on its own is no sign of the user.
    let user = !matches!(
        command,
        Command::Ready
            | Command::OverlayHeight(_)
            | Command::MenuTargets { .. }
            | Command::PermissionPromptHeight(_)
            // Nor is the pointer passing over the window's edge.
            | Command::RevealSidebar
            | Command::ConcealSidebar
    );
    let driven = with_mut(|app| {
        let driven = app.view(window);
        if driven && user {
            app.focused = Some(window);
        }
        driven
    });
    if !driven {
        return;
    }
    // The user picks what shows: a stray in front no longer holds it.
    if matches!(
        command,
        Command::Select(_)
            | Command::NextTab
            | Command::PreviousTab
            | Command::ShowSpace(_)
            | Command::SpaceNumber(_)
            | Command::NextSpace
            | Command::PreviousSpace
            | Command::Close(_)
    ) {
        with_mut(|app| app.front = None);
    }
    match command {
        Command::Ready => {
            send_state();
            crate::welcome::ready(window);
            crate::downloads_ui::send(window);
            crate::permission_prompt::sync(window);
        }
        Command::Download(action, id) => crate::downloads_ui::command(action, id),
        Command::AnswerPermission(id, allow) => crate::permission_prompt::answer(id, allow),
        Command::PermissionPromptHeight(height) => crate::permission_prompt::height(window, height),
        Command::ToggleSidebar => set_sidebar(window, SidebarMode::toggled),
        Command::RevealSidebar if !engine::in_page_full_screen(window) => {
            set_sidebar(window, |mode, _| match mode {
                SidebarMode::Hidden => SidebarMode::Revealed,
                mode => mode,
            });
        }
        Command::ConcealSidebar => set_sidebar(window, |mode, _| match mode {
            SidebarMode::Revealed => SidebarMode::Hidden,
            mode => mode,
        }),
        Command::ShowDownloads | Command::ShowLibraryPage => {
            set_sidebar(window, |mode, _| match mode {
                SidebarMode::Hidden => SidebarMode::Shown,
                mode => mode,
            });
            let event = match command {
                Command::ShowDownloads => "arbalete:show-downloads",
                _ => "arbalete:open-library",
            };
            ui::send(window, event, "null");
        }
        Command::SendArchive => send_archive(window),
        Command::RestoreArchived(rank) => {
            let space = update(|app| {
                let (space, tab) = app.sidebar.restore(rank, now()).ok()?;
                app.front = None;
                app.select(tab);
                let spaces = app.sidebar.spaces();
                let space = spaces.iter().find(|found| found.id == space)?;
                Some(space.title.clone())
            });
            if let Some(space) = space {
                let text = format!("Tab restored to {space}.");
                toast(
                    window,
                    &json!({ "text": text, "icon": "tray.and.arrow.up" }),
                );
            }
        }
        Command::SaveCaptureToLibrary(file) => {
            if let Some(page) = with(App::shown) {
                crate::downloads_ui::keep_capture(page, &file);
            }
        }
        Command::Peek(_) | Command::ClosePeek | Command::PeekPage(_) => {
            crate::peek::command(window, command);
        }
        Command::KeepPeek { split } => {
            if let Some(url) = crate::peek::take(window) {
                let open = if split {
                    Command::OpenInSplit(url)
                } else {
                    Command::Open(url)
                };
                self::command(window, open);
            }
        }
        Command::Select(tab) => update(|app| app.select(tab)),
        Command::NextTab => update(|app| {
            let space = app.sidebar.displayed().id;
            if let Some(tab) = app.sidebar.next_tab(space, true) {
                app.select(tab);
            }
        }),
        Command::PreviousTab => update(|app| {
            let space = app.sidebar.displayed().id;
            if let Some(tab) = app.sidebar.next_tab(space, false) {
                app.select(tab);
            }
        }),
        Command::ShowSpace(space) => update(|app| app.show_space(space)),
        Command::SpaceNumber(number) => update(|app| {
            if let Some(space) = app.sidebar.space_at(number) {
                app.show_space(space);
            }
        }),
        Command::NextSpace => update(|app| {
            if let Some(space) = app.sidebar.next_space(true) {
                app.show_space(space);
            }
        }),
        Command::PreviousSpace => update(|app| {
            if let Some(space) = app.sidebar.next_space(false) {
                app.show_space(space);
            }
        }),
        Command::Close(tab) => update(|app| app.close(tab, false)),
        Command::Pin(tab) => update(|app| {
            let space = app.sidebar.displayed();
            if let Some(tab) = tab.or(space.selected) {
                let space = space.id;
                let _ = app.sidebar.toggle_pin(space, tab);
            }
        }),
        Command::Move(id, parent, index) => update(|app| {
            let _ = app.sidebar.move_node(id, parent, index);
        }),
        Command::MoveToSpace(id, space) => update(|app| {
            let _ = app.sidebar.move_to_space(id, space);
        }),
        Command::ToggleFolder(id) => update(|app| {
            let _ = app.sidebar.toggle_folder(id);
        }),
        Command::ToggleSpace(id) => update(|app| {
            let _ = app.sidebar.toggle_space(id);
        }),
        Command::Rename(id, name) => update(|app| {
            let _ = app.sidebar.rename(id, &name);
        }),
        Command::MoveSpace(id, index) => update(|app| {
            let _ = app.sidebar.move_space(id, index);
        }),
        // A row's menu, and what its items ask.
        Command::Menu(target) => {
            if let Some(entries) = with(|app| menu::build(&app.sidebar, target)) {
                crate::popup_menu::pop_up(entries, perform);
            }
        }
        Command::ChooseMenu(target, item) => {
            let entries = with(|app| menu::build(&app.sidebar, target));
            if let Some(action) = entries.and_then(|entries| menu::find(entries, &item)) {
                perform(action);
            }
        }
        Command::TabsMenu(tabs) => {
            let entries = with(|app| menu::tabs_menu(&app.sidebar, &tabs));
            crate::popup_menu::pop_up(entries, perform);
        }
        // A split full stays as it is: the CEF build's toast that tells it is not ported.
        Command::Split(tab, target, before) => update(|app| {
            let _ = app.sidebar.split_beside(tab, target, before);
        }),
        Command::SplitDuplicate(tab, target, before) => update(|app| {
            let _ = app.sidebar.split_duplicate(tab, target, before);
        }),
        Command::Separate(tab) => update(|app| {
            let _ = app.sidebar.separate(tab);
        }),
        Command::SeparateAll(split) => update(|app| {
            let _ = app.sidebar.separate_all(split);
        }),
        Command::CloseSplit(split) => {
            update(|app| app.close_rows(|s| s.remove_split(split)));
        }
        Command::OpenInSplit(url) => {
            hide_overlay(window);
            update(|app| {
                let beside = app.sidebar.displayed().selected;
                app.open(&url);
                if let (Some(beside), Some(tab)) = (beside, app.sidebar.displayed().selected) {
                    let _ = app.sidebar.split(tab, beside);
                }
            });
        }
        Command::SwitchPane(next) => update(|app| {
            let Some(selected) = app.sidebar.displayed().selected else {
                return;
            };
            let row = app.sidebar.row_of(selected);
            let Some(split) = app.sidebar.node(row).filter(|_| row != selected) else {
                return;
            };
            let tabs = split.children.clone();
            if let Some(index) = tabs.iter().position(|&tab| tab == selected) {
                let step = if next { 1 } else { tabs.len() - 1 };
                app.select(tabs[(index + step) % tabs.len()]);
            }
        }),
        Command::ClosePane => update(|app| {
            let selected = app.sidebar.displayed().selected;
            if selected.is_some_and(|tab| app.sidebar.row_of(tab) != tab) {
                app.close(selected, false);
            }
        }),
        Command::FlipPanes(split) => update(|app| {
            let split = split.or_else(|| {
                let selected = app.sidebar.displayed().selected?;
                Some(app.sidebar.row_of(selected)).filter(|&row| row != selected)
            });
            if let Some(split) = split {
                let stacked = app.sidebar.split_layout(split).stacked;
                let _ = app.sidebar.set_split_stacked(split, !stacked);
            }
        }),
        Command::EvenPanes(index) => update(|app| {
            let Some(selected) = app.sidebar.displayed().selected else {
                return;
            };
            let split = app.sidebar.row_of(selected);
            let mut factors = app.sidebar.split_layout(split).factors;
            if split != selected && index + 1 < factors.len() {
                let pair = factors[index] + factors[index + 1];
                factors[index] = pair / 2.0;
                factors[index + 1] = pair / 2.0;
                let _ = app.sidebar.set_split_factors(split, &factors);
            }
        }),
        Command::DuplicateRow(id) => update(|app| {
            let _ = app.sidebar.duplicate_below(id);
        }),
        Command::CloseTabsBelow(tab) => {
            update(|app| app.close_rows(|s| s.remove_below(tab)));
        }
        Command::CloseTabsAbove(tab) => {
            update(|app| app.close_rows(|s| s.remove_above(tab)));
        }
        Command::CloseOtherTabs(tab) => {
            update(|app| app.close_rows(|s| s.remove_others(tab)));
        }
        Command::DeleteFolder(folder) => {
            let count = update(|app| app.close_rows(|s| s.remove_folder(folder)));
            tell_closed(window, "Folder deleted", count);
        }
        Command::ClearToday => {
            let space = with(|app| app.sidebar.displayed().id);
            let count = update(|app| app.close_rows(|s| s.clear_today(space)));
            // Arc's words.
            tell_closed(window, "Cleared Tabs", count);
        }
        Command::Reopen(rank) => update(|app| app.reopen(rank)),
        Command::Undo => update(App::undo),
        Command::Redo => update(|app| {
            if app.edits.redo(&mut app.sidebar) {
                app.front = None;
            }
        }),
        Command::CopyLink => {
            let url =
                with(
                    |app| match &app.sidebar.node(app.sidebar.displayed().selected?)?.kind {
                        NodeKind::Tab(tab) => Some(tab.url.clone()),
                        _ => None,
                    },
                );
            if let Some(url) = url {
                crate::popup_menu::copy(&url);
                toast(
                    window,
                    &json!({ "text": "Copied Current URL", "icon": "link" }),
                );
            }
        }
        // The selected tab last, so that the others do not show on the way.
        Command::CloseFolderTabs(folder) => update(|app| {
            let selected = app.sidebar.displayed().selected;
            let mut tabs = app.sidebar.folder_tabs(folder).unwrap_or_default();
            tabs.sort_by_key(|&tab| Some(tab) == selected);
            let since = SystemTime::now();
            for tab in tabs {
                app.close(Some(tab), true);
            }
            closed::join(&mut app.closed, since);
        }),
        Command::RemoveFavorite(tab) => update(|app| {
            if app.sidebar.is_favorite(tab) {
                let selected = app.sidebar.displayed().selected == Some(tab);
                let next = app.remove(tab);
                if selected {
                    app.show_next(next);
                }
            }
        }),
        Command::NewFolder(parent) => {
            let folder = update(|app| {
                let parent = parent.unwrap_or(app.sidebar.displayed().pinned);
                // Like Arc's.
                app.sidebar.add_folder(parent, "Untitled")
            });
            if let Ok(folder) = folder {
                ui::send(window, "arbalete:rename", &json!(folder).to_string());
            }
        }
        Command::FolderWith(tabs) => {
            if let Ok(folder) = update(|app| app.sidebar.folder_with(&tabs, "Untitled")) {
                ui::send(window, "arbalete:rename", &json!(folder).to_string());
            }
        }
        Command::FolderToSpace(folder) => update(|app| {
            let _ = app.sidebar.folder_to_space(folder);
        }),
        Command::SetPinnedUrl(tab, url) => update(|app| {
            let _ = app.sidebar.set_saved_url(tab, &url);
        }),
        Command::DeleteSpace(space) => update(|app| {
            let _ = app.sidebar.delete_space(space);
        }),
        Command::SpaceToFolder(space, into) => update(|app| {
            let _ = app.sidebar.space_to_folder(space, into);
        }),
        // The shown page's; Chrome's own keys for them act on its active tab, the same page.
        Command::Back => with(App::shown).map_or((), |page| page.go(-1)),
        Command::Forward => with(App::shown).map_or((), |page| page.go(1)),
        Command::HistoryMenu { forward } => show_history_menu(window, forward),
        Command::ShowHistory => self::command(window, Command::Open("chrome://history".into())),
        Command::GoInHistory(offset) => with(App::shown).map_or((), |page| page.go(offset)),
        Command::Reload => with(App::shown).map_or((), |page| page.reload(false)),
        Command::ForceReload => with(App::shown).map_or((), |page| page.reload(true)),
        Command::Stop => with(App::shown).map_or((), Page::stop),
        Command::ShowOverlay => show_overlay(window, false),
        Command::EditUrl => show_overlay(window, true),
        Command::HideOverlay => hide_overlay(window),
        Command::SearchOverlay(text) => overlay::search(window, "overlay", &text),
        Command::OverlayHeight(height) => {
            let shown = with_mut(|app| {
                let overlay = app.overlay.as_mut()?;
                overlay.height = i32::try_from(height).unwrap_or(overlay.height);
                Some(*overlay)
            });
            if shown.is_some() {
                overlay::place(window, shown);
            }
        }
        Command::Navigate(url) => {
            hide_overlay(window);
            match with(App::shown) {
                Some(page) => page.load(&url),
                None => update(|app| app.open(&url)),
            }
        }
        Command::Open(url) => {
            hide_overlay(window);
            update(|app| app.open(&url));
        }
        Command::OpenPinnedExtension(id, button) => {
            engine::run_extension_action(window, &id, button.y);
        }
        Command::NewLittle(None) => {
            if let Some((_, _, search)) = little_spaces() {
                ui::show_little_bar(&search.to_string());
            }
        }
        Command::NewLittle(Some(url)) => crate::little::open_link(&url),
        Command::OpenInLittle(url) => crate::little::open(window, &url),
        Command::SearchLittle(text) => overlay::search(window, "little", &text),
        Command::NewEasel => {
            let tab = update(|app| {
                let number = crate::easels::new_number(&app.sidebar)?;
                app.open(&easel::url(number));
                let tab = app.sidebar.displayed().selected?;
                app.sidebar.tab_mut(tab)?.title = crate::easels::UNTITLED.into();
                Some(tab)
            });
            if let Some(tab) = tab {
                ui::send(window, "arbalete:rename", &json!(tab).to_string());
            }
        }
        Command::SaveEasel(number, board) => crate::easels::save(number, &board),
        Command::AddEaselImage(number, file, name) => {
            crate::easels::add_image(number, &file, &name);
        }
        Command::AddCaptureToEasel(file, width, height, number, page) => {
            add_capture_to_easel(&file, (width, height), number, page);
        }
        Command::Capture | Command::CaptureArea | Command::CaptureFull => {
            let mode = match command {
                Command::Capture => crate::easels::Mode::Portrait,
                Command::CaptureArea => crate::easels::Mode::Area,
                _ => crate::easels::Mode::Full,
            };
            // Not in a split yet: the veil would stretch one pane's picture over the room.
            let alone = |app: &App, page| {
                let tab = app.tabs.get(&page);
                tab.is_some_and(|&tab| app.sidebar.row_of(tab) == tab)
            };
            if let Some(page) = with(|app| app.shown().filter(|&page| alone(app, page))) {
                crate::easels::capture(window, page, mode);
            }
        }
        Command::ScrollCapture(dx, dy, x, y) => {
            if let Some(page) = with(App::shown) {
                crate::easels::scroll(window, page, [dx, dy, x, y]);
            }
        }
        Command::ToggleMute(tab) => {
            if with_mut(|app| app.sidebar.toggle_mute(tab)).is_ok()
                && let Some(page) = with(|app| app.pages.get(&tab).copied())
            {
                mute(page);
            }
            changed();
        }
        Command::Media(tab, action) => {
            if let Some(page) = with(|app| app.pages.get(&tab).copied()) {
                media_command(page, action);
            }
        }
        Command::ShowImport => crate::import::show(window),
        Command::ImportReady => crate::import::send_sources(window),
        Command::CloseImport => crate::import::close(window),
        Command::Import(choices) => crate::import::run(window, choices),
        // Each into the profile the import picked.
        Command::InstallExtensions(list) => {
            for extension in list {
                let profile =
                    with(|app| crate::profiles::chrome_name(&app.sidebar, extension.profile));
                engine::install_extension(&profile, &extension.id);
            }
        }
        Command::NewWindow => engine::open_window(window),
        // From the Command Bar or the Boost editor: the developer bar, which opens a panel or
        // inspects a point, is not ported.
        Command::DevTools(None) => engine::toggle_devtools(window),
        // Chromium's pages, as in the CEF build, from the Command Bar.
        Command::ManageExtensions => {
            self::command(window, Command::Open("chrome://extensions".into()))
        }
        Command::ShowStore => self::command(
            window,
            Command::Open("https://chromewebstore.google.com/category/extensions".into()),
        ),
        // Not of a new tab, an Easel's board, or a page's source already.
        Command::ViewSource => {
            let url = shown_page(window).and_then(page_url).filter(|url| {
                !is_blank(url) && easel::number(url).is_none() && !url.starts_with("view-source:")
            });
            if let Some(url) = url {
                self::command(window, Command::Open(format!("view-source:{url}")));
            }
        }
        Command::ShowOnboarding => crate::welcome::show(window),
        Command::OnboardingReady => crate::welcome::send(window),
        Command::AddWorkSpace => crate::welcome::add_work_space(window),
        Command::FinishOnboarding => crate::welcome::finish(window),
        Command::CloseOnboarding => crate::welcome::close(window),
        Command::OpenFullDiskAccess => crate::import::open_full_disk_access(),
        Command::NewBoost
        | Command::EditBoost(_)
        | Command::ChangeBoost(..)
        | Command::BoostEditor(_)
        | Command::SetBoostActive(..)
        | Command::RenameBoost(..)
        | Command::DeleteBoost(_)
        | Command::PeekBoost(_)
        | Command::SendBoosts => crate::boosts::command(window, command),
        Command::CreateSpace { .. }
        | Command::RenameSpace(..)
        | Command::SetSpaceEmoji(..)
        | Command::SetSpaceSite(..)
        | Command::SetSpaceImage(..)
        | Command::SetSpaceTheme(..)
        | Command::HideFavoritesHint(_)
        | Command::ShowThemePicker(..)
        | Command::HideThemePicker => crate::spaces_ui::command(window, command),
        Command::ShowSettings(_)
        | Command::HideSettings
        | Command::SettingsReady
        | Command::SetSetting(..)
        | Command::KeepAwake(..)
        | Command::SetSiteSearches(_)
        | Command::RemoveSiteSearch(_)
        | Command::RenameProfile(..)
        | Command::SetArchiveAfter(..)
        | Command::SetSearchEngine(..)
        | Command::SetUrlRouting(_)
        | Command::ProfilePage(..) => crate::settings_ui::command(window, command),
        Command::NewProfile
        | Command::CreateProfile { .. }
        | Command::DeleteProfile(_)
        | Command::SetDownloadLocation(..)
        | Command::SetSpaceProfile(..) => crate::profiles::command(window, command),
        // The rest is not ported to //chrome yet.
        _ => {}
    }
}

/// Adds a capture of the shown page, at `file`, `size` points, to the Easel `number`, or to a new
/// one in the displayed Space's "Today", behind the page. Its board, if shown, adds it itself.
fn add_capture_to_easel(
    file: &std::path::Path,
    size: (f64, f64),
    number: Option<u64>,
    page: Option<easel::PageView>,
) {
    let source = with(|app| {
        let tab = app.sidebar.displayed().selected?;
        let profile = app.sidebar.profile_of(tab)?;
        let NodeKind::Tab(tab) = &app.sidebar.node(tab)?.kind else {
            return None;
        };
        let favicon = tab.favicon.as_deref().zip(profile_dir(profile));
        Some(crate::easels::Source {
            title: tab.label().to_string(),
            url: tab.url.clone(),
            favicon: favicon.map(|(source, dir)| crate::easels::favicon_file(&dir, source)),
        })
    });
    let Some(source) = source else { return };
    let number = number.or_else(|| {
        update(|app| {
            let number = crate::easels::new_number(&app.sidebar)?;
            let space = app.sidebar.displayed().id;
            let tab = app.sidebar.open_tab(space, &easel::url(number)).ok()?;
            app.sidebar.tab_mut(tab)?.title = crate::easels::UNTITLED.into();
            Some(number)
        })
    });
    if let Some(number) = number {
        crate::easels::add_capture(number, file, size, &source, page);
    }
}

/// Runs the item picked in a menu of the focused window, once the menu is gone.
fn perform(action: Action) {
    let Some(window) = with(|app| app.focused) else {
        return;
    };
    let run = move |commands: Vec<Command>| {
        engine::post(move || commands.into_iter().for_each(|c| command(window, c)));
    };
    match action {
        Action::Run(command) => run(vec![command]),
        Action::RunEach(commands) => run(commands),
        Action::Ask(event, detail) => ui::send(window, event, &detail.to_string()),
        Action::CopyLink(url) => crate::popup_menu::copy(&url),
        Action::Share(url) => crate::popup_menu::share(&url),
        Action::EditPinnedUrl { tab, url } => {
            let detail = "This is what opens first when you click this tab.";
            if let Some(url) = crate::popup_menu::prompt("Edit Pinned URL", detail, &url, "Save") {
                run(vec![Command::SetPinnedUrl(tab, url)]);
            }
        }
        Action::Confirm {
            question,
            detail,
            button,
            command,
        } => {
            if crate::popup_menu::confirm(&question, detail, button) {
                run(vec![command]);
            }
        }
    }
}

/// Shows a toast over `window`'s page, like the CEF build's (app/src/shell/toasts.rs).
fn toast(window: Window, toast: &serde_json::Value) {
    ui::send_surface(window, "toast", "show", &toast.to_string());
}

/// Tells that `what` closed `count` tabs, if any, which ⌘Z puts back.
fn tell_closed(window: Window, what: &str, count: usize) {
    if count > 0 {
        let text = format!("{what}.");
        toast(
            window,
            &json!({ "key": "closed", "text": text, "keys": "⌘Z", "trailing": "to Undo" }),
        );
    }
}

/// Lists the shown page's earlier pages, or its later ones, under the button right-clicked, as the
/// CEF build does.
fn show_history_menu(window: Window, forward: bool) {
    let Some(page) = with(App::shown) else {
        return;
    };
    page.history(move |chromium, pages| {
        let Some(current) = pages.iter().position(|page| page["offset"] == 0) else {
            return;
        };
        let pages: Vec<_> = pages
            .iter()
            .map(|page| [&page["url"], &page["title"]].map(|of| of.as_str().unwrap_or_default()))
            .map(|[url, title]| (url.to_string(), title.to_string()))
            .collect();
        let profile = with(|app| app.sidebar.displayed().profile);
        let icon = page_icons(profile, profile_dir(profile), chromium);
        let detail = crate::menu::history(&pages, current, forward, icon);
        ui::send(window, "arbalete:history", &detail.to_string());
    });
}

/// Shows the Command Bar, empty to open a tab or holding the shown tab's address to edit it.
fn show_overlay(window: Window, edit: bool) {
    let overlay = with(|app| overlay::show(window, &app.sidebar, edit));
    with_mut(|app| app.overlay = Some(overlay));
    // Like Arc's, an empty bar lists the sites visited most.
    overlay::search(window, "overlay", "");
}

/// Hides the Command Bar, the page taking the keyboard back.
fn hide_overlay(window: Window) {
    if with_mut(|app| app.overlay.take()).is_none() {
        return;
    }
    overlay::place(window, None);
    // Chrome focuses a tab it activates too, once the model's selection reaches the tab strip:
    // this gives the keyboard back to the page shown already, as after Escape.
    if let Some(page) = with(App::shown) {
        page.focus();
    }
}

impl App {
    fn drives(&self, window: Window) -> bool {
        self.open.iter().any(|shown| shown.window == window)
    }

    /// The profile of the Space `window` shows, the view staying as it was.
    fn shown_profile(&mut self, window: Window) -> ProfileId {
        let viewing = self.viewing;
        self.view(window);
        let profile = self.sidebar.displayed().profile;
        if let Some(viewing) = viewing {
            self.view(viewing);
        }
        profile
    }

    /// Makes the sidebar, `front` and `overlay` `window`'s, keeping those of the window they
    /// were; false for a window the app does not drive.
    fn view(&mut self, window: Window) -> bool {
        if self.viewing == Some(window) {
            return true;
        }
        let Some(index) = self.open.iter().position(|shown| shown.window == window) else {
            return false;
        };
        let (view, front, overlay) = (self.sidebar.view(), self.front, self.overlay);
        if let Some(shown) = self
            .open
            .iter_mut()
            .find(|s| Some(s.window) == self.viewing)
        {
            shown.view = view;
            shown.front = front;
            shown.overlay = overlay;
        }
        let shown = &self.open[index];
        self.sidebar.set_view(&shown.view);
        self.front = shown.front;
        self.overlay = shown.overlay;
        self.viewing = Some(window);
        true
    }

    /// Makes the sidebar the page's window's.
    fn view_page(&mut self, page: Page) {
        if let Some(&window) = self.located.get(&page) {
            self.view(window);
        }
    }

    /// Forgets a page its window took along as it closed.
    fn forget(&mut self, page: Page) {
        crate::boosts::page_closed(page);
        crate::devtools::page_closed(page);
        crate::media::page_closed(page);
        self.located.remove(&page);
        self.discarded.remove(&page);
        self.loading.remove(&page);
        self.strays.remove(&page);
        if let Some(tab) = self.tabs.remove(&page) {
            self.pages.remove(&tab);
        }
    }

    /// Notes that the tabs the windows show do so at `now`.
    fn touch_shown(&mut self, now: u64) {
        for (&page, &tab) in &self.tabs {
            if crate::media::is_shown(page) {
                self.sidebar.touch(tab, now);
            }
        }
    }

    /// The page the window shows: the displayed Space's selected tab's, or a stray in front.
    fn shown(&self) -> Option<Page> {
        let tab = self.sidebar.displayed().selected;
        tab.and_then(|tab| self.pages.get(&tab).copied())
            .or(self.front)
    }

    /// The model's tab of a page.
    fn tab_mut(&mut self, page: Page) -> Option<&mut Tab> {
        let tab = *self.tabs.get(&page)?;
        self.sidebar.tab_mut(tab)
    }

    /// Opens a tab on `url` in the displayed Space, and shows it.
    fn open(&mut self, url: &str) {
        let space = self.sidebar.displayed().id;
        if let Ok(tab) = self.sidebar.open_tab(space, url) {
            self.front = None;
            self.select(tab);
        }
    }

    /// Shows a tab, in its Space; like a selection in the CEF build, an unknown tab is ignored.
    fn select(&mut self, tab: NodeId) {
        let sidebar = &mut self.sidebar;
        let space = sidebar.space_of(tab).unwrap_or(sidebar.displayed().id);
        let _ = sidebar
            .select(space, tab)
            .and_then(|()| sidebar.display(space));
    }

    fn show_space(&mut self, space: SpaceId) {
        let _ = self.sidebar.display(space);
    }

    /// Shows `next` after the displayed tab closed; without one, the Space shows no tab, as
    /// closing the tab left it.
    fn show_next(&mut self, next: Option<NodeId>) {
        if let Some(next) = next {
            self.select(next);
        }
    }

    /// Closes a tab, or the displayed one, as the CEF build does: a favorite, or a pinned tab
    /// with a page, or any pinned tab with `keep_pinned`, stays and goes back to its saved
    /// address; the others go.
    fn close(&mut self, tab: Option<NodeId>, keep_pinned: bool) {
        let selected = self.sidebar.displayed().selected;
        let Some(tab) = tab
            .or(selected)
            .filter(|&id| self.sidebar.tab_mut(id).is_some())
        else {
            return;
        };
        let open = keep_pinned || self.loaded(tab) || selected == Some(tab);
        let sidebar = &mut self.sidebar;
        let next = if sidebar.is_favorite(tab) || (sidebar.is_pinned(tab) && open) {
            self.unload(tab);
            let space = self.sidebar.displayed().id;
            self.sidebar.close_in_place(space, tab).ok().flatten()
        } else {
            self.remove(tab)
        };
        if selected == Some(tab) {
            self.show_next(next);
        }
    }

    /// Removes a tab, which may be reopened and goes to the archive, and tells the tab to show
    /// instead.
    fn remove(&mut self, tab: NodeId) -> Option<NodeId> {
        let next = self.sidebar.next_after_close(tab);
        if let Some(closed) = Closed::closing(&mut self.sidebar, tab) {
            if let Some(space) = self.sidebar.space_of(tab) {
                self.sidebar
                    .archive_closed(closed.tab.clone(), space, now());
            }
            closed::keep(&mut self.closed, [closed]);
        }
        let _ = self.sidebar.remove(tab);
        next
    }

    /// Reopens a closed tab, by its rank from the last closed one, where it was, and shows it.
    fn reopen(&mut self, rank: usize) {
        let Some(closed) = closed::take(&mut self.closed, rank) else {
            return;
        };
        let was = closed.id;
        let tab = closed.reopen(&mut self.sidebar);
        if let Some(was) = was {
            closed::reopened(&mut self.closed, was, tab);
        }
        self.front = None;
        self.select(tab);
    }

    /// Undoes the user's last sidebar edit, the tabs it closed no longer to reopen, being back;
    /// with none left to undo, reopens the tabs closed last.
    fn undo(&mut self) {
        if let Some(at) = self.edits.undo(&mut self.sidebar) {
            let at = UNIX_EPOCH + Duration::from_millis(at);
            self.closed.retain(|closed| closed.at < at);
            self.front = None;
            return;
        }
        for _ in 0..closed::last_together(&self.closed) {
            self.reopen(0);
        }
    }

    /// Removes rows with `remove`; when the selected tab was one of them, shows the tab closing
    /// it would have shown, if it is left. Like a selection, an unknown row is ignored. The tabs
    /// may be reopened and go to the archive: how many.
    fn close_rows(
        &mut self,
        remove: impl FnOnce(&mut Sidebar) -> Result<Vec<Tab>, Error>,
    ) -> usize {
        let selected = self.sidebar.displayed().selected;
        let next = selected.and_then(|tab| self.sidebar.next_after_close(tab));
        let space = self.sidebar.displayed();
        let (space, profile) = (space.id, space.profile);
        let Ok(removed) = remove(&mut self.sidebar) else {
            return 0;
        };
        let count = removed.len();
        for tab in removed.iter().rev() {
            self.sidebar.archive_closed(tab.clone(), space, now());
        }
        let at = SystemTime::now();
        let removed = removed.into_iter();
        closed::keep(
            &mut self.closed,
            removed.map(|tab| Closed::together(tab, profile, at)),
        );
        if selected.is_some_and(|tab| self.sidebar.node(tab).is_none()) {
            self.show_next(next.filter(|&tab| self.sidebar.node(tab).is_some()));
        }
        count
    }

    /// Whether a tab's page is loaded.
    fn loaded(&self, tab: NodeId) -> bool {
        self.pages
            .get(&tab)
            .is_some_and(|page| !self.discarded.contains(page))
    }

    /// Closes a tab's page, the tab staying: `sync` gives it a discarded one, on its address.
    fn unload(&mut self, tab: NodeId) {
        if let Some(page) = self.pages.remove(&tab) {
            self.tabs.remove(&page);
            self.discarded.remove(&page);
            self.closing.push(page);
        }
    }

    /// Puts a stray page in the model, as a tab opened from the displayed one, shown if it is
    /// in front.
    fn adopt(&mut self, page: Page, url: &str) {
        let space = self.sidebar.displayed().id;
        let Ok(tab) = self.sidebar.open_tab_below(space, url) else {
            return;
        };
        self.strays.remove(&page);
        self.pages.insert(tab, page);
        self.tabs.insert(page, tab);
        if self.front == Some(page) {
            self.front = None;
            self.select(tab);
        }
    }

    /// The model's pages in `window`, in sidebar order, and how many of them, first, are pinned.
    fn order(&self, window: Window) -> (Vec<Page>, usize) {
        let (tabs, pinned) = self.tab_order();
        let page = |tab: &NodeId| {
            let page = self.pages.get(tab).copied()?;
            (self.located.get(&page) == Some(&window)).then_some(page)
        };
        let count = tabs[..pinned].iter().filter_map(page).count();
        (tabs.iter().filter_map(page).collect(), count)
    }

    /// The model's tabs in sidebar order, and how many of them, first, are pinned: the
    /// favorites and every Space's pinned tabs, then every Space's other tabs.
    fn tab_order(&self) -> (Vec<NodeId>, usize) {
        let mut pinned = Vec::new();
        let mut today = Vec::new();
        let mut favorites = Vec::new();
        for space in self.sidebar.spaces() {
            if let Some(container) = self.sidebar.favorites_of(space.id)
                && !favorites.contains(&container)
            {
                favorites.push(container);
                self.walk(container, &mut pinned);
            }
        }
        for space in self.sidebar.spaces() {
            self.walk(space.pinned, &mut pinned);
        }
        for space in self.sidebar.spaces() {
            self.walk(space.today, &mut today);
        }
        let count = pinned.len();
        pinned.extend(today);
        (pinned, count)
    }

    /// The tabs inside `parent`, in order, folders and splits included.
    fn walk(&self, parent: NodeId, tabs: &mut Vec<NodeId>) {
        let Some(node) = self.sidebar.node(parent) else {
            return;
        };
        for &child in &node.children {
            match self.sidebar.node(child).map(|node| &node.kind) {
                Some(NodeKind::Tab(_)) => tabs.push(child),
                Some(_) => self.walk(child, tabs),
                None => {}
            }
        }
    }
}

/// Whether an address shows nothing: a new tab's.
fn is_blank(url: &str) -> bool {
    url.is_empty()
        || url == "about:blank"
        || url.starts_with("chrome://newtab")
        || url.starts_with("chrome://new-tab-page")
}

/// The address Chrome's tab loads for a tab of the model at `url`: an Easel's board shows over a
/// blank page.
fn engine_url(url: &str) -> &str {
    if easel::number(url).is_some() {
        "about:blank"
    } else {
        url
    }
}

/// Opens a page at the end of `window`'s tabs, for `what`: in its tab's profile, or else in the
/// one the window shows.
fn open(window: Window, what: Opening, url: &str) -> Option<Page> {
    let profile = with_mut(|app| {
        let profile = match what {
            Opening::Tab(tab) => app.sidebar.profile_of(tab),
            _ => None,
        };
        let profile = profile.unwrap_or_else(|| app.shown_profile(window));
        crate::profiles::chrome_name(&app.sidebar, profile)
    });
    OPENING.set(Some(what));
    let page = engine::open_page(window, &profile, url);
    OPENING.set(None);
    page
}

/// Adds `tab`'s page, discarded, in its profile.
fn restore(window: Window, tab: NodeId, url: &str, title: &str) -> Option<Page> {
    let profile = with(|app| {
        let profile = app.sidebar.profile_of(tab)?;
        Some(crate::profiles::chrome_name(&app.sidebar, profile))
    })?;
    OPENING.set(Some(Opening::Tab(tab)));
    let page = engine::restore_page(window, &profile, url, title);
    OPENING.set(None);
    page
}

/// Makes the tab strips what the model says: each window's view shown, its selected tab active,
/// opening its page if it has none; every other tab in the first window, discarded; the pages of
/// tabs gone closed; the tabs in sidebar order.
fn sync() {
    // The tabs left count as shown until now, and those shown from now on.
    with_mut(|app| app.touch_shown(now()));
    // A tab moved into another profile's Space, or whose Space changed profile, opens again there:
    // a page stays in its profile for life.
    with_mut(|app| {
        let moved: Vec<NodeId> = app
            .pages
            .iter()
            .filter(|&(&tab, page)| {
                let opened = app.profiles.get(page).copied();
                opened.is_some() && opened != app.sidebar.profile_of(tab)
            })
            .map(|(&tab, _)| tab)
            .collect();
        for tab in moved {
            app.unload(tab);
        }
    });
    // The focused window first, which takes the page it shows from another window.
    let focused = with(|app| app.focused);
    let windows: Vec<Window> = with(|app| {
        let others = app.open.iter().map(|shown| shown.window);
        focused
            .into_iter()
            .chain(others.filter(|&w| Some(w) != focused))
            .collect()
    });
    let Some(first) = with(|app| app.open.first().map(|shown| shown.window)) else {
        return;
    };
    let shown: Vec<Page> = windows
        .iter()
        .filter_map(|&window| {
            with_mut(|app| app.view(window));
            show(window, Some(window) == focused)
        })
        .collect();
    with_mut(|app| app.view(focused.unwrap_or(first)));
    // Every other tab of the model is a tab in the first window, not loaded until it shows.
    let missing: Vec<(NodeId, String, String)> = with(|app| {
        app.tab_order()
            .0
            .into_iter()
            .filter(|tab| !app.pages.contains_key(tab))
            .filter_map(|tab| match &app.sidebar.node(tab)?.kind {
                NodeKind::Tab(node) => Some((tab, node.url.clone(), node.label().to_string())),
                _ => None,
            })
            .collect()
    });
    for (tab, url, title) in missing {
        if let Some(page) = restore(first, tab, engine_url(&url), &title) {
            with_mut(|app| app.discarded.insert(page));
        }
    }
    // After the shown pages are active: closing the active one would activate another.
    let closing = with_mut(|app| {
        let gone: Vec<NodeId> = app
            .pages
            .keys()
            .filter(|&&tab| app.sidebar.node(tab).is_none())
            .copied()
            .collect();
        for tab in gone {
            app.unload(tab);
        }
        let blank: Vec<Page> = app
            .strays
            .iter()
            .filter(|&(page, url)| !shown.contains(page) && !url.is_empty() && is_blank(url))
            .map(|(&page, _)| page)
            .collect();
        for page in &blank {
            app.strays.remove(page);
        }
        let mut closing = std::mem::take(&mut app.closing);
        closing.extend(blank);
        closing
    });
    // Chrome closes a window with its last tab: one left without a page gets a blank one first.
    let emptied: Vec<Window> = with(|app| {
        app.open
            .iter()
            .map(|shown| shown.window)
            .filter(|&window| {
                app.located
                    .iter()
                    .all(|(page, &w)| w != window || closing.contains(page))
            })
            .collect()
    });
    for window in emptied {
        open(window, Opening::Stray, "about:blank");
    }
    for page in closing {
        engine::close_page(page);
    }
    for window in windows {
        let (pages, pinned) = with(|app| app.order(window));
        engine::arrange_pages(window, &pages, pinned);
    }
    with_mut(|app| app.touch_shown(now()));
}

/// Makes `window`, viewed, show its view: the selected tab's page active, opened if it has
/// none, and taken from another window if `take`; or a stray. The page shown, if any.
fn show(window: Window, take: bool) -> Option<Page> {
    // A page or an extension's new tab stays in front until it commits an address.
    let waiting = with(|app| {
        app.front
            .is_some_and(|page| app.strays.get(&page).is_some_and(String::is_empty))
    });
    let selected = with(|app| {
        let tab = app.sidebar.displayed().selected?;
        let url = match &app.sidebar.node(tab)?.kind {
            NodeKind::Tab(tab) => tab.url.clone(),
            _ => return None,
        };
        Some((tab, app.pages.get(&tab).copied(), url))
    });
    let shown = match selected {
        _ if waiting => None,
        Some((_, Some(page), _)) if with(|app| app.located.get(&page) == Some(&window)) => {
            Some(page)
        }
        Some((_, Some(page), _)) if take => {
            take_page(page, window);
            Some(page)
        }
        // Another window shows it.
        Some((_, Some(_), _)) => None,
        Some((tab, None, url)) => open(window, Opening::Tab(tab), engine_url(&url)),
        None => with(|app| {
            let here = |page: &&Page| app.located.get(page) == Some(&window);
            (app.front.iter().find(here).copied()).or_else(|| app.strays.keys().find(here).copied())
        })
        .or_else(|| open(window, Opening::Stray, "about:blank")),
    };
    // The split's pages first: a page moved here becomes the active one.
    let (pages, parts, stacked) = shown
        .and_then(|page| split_pages(window, page, take))
        .unwrap_or_default();
    if let Some(page) = shown {
        engine::activate_page(page);
    }
    engine::show_panes(window, &pages, &parts, stacked);
    let showing = if pages.is_empty() {
        shown.into_iter().collect()
    } else {
        pages.clone()
    };
    crate::media::showing(window, showing);
    // An Easel's board shows over its blank page, alone rather than in a split.
    let board = with(|app| {
        let tab = *app.tabs.get(&shown?)?;
        let NodeKind::Tab(node) = &app.sidebar.node(tab)?.kind else {
            return None;
        };
        Some((tab, easel::number(&node.url)?))
    });
    crate::easels::show(window, board.filter(|_| pages.is_empty()));
    shown
}

/// The pages of the split `page`'s tab is in, in order, opened if they have none and taken from
/// another window if `take`, with their parts of the room and whether one above the other; none
/// for a tab alone, or a split another window shows a page of.
fn split_pages(window: Window, page: Page, take: bool) -> Option<(Vec<Page>, Vec<f64>, bool)> {
    let (tabs, layout) = with(|app| {
        let tab = *app.tabs.get(&page)?;
        let row = app.sidebar.row_of(tab);
        // A tab's row is its split, or the tab itself.
        let split = app.sidebar.node(row).filter(|_| row != tab)?;
        Some((split.children.clone(), app.sidebar.split_layout(row)))
    })?;
    let mut pages = Vec::new();
    for tab in tabs {
        let (loaded, url) = with(|app| {
            let NodeKind::Tab(node) = &app.sidebar.node(tab)?.kind else {
                return None;
            };
            Some((app.pages.get(&tab).copied(), node.url.clone()))
        })?;
        let pane = match loaded {
            Some(pane) if with(|app| app.located.get(&pane) == Some(&window)) => pane,
            Some(pane) if take => {
                take_page(pane, window);
                pane
            }
            Some(_) => return None,
            None => open(window, Opening::Tab(tab), engine_url(&url))?,
        };
        pages.push(pane);
    }
    // Showing a discarded page loads it.
    with_mut(|app| {
        for pane in &pages {
            app.discarded.remove(pane);
        }
    });
    Some((pages, layout.factors, layout.stacked))
}

/// Moves a page to `window` from its own, which then shows nothing of it: like a Space without
/// a selected tab, a blank page, rather than the tab Chrome would activate there.
fn take_page(page: Page, window: Window) {
    let left = with_mut(|app| {
        let from = *app.located.get(&page)?;
        let tab = *app.tabs.get(&page)?;
        app.view(from);
        let space = app.sidebar.displayed().id;
        (app.sidebar.displayed().selected == Some(tab)).then(|| {
            let view = app.sidebar.view_showing(space);
            app.sidebar.set_view(&view);
            from
        })
    });
    if let Some(from) = left
        && let Some(blank) = open(from, Opening::Stray, "about:blank")
    {
        engine::activate_page(blank);
    }
    with_mut(|app| app.view(window));
    engine::move_page(page, window);
}

/// Acts on a page's media from its tab's player.
fn media_command(page: Page, action: MediaAction) {
    let name = match action {
        MediaAction::Dismiss => return crate::media::dismiss(page),
        MediaAction::Play => "play",
        MediaAction::Pause => "pause",
        MediaAction::PreviousTrack => "previoustrack",
        MediaAction::NextTrack => "nexttrack",
        // A call's, which this engine does not tell yet.
        _ => return,
    };
    crate::media::run(page, name);
}

/// Sends the sidebars what they show again, once the current work is done: what a page plays
/// changed.
pub fn state_changed() {
    if !STATE_PENDING.replace(true) {
        engine::post(|| {
            STATE_PENDING.set(false);
            send_state();
        });
    }
}

/// Sends each window's sidebar what it shows.
fn send_state() {
    let Some(focused) = with(|app| app.focused) else {
        return;
    };
    let windows: Vec<Window> = with(|app| app.open.iter().map(|shown| shown.window).collect());
    for window in windows {
        let state = with_mut(|app| {
            app.view(window);
            state_json(app)
        });
        ui::send(window, "arbalete:state", &state.to_string());
        set_sidebar(window, SidebarMode::beside);
    }
    with_mut(|app| app.view(focused));
}

/// Moves the window's sidebar to the mode `to` tells, from its own and whether a tab shows.
fn set_sidebar(window: Window, to: impl FnOnce(SidebarMode, bool) -> SidebarMode) {
    let moved = with_mut(|app| {
        app.view(window);
        let has_tab = app.sidebar.displayed().selected.is_some();
        let shown = app.open.iter_mut().find(|shown| shown.window == window)?;
        let mode = to(shown.sidebar, has_tab);
        (std::mem::replace(&mut shown.sidebar, mode) != mode).then_some(mode)
    });
    if let Some(mode) = moved {
        engine::show_sidebar(window, mode == SidebarMode::Shown);
        ui::float_sidebar(window, mode);
    }
}

/// The state the interface decodes (`AppState` in app/macos/Models.swift), of what this engine
/// knows so far.
fn state_json(app: &App) -> serde_json::Value {
    let sidebar = &app.sidebar;
    let displayed = sidebar.displayed();
    let tree = Tree {
        sidebar,
        tab: |id, tab: &Tab, profile| {
            json!({
                "id": id,
                "url": tab.url,
                "title": tab.label(),
                "favicon": favicon_url(profile, tab),
                "muted": tab.muted,
                "audible": app.pages.get(&id).is_some_and(|&page| crate::media::audible(page)),
                "open": app.loaded(id),
            })
        },
    };
    let shown = app.shown();
    json!({
        "page": {
            "loading": shown.is_some_and(|page| app.loading.contains(&page)),
            "canGoBack": shown.is_some_and(|page| page.can_go(-1)),
            "canGoForward": shown.is_some_and(|page| page.can_go(1)),
        },
        "toolbar": false,
        "incognito": false,
        "standalone": displayed.standalone,
        "space": displayed.id,
        "spaces": sidebar.spaces().iter().map(|s| tree.space(s)).collect::<Vec<_>>(),
        "pages": sidebar.spaces().iter().map(|s| tree.page(s)).collect::<Vec<_>>(),
        "profiles": tree.profiles(),
        // Every extension's action, which the address row shows.
        "extensions": app.extensions.iter().map(|extension| json!({
            "id": extension.id,
            "name": extension.name,
            "popup": true,
        })).collect::<Vec<_>>(),
        "closed": [],
        "players": players(app),
    })
}

/// The players of the tabs left playing media, of the Spaces the window reaches.
fn players(app: &App) -> Vec<serde_json::Value> {
    let sidebar = &app.sidebar;
    let shown = sidebar.displayed().id;
    let mut players: Vec<_> = app
        .pages
        .iter()
        .filter(|&(&tab, _)| {
            (sidebar.space_of(tab)).is_some_and(|space| sidebar.reaches(shown, space))
        })
        .filter_map(|(&tab, &page)| {
            let player = crate::media::player(page)?;
            let NodeKind::Tab(node) = &sidebar.node(tab)?.kind else {
                return None;
            };
            let profile = sidebar.profile_of(tab)?;
            let site = boosts::site(&node.url).unwrap_or_default();
            Some(json!({
                "tab": tab,
                "title": player.title.as_deref().unwrap_or(node.label()),
                "subtitle": player.artist.unwrap_or(site),
                "artwork": player.artwork,
                "favicon": favicon_url(profile, node),
                "playing": player.playing,
                "muted": node.muted,
                "previous": player.previous,
                "next": player.next,
            }))
        })
        .collect();
    players.sort_by_key(|player| player["tab"].as_u64());
    players
}

#[cfg(test)]
mod tests {
    use super::{App, is_blank};

    #[test]
    fn orders_favorites_then_pinned_tabs_then_the_others_of_every_space() {
        let mut app = App::default();
        let sidebar = &mut app.sidebar;
        let home = sidebar.spaces()[0].id;
        let profile = sidebar.spaces()[0].profile;
        let work = sidebar.add_space("Work", profile).unwrap();
        let today = sidebar.open_tab(home, "https://a.example/").unwrap();
        let pinned = sidebar.open_tab(home, "https://b.example/").unwrap();
        sidebar.toggle_pin(home, pinned).unwrap();
        let other = sidebar.open_tab(work, "https://c.example/").unwrap();
        let favorite = sidebar.open_tab(work, "https://d.example/").unwrap();
        let favorites = sidebar.favorites_of(work).unwrap();
        sidebar.move_node(favorite, favorites, 0).unwrap();
        assert_eq!(app.tab_order(), (vec![favorite, pinned, today, other], 2));
    }

    #[test]
    fn undoes_an_edit_or_else_reopens_the_tabs_closed_last() {
        let mut app = App::default();
        let space = app.sidebar.displayed().id;
        let today = app.sidebar.displayed().today;
        for url in ["https://a.example/", "https://b.example/"] {
            app.sidebar.open_tab(space, url).unwrap();
        }
        let rows = |app: &App| app.sidebar.node(today).unwrap().children.len();
        let before = app.sidebar.clone();
        let at = super::now();
        assert_eq!(app.close_rows(|s| s.clear_today(space)), 2);
        assert_eq!((rows(&app), app.closed.len()), (0, 2));
        assert_eq!(app.sidebar.archive().len(), 2);
        app.edits.record(before, &app.sidebar, at, false);
        app.undo();
        // Back, so no longer to reopen.
        assert_eq!((rows(&app), app.closed.len()), (2, 0));
        // Closed out of the user's commands, as by their pages.
        for tab in app.sidebar.node(today).unwrap().children.clone() {
            app.remove(tab);
        }
        super::closed::join(&mut app.closed, std::time::UNIX_EPOCH);
        app.undo();
        assert_eq!((rows(&app), app.closed.len()), (2, 0));
    }

    #[test]
    fn reopens_a_tab_shown_where_it_was() {
        let mut app = App::default();
        let space = app.sidebar.displayed().id;
        let pinned = app.sidebar.displayed().pinned;
        let tab = app.sidebar.open_tab(space, "https://a.example/").unwrap();
        app.sidebar.toggle_pin(space, tab).unwrap();
        app.close(Some(tab), false);
        assert!(app.sidebar.node(tab).is_none());
        app.reopen(0);
        let back = app.sidebar.displayed().selected.unwrap();
        assert_eq!(app.sidebar.node(pinned).unwrap().children, [back]);
        app.reopen(0);
        assert_eq!(app.sidebar.displayed().selected, Some(back));
    }

    #[test]
    fn tells_new_tabs_from_pages() {
        for url in [
            "",
            "about:blank",
            "chrome://newtab/",
            "chrome://new-tab-page/",
        ] {
            assert!(is_blank(url), "{url}");
        }
        assert!(!is_blank("https://a.example/"));
    }
}
