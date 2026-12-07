//! Chromium's own pages and windows: its settings and others in tabs, shown as arb://, the
//! rest in a window, the windows it asks the user in, the browsers it opens by itself, and the
//! pages drawn nowhere.

use super::*;

/// Clears what the shown page's site keeps, through Chromium's DevTools protocol, then reloads the
/// page: its cache storage and service workers, loading it again from the network, or its
/// cookies.
pub(super) fn clear_site_data(browser: Page, data: SiteData) {
    let Some(url) = browser.url() else {
        return;
    };
    let Some(origin) = origin(&url) else { return };
    let types = match data {
        SiteData::Cache => "cache_storage,service_workers",
        SiteData::Cookies => "cookies",
    };
    browser.devtools_method(
        "Storage.clearDataForOrigin",
        &[("origin", origin), ("storageTypes", types)],
    );
    match data {
        SiteData::Cache => browser.reload_ignoring_cache(),
        SiteData::Cookies => browser.reload(),
    }
}

thread_local! {
    /// The window showing Chromium's own pages, and its page, while it is open.
    pub(super) static CHROME_PAGE: RefCell<Option<(engine::ChromeWindow, ProfileId)>> = const { RefCell::new(None) };
}

/// Chromium's own pages that open in a tab, like any page, rather than in a window of their own:
/// those the CEF Arbalete takes lets Alloy pages show (cef-builds' alloy-webui patch, which keeps
/// what their buttons do from crashing out of a Chromium window), and the internals CEF lets them
/// show already. The others, like chrome://bookmarks, need a Chromium window and crash in a tab.
const TAB_PAGES: [&str; 26] = [
    "settings",
    "extensions",
    "history",
    "downloads",
    "password-manager",
    "flags",
    "management",
    "components",
    "inspect",
    "about",
    "chrome-urls",
    "version",
    "credits",
    "gpu",
    "net-internals",
    "net-export",
    "accessibility",
    "histograms",
    "media-internals",
    "process-internals",
    "serviceworker-internals",
    "webrtc-internals",
    "indexeddb-internals",
    "blob-internals",
    "tracing",
    "system",
];

/// The scheme the user sees Chromium's pages that open in a tab under, as Arbalete's own.
const SHOWN_SCHEME: &str = "arb://";

/// Whether `url` is one of Chromium's own pages that open in a tab.
pub(super) fn is_tab_page(url: &str) -> bool {
    page_host(url, "chrome://").is_some()
}

/// The host of one of Chromium's pages that open in a tab, at `url` under `scheme`.
fn page_host<'a>(url: &'a str, scheme: &str) -> Option<&'a str> {
    let rest = url
        .get(..scheme.len())
        .filter(|start| start.eq_ignore_ascii_case(scheme))
        .map(|_| &url[scheme.len()..])?;
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    TAB_PAGES
        .iter()
        .any(|page| page.eq_ignore_ascii_case(host))
        .then_some(host)
}

/// The address the user sees for `url`: arb://settings for chrome://settings, a page that
/// opens in a tab; any other as it is. Only what shows changes: the session and the history
/// keep Chromium's.
pub(super) fn shown_url(url: &str) -> String {
    match page_host(url, "chrome://") {
        Some(_) => format!("{SHOWN_SCHEME}{}", &url["chrome://".len()..]),
        None => url.to_string(),
    }
}

/// The address to load for `url`, typed or opened by the user: chrome://settings for
/// arb://settings (shown_url); any other as it is.
pub(super) fn url_to_load(url: &str) -> String {
    match page_host(url, SHOWN_SCHEME) {
        Some(_) => format!("chrome://{}", &url[SHOWN_SCHEME.len()..]),
        None => url.to_string(),
    }
}

/// Whether a page at `page` may send the app to `url`, in a tab, Peek or a window: never to the
/// app's pages, DevTools or a page's source, and to Chromium's own pages only from one of them
/// that opens in a tab, like chrome://settings to chrome://extensions. The app's loads reach
/// every chrome:// page in the CEF it takes, which refuses them to web pages only. Spaces and
/// controls inside a scheme are dropped first, like Chromium does.
pub(super) fn page_may_open(page: &str, url: &str) -> bool {
    let url: String = url
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && !c.is_ascii_control())
        .collect();
    let scheme = url
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    match scheme.as_deref() {
        Some("chrome") => is_tab_page(page),
        Some("arb" | "devtools" | "view-source") => false,
        _ => true,
    }
}

/// Whether `url` is one of Chromium's own pages that opens in its window rather than in a tab:
/// one that tabs do not show, or any of them in an incognito window, whose profile has none.
pub(super) fn is_chrome_page(url: &str) -> bool {
    let incognito = INCOGNITO.with_borrow(|incognito| incognito.contains_key(&displayed_profile()));
    url.starts_with("chrome://") && (incognito || !is_tab_page(url))
}

/// A tab's page leaves its address, hidden or gone elsewhere: when it was the extensions page,
/// what it changed shows, as Chromium tells nothing of it.
pub(super) fn left_page(profile: ProfileId, tab: NodeId) {
    if tab_has(tab, |tab| tab.url.starts_with("chrome://extensions")) {
        extensions::page_left(profile);
    }
}

/// Whether the window of Chromium's own pages is the one in front.
pub(super) fn chrome_page_focused() -> bool {
    CHROME_PAGE.with_borrow(|page| page.as_ref().is_some_and(|(window, _)| window.is_active()))
}

/// Shows one of Chromium's own pages that tabs do not show, like its bookmarks, in a Chrome-style
/// window of its own, in the displayed Space's profile: macOS has no Chrome style in a native
/// view.
pub(super) fn open_chrome_page(url: &str) {
    // An incognito window's profile, whose web data stays in memory, has no Chrome-style page:
    // Chromium's own pages show the first profile's, as an incognito window keeps no history.
    let profile = Some(displayed_profile())
        .filter(|profile| INCOGNITO.with_borrow(|incognito| !incognito.contains_key(profile)))
        .or_else(|| STATE.with_borrow(|state| state.sidebar.profiles().first().map(|p| p.id)))
        .unwrap_or_else(displayed_profile);
    open_profile_page(url, profile);
}

/// Shows one of Chromium's own pages in `profile`: the window open loads it if it shows that
/// profile's pages, else it closes for one of that profile.
pub(super) fn open_profile_page(url: &str, profile: ProfileId) {
    hide_site_controls();
    show_overlay(false);
    if let Some((window, shown)) = CHROME_PAGE.with_borrow(Clone::clone) {
        if shown != profile {
            window.close();
        } else if let Some(page) = window.page() {
            page.load(url);
            window.activate();
            return;
        }
    }
    engine::open_chrome_window(engine::ChromeWindowOptions {
        purpose: engine::ChromeWindowPurpose::Pages(profile),
        title: "Chromium".to_string(),
        url: url.to_string(),
        context: profile_context(profile),
        size: CHROME_PAGE_SIZE,
        bounds: None,
        resizable: true,
        hidden: false,
    });
}

/// Shows the selected tab's site's settings, like Arc's All Site Settings…: Chromium's own page
/// for the site.
pub(super) fn show_site_settings() {
    let Some(origin) = selected_url().and_then(|url| origin(&url).map(str::to_string)) else {
        return;
    };
    // The origin as a query's value: its ":" and "/" encoded, like Chrome's own links to it.
    let site = origin.replace(':', "%3A").replace('/', "%2F");
    open_tab(&format!(
        "chrome://settings/content/siteDetails?site={site}"
    ));
}

/// A web page's origin: its scheme, host and port.
pub(super) fn origin(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once("://")?;
    Some(&url[..scheme.len() + 3 + site(url).len()])
}

/// The displayed Space's profile.
/// The extensions' bridge's browser, which outlives every page and window: their DevTools
/// session runs in it.
pub fn bridge_host() -> Option<Page> {
    BRIDGE.with_borrow(|bridge| *bridge)
}

/// Makes the extensions' bridge's browser: a blank page without a window, the only one the app
/// keeps for itself, as DevTools sessions run in a browser.
pub(super) fn make_bridge() {
    BRIDGE.set(engine::open_bridge());
}

/// The invisible window's size, which its sheet, like Chromium's folder picker, fits.
const HIDDEN_SIZE: Rect = Rect {
    x: 0,
    y: 0,
    width: 720,
    height: 460,
};

/// The permission window's size, which holds Chromium's prompt.
const PERMISSION_SIZE: Size = Size {
    width: 480,
    height: 280,
};

/// Opens a small Chrome-style window, `title`, on a page of an extension, `url`, in a profile, for
/// Chromium to ask the user there: it prompts only from a Chrome-style page
/// (extensions::ChromeTask).
/// `hidden`, the window is invisible: only a sheet it shows, like Chromium's folder picker, is.
pub fn open_chrome_task_window(profile: ProfileId, url: &str, title: &str, hidden: bool) {
    let main = win()
        .window
        .with_borrow(|w| w.as_ref().map(MainWindow::bounds));
    // Hidden, its sheet shows at its top, over the main window's middle.
    let bounds = main.filter(|_| hidden).map(|main| Rect {
        x: main.x + (main.width - HIDDEN_SIZE.width) / 2,
        y: main.y + main.height / 6,
        ..HIDDEN_SIZE
    });
    PERMISSION_WINDOW_HIDDEN.set(hidden);
    engine::open_chrome_window(engine::ChromeWindowOptions {
        purpose: engine::ChromeWindowPurpose::Task,
        title: title.to_string(),
        url: url.to_string(),
        context: profile_context(profile),
        size: PERMISSION_SIZE,
        bounds,
        resizable: false,
        hidden,
    });
}

/// An extension was removed: it is unpinned, and the UI shows the extensions left.
pub fn extension_removed(profile: ProfileId, id: &str) {
    let _ = update_sidebar(|sidebar| sidebar.pin_extension(profile, id, false));
}

/// Closes the window Chromium asked in, later, out of the callback that learns the answer.
pub fn close_chrome_task_window() {
    engine::post(close_permission_window);
}

fn close_permission_window() {
    if let Some(window) = PERMISSION_WINDOW.with_borrow(Clone::clone) {
        window.close();
    }
}

/// A Chrome-style window opened.
pub(crate) fn chrome_window_opened(
    purpose: engine::ChromeWindowPurpose,
    window: engine::ChromeWindow,
) {
    match purpose {
        engine::ChromeWindowPurpose::Pages(profile) => CHROME_PAGE.set(Some((window, profile))),
        engine::ChromeWindowPurpose::Task => PERMISSION_WINDOW.set(Some(window)),
    }
}

/// A Chrome-style window closed.
pub(crate) fn chrome_window_closed(purpose: engine::ChromeWindowPurpose) {
    match purpose {
        engine::ChromeWindowPurpose::Pages(profile) => {
            // Unless one of another profile's took its place already.
            CHROME_PAGE.with_borrow_mut(|page| {
                if page.as_ref().is_some_and(|(_, shown)| *shown == profile) {
                    *page = None;
                }
            });
            // What the extensions page changed shows.
            extensions::page_left(profile);
        }
        engine::ChromeWindowPurpose::Task => {
            PERMISSION_WINDOW.set(None);
            extensions::chrome_task_window_closed();
        }
    }
}

/// The size of the window showing Chromium's own pages.
const CHROME_PAGE_SIZE: Size = Size {
    width: 820,
    height: 720,
};

/// The page of the window Chromium asks in has loaded: Chromium is asked.
pub(crate) fn chrome_task_loaded(browser: Page) {
    // The window exists for sure by now: hidden, it is made invisible again.
    #[cfg(target_os = "macos")]
    if PERMISSION_WINDOW_HIDDEN.get() && browser.is_open() {
        crate::mac::hide_window(browser.native_view());
    }
    extensions::chrome_task_page_loaded(browser);
}

/// Opens the Chrome Web Store in a tab, to install extensions, like Arc.
pub(super) fn show_store() {
    hide_site_controls();
    open_tab("https://chromewebstore.google.com/category/extensions");
}

/// Closes the windows Chromium opened by itself, once an extension is installed: to say it was
/// added. Later, out of the callback that learns it.
pub fn extension_installed() {
    engine::post(close_strays);
}

/// Keeps the windows Chromium opens by itself invisible while extensions are added from the
/// Web Store, one after the other: each extension's welcome page, which opens in a tab instead.
/// Once the last is added, they close a moment later, after the extensions that open them late.
pub fn hide_strays(hide: bool) {
    if hide {
        HIDE_STRAYS.set(true);
        for stray in STRAYS.with_borrow(Clone::clone) {
            #[cfg(target_os = "macos")]
            crate::mac::hide_window(stray.native_view());
        }
    } else {
        engine::post_delayed(2000, close_strays);
    }
}

fn hide_stray(browser: Page) {
    #[cfg(target_os = "macos")]
    if HIDE_STRAYS.get() && browser.is_open() {
        crate::mac::hide_window(browser.native_view());
    }
}

fn close_strays() {
    HIDE_STRAYS.set(crate::extensions::installing_from_store());
    // An extension may have opened its welcome page there: it opens in a tab instead.
    for stray in STRAYS.take() {
        if let Some(url) = stray.url().filter(|url| url.starts_with("https://")) {
            open_tab(&url);
        }
        stray.close(true);
    }
}

/// A browser Chromium opened by itself, outside the app's windows: after an install, a full
/// Chromium window to say the extension was added. Extensions would take its tab for the active
/// one: it closes once the extension is installed. Closed sooner, while Chromium shows its
/// bubble in it, it takes the app down.
pub(crate) fn stray_opened(browser: Option<Page>) {
    OPEN_BROWSERS.set(OPEN_BROWSERS.get() + 1);
    let Some(browser) = browser else { return };
    STRAYS.with_borrow_mut(|strays| strays.push(browser));
    // Its window only comes a moment later: hidden then, and again after.
    if HIDE_STRAYS.get() {
        for delay in [0, 50, 150, 400, 1000] {
            engine::post_delayed(delay, move || hide_stray(browser));
        }
    }
}

pub(crate) fn stray_closed(browser: Option<Page>) {
    if let Some(page) = browser {
        STRAYS.with_borrow_mut(|strays| strays.retain(|&stray| stray != page));
    }
    browser_closed();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_origin_of_a_web_page() {
        assert_eq!(
            origin("https://www.example.com/a?b#c"),
            Some("https://www.example.com")
        );
        assert_eq!(
            origin("http://localhost:3000/"),
            Some("http://localhost:3000")
        );
        assert_eq!(origin("https://example.com"), Some("https://example.com"));
        assert_eq!(origin("about:blank"), None);
    }

    #[test]
    fn shows_chromium_pages_that_open_in_a_tab_as_arb_s() {
        assert_eq!(shown_url("chrome://settings"), "arb://settings");
        assert_eq!(
            shown_url("chrome://settings/content/siteDetails?site=https%3A%2F%2Fa.test"),
            "arb://settings/content/siteDetails?site=https%3A%2F%2Fa.test"
        );
        assert_eq!(
            shown_url("chrome://extensions/?id=a"),
            "arb://extensions/?id=a"
        );
        assert_eq!(shown_url("chrome://bookmarks/"), "chrome://bookmarks/");
        assert_eq!(shown_url("chrome://settingsx/"), "chrome://settingsx/");
        assert_eq!(
            shown_url("https://settings.test/"),
            "https://settings.test/"
        );
        assert_eq!(shown_url("arb://ui/"), "arb://ui/");
    }

    #[test]
    fn loads_arb_addresses_as_chromium_s() {
        assert_eq!(url_to_load("arb://settings"), "chrome://settings");
        assert_eq!(url_to_load("Arb://history/?q=a"), "chrome://history/?q=a");
        assert_eq!(url_to_load("arb://bookmarks"), "arb://bookmarks");
        assert_eq!(url_to_load("arb://ui/"), "arb://ui/");
        assert_eq!(url_to_load("https://a.test/"), "https://a.test/");
        for url in [
            "chrome://settings/help",
            "chrome://password-manager/passwords",
            "chrome://flags/#a",
        ] {
            assert_eq!(url_to_load(&shown_url(url)), url);
        }
    }

    #[test]
    fn opens_only_some_chromium_pages_in_a_tab() {
        assert!(is_tab_page("chrome://settings/privacy"));
        assert!(is_tab_page("chrome://downloads"));
        assert!(!is_tab_page("chrome://bookmarks"));
        assert!(!is_tab_page("chrome://newtab/"));
        assert!(!is_tab_page("arb://settings"));
    }

    #[test]
    fn web_pages_never_open_internal_pages() {
        let web = "https://a.test/";
        assert!(page_may_open(web, "https://b.test/"));
        assert!(page_may_open(web, "chrome-extension://abc/welcome.html"));
        assert!(page_may_open(web, "about:blank"));
        assert!(page_may_open("chrome://settings/", "chrome://extensions/"));
        assert!(page_may_open("chrome://settings/", "https://a.test/"));
        assert!(!page_may_open("chrome://bookmarks/", "chrome://settings/"));
        assert!(!page_may_open("chrome://settings/", "arb://ui/"));
        for url in [
            "chrome://settings",
            "CHROME://settings",
            " chrome://settings",
            "chr\tome://settings",
            "chrome:settings",
            "arb://settings",
            "arb://ui/",
            "devtools://devtools/bundled/inspector.html",
            "view-source:chrome://settings",
        ] {
            assert!(!page_may_open(web, url), "{url}");
        }
    }
}
