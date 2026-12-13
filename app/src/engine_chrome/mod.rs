//! The web engine on //chrome (decision 0020, step 4): Chromium loads the app and calls the
//! `arbalete_engine_*` functions, and the app calls Chromium back through the [`Engine`] it gets
//! at startup. The C side is `engine/arbalete/app.h`; everything runs on the UI thread.

use arbalete_core::history::{CANDIDATES, Entry};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::sync::OnceLock;

/// What the app calls in Chromium: `ArbaleteEngine` in `engine/arbalete/app.h`.
#[repr(C)]
pub struct Engine {
    open_page: unsafe extern "C" fn(window: i32, profile: *const c_char, url: *const c_char) -> i32,
    post: unsafe extern "C" fn(
        task: unsafe extern "C" fn(*mut c_void),
        context: *mut c_void,
        delay_ms: i64,
    ),
    run_extension_action: unsafe extern "C" fn(window: i32, extension: *const c_char, y: i32),
    activate_page: unsafe extern "C" fn(page: i32),
    close_page: unsafe extern "C" fn(page: i32),
    arrange_pages: unsafe extern "C" fn(window: i32, pages: *const i32, count: i32, pinned: i32),
    restore_page: unsafe extern "C" fn(
        window: i32,
        profile: *const c_char,
        url: *const c_char,
        title: *const c_char,
    ) -> i32,
    go_page: unsafe extern "C" fn(page: i32, offset: i32),
    page_can_go: unsafe extern "C" fn(page: i32, offset: i32) -> bool,
    reload_page: unsafe extern "C" fn(page: i32, bypass_cache: bool),
    stop_page: unsafe extern "C" fn(page: i32),
    load_page: unsafe extern "C" fn(page: i32, url: *const c_char),
    focus_page: unsafe extern "C" fn(page: i32),
    move_page: unsafe extern "C" fn(page: i32, window: i32),
    cancel_download: unsafe extern "C" fn(download: u32),
    answer_permission: unsafe extern "C" fn(prompt: u32, allow: bool),
    show_panes: unsafe extern "C" fn(
        window: i32,
        pages: *const i32,
        parts: *const f64,
        count: i32,
        stacked: bool,
    ),
    open_little: unsafe extern "C" fn(window: i32, url: *const c_char),
    open_peek: unsafe extern "C" fn(window: i32, url: *const c_char),
    close_peek: unsafe extern "C" fn(window: i32),
    peek_page: unsafe extern "C" fn(window: i32, action: i32),
    send_devtools: unsafe extern "C" fn(page: i32, message: *const c_char),
    mute_page: unsafe extern "C" fn(page: i32, muted: bool),
    import_history: unsafe extern "C" fn(profile: *const c_char, json: *const c_char),
    has_extension: unsafe extern "C" fn(profile: *const c_char, id: *const c_char) -> bool,
    install_extension: unsafe extern "C" fn(profile: *const c_char, id: *const c_char),
    import_cookies: unsafe extern "C" fn(profile: *const c_char, json: *const c_char),
    import_passwords: unsafe extern "C" fn(profile: *const c_char, json: *const c_char),
    open_window: unsafe extern "C" fn(window: i32),
    toggle_devtools: unsafe extern "C" fn(window: i32),
    show_sidebar: unsafe extern "C" fn(window: i32, shown: bool),
    in_page_full_screen: unsafe extern "C" fn(window: i32) -> bool,
    apply_settings: unsafe extern "C" fn(warn: bool, suspend: bool),
    keep_awake: unsafe extern "C" fn(profile: *const c_char, site: *const c_char, on: bool),
    find_history: unsafe extern "C" fn(
        window: i32,
        text: *const c_char,
        count: i32,
        answer: HistoryAnswer,
        context: *mut c_void,
    ),
    page_history: unsafe extern "C" fn(page: i32, answer: HistoryAnswer, context: *mut c_void),
    set_download_folder:
        unsafe extern "C" fn(profile: *const c_char, folder: *const c_char, ask: bool),
    delete_profile: unsafe extern "C" fn(profile: *const c_char),
}

/// `ArbaleteHistoryAnswer` in `engine/arbalete/app.h`.
type HistoryAnswer =
    unsafe extern "C" fn(context: *mut c_void, profile: *const c_char, pages: *const c_char);

/// Who waits for such an answer: the profile's directory, and the list.
type HistoryWaiter = Box<dyn FnOnce(&Path, Vec<serde_json::Value>)>;

/// Hands the answer to its waiter, the `Box<HistoryWaiter>` `context` points to.
unsafe extern "C" fn answer_history(
    context: *mut c_void,
    profile: *const c_char,
    pages: *const c_char,
) {
    let waiter = unsafe { Box::from_raw(context.cast::<HistoryWaiter>()) };
    let (profile, pages) = unsafe { (text(profile), text(pages)) };
    waiter(
        Path::new(&profile),
        serde_json::from_str(&pages).unwrap_or_default(),
    );
}

fn history_waiter(waiter: impl FnOnce(&Path, Vec<serde_json::Value>) + 'static) -> *mut c_void {
    let waiter: HistoryWaiter = Box::new(waiter);
    Box::into_raw(Box::new(waiter)).cast()
}

static ENGINE: OnceLock<&'static Engine> = OnceLock::new();

fn engine() -> &'static Engine {
    ENGINE.get().expect("Chromium started the app")
}

/// A browser window of Chromium's, by its session id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Window(i32);

impl Window {
    pub fn of(id: i32) -> Self {
        Self(id)
    }

    pub fn id(self) -> i32 {
        self.0
    }
}

/// A web page: a tab's, by its tab handle, unique while the app runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Page(i32);

/// Opens `url` in a new background tab at the end of `window`'s tabs of `profile`, a folder of
/// Chrome's data folder; none for a window that is gone.
pub fn open_page(window: Window, profile: &str, url: &str) -> Option<Page> {
    let (profile, url) = (CString::new(profile).ok()?, CString::new(url).ok()?);
    let page = unsafe { (engine().open_page)(window.0, profile.as_ptr(), url.as_ptr()) };
    (page != 0).then_some(Page(page))
}

/// Adds an unloaded tab at the end of `window`'s tabs of `profile`, on `url` with `title`,
/// discarded as Chrome discards a tab; none for a window that is gone. Showing it loads it.
pub fn restore_page(window: Window, profile: &str, url: &str, title: &str) -> Option<Page> {
    let profile = CString::new(profile).ok()?;
    let (url, title) = (CString::new(url).ok()?, CString::new(title).ok()?);
    let page = unsafe {
        (engine().restore_page)(window.0, profile.as_ptr(), url.as_ptr(), title.as_ptr())
    };
    (page != 0).then_some(Page(page))
}

/// Shows the page, its window's tab.
pub fn activate_page(page: Page) {
    unsafe { (engine().activate_page)(page.0) };
}

/// Closes the page's tab, which then reports it closed.
pub fn close_page(page: Page) {
    unsafe { (engine().close_page)(page.0) };
}

/// Orders `window`'s tabs: `pages` first and in that order, the first `pinned` of them pinned;
/// the window's other tabs after them.
pub fn arrange_pages(window: Window, pages: &[Page], pinned: usize) {
    let ids: Vec<i32> = pages.iter().map(|page| page.0).collect();
    let count = i32::try_from(ids.len()).unwrap_or(i32::MAX);
    let pinned = i32::try_from(pinned).unwrap_or(i32::MAX);
    unsafe { (engine().arrange_pages)(window.0, ids.as_ptr(), count, pinned) };
}

/// Moves the page's tab to the end of `window`'s tabs, its active tab if it was its own window's:
/// the page then reports it opened there.
pub fn move_page(page: Page, window: Window) {
    unsafe { (engine().move_page)(page.0, window.0) };
}

/// Cancels a download of this session, by the engine's id for it.
pub fn cancel_download(download: u32) {
    unsafe { (engine().cancel_download)(download) };
}

/// Gives the site the user's answer to a permission prompt, by its id.
pub fn answer_permission(prompt: u32, allow: bool) {
    unsafe { (engine().answer_permission)(prompt, allow) };
}

/// Shows the window's active page among `pages`, a split, each taking its part of the room:
/// fewer than two shows it alone.
pub fn show_panes(window: Window, pages: &[Page], parts: &[f64], stacked: bool) {
    let ids: Vec<i32> = pages.iter().map(|page| page.0).collect();
    let count = i32::try_from(ids.len().min(parts.len())).unwrap_or_default();
    let (pages, parts) = (ids.as_ptr(), parts.as_ptr());
    unsafe { (engine().show_panes)(window.0, pages, parts, count, stacked) };
}

/// Opens a Little Arbalete window on `url`, in `window`'s profile: Chrome's popup window, which
/// then reports it opened.
pub fn open_little(window: Window, url: &str) {
    if let Ok(url) = CString::new(url) {
        unsafe { (engine().open_little)(window.0, url.as_ptr()) };
    }
}

/// Shows `url` in Peek over `window`, in its profile, in place of what Peek showed: a page of its
/// own, outside the window's tabs, which then reports where its card shows.
pub fn open_peek(window: Window, url: &str) {
    if let Ok(url) = CString::new(url) {
        unsafe { (engine().open_peek)(window.0, url.as_ptr()) };
    }
}

/// Pages imported from another browser, as `import_history` takes them.
pub fn history_json(entries: &[arbalete_core::history::Entry]) -> String {
    let list: Vec<_> = entries
        .iter()
        .map(|entry| {
            serde_json::json!({
                "url": entry.url, "title": entry.title, "visits": entry.visit_count,
                "last": entry.last_visit,
            })
        })
        .collect();
    serde_json::Value::from(list).to_string()
}

/// Adds cookies imported from another browser to `profile`, but those it has. Their values are
/// sign-ins: the JSON goes nowhere else.
pub fn import_cookies(profile: &str, cookies: &[arbalete_core::import::cookies::Cookie]) {
    let list: Vec<_> = cookies
        .iter()
        .map(|cookie| {
            serde_json::json!({
                "host": cookie.host, "name": cookie.name, "value": cookie.value,
                "path": cookie.path, "creation": cookie.creation,
                "last_access": cookie.last_access, "expires": cookie.expires,
                "secure": cookie.secure, "http_only": cookie.http_only,
                "same_site": cookie.same_site, "priority": cookie.priority,
            })
        })
        .collect();
    let json = CString::new(serde_json::Value::from(list).to_string());
    if let (Ok(profile), Ok(json)) = (CString::new(profile), json) {
        unsafe { (engine().import_cookies)(profile.as_ptr(), json.as_ptr()) };
    }
}

/// Adds passwords imported from another browser to `profile`, but those it has for the same site
/// and user name. Secret, as the cookies.
pub fn import_passwords(profile: &str, passwords: &[arbalete_core::import::passwords::Password]) {
    let list: Vec<_> = passwords
        .iter()
        .map(
            |p| serde_json::json!({ "url": p.url, "username": p.username, "password": p.password }),
        )
        .collect();
    let json = CString::new(serde_json::Value::from(list).to_string());
    if let (Ok(profile), Ok(json)) = (CString::new(profile), json) {
        unsafe { (engine().import_passwords)(profile.as_ptr(), json.as_ptr()) };
    }
}

/// Opens a new window of `window`'s profile, as Chrome's New Window does.
pub fn open_window(window: Window) {
    unsafe { (engine().open_window)(window.0) };
}

/// Shows the developer tools of the page `window` shows, docked, or closes them, as Chrome's menu
/// does.
pub fn toggle_devtools(window: Window) {
    unsafe { (engine().toggle_devtools)(window.0) };
}

/// Shows `window`'s sidebar beside its page, or hides it, the page filling the window.
pub fn show_sidebar(window: Window, shown: bool) {
    unsafe { (engine().show_sidebar)(window.0, shown) };
}

/// Whether a page fills `window` in full screen, as a video does.
pub fn in_page_full_screen(window: Window) -> bool {
    unsafe { (engine().in_page_full_screen)(window.0) }
}

/// Sets the settings Chrome applies itself: whether it warns before quitting, and whether it
/// unloads the tabs left aside.
pub fn apply_settings(warn: bool, suspend: bool) {
    unsafe { (engine().apply_settings)(warn, suspend) };
}

/// Keeps the pages of `site`, a host and maybe a port, loaded in `profile`, or no longer.
pub fn keep_awake(profile: &str, site: &str, on: bool) {
    // Chrome's filter takes a host for its subdomains too, but after a dot.
    if let (Ok(profile), Ok(site)) = (CString::new(profile), CString::new(format!(".{site}"))) {
        unsafe { (engine().keep_awake)(profile.as_ptr(), site.as_ptr(), on) };
    }
}

/// Where `profile`'s downloads go, and whether they ask where each time.
pub fn set_download_folder(profile: &str, folder: &Path, ask: bool) {
    let folder = CString::new(folder.to_string_lossy().as_bytes());
    if let (Ok(profile), Ok(folder)) = (CString::new(profile), folder) {
        unsafe { (engine().set_download_folder)(profile.as_ptr(), folder.as_ptr(), ask) };
    }
}

/// Deletes `profile`, its tabs closed and its data gone.
pub fn delete_profile(profile: &str) {
    if let Ok(profile) = CString::new(profile) {
        unsafe { (engine().delete_profile)(profile.as_ptr()) };
    }
}

/// Whether the extension `id` is installed in `profile`.
pub fn has_extension(profile: &str, id: &str) -> bool {
    let (Ok(profile), Ok(id)) = (CString::new(profile), CString::new(id)) else {
        return false;
    };
    unsafe { (engine().has_extension)(profile.as_ptr(), id.as_ptr()) }
}

/// Installs the extension `id` from the Chrome Web Store into `profile`, without asking:
/// the user picked it.
pub fn install_extension(profile: &str, id: &str) {
    if let (Ok(profile), Ok(id)) = (CString::new(profile), CString::new(id)) {
        unsafe { (engine().install_extension)(profile.as_ptr(), id.as_ptr()) };
    }
}

/// Adds pages imported from another browser (`history_json`) to the history of `profile`.
pub fn import_history(profile: &str, json: &str) {
    if let (Ok(profile), Ok(json)) = (CString::new(profile), CString::new(json)) {
        unsafe { (engine().import_history)(profile.as_ptr(), json.as_ptr()) };
    }
}

/// Hands `found` the directory of `window`'s profile and the pages it visited whose address or
/// title holds `text`, the most visited, for `rank` to pick the best.
pub fn find_history(window: Window, text: &str, found: impl FnOnce(&Path, Vec<Entry>) + 'static) {
    let Ok(text) = CString::new(text) else {
        return;
    };
    let waiter = history_waiter(|profile, pages| {
        let entry = |page: &serde_json::Value| Entry {
            url: page["url"].as_str().unwrap_or_default().into(),
            title: page["title"].as_str().unwrap_or_default().into(),
            visit_count: page["visits"].as_i64().unwrap_or_default(),
            last_visit: page["last"].as_f64().unwrap_or_default() as i64,
        };
        found(profile, pages.iter().map(entry).collect());
    });
    let count = CANDIDATES as i32;
    unsafe { (engine().find_history)(window.0, text.as_ptr(), count, answer_history, waiter) };
}

/// Closes `window`'s Peek and its page, which then reports it went.
pub fn close_peek(window: Window) {
    unsafe { (engine().close_peek)(window.0) };
}

/// Moves `window`'s Peek's page back or forward, reloads it or stops it.
pub fn peek_page(window: Window, action: crate::command::PeekAction) {
    use crate::command::PeekAction;
    let action = match action {
        PeekAction::Back => 0,
        PeekAction::Forward => 1,
        PeekAction::Reload => 2,
        PeekAction::Stop => 3,
    };
    unsafe { (engine().peek_page)(window.0, action) };
}

impl Page {
    /// Goes `offset` entries back in the page's history, if negative, or forward.
    pub fn go(self, offset: i32) {
        unsafe { (engine().go_page)(self.0, offset) };
    }

    /// Whether the page's history has an entry `offset` away.
    pub fn can_go(self, offset: i32) -> bool {
        unsafe { (engine().page_can_go)(self.0, offset) }
    }

    /// Hands `found` the directory of the page's profile and the page's history, in order: each
    /// entry's "url", "title" and "offset" from the current one.
    pub fn history(self, found: impl FnOnce(&Path, Vec<serde_json::Value>) + 'static) {
        unsafe { (engine().page_history)(self.0, answer_history, history_waiter(found)) };
    }

    /// Reloads the page, from the network rather than its cache if `bypass_cache`.
    pub fn reload(self, bypass_cache: bool) {
        unsafe { (engine().reload_page)(self.0, bypass_cache) };
    }

    /// Mutes the page, or gives it its sound back.
    pub fn set_muted(self, muted: bool) {
        unsafe { (engine().mute_page)(self.0, muted) };
    }

    /// Stops the page loading.
    pub fn stop(self) {
        unsafe { (engine().stop_page)(self.0) };
    }

    /// Loads `url`, as typed in an address bar.
    pub fn load(self, url: &str) {
        if let Ok(url) = CString::new(url) {
            unsafe { (engine().load_page)(self.0, url.as_ptr()) };
        }
    }

    /// Gives the page the keyboard.
    pub fn focus(self) {
        unsafe { (engine().focus_page)(self.0) };
    }

    /// Sends the app's DevTools session in the page a message: its answer and the events of the
    /// domains it enables come back to `devtools_message`. A tab whose contents Chrome replaces,
    /// as it discards one, has a new session.
    pub fn send_devtools(self, message: &str) {
        if let Ok(message) = CString::new(message) {
            unsafe { (engine().send_devtools)(self.0, message.as_ptr()) };
        }
    }
}

/// An extension with an action, which shows in the sidebar.
pub struct ExtensionAction {
    pub id: String,
    pub name: String,
}

/// Runs the extension's action on `window`'s active tab, as Chrome's toolbar button does: its
/// popup hangs beside the sidebar, `y` points from its top.
pub fn run_extension_action(window: Window, extension: &str, y: i32) {
    let Ok(extension) = CString::new(extension) else {
        return;
    };
    unsafe { (engine().run_extension_action)(window.0, extension.as_ptr(), y) };
}

/// Runs `task` on the UI thread, once the current work is done.
pub fn post(task: impl FnOnce() + Send + 'static) {
    post_delayed(0, task);
}

/// Runs `task` on the UI thread in `ms` milliseconds.
pub fn post_delayed(ms: i64, task: impl FnOnce() + Send + 'static) {
    type Task = Box<dyn FnOnce()>;
    unsafe extern "C" fn run(context: *mut c_void) {
        let task = unsafe { Box::from_raw(context.cast::<Task>()) };
        task();
    }
    let task: Box<Task> = Box::new(Box::new(task));
    unsafe { (engine().post)(run, Box::into_raw(task).cast(), ms) };
}

/// # Safety
/// `string` is a NUL-terminated string.
unsafe fn text(string: *const c_char) -> String {
    unsafe { CStr::from_ptr(string) }
        .to_string_lossy()
        .into_owned()
}

/// # Safety
/// `engine` outlives the app.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_start(engine: *const Engine) {
    let _ = ENGINE.set(unsafe { &*engine });
}

/// # Safety
/// `sidebar` is an `NSView` that lives as long as the window.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_window_opened(window: i32, sidebar: *mut c_void) {
    crate::tabs::window_opened(Window(window), sidebar);
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_window_closed(window: i32) {
    crate::tabs::window_closed(Window(window));
}

/// # Safety
/// `command` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_window_command(
    window: i32,
    command: *const c_char,
) -> bool {
    crate::tabs::window_command(Window(window), &unsafe { text(command) })
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_page_opened(
    window: i32,
    page: i32,
    opener: i32,
    profile: *const c_char,
) {
    let opener = (opener != 0).then_some(Page(opener));
    let profile = unsafe { text(profile) };
    crate::tabs::page_opened(Window(window), Page(page), opener, &profile);
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_page_activated(window: i32, page: i32) {
    crate::tabs::page_activated(Window(window), Page(page));
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_page_loading(page: i32, loading: bool) {
    crate::tabs::page_loading(Page(page), loading);
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_page_discarded(page: i32) {
    crate::tabs::page_discarded(Page(page));
}

/// # Safety
/// `url` is a NUL-terminated string, `png` holds `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_page_favicon(
    page: i32,
    url: *const c_char,
    png: *const u8,
    size: usize,
) {
    let png = unsafe { std::slice::from_raw_parts(png, size) };
    crate::tabs::favicon_changed(Page(page), &unsafe { text(url) }, png);
}

/// # Safety
/// `title` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_page_title_changed(page: i32, title: *const c_char) {
    crate::tabs::title_changed(Page(page), unsafe { text(title) });
}

/// # Safety
/// `url` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_page_url_changed(page: i32, url: *const c_char) {
    crate::tabs::url_changed(Page(page), unsafe { text(url) });
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_page_closed(page: i32) {
    crate::tabs::page_closed(Page(page));
}

/// # Safety
/// `url` and `path` are NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_download_updated(
    download: u32,
    page: i32,
    url: *const c_char,
    path: *const c_char,
    received: i64,
    total: i64,
    speed: i64,
    state: i32,
) {
    use crate::downloads::State;
    let state = match state {
        1 => State::Complete,
        2 => State::Canceled,
        3 => State::Failed,
        _ => State::InProgress,
    };
    let (url, path) = unsafe { (text(url), text(path)) };
    let page = (page != 0).then_some(Page(page));
    let progress = [received, total, speed];
    crate::downloads_ui::updated(download, page, url, path.into(), progress, state);
}

/// # Safety
/// `site` and `asks` are NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_permission_asked(
    page: i32,
    prompt: u32,
    site: *const c_char,
    asks: *const c_char,
) {
    let (site, asks) = unsafe { (text(site), text(asks)) };
    crate::permission_prompt::asked(Page(page), prompt, site, &asks);
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_page_clicked(page: i32) {
    crate::tabs::page_clicked(Page(page));
}

/// # Safety
/// `bar` is an `NSView` that lives as long as the window.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_little_opened(window: i32, bar: *mut c_void) {
    crate::little::opened(Window(window), bar);
}

/// # Safety
/// `url` and `title` are NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_little_changed(
    window: i32,
    page: i32,
    url: *const c_char,
    title: *const c_char,
) {
    let (url, title) = unsafe { (text(url), text(title)) };
    crate::little::changed(Window(window), Page(page), url, title);
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_little_closed(window: i32) {
    crate::little::closed(Window(window));
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_peek_placed(
    window: i32,
    shown: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) {
    let card = shown.then_some([x, y, width, height]);
    crate::peek::placed(Window(window), card);
}

/// # Safety
/// `url` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_peek_changed(
    window: i32,
    url: *const c_char,
    back: bool,
    forward: bool,
    loading: bool,
) {
    let url = unsafe { text(url) };
    crate::peek::changed(Window(window), url, [back, forward, loading]);
}

/// # Safety
/// `url` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_peek_link(
    page: i32,
    url: *const c_char,
    shift: bool,
) -> bool {
    crate::peek::link(Page(page), unsafe { text(url) }, shift)
}

/// # Safety
/// `message` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_page_devtools(page: i32, message: *const c_char) {
    let message = unsafe { CStr::from_ptr(message) };
    if let Ok(message) = serde_json::from_slice(message.to_bytes()) {
        crate::devtools::message(Page(page), &message);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn arbalete_engine_permission_gone(prompt: u32) {
    crate::permission_prompt::gone(prompt);
}

/// # Safety
/// `ids` and `names` hold `count` NUL-terminated strings each.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arbalete_engine_extension_actions(
    window: i32,
    count: i32,
    ids: *const *const c_char,
    names: *const *const c_char,
) {
    let count = usize::try_from(count).unwrap_or_default();
    let actions = (0..count)
        .map(|i| unsafe {
            ExtensionAction {
                id: text(*ids.add(i)),
                name: text(*names.add(i)),
            }
        })
        .collect();
    crate::tabs::extension_actions_changed(Window(window), actions);
}
