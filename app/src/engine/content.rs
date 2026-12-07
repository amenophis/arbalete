//! The web pages' client: what pages ask of the app, from requests to closing, told to the shell
//! (shell::content) in the app's own types.

use super::Page;
use crate::shell;
use arbalete_core::sidebar::{NodeId, ProfileId};
use cef::*;
use std::ffi::c_void;
use std::path::PathBuf;

/// Which client a page gets, as the shell opens it or lets a popup open.
#[derive(Clone, Debug)]
pub enum PageKind {
    /// A profile's web page: a tab's, or a Little Arbalete window's (`little`), maybe a page's
    /// popup (`popup`, its window).
    Content {
        profile: ProfileId,
        little: bool,
        popup: Option<u32>,
    },
    /// A Picture in Picture window's page, which its opener fills.
    #[cfg(target_os = "macos")]
    Picture(u32),
    /// The front end of a tab's page's developer tools.
    Inspector(NodeId),
    /// An extension's popup, which loads `url` once ready (shell::extension_popup_loaded).
    ExtensionPopup { profile: ProfileId, url: String },
    /// The password manager passwords are imported through, without a window: the import's id.
    Passwords(u32),
}

impl PageKind {
    fn make(self) -> cef::Client {
        match self {
            Self::Content {
                profile,
                little,
                popup,
            } => ContentClient::new(profile, little, popup),
            #[cfg(target_os = "macos")]
            Self::Picture(id) => PictureClient::new(id),
            Self::Inspector(tab) => super::tools::InspectorClient::new(tab),
            Self::ExtensionPopup { profile, url } => {
                super::tools::ExtensionPopupClient::new(profile, url)
            }
            Self::Passwords(id) => super::tools::PasswordsClient::new(id),
        }
    }
}

/// Opens a page in `view`, any size: its container gives it its own.
pub fn open_page(
    view: *mut c_void,
    url: &str,
    kind: PageKind,
    context: Option<&super::Context>,
) -> Option<Page> {
    // An extension's popup takes its page's own size, once it has one.
    let (width, height) = match kind {
        PageKind::ExtensionPopup { .. } => (25, 25),
        _ => (800, 600),
    };
    let info = window_in(view, width, height);
    let mut context = context.map(|context| context.0.clone());
    browser_host_create_browser_sync(
        Some(&info),
        Some(&mut kind.make()),
        Some(&CefString::from(url)),
        Some(&BrowserSettings::default()),
        None,
        context.as_mut(),
    )
    .as_ref()
    .map(Page::of)
}

/// Opens a page without a window, once its profile's web data is ready: whether it will.
pub fn open_hidden_page(url: &str, kind: PageKind, context: Option<&super::Context>) -> bool {
    let info = WindowInfo {
        windowless_rendering_enabled: 1,
        ..Default::default()
    };
    let mut context = context.map(|context| context.0.clone());
    browser_host_create_browser(
        Some(&info),
        Some(&mut kind.make()),
        Some(&CefString::from(url)),
        Some(&BrowserSettings::default()),
        None,
        context.as_mut(),
    ) == 1
}

fn window_in(view: *mut c_void, width: i32, height: i32) -> WindowInfo {
    WindowInfo {
        parent_view: view.cast(),
        bounds: cef::Rect {
            x: 0,
            y: 0,
            width,
            height,
        },
        runtime_style: RuntimeStyle::ALLOY,
        ..Default::default()
    }
}

/// How a page asks to open a link or a popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    ForegroundTab,
    BackgroundTab,
    NewWindow,
    /// A popup with `window.open` and a size, like a sign-in's.
    Popup,
    /// A Picture in Picture window, which the Document Picture-in-Picture API opens.
    Picture,
    Other,
}

impl From<WindowOpenDisposition> for Disposition {
    fn from(disposition: WindowOpenDisposition) -> Self {
        if disposition == WindowOpenDisposition::NEW_FOREGROUND_TAB {
            Self::ForegroundTab
        } else if disposition == WindowOpenDisposition::NEW_BACKGROUND_TAB {
            Self::BackgroundTab
        } else if disposition == WindowOpenDisposition::NEW_WINDOW {
            Self::NewWindow
        } else if disposition == WindowOpenDisposition::NEW_POPUP {
            Self::Popup
        } else if disposition == WindowOpenDisposition::NEW_PICTURE_IN_PICTURE {
            Self::Picture
        } else {
            Self::Other
        }
    }
}

/// A popup a page asks to open.
#[derive(Debug)]
pub struct PopupRequest {
    pub opener: Option<Page>,
    /// What the popup is known by until it is made.
    pub id: i32,
    pub url: String,
    /// The address of the frame asking.
    pub frame_url: String,
    pub disposition: Disposition,
    pub user_gesture: bool,
    /// The size it asks for, if any.
    pub size: Option<(i32, i32)>,
}

/// What becomes of a popup.
pub enum Popup {
    /// It does not open, or the shell opened its address elsewhere.
    Blocked,
    /// It opens in `view`, keeping its opener, as `kind`.
    In {
        view: *mut c_void,
        width: i32,
        height: i32,
        kind: PageKind,
    },
}

/// A site's or a proxy's request to sign in, which the user answers.
#[derive(Clone)]
pub struct Auth(AuthCallback);

impl Auth {
    /// Signs in with a user name and password, or turns the request down.
    pub fn answer(&self, credentials: Option<(&str, &str)>) {
        match credentials {
            Some((user, password)) => self.0.cont(
                Some(&CefString::from(user)),
                Some(&CefString::from(password)),
            ),
            None => self.0.cancel(),
        }
    }
}

/// What a download is at, as it goes.
#[derive(Clone, Debug, Default)]
pub struct DownloadInfo {
    /// The engine's id for it.
    pub id: u32,
    pub url: String,
    pub original_url: String,
    pub mime_type: String,
    /// Where it is saved, once known.
    pub path: PathBuf,
    pub received: i64,
    pub total: i64,
    pub speed: i64,
    pub complete: bool,
    pub canceled: bool,
    pub interrupted: bool,
}

impl DownloadInfo {
    fn of(item: &DownloadItem) -> Self {
        Self {
            id: item.id(),
            url: CefString::from(&item.url()).to_string(),
            original_url: CefString::from(&item.original_url()).to_string(),
            mime_type: CefString::from(&item.mime_type()).to_string(),
            path: PathBuf::from(CefString::from(&item.full_path()).to_string()),
            received: item.received_bytes(),
            total: item.total_bytes(),
            speed: item.current_speed(),
            complete: item.is_complete() == 1,
            canceled: item.is_canceled() == 1,
            interrupted: item.is_interrupted() == 1,
        }
    }
}

/// What cancels a download going on.
#[derive(Clone)]
pub struct DownloadControl(DownloadItemCallback);

impl DownloadControl {
    pub fn cancel(&self) {
        self.0.cancel();
    }
}

/// Where a page's menu was asked for, and on what.
#[derive(Clone, Debug, Default)]
pub struct MenuParams {
    pub link_url: String,
    /// An image's address.
    pub source_url: String,
    pub page_url: String,
    pub selection: String,
    pub image: bool,
    pub x: i32,
    pub y: i32,
}

impl MenuParams {
    fn of(params: &ContextMenuParams) -> Self {
        Self {
            link_url: CefString::from(&params.link_url()).to_string(),
            source_url: CefString::from(&params.source_url()).to_string(),
            page_url: CefString::from(&params.page_url()).to_string(),
            selection: CefString::from(&params.selection_text()).to_string(),
            image: params.media_type() == ContextMenuMediaType::IMAGE,
            x: params.xcoord(),
            y: params.ycoord(),
        }
    }
}

/// A page's menu, as it is about to show: Chromium's items, by their command id, and the app's.
pub struct Menu(MenuModel);

impl Menu {
    pub fn count(&self) -> usize {
        self.0.count()
    }

    /// The index of the item `id`, if the menu has it.
    pub fn index_of(&self, id: i32) -> Option<usize> {
        usize::try_from(self.0.index_of(id)).ok()
    }

    pub fn add_item(&self, id: i32, label: &str) {
        self.0.add_item(id, Some(&CefString::from(label)));
    }

    pub fn add_check_item(&self, id: i32, label: &str, checked: bool) {
        self.0.add_check_item(id, Some(&CefString::from(label)));
        self.0.set_checked(id, checked.into());
    }

    pub fn add_separator(&self) {
        self.0.add_separator();
    }

    pub fn insert_item_at(&self, at: usize, id: i32, label: &str) {
        self.0.insert_item_at(at, id, Some(&CefString::from(label)));
    }

    pub fn insert_separator_at(&self, at: usize) {
        self.0.insert_separator_at(at);
    }

    /// Inserts a submenu at `at`, which it gives.
    pub fn insert_submenu_at(&self, at: usize, id: i32, label: &str) -> Option<Menu> {
        self.0
            .insert_sub_menu_at(at, id, Some(&CefString::from(label)))
            .map(Menu)
    }
}

// Shows a profile's web pages.
wrap_client! {
    struct ContentClient {
        profile: ProfileId,
        // A Little Arbalete window's page, rather than a tab's.
        little: bool,
        // The Little Arbalete window of a page's popup.
        popup: Option<u32>,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            let tab = (!self.little).then_some(self.profile);
            Some(PageLifeSpan::new(tab, Some(self.profile), self.popup))
        }

        fn focus_handler(&self) -> Option<FocusHandler> {
            (!self.little).then(PageFocus::new)
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(ContentDisplay::new(self.profile))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(ContentLoad::new(self.profile))
        }

        fn find_handler(&self) -> Option<FindHandler> {
            Some(ContentFind::new())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(ContentMenu::new())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(ContentKeyboard::new())
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(ContentDownloads::new())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(ContentRequests::new(self.little))
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(super::permissions::Permissions::new())
        }
    }
}

/// The address of a frame, empty without one.
fn frame_url(frame: Option<&Frame>) -> String {
    frame
        .map(|frame| CefString::from(&frame.url()).to_string())
        .unwrap_or_default()
}

fn text(text: Option<&CefString>) -> String {
    text.map(CefString::to_string).unwrap_or_default()
}

wrap_keyboard_handler! {
    struct ContentKeyboard {}

    impl KeyboardHandler {
        fn on_pre_key_event(&self, browser: Option<&mut Browser>, event: Option<&KeyEvent>, os_event: *mut u8, _is_keyboard_shortcut: Option<&mut i32>) -> i32 {
            let (Some(browser), Some(event)) = (browser, event) else { return 0 };
            if event.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            shell::key_down(Page::of(browser), event.windows_key_code, os_event.cast()).into()
        }

        fn on_key_event(&self, _browser: Option<&mut Browser>, event: Option<&KeyEvent>, _os_event: *mut u8) -> i32 {
            if event.is_some_and(|event| event.type_ == KeyEventType::RAWKEYDOWN) {
                shell::key_left();
            }
            0
        }
    }
}

wrap_request_handler! {
    struct ContentRequests {
        // A Little Arbalete window's page, which only another app's links concern.
        little: bool,
    }

    impl RequestHandler {
        fn on_before_browse(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, request: Option<&mut Request>, user_gesture: i32, is_redirect: i32) -> i32 {
            let (Some(browser), Some(frame), Some(request)) = (browser, frame, request) else { return 0 };
            let browse = shell::Browse {
                url: CefString::from(&request.url()).to_string(),
                frame_url: frame_url(Some(frame)),
                main_frame: frame.is_main() == 1,
                user_gesture: user_gesture == 1,
                redirect: is_redirect == 1,
            };
            shell::before_browse(Page::of(browser), self.little, browse).into()
        }

        fn on_render_process_terminated(&self, browser: Option<&mut Browser>, _status: TerminationStatus, _error_code: i32, _error_string: Option<&CefString>) {
            // Once Chromium is done telling it, which a reload now would disturb.
            if let Some(browser) = browser.filter(|_| !self.little) {
                let page = Page::of(browser);
                super::post(move || shell::page_ended(page));
            }
        }

        /// On the IO thread.
        fn auth_credentials(&self, browser: Option<&mut Browser>, _origin_url: Option<&CefString>, is_proxy: i32, host: Option<&CefString>, _port: i32, realm: Option<&CefString>, _scheme: Option<&CefString>, callback: Option<&mut AuthCallback>) -> i32 {
            let (Some(browser), Some(callback)) = (browser.filter(|_| !self.little), callback) else { return 0 };
            let page = Page::of(browser);
            let (host, realm, proxy) = (text(host), text(realm), is_proxy == 1);
            let auth = Auth(callback.clone());
            super::post(move || shell::ask_auth(page, host, realm, proxy, auth));
            1
        }

        fn on_open_urlfrom_tab(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, target_url: Option<&CefString>, target_disposition: WindowOpenDisposition, user_gesture: i32) -> i32 {
            let Some(url) = target_url.map(CefString::to_string).filter(|_| user_gesture == 1 && !self.little) else { return 0 };
            shell::open_from_page(&frame_url(frame.as_deref()), url, target_disposition.into()).into()
        }
    }
}

wrap_download_handler! {
    struct ContentDownloads {}

    impl DownloadHandler {
        fn can_download(&self, _browser: Option<&mut Browser>, _url: Option<&CefString>, _request_method: Option<&CefString>) -> i32 {
            1
        }

        fn on_before_download(&self, browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, suggested_name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> i32 {
            let (Some(item), Some(callback)) = (item, callback) else { return 0 };
            let page = browser.as_deref().map(Page::of);
            let download = DownloadInfo::of(item);
            let Some((path, ask)) = shell::before_download(page, &download, &text(suggested_name)) else {
                return 0;
            };
            callback.cont(Some(&CefString::from(path.to_string_lossy().as_ref())), ask.into());
            1
        }

        fn on_download_updated(&self, _browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, callback: Option<&mut DownloadItemCallback>) {
            let Some(item) = item else { return };
            let control = callback.map(|callback| DownloadControl(callback.clone()));
            shell::download_updated(&DownloadInfo::of(item), control);
        }
    }
}

wrap_context_menu_handler! {
    struct ContentMenu {}

    impl ContextMenuHandler {
        fn on_before_context_menu(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, params: Option<&mut ContextMenuParams>, model: Option<&mut MenuModel>) {
            let (Some(params), Some(model)) = (params, model) else { return };
            shell::fill_menu(&Menu(model.clone()), &MenuParams::of(params));
        }

        fn on_context_menu_command(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, params: Option<&mut ContextMenuParams>, command_id: i32, _event_flags: EventFlags) -> i32 {
            let Some(params) = params else { return 0 };
            let page = browser.as_deref().map(Page::of);
            shell::menu_command(page, &MenuParams::of(params), command_id).into()
        }
    }
}

wrap_find_handler! {
    struct ContentFind {}

    impl FindHandler {
        /// Only the last update counts the matches with the active one.
        fn on_find_result(&self, browser: Option<&mut Browser>, _identifier: i32, count: i32, _selection_rect: Option<&cef::Rect>, active_match_ordinal: i32, final_update: i32) {
            if let Some(browser) = browser.filter(|_| final_update == 1) {
                shell::found(Page::of(browser), count, active_match_ordinal);
            }
        }
    }
}

wrap_display_handler! {
    struct ContentDisplay {
        profile: ProfileId,
    }

    impl DisplayHandler {
        fn on_address_change(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            if frame.is_none_or(|frame| frame.is_main() == 0) {
                return;
            }
            if let Some(browser) = browser {
                shell::address_changed(self.profile, Page::of(browser), text(url));
            }
        }

        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(browser) = browser {
                shell::title_changed(self.profile, Page::of(browser), text(title));
            }
        }

        fn on_favicon_urlchange(&self, browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            let Some(browser) = browser else { return };
            // Not cloned: a clone of the list CEF lends lists no string.
            let source = icon_urls.and_then(|urls| std::mem::take(urls).into_iter().next());
            shell::favicon_changed(self.profile, Page::of(browser), source);
        }

        fn on_media_access_change(&self, browser: Option<&mut Browser>, has_video_access: i32, has_audio_access: i32) {
            if let Some(browser) = browser {
                shell::media_access_changed(Page::of(browser), has_video_access == 1 || has_audio_access == 1);
            }
        }

        fn on_status_message(&self, browser: Option<&mut Browser>, value: Option<&CefString>) {
            if let Some(browser) = browser {
                shell::status_message(Page::of(browser), &text(value));
            }
        }

        fn on_fullscreen_mode_change(&self, browser: Option<&mut Browser>, fullscreen: i32) {
            shell::full_screen_changed(browser.as_deref().map(Page::of), fullscreen == 1);
        }
    }
}

wrap_load_handler! {
    struct ContentLoad {
        profile: ProfileId,
    }

    impl LoadHandler {
        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _transition_type: TransitionType) {
            let (Some(browser), Some(frame)) = (browser, frame.filter(|frame| frame.is_main() == 1)) else { return };
            shell::load_started(self.profile, Page::of(browser), &frame_url(Some(frame)));
        }

        fn on_loading_state_change(&self, browser: Option<&mut Browser>, is_loading: i32, can_go_back: i32, can_go_forward: i32) {
            let Some(browser) = browser else { return };
            let state = shell::Loading {
                loading: is_loading == 1,
                can_go_back: can_go_back == 1,
                can_go_forward: can_go_forward == 1,
            };
            shell::loading_changed(self.profile, Page::of(browser), state);
        }
    }
}

wrap_focus_handler! {
    struct PageFocus {}

    impl FocusHandler {
        fn on_got_focus(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                shell::got_focus(Page::of(browser));
            }
        }

        fn on_set_focus(&self, browser: Option<&mut Browser>, source: FocusSource) -> i32 {
            let Some(browser) = browser else { return 0 };
            shell::asks_focus(Page::of(browser), source == FocusSource::SYSTEM).into()
        }
    }
}

/// Watches a page from its making to its closing: a tab's page's (`profile`), any web page's
/// (`opener`, whose popups open in windows of their own), a popup's Little Arbalete window's
/// (`popup`), or none, for the app's own pages.
pub(crate) fn life_span(
    profile: Option<ProfileId>,
    opener: Option<ProfileId>,
    popup: Option<u32>,
) -> LifeSpanHandler {
    PageLifeSpan::new(profile, opener, popup)
}

wrap_life_span_handler! {
    struct PageLifeSpan {
        profile: Option<ProfileId>,
        opener: Option<ProfileId>,
        popup: Option<u32>,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: i32,
            popup_features: Option<&PopupFeatures>,
            window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<cef::Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            let request = PopupRequest {
                opener: browser.as_deref().map(Page::of),
                id: popup_id,
                url: text(target_url),
                frame_url: frame_url(frame.as_deref()),
                disposition: target_disposition.into(),
                user_gesture: user_gesture == 1,
                size: popup_features
                    .filter(|features| features.width_set == 1 && features.height_set == 1)
                    .map(|features| (features.width, features.height)),
            };
            let popup = shell::before_popup(self.profile, self.opener, request);
            match (popup, window_info, client) {
                (Popup::In { view, width, height, kind }, Some(info), Some(client)) => {
                    *info = window_in(view, width, height);
                    *client = Some(kind.make());
                    0
                }
                _ => 1,
            }
        }

        fn on_before_popup_aborted(&self, _browser: Option<&mut Browser>, popup_id: i32) {
            shell::popup_aborted(popup_id);
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            shell::page_created(self.profile, self.opener, self.popup, browser.as_deref().map(Page::of));
        }

        /// A page closing leaves its container, which CEF would otherwise close the window of.
        fn do_close(&self, browser: Option<&mut Browser>) -> i32 {
            let Some(browser) = browser else { return 0 };
            shell::page_closing(self.profile, Page::of(browser)).into()
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let page = browser.as_deref().map(Page::of);
            shell::page_closed(self.profile, page);
            if let Some(page) = page {
                page.forget();
            }
        }
    }
}

// A Picture in Picture window's page, which its opener fills.
#[cfg(target_os = "macos")]
wrap_client! {
    struct PictureClient {
        id: u32,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(PictureLifeSpan::new(self.id))
        }

        /// Its page asks like its opener's, like Google Meet's button to share the screen.
        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(super::permissions::Permissions::new())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(PictureDisplay::new())
        }
    }
}

#[cfg(target_os = "macos")]
wrap_display_handler! {
    struct PictureDisplay {}

    impl DisplayHandler {
        /// Its page sharing the screen shows the bar to end it, like its opener's.
        fn on_media_access_change(&self, browser: Option<&mut Browser>, _has_video_access: i32, _has_audio_access: i32) {
            if let Some(browser) = browser {
                shell::media_changed(Page::of(browser));
            }
        }
    }
}

#[cfg(target_os = "macos")]
wrap_life_span_handler! {
    struct PictureLifeSpan {
        id: u32,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            shell::picture_created(self.id, browser.as_deref().map(Page::of));
        }

        /// Its page closing, from its opener or the window's close button, closes its window,
        /// which CEF would otherwise close on its own.
        fn do_close(&self, _browser: Option<&mut Browser>) -> i32 {
            shell::picture_closing(self.id);
            1
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            shell::picture_closed();
            if let Some(browser) = browser {
                Page::of(browser).forget();
            }
        }
    }
}

impl Page {
    /// Downloads an image through the page, with its cookies and network settings, as a PNG at
    /// most `size` pixels on its largest side; `done` gets it, or none.
    pub fn download_image(
        self,
        url: &str,
        size: u32,
        done: impl FnOnce(Option<Vec<u8>>) + Send + 'static,
    ) {
        let Some(host) = self.host() else {
            return;
        };
        let done: ImageDone = std::sync::Arc::new(std::sync::Mutex::new(Some(Box::new(done))));
        host.download_image(
            Some(&CefString::from(url)),
            1,
            size,
            0,
            Some(&mut ImageDownload::new(done)),
        );
    }

    /// Downloads `url` as the page would, into the downloads (shell::before_download).
    pub fn start_download(self, url: &str) {
        if let Some(host) = self.host() {
            host.start_download(Some(&CefString::from(url)));
        }
    }

    pub fn is_full_screen(self) -> bool {
        self.host().is_some_and(|host| host.is_fullscreen() == 1)
    }

    /// Runs a script in the page's main frame as if it came from `url`.
    pub fn run_script_at(self, script: &str, url: &str) {
        if let Some(frame) = self.main_frame() {
            frame.execute_java_script(
                Some(&CefString::from(script)),
                Some(&CefString::from(url)),
                0,
            );
        }
    }

    /// The address of the page's main frame.
    pub fn url(self) -> Option<String> {
        let frame = self.main_frame()?;
        Some(CefString::from(&frame.url()).to_string())
    }
}

type ImageDone = std::sync::Arc<std::sync::Mutex<Option<Box<dyn FnOnce(Option<Vec<u8>>) + Send>>>>;

wrap_download_image_callback! {
    struct ImageDownload {
        done: ImageDone,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(&self, _image_url: Option<&CefString>, _http_status_code: i32, image: Option<&mut Image>) {
            let Some(done) = self.done.lock().ok().and_then(|mut done| done.take()) else { return };
            let image = image.filter(|image| image.is_empty() == 0);
            // Its one representation holds every pixel downloaded. CEF refuses to encode without
            // the size's out parameters.
            let (mut width, mut height) = (0, 0);
            let png = image.and_then(|image| image.as_png(1.0, 1, Some(&mut width), Some(&mut height)));
            done(png.map(|png| {
                let mut bytes = vec![0; png.size()];
                png.data(Some(&mut bytes), 0);
                bytes
            }));
        }
    }
}
