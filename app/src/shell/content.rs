//! What tabs' pages ask of the app: their client and its handlers, from requests to closing.

use super::*;

/// A key pressed in a page, before the page gets it: whether Arbalete takes it. Arbalete takes
/// the shortcuts it takes before the page, as their priority says (settings::Priority): the
/// others reach the page first, and the menu only when the page leaves them (key_left).
pub(crate) fn key_down(page: Page, key_code: i32, os_event: *mut std::ffi::c_void) -> bool {
    // Like Chrome's, Escape takes a page out of full screen, which Alloy leaves to the app.
    if key_code == ESCAPE && page.is_full_screen() {
        page.exit_full_screen();
        return true;
    }
    if os_event.is_null() {
        return false;
    }
    #[cfg(target_os = "macos")]
    return crate::mac::take_shortcut(os_event.cast(), shortcut_priority);
    #[cfg(not(target_os = "macos"))]
    false
}

/// The page left the key: a shortcut it was offered goes to the menu.
pub(crate) fn key_left() {
    OFFERED_SHORTCUT.take();
}

/// The Escape key's Windows key code, which CEF gives on every platform.
const ESCAPE: i32 = 0x1B;

/// How long the page has to leave a shortcut offered first before a toast says it kept it, in
/// milliseconds: it answers within a few frames.
const PAGE_KEY_ANSWER_MS: i64 = 150;

/// Like Arc's, a shortcut both the page and Arbalete take, which the page kept on a first press,
/// is told in a toast: "Press Again to Find…". `action` is its menu item's title, or none on the
/// second press, which Arbalete took.
pub fn page_offered_shortcut(action: Option<String>) {
    let offered = action.is_some();
    OFFERED_SHORTCUT.set(action);
    if offered {
        engine::post_delayed(PAGE_KEY_ANSWER_MS, press_again);
    }
}

fn press_again() {
    let Some(action) = OFFERED_SHORTCUT.take() else {
        return;
    };
    // As long as the toast shows (app/macos/Toast.swift).
    #[cfg(target_os = "macos")]
    crate::mac::wait_second_press(5.0);
    toast(json!({
        "key": "press-again",
        "text": format!("Press Again to {}", action.trim_end_matches('…')),
        "icon": "command",
    }));
}

/// Brings back a page whose renderer ended: a hidden tab's closes, to open again at its url when
/// shown, like an unloaded one; a page shown reloads, unless it ended a moment ago, as one that
/// crashes as it loads would, which the user's reload tries again.
pub(crate) fn page_ended(browser: Page) {
    let hidden = page_tab(browser).filter(|tab| {
        PAGES.with_borrow(|pages| {
            pages
                .get(tab)
                .is_some_and(|live| live.hidden_since.is_some())
        })
    });
    if let Some(tab) = hidden {
        unload_page(tab);
        return;
    }
    let (id, now) = (browser.id(), now());
    let again = LAST_CRASH
        .get()
        .is_some_and(|(last, at)| last == id && now - at < 60_000);
    LAST_CRASH.set(Some((id, now)));
    if !again {
        browser.reload();
    }
}

/// Who takes a shortcut first: the settings' choice, or its default.
fn shortcut_priority(id: &str) -> settings::Priority {
    let changed = app_settings()
        .shortcuts
        .get(id)
        .and_then(|changed| changed.priority);
    changed.unwrap_or_else(|| settings::default_priority(id))
}

/// A page about to go to an address.
pub(crate) struct Browse {
    pub url: String,
    /// The address of the frame going.
    pub frame_url: String,
    pub main_frame: bool,
    pub user_gesture: bool,
    pub redirect: bool,
}

/// Whether a page goes nowhere rather than to `browse.url`. Another app's link, even one a
/// sign-in redirects to, goes to macOS (app_links). Like Arc's, a link from a pinned tab or a
/// favorite to another site shows in Peek, the tab staying on its site. A Little Arbalete
/// window's page (`little`) only minds another app's links.
pub(crate) fn before_browse(browser: Page, little: bool, browse: Browse) -> bool {
    if leave_for_app(browser, &browse.frame_url, browse.main_frame, &browse.url) {
        return true;
    }
    if little {
        return false;
    }
    let url = browse.url;
    // A page going elsewhere no longer asks to sign in.
    if browse.main_frame {
        forget_auth(browser);
        // Nor reaches a Chromium page that crashes out of a Chromium window, from a link
        // of chrome://about or a tab saved on one.
        if url.starts_with("chrome://") && !is_tab_page(&url) {
            return true;
        }
    }
    if !browse.user_gesture || browse.redirect || !browse.main_frame {
        return false;
    }
    let Some(tab) = page_tab(browser) else {
        return false;
    };
    let anchored =
        STATE.with_borrow(|state| state.sidebar.is_pinned(tab) || state.sidebar.is_favorite(tab));
    let current = browse.frame_url;
    let elsewhere =
        origin(&current).is_some() && origin(&url).is_some() && origin(&url) != origin(&current);
    if !(anchored && elsewhere && page_may_open(&current, &url)) {
        return false;
    }
    post(Command::Peek(url));
    true
}

/// Whether a link a page opens elsewhere opened. A link clicked with ⇧ shows in Peek, one
/// clicked with ⌘ opens in a tab behind the one shown, and one clicked with ⌘⇧ in a tab shown,
/// like Arc's.
pub(crate) fn open_from_page(frame_url: &str, url: String, disposition: Disposition) -> bool {
    if !page_may_open(frame_url, &url) {
        return true;
    }
    match disposition {
        Disposition::NewWindow => post(Command::Peek(url)),
        Disposition::ForegroundTab => post(Command::Open(url)),
        Disposition::BackgroundTab => post(Command::OpenInBackground(url)),
        _ => return false,
    }
    true
}

/// Where a download is saved, and whether to ask where first: in the Downloads folder without
/// asking, under a name no file or other download has yet; the sidebars show it. None stops it.
pub(crate) fn before_download(
    browser: Option<Page>,
    download: &DownloadInfo,
    name: &str,
) -> Option<(PathBuf, bool)> {
    // The Web Store's extensions, which Chromium installs once downloaded: kept out of the
    // downloads, in a temporary folder. Another site's are ordinary downloads.
    let extension =
        download.mime_type == "application/x-chrome-extension" || name.ends_with(".crx");
    if extension && downloads::from_web_store(&download.original_url) {
        return Some((std::env::temp_dir().join(name), false));
    }
    let profile = browser
        .and_then(page_tab)
        .and_then(|tab| STATE.with_borrow(|state| state.sidebar.profile_of(tab)));
    // Save Link As… and Save Image As… ask where, from the profile's downloads folder,
    // like a profile whose downloads always ask.
    let save_as = SAVE_AS.with_borrow_mut(|urls| urls.remove(&download.original_url));
    let (dir, always_ask) = download_folder(profile);
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!("cannot create the downloads folder: {error}");
        return None;
    }
    let path = DOWNLOADS.with_borrow(|downloads| {
        downloads::unique_path(&dir, name, |path| {
            path.exists() || downloads.iter().any(|download| download.path == path)
        })
    });
    DOWNLOADS.with_borrow_mut(|list| {
        let id = downloads::next_id(list);
        let mut entry = Download::new(id, download.id, path.clone(), download.url.clone(), now());
        entry.profile = profile;
        list.push(entry);
    });
    save_downloads();
    send_downloads();
    Some((path, save_as || always_ask))
}

/// Tells the sidebars how a download goes.
pub(crate) fn download_updated(item: &DownloadInfo, control: Option<DownloadControl>) {
    let Some(id) = DOWNLOADS.with_borrow(|list| {
        list.iter()
            .find(|download| download.engine_id == Some(item.id))
            .map(|download| download.id)
    }) else {
        return;
    };
    let state = if item.complete {
        downloads::State::Complete
    } else if item.canceled {
        downloads::State::Canceled
    } else if item.interrupted {
        downloads::State::Failed
    } else {
        downloads::State::InProgress
    };
    DOWNLOAD_CALLBACKS.with_borrow_mut(|callbacks| match (state, control) {
        (downloads::State::InProgress, Some(control)) => {
            callbacks.insert(id, control);
        }
        _ => {
            callbacks.remove(&id);
        }
    });
    let (changed, finished) = DOWNLOADS.with_borrow_mut(|list| {
        let Some(download) = list.iter_mut().find(|download| download.id == id) else {
            return (false, false);
        };
        let before = download.clone();
        download.received = item.received;
        download.total = item.total.max(0);
        download.speed = item.speed;
        download.state = state;
        // Where the file is saved, which Save As… asks, elsewhere than planned maybe.
        if let Some(name) = item
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        {
            download.name = name;
            download.path = item.path.clone();
        }
        (*download != before, before.state != state)
    });
    // Only the end is saved: progress changes several times a second.
    if finished {
        save_downloads();
    }
    if changed {
        send_downloads();
    }
}

/// The items Arbalete adds to a page's menu, numbered from the first id CEF leaves to apps, like
/// Arc's: Chromium's on a link, an image or selected text, and Arc's own.
const OPEN_LINK: i32 = 26500;
const OPEN_LINK_WINDOW: i32 = OPEN_LINK + 1;
const OPEN_LINK_SPLIT: i32 = OPEN_LINK + 2;
const OPEN_LINK_LITTLE: i32 = OPEN_LINK + 3;
const OPEN_LINK_INCOGNITO: i32 = OPEN_LINK + 4;
const SAVE_LINK: i32 = OPEN_LINK + 5;
const COPY_LINK: i32 = OPEN_LINK + 6;
const OPEN_IMAGE: i32 = OPEN_LINK + 7;
const SAVE_IMAGE: i32 = OPEN_LINK + 8;
const COPY_IMAGE: i32 = OPEN_LINK + 9;
const COPY_IMAGE_ADDRESS: i32 = OPEN_LINK + 10;
const SEARCH_IMAGE: i32 = OPEN_LINK + 11;
const SEARCH_SELECTION: i32 = OPEN_LINK + 12;
const INSPECT: i32 = OPEN_LINK + 13;
const COPY_HIGHLIGHT: i32 = OPEN_LINK + 14;
const OPEN_LINK_SPACE: i32 = OPEN_LINK + 15;
const OPEN_LINK_NEW_SPACE: i32 = OPEN_LINK + 16;
/// Open Link in Space's Spaces, by their rank in the sidebar from this id.
const OPEN_LINK_IN_SPACE: i32 = OPEN_LINK + 100;
/// Chromium's Copy, which the menu has on selected text.
const CHROMIUM_COPY: i32 = 113;
/// Chromium's Print…, which prints with a preview (print.rs).
const CHROMIUM_PRINT: i32 = 131;

thread_local! {
    /// The addresses Save Link As… or Save Image As… asked to download, which ask where.
    static SAVE_AS: RefCell<HashSet<String>> = RefCell::default();
    /// The Spaces Open Link in Space listed, by rank, as the menu showed them.
    static MENU_SPACES: RefCell<Vec<SpaceId>> = RefCell::default();
}

/// Open Link in Space's submenu, after Open Link in Little Arbalete, like the sidebar's Move to:
/// the Spaces, the displayed one checked, and a new one. An incognito window reaches no other.
fn add_space_submenu(model: &engine::Menu) {
    let (spaces, displayed, incognito) = STATE.with_borrow(|state| {
        let sidebar = &state.sidebar;
        let displayed = sidebar.displayed().id;
        let spaces: Vec<_> = sidebar
            .spaces()
            .iter()
            .map(|space| (space.id, menu::space_title(space)))
            .collect();
        (spaces, displayed, sidebar.is_incognito(displayed))
    });
    if incognito {
        return;
    }
    let Some(at) = model.index_of(OPEN_LINK_LITTLE).map(|at| at + 1) else {
        return;
    };
    let label = chromium_with("Open Link in $1", &["Space"]);
    let Some(submenu) = model.insert_submenu_at(at, OPEN_LINK_SPACE, &label) else {
        return;
    };
    for (rank, (id, title)) in (OPEN_LINK_IN_SPACE..).zip(&spaces) {
        submenu.add_check_item(rank, title, *id == displayed);
    }
    submenu.add_separator();
    submenu.add_item(OPEN_LINK_NEW_SPACE, "New Space…");
    MENU_SPACES.with_borrow_mut(|listed| *listed = spaces.into_iter().map(|(id, _)| id).collect());
}

/// The search engine of the displayed Space's profile.
fn displayed_search_engine() -> SearchEngine {
    STATE.with_borrow(|state| {
        let profile = state.sidebar.displayed().profile;
        state
            .sidebar
            .profiles()
            .iter()
            .find(|p| p.id == profile)
            .map(|p| p.search_engine)
            .unwrap_or_default()
    })
}

/// A link to text in a page, a text fragment that browsers scroll to and highlight: the page's
/// address, without its own fragment, and the text, its spaces and the fragment's syntax encoded.
fn highlight_link(page: &str, text: &str) -> String {
    let base = page.split('#').next().unwrap_or(page);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let encoded = arbalete_core::search::encode(&text).replace('-', "%2D");
    format!("{base}#:~:text={encoded}")
}

/// Selected text as a menu shows it: on one line, cut after 32 characters.
fn quoted_selection(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(32) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

/// Adds what Arc offers on a link, an image or selected text above Chromium's own items, and
/// Inspect below them.
pub(crate) fn fill_menu(model: &engine::Menu, params: &MenuParams) {
    // Groups of items, separated.
    let mut groups: Vec<Vec<(i32, String)>> = Vec::new();
    let item = |id: i32, english: &str| (id, chromium(english));
    let link = !params.link_url.is_empty();
    if link {
        groups.push(vec![
            item(OPEN_LINK, "Open Link in New &Tab"),
            item(OPEN_LINK_WINDOW, "Open Link in New &Window"),
            item(OPEN_LINK_SPLIT, "Open Link in Split View"),
            (
                OPEN_LINK_LITTLE,
                chromium_with("Open Link in $1", &["Little Arbalete"]),
            ),
            item(OPEN_LINK_INCOGNITO, "Open Link in Inco&gnito Window"),
        ]);
        groups.push(vec![
            item(SAVE_LINK, "Save Lin&k As…"),
            item(COPY_LINK, "Copy Link Addr&ess"),
        ]);
    }
    if params.image {
        groups.push(vec![
            item(OPEN_IMAGE, "Open &Image in New Tab"),
            item(SAVE_IMAGE, "Sa&ve Image As…"),
            item(COPY_IMAGE, "Cop&y Image"),
            item(COPY_IMAGE_ADDRESS, "C&opy Image Address"),
            (
                SEARCH_IMAGE,
                chromium_with("Search Image with $1", &["Google"]),
            ),
        ]);
    }
    let selection = &params.selection;
    if !selection.trim().is_empty() {
        let label = chromium_with(
            "&Search $1 for “$2”",
            &[
                displayed_search_engine().name(),
                &quoted_selection(selection),
            ],
        );
        groups.push(vec![(SEARCH_SELECTION, label)]);
    }
    for group in groups.into_iter().rev() {
        if model.count() > 0 {
            model.insert_separator_at(0);
        }
        for (id, label) in group.into_iter().rev() {
            model.insert_item_at(0, id, &label);
        }
    }
    if link {
        add_space_submenu(model);
    }
    // Like Arc's, a link to the selected text after Chromium's Copy.
    if !selection.trim().is_empty() {
        let label = chromium("Copy Link to Highlight");
        match model.index_of(CHROMIUM_COPY) {
            None => model.add_item(COPY_HIGHLIGHT, &label),
            Some(copy) => model.insert_item_at(copy + 1, COPY_HIGHLIGHT, &label),
        };
    }
    if model.count() > 0 {
        model.add_separator();
    }
    model.add_item(INSPECT, &chromium("Inspect"));
}

/// Runs the item `command_id` of a page's menu: whether it was Arbalete's.
pub(crate) fn menu_command(browser: Option<Page>, params: &MenuParams, command_id: i32) -> bool {
    // The page's own developer tools, docked in it, a split's other pages' too.
    if command_id == INSPECT {
        let at = InspectorAction::InspectAt(params.x, params.y);
        if let Some(tab) = browser.and_then(page_tab) {
            show_inspector(tab, "elements", Some(at));
        }
        return true;
    }
    if command_id == CHROMIUM_PRINT {
        if let Some(browser) = browser {
            print(browser);
        }
        return true;
    }
    let link = params.link_url.clone();
    let image = params.source_url.clone();
    // A web page's link to an internal page goes nowhere, like a click on it.
    let page = &params.page_url;
    if !page_may_open(page, &link) || !page_may_open(page, &image) {
        return true;
    }
    let download = |url: String| {
        SAVE_AS.with_borrow_mut(|urls| urls.insert(url.clone()));
        if let Some(browser) = browser {
            browser.start_download(&url);
        }
    };
    match command_id {
        OPEN_LINK => perform(Action::Run(Command::OpenInBackground(link))),
        OPEN_LINK_WINDOW => open_link_in_new_window(&link),
        OPEN_LINK_SPLIT => open_in_pane(&link),
        OPEN_LINK_LITTLE => open_little(Some(link)),
        OPEN_LINK_INCOGNITO => open_incognito_window(Some(&link)),
        OPEN_LINK_NEW_SPACE => open_in_new_space(&link),
        rank if rank >= OPEN_LINK_IN_SPACE => {
            let index = usize::try_from(rank - OPEN_LINK_IN_SPACE).unwrap_or(usize::MAX);
            match MENU_SPACES.with_borrow(|spaces| spaces.get(index).copied()) {
                Some(space) => open_in_space(&link, space),
                None => return false,
            }
        }
        SAVE_LINK => download(link),
        COPY_LINK => perform(Action::CopyLink(link)),
        OPEN_IMAGE => perform(Action::Run(Command::Open(image))),
        SAVE_IMAGE => download(image),
        #[cfg(target_os = "macos")]
        COPY_IMAGE => crate::mac::copy_image(&image),
        COPY_IMAGE_ADDRESS => perform(Action::CopyLink(image)),
        SEARCH_IMAGE => {
            let url = format!(
                "https://lens.google.com/uploadbyurl?url={}",
                arbalete_core::search::encode(&image)
            );
            perform(Action::Run(Command::Open(url)));
        }
        COPY_HIGHLIGHT => {
            perform(Action::CopyLink(highlight_link(page, &params.selection)));
        }
        SEARCH_SELECTION => {
            let query = arbalete_core::search::encode(params.selection.trim());
            perform(Action::Run(Command::Open(format!(
                "{}{query}",
                displayed_search_engine().url()
            ))));
        }
        _ => return false,
    }
    true
}

/// A page's main frame went to another address.
pub(crate) fn address_changed(profile: ProfileId, browser: Page, url: String) {
    status(browser, "", true);
    if is_peek(browser) {
        return send_peek();
    }
    let Some(tab) = page_tab(browser) else {
        return little_changed(browser, |little| little.url = url);
    };
    if tab_has(tab, |tab| tab.url == url) {
        return;
    }
    left_page(profile, tab);
    update_sidebar(|sidebar| {
        if let Some(tab) = sidebar.tab_mut(tab) {
            // Another site's page has its own icon, or none: the previous page's goes
            // until it is known (favicon_changed).
            if site(&tab.url) != site(&url) {
                tab.favicon = None;
            }
            tab.url = url;
        }
    });
    pane_changed(tab);
}

pub(crate) fn title_changed(profile: ProfileId, browser: Page, title: String) {
    // An incognito window keeps no history, and its folder goes with it.
    let incognito = INCOGNITO.with_borrow(|incognito| incognito.contains_key(&profile));
    if let Some(url) = browser.url().filter(|_| !incognito) {
        NEW_TITLES.with_borrow_mut(|titles| titles.insert((profile, url), title.clone()));
        save_later();
    }
    let Some(tab) = page_tab(browser) else {
        return little_changed(browser, |little| little.title = title);
    };
    if tab_has(tab, |tab| tab.title == title) {
        return;
    }
    update_sidebar(|sidebar| {
        if let Some(tab) = sidebar.tab_mut(tab) {
            tab.title = title;
        }
    });
}

/// A page gave its icon's address, or none.
pub(crate) fn favicon_changed(profile: ProfileId, browser: Page, source: Option<String>) {
    if let Some(tab) = page_tab(browser) {
        change_favicon(profile, tab, source, browser);
    }
}

/// A page captures, or no longer, the camera or the microphone. A page capturing is never
/// suspended, and its row shows the recording dot. A page sharing its screen shows the bar to
/// end it.
pub(crate) fn media_access_changed(browser: Page, capturing: bool) {
    media_changed(browser);
    let Some(tab) = page_tab(browser) else { return };
    PAGES.with_borrow_mut(|pages| {
        if let Some(live) = pages.get_mut(&tab) {
            live.capturing = capturing;
        }
    });
    // Its row shows the recording dot, or no longer.
    send_state();
}

/// The hovered link's address, or none.
pub(crate) fn status_message(browser: Page, address: &str) {
    status(browser, &readable_address(address), false);
}

/// Like Arc's, a page going full screen, like a video, fills the screen and tells how to leave
/// it.
pub(crate) fn full_screen_changed(browser: Option<Page>, full_screen: bool) {
    if !full_screen {
        fill_with_page(false);
    } else if is_shown(browser) {
        fill_with_page(true);
        toast(json!({ "key": "fullscreen", "text": "To exit full screen, press", "keys": "⎋" }));
    }
}

/// Shows `text` at the bottom of `browser`'s page, or hides it without text (native::page_status).
fn status(browser: Page, text: &str, instant: bool) {
    crate::native::page_status(browser.native_view(), text, instant);
}

/// `address` as people read it, like Chromium's status bubble: an international host in its own
/// letters unless they mix scripts whose lookalikes pass for another site, and the characters
/// beyond ASCII decoded but invisible ones. ASCII ones, like `%20` or `%2F`, stay encoded:
/// decoded, they could change what the address means.
fn readable_address(address: &str) -> String {
    let Some(at) = address.find("://") else {
        return decoded(address);
    };
    let (scheme, rest) = address.split_at(at + 3);
    let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (user, host_port) = authority.split_at(authority.rfind('@').map_or(0, |at| at + 1));
    let (host, port) = host_port.split_at(host_port.find(':').unwrap_or(host_port.len()));
    format!(
        "{scheme}{user}{}{port}{}",
        readable_host(host),
        decoded(tail)
    )
}

/// `host` in its own letters when they are all of one script, as far as `script` tells.
fn readable_host(host: &str) -> String {
    let (unicode, valid) = idna::domain_to_unicode(host);
    let mut scripts = unicode.chars().filter_map(script);
    let first = scripts.next();
    if valid.is_err() || scripts.any(|script| Some(script) != first) {
        return host.to_owned();
    }
    unicode
}

/// A letter's script, as far as telling lookalikes apart: Latin, Greek, Cyrillic, or another.
fn script(letter: char) -> Option<u8> {
    match letter {
        'a'..='z' | 'A'..='Z' | '\u{C0}'..='\u{24F}' | '\u{1E00}'..='\u{1EFF}' => Some(0),
        '\u{370}'..='\u{3FF}' | '\u{1F00}'..='\u{1FFF}' => Some(1),
        '\u{400}'..='\u{52F}' => Some(2),
        _ if letter.is_alphabetic() => Some(3),
        _ => None,
    }
}

/// `text` with its percent-encoded characters beyond ASCII decoded, but invisible ones and bytes
/// that are no UTF-8.
fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let bytes: Vec<u8> = rest.as_bytes().chunks(3).map_while(high_byte).collect();
        if bytes.is_empty() {
            out.push('%');
            rest = &rest[1..];
            continue;
        }
        // Each byte is three characters of `run`.
        let (run, after) = rest.split_at(bytes.len() * 3);
        let mut taken = 0;
        for chunk in bytes.utf8_chunks() {
            for character in chunk.valid().chars() {
                let next = taken + character.len_utf8();
                if invisible(character) {
                    out.push_str(&run[taken * 3..next * 3]);
                } else {
                    out.push(character);
                }
                taken = next;
            }
            let next = taken + chunk.invalid().len();
            out.push_str(&run[taken * 3..next * 3]);
            taken = next;
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The byte beyond ASCII that `escape`, like `%D0`, encodes.
fn high_byte(escape: &[u8]) -> Option<u8> {
    let [b'%', high, low] = escape else {
        return None;
    };
    let byte = u8::from_str_radix(std::str::from_utf8(&[*high, *low]).ok()?, 16).ok()?;
    (byte >= 0x80).then_some(byte)
}

/// Whether `character` shows nothing, or could hide or reorder what follows it.
fn invisible(character: char) -> bool {
    character.is_whitespace()
        || character.is_control()
        || matches!(
            character,
            '\u{AD}' | '\u{61C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
        )
}

/// Whether the sidebar's tab `tab` is as `is` asks.
pub(super) fn tab_has(tab: NodeId, is: impl FnOnce(&Tab) -> bool) -> bool {
    STATE.with_borrow(|state| {
        state
            .sidebar
            .node(tab)
            .is_some_and(|node| matches!(&node.kind, NodeKind::Tab(tab) if is(tab)))
    })
}

/// Shows a tab's new icon once it is cached, downloading it first through its page's browser:
/// with the page's cookies and network settings, and no service of a third party.
fn change_favicon(profile: ProfileId, tab: NodeId, source: Option<String>, browser: Page) {
    let Some((url, shown)) = STATE.with_borrow(|state| {
        let NodeKind::Tab(tab) = &state.sidebar.node(tab)?.kind else {
            return None;
        };
        Some((tab.url.clone(), tab.favicon.clone()))
    }) else {
        return;
    };
    let missing = source
        .as_ref()
        .filter(|source| !favicon::path(&profile_dir(profile), source).exists());
    let Some(missing) = missing else {
        return set_favicon(tab, &url, source);
    };
    // Its file is missing, as for a tab moved from another profile: the same icon set again once
    // downloaded would not reload.
    if shown.as_ref() == Some(missing) {
        set_favicon(tab, &url, None);
    }
    // Once, like Chrome, though the page gives its icon again before it is cached: a second
    // answer can come after the page passed a bot check like DataDome's and set its cookie
    // back to the one that fails it, sending the page back to the check.
    if !DOWNLOADING.with_borrow_mut(|downloading| downloading.insert((tab, missing.clone()))) {
        return;
    }
    let source = missing.clone();
    browser.download_image(missing, FAVICON_SIZE, move |png| {
        favicon_downloaded(profile, tab, url, source, png)
    });
}

/// The largest side of a cached icon, in pixels: twice the sidebar's 16 pt.
const FAVICON_SIZE: u32 = 64;

thread_local! {
    /// The icons downloading, by tab.
    static DOWNLOADING: RefCell<HashSet<(NodeId, String)>> = RefCell::default();
}

/// Changes a tab's icon unless the tab has gone or moved to another page since.
fn set_favicon(tab: NodeId, url: &str, source: Option<String>) {
    update_sidebar(|sidebar| {
        if let Some(tab) = sidebar.tab_mut(tab).filter(|tab| tab.url == url) {
            tab.favicon = source;
        }
    });
}

/// Caches a tab's icon once downloaded, then shows it.
fn favicon_downloaded(
    profile: ProfileId,
    tab: NodeId,
    url: String,
    source: String,
    png: Option<Vec<u8>>,
) {
    DOWNLOADING.with_borrow_mut(|downloading| downloading.remove(&(tab, source.clone())));
    let Some(png) = png else {
        return;
    };
    // A few kilobytes: quick enough for the UI thread, which then shows the icon.
    if let Err(error) = favicon::write(&profile_dir(profile), &source, &png) {
        return eprintln!("cannot cache the favicon: {error}");
    }
    set_favicon(tab, &url, Some(source));
}

/// A page's navigation is committed: it is a visit, whether or not the page loads fully.
pub(crate) fn load_started(profile: ProfileId, browser: Page, url: &str) {
    // An Easel's live capture shows a page the user visited already.
    if is_live_capture(browser) {
        return;
    }
    update_history(profile, |history| history.visit(url, now()));
}

/// Whether a page loads, and can go back or forward.
pub(crate) struct Loading {
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

pub(crate) fn loading_changed(profile: ProfileId, browser: Page, state: Loading) {
    let loaded = !state.loading;
    if is_live_capture(browser) {
        if loaded {
            live_capture_loaded(browser);
        }
        return;
    }
    if is_peek(browser) {
        if loaded {
            ask_top_color(Some(browser));
        }
        return send_peek();
    }
    #[cfg(target_os = "macos")]
    cover_revived(Some(browser), state.loading);
    let url = browser.url().unwrap_or_default();
    if loaded && site(&url) == "github.com" {
        refresh_github_folders_soon(|sidebar, folder| sidebar.profile_of(folder) == Some(profile));
        if let Some(tab) = page_tab(browser) {
            opened_github_page(profile, tab, &url);
        }
    }
    if let Some(tab) = page_tab(browser) {
        pane_changed(tab);
        if loaded {
            extensions::store_page_loaded(tab, browser);
        }
    }
    if loaded {
        ask_top_color(Some(browser));
    }
    if !is_shown(Some(browser)) {
        return;
    }
    if loaded {
        snapshot_shown();
    }
    update_page(|page| {
        page.loading = state.loading;
        page.can_go_back = state.can_go_back;
        page.can_go_forward = state.can_go_forward;
    });
}

/// Whether a page's popup opens: only one the user asked for, by a click or a key, so a
/// page cannot open tabs or windows on its own, like a script calling `window.open` in a loop.
pub(super) fn popup_allowed(user_gesture: i32) -> bool {
    user_gesture == 1
}

/// A page got the focus. A click in a page of a split selects its tab, like Arc's Split View.
/// The focus the app gives a page does not: it comes late, and the pages of a split would take
/// turns being selected.
pub(crate) fn got_focus(browser: Page) {
    let Some(tab) = page_tab(browser) else {
        return;
    };
    #[cfg(target_os = "macos")]
    if !crate::mac::mouse_down() {
        return;
    }
    if win().shown.get() != Some(tab) && win().split.borrow().0.contains(&tab) {
        select_tab(tab);
        // Its find bar, as a command's.
        #[cfg(target_os = "macos")]
        sync_native_surfaces();
    }
}

/// Whether a page asking for the focus, from the `system` or the page, gets it the app's way. A
/// hidden page asked to come forward, like Picture in Picture's back to tab button does (the
/// ActivateContents patch, in amenophis/cef-codecs): its tab shows, in front. The app's own
/// focus only goes to shown pages.
pub(crate) fn asks_focus(browser: Page, system: bool) -> bool {
    let Some(tab) = page_tab(browser) else {
        return false;
    };
    let hidden = PAGES.with_borrow(|pages| {
        pages
            .get(&tab)
            .is_some_and(|live| live.hidden_since.is_some())
    });
    let selected = STATE.with_borrow(|state| state.sidebar.displayed().selected == Some(tab));
    if !system || !hidden || selected {
        return false;
    }
    tab_to_front(tab);
    true
}

/// What becomes of a popup a page opens: the page is a tab's (`profile`), or any web page's
/// (`opener`). A popup a page opens with `window.open` and a size, like a sign-in's, opens in a
/// Little Arbalete window, like Arc's, keeping its opener: it sends its result there and closes.
/// Others open in tabs, behind the one shown for a link clicked with ⌘, which the engine makes
/// from a tab's page too, so `window.open` returns the tab's window, like Chrome's.
pub(crate) fn before_popup(
    profile: Option<ProfileId>,
    opener: Option<ProfileId>,
    request: PopupRequest,
) -> engine::Popup {
    if request.disposition == Disposition::Picture {
        #[cfg(target_os = "macos")]
        if let Some(popup) = request
            .opener
            .and_then(|page| open_picture(page, request.id))
        {
            return popup;
        }
        return engine::Popup::Blocked;
    }
    let url = request.url;
    if !(popup_allowed(request.user_gesture.into()) && page_may_open(&request.frame_url, &url)) {
        return engine::Popup::Blocked;
    }
    #[cfg(target_os = "macos")]
    if let Some(profile) = opener
        && request.disposition == Disposition::Popup
        && !is_chrome_page(&url)
    {
        let Some((id, view)) = open_popup(request.size) else {
            return engine::Popup::Blocked;
        };
        let (width, height) = request.size.unwrap_or((800, 600));
        OPENING_POPUPS.with_borrow_mut(|popups| popups.push((request.id, id)));
        return engine::Popup::In {
            view,
            width,
            height,
            kind: engine::PageKind::Content {
                profile,
                little: true,
                popup: Some(id),
            },
        };
    }
    let behind = request.disposition == Disposition::BackgroundTab;
    // A tab's page opens a tab the engine makes, keeping its opener, in the displayed Space
    // when it is in the page's profile, which the engine makes the popup in.
    #[cfg(target_os = "macos")]
    if let Some(profile) = profile
        && !is_chrome_page(&url)
        && displayed_profile() == profile
    {
        let Some(view) = open_popup_tab(request.id, &url, behind) else {
            return engine::Popup::Blocked;
        };
        return engine::Popup::In {
            view,
            // Any size: the container gives the page its own.
            width: 800,
            height: 600,
            kind: engine::PageKind::Content {
                profile,
                little: false,
                popup: None,
            },
        };
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (profile, opener);
    if behind {
        open_background_tab(&url);
    } else {
        open_tab(&url);
    }
    engine::Popup::Blocked
}

/// A popup the engine did not make after all leaves its window.
pub(crate) fn popup_aborted(popup_id: i32) {
    let popup = OPENING_POPUPS.with_borrow_mut(|popups| {
        let at = popups.iter().position(|&(id, _)| id == popup_id)?;
        Some(popups.remove(at).1)
    });
    #[cfg(target_os = "macos")]
    if let Some(little) = popup {
        crate::native::little_closed(little);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = popup;
    #[cfg(target_os = "macos")]
    picture_aborted(popup_id);
    popup_tab_aborted(popup_id);
}

/// A page was made: a tab's (`profile`), any web page's (`opener`), a popup's Little Arbalete
/// window's (`popup`), or the app's own.
pub(crate) fn page_created(
    profile: Option<ProfileId>,
    opener: Option<ProfileId>,
    popup: Option<u32>,
    browser: Option<Page>,
) {
    OPEN_BROWSERS.set(OPEN_BROWSERS.get() + 1);
    #[cfg(target_os = "macos")]
    if let (Some(id), Some(profile), Some(browser)) = (popup, opener, browser) {
        OPENING_POPUPS.with_borrow_mut(|popups| popups.retain(|&(_, little)| little != id));
        popup_created(id, profile, browser);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (popup, opener);
    if let Some(profile) = profile {
        // A tab's page not made in page() is a popup's.
        if MAKING.get().is_none()
            && let Some(browser) = browser
        {
            popup_tab_created(profile, browser);
        }
        content_created(profile, browser);
    }
}

/// Whether a page closing leaves its container, which the engine would otherwise close the
/// window of.
pub(crate) fn page_closing(profile: Option<ProfileId>, browser: Page) -> bool {
    if profile.is_none() {
        // A Little Arbalete window's page closes its window; Peek's leaves its card.
        #[cfg(target_os = "macos")]
        {
            let replaced = REPLACED_LITTLE_PAGES.with_borrow_mut(|pages| {
                let at = pages.iter().position(|&page| page == browser.id())?;
                Some(pages.remove(at))
            });
            if replaced.is_some() && browser.is_open() {
                let view = browser.native_view() as usize;
                engine::post(move || {
                    crate::native::little_page_closed(view as *mut std::ffi::c_void)
                });
                return true;
            }
            if let Some(id) = little_of(browser) {
                engine::post(move || remove_little(id));
                return true;
            }
        }
        if live_capture_closing(browser) {
            let view = browser.native_view() as usize;
            engine::post(move || remove_live_capture(view));
            return true;
        }
        let Some((id, window)) = PEEK_CLOSING.get() else {
            return false;
        };
        if browser.id() != id {
            return false;
        }
        PEEK_CLOSING.set(None);
        engine::post(move || remove_peek(window));
        return true;
    }
    // A page closing by itself, like a popup's tab with window.close(), closes its tab, like
    // Chrome's: the app's own closes take the page from its tab first, but quitting.
    if let Some(tab) = page_tab(browser).filter(|_| !CLOSING.get()) {
        page_closed_itself(tab);
    }
    if !browser.is_open() {
        return false;
    }
    let view = browser.native_view() as usize;
    engine::post(move || remove_container(view));
    true
}

/// A page closed: a tab's (`profile`) or another.
pub(crate) fn page_closed(profile: Option<ProfileId>, browser: Option<Page>) {
    if let (Some(page), Some(_)) = (browser, profile) {
        extensions::page_closed(page.id());
    }
    browser_closed();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_popup_the_user_asked_for_opens() {
        assert!(popup_allowed(1));
        assert!(!popup_allowed(0));
    }

    #[test]
    fn links_to_selected_text_with_a_text_fragment() {
        assert_eq!(
            super::highlight_link("https://a.test/page#top", "Dia  reads-between,\n& more"),
            "https://a.test/page#:~:text=Dia%20reads%2Dbetween%2C%20%26%20more"
        );
    }

    #[test]
    fn shows_a_link_address_readable() {
        // A Cyrillic path, query and fragment, decoded.
        assert_eq!(
            readable_address(
                "https://ru.wikipedia.org/wiki/%D0%9C%D0%BE%D1%81%D0%BA%D0%B2%D0%B0?q=%D0%B0#%D0%B1"
            ),
            "https://ru.wikipedia.org/wiki/Москва?q=а#б"
        );
        // International hosts in their own letters, the user and port kept.
        assert_eq!(
            readable_address("https://u@xn--mnchen-3ya.de:8080/"),
            "https://u@münchen.de:8080/"
        );
        assert_eq!(
            readable_address("http://xn--e1afmkfd.xn--p1ai/"),
            "http://пример.рф/"
        );
        // Both, ASCII escapes kept encoded.
        assert_eq!(
            readable_address("https://xn--e1afmkfd.xn--p1ai/%D0%B0%20b%2Fc"),
            "https://пример.рф/а%20b%2Fc"
        );
        // A Cyrillic "а" in a Latin host stays in punycode.
        assert_eq!(
            readable_address("https://xn--pple-43d.com/"),
            "https://xn--pple-43d.com/"
        );
        // Bytes that are no UTF-8, and invisible characters, stay encoded.
        assert_eq!(
            readable_address("https://a.test/%D0%9C%FF%D0"),
            "https://a.test/М%FF%D0"
        );
        assert_eq!(
            readable_address("https://a.test/a%E2%80%AEb%C2%A0"),
            "https://a.test/a%E2%80%AEb%C2%A0"
        );
        assert_eq!(
            readable_address("https://a.test/100%"),
            "https://a.test/100%"
        );
        assert_eq!(readable_address("mailto:%D0%B0@a.test"), "mailto:а@a.test");
    }
}
