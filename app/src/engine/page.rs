//! Pages: the engine's browsers, which the app knows by an id.

use cef::*;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, LazyLock, Mutex};

/// The pages the app knows, by id: some of CEF's handlers run on other threads than the UI's.
static PAGES: LazyLock<Mutex<HashMap<i32, Browser>>> = LazyLock::new(Mutex::default);

fn pages() -> std::sync::MutexGuard<'static, HashMap<i32, Browser>> {
    PAGES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A web page: a tab's, Peek's, a popup's, the developer tools'… Its id is CEF's browser
/// identifier, unique while the app runs. Once the page has closed, what it is asked does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Page(i32);

impl Page {
    /// The page a CEF browser shows, which the app knows from now on.
    pub(super) fn of(browser: &Browser) -> Self {
        let id = browser.identifier();
        pages().entry(id).or_insert_with(|| browser.clone());
        Self(id)
    }

    /// The page closed: the engine lets its browser go.
    pub(super) fn forget(self) {
        pages().remove(&self.0);
    }

    pub fn id(self) -> i32 {
        self.0
    }

    /// Whether the page is still there, not closed.
    pub fn is_open(self) -> bool {
        self.browser()
            .is_some_and(|browser| browser.is_valid() == 1)
    }

    pub(super) fn browser(self) -> Option<Browser> {
        pages().get(&self.0).cloned()
    }

    pub(super) fn host(self) -> Option<BrowserHost> {
        self.browser()?.host()
    }

    pub(super) fn main_frame(self) -> Option<Frame> {
        self.browser()?.main_frame()
    }

    pub fn load(self, url: &str) {
        if let Some(frame) = self.main_frame() {
            frame.load_url(Some(&CefString::from(url)));
        }
    }

    /// Runs a script in the page's main frame.
    pub fn run_script(self, script: &str) {
        if let Some(frame) = self.main_frame() {
            frame.execute_java_script(Some(&CefString::from(script)), None, 0);
        }
    }

    pub fn is_loading(self) -> bool {
        self.browser()
            .is_some_and(|browser| browser.is_loading() == 1)
    }

    pub fn can_go_back(self) -> bool {
        self.browser()
            .is_some_and(|browser| browser.can_go_back() == 1)
    }

    pub fn can_go_forward(self) -> bool {
        self.browser()
            .is_some_and(|browser| browser.can_go_forward() == 1)
    }

    pub fn go_back(self) {
        if let Some(browser) = self.browser() {
            browser.go_back();
        }
    }

    pub fn go_forward(self) {
        if let Some(browser) = self.browser() {
            browser.go_forward();
        }
    }

    pub fn reload(self) {
        if let Some(browser) = self.browser() {
            browser.reload();
        }
    }

    pub fn reload_ignoring_cache(self) {
        if let Some(browser) = self.browser() {
            browser.reload_ignore_cache();
        }
    }

    pub fn stop(self) {
        if let Some(browser) = self.browser() {
            browser.stop_load();
        }
    }

    /// Closes the page: `force`d, without asking the page whether it may.
    pub fn close(self, force: bool) {
        if let Some(host) = self.host() {
            host.close_browser(force.into());
        }
    }

    /// Asks the page whether it may close, closing it if so, like a window's close button:
    /// whether it closed.
    pub fn try_close(self) -> bool {
        self.host()
            .is_some_and(|host| host.try_close_browser() == 1)
    }

    /// Gives the page the keyboard focus, or takes it away.
    pub fn focus(self, focused: bool) {
        if let Some(host) = self.host() {
            host.set_focus(focused.into());
        }
    }

    /// Tells the page whether it shows: hidden, it stops drawing.
    pub fn set_hidden(self, hidden: bool) {
        if let Some(host) = self.host() {
            host.was_hidden(hidden.into());
        }
    }

    pub fn set_muted(self, muted: bool) {
        if let Some(host) = self.host() {
            host.set_audio_muted(muted.into());
        }
    }

    /// The native view the page draws in, null without one.
    pub fn native_view(self) -> *mut c_void {
        self.host()
            .map_or(std::ptr::null_mut(), |host| host.window_handle().cast())
    }

    pub fn exit_full_screen(self) {
        if let Some(host) = self.host() {
            host.exit_fullscreen(1);
        }
    }

    /// Watches the page's DevTools messages, in JSON, until the observer drops: `on_message`
    /// gets each, and tells whether it was handled.
    pub fn observe_devtools(
        self,
        on_message: impl Fn(&[u8]) -> bool + 'static,
    ) -> Option<DevToolsObserver> {
        let mut observer = MessageObserver::new(std::rc::Rc::new(on_message));
        self.host()?
            .add_dev_tools_message_observer(Some(&mut observer))
            .map(DevToolsObserver)
    }

    /// Runs a DevTools method in the page, its parameters all strings, without its answer.
    pub fn devtools_method(self, method: &str, params: &[(&str, &str)]) {
        let (Some(host), Some(mut dictionary)) = (self.host(), dictionary_value_create()) else {
            return;
        };
        for (name, value) in params {
            dictionary.set_string(
                Some(&CefString::from(*name)),
                Some(&CefString::from(*value)),
            );
        }
        host.execute_dev_tools_method(0, Some(&CefString::from(method)), Some(&mut dictionary));
    }

    /// Sends the page's DevTools a message, in JSON: whether it was sent.
    pub fn send_devtools(self, message: &str) -> bool {
        self.host()
            .is_some_and(|host| host.send_dev_tools_message(Some(message.as_bytes())) == 1)
    }

    /// Finds `text` in the page, `forward` or back; `next` goes on from the active match rather
    /// than starting a new search. The page tells what it found (find::found).
    pub fn find(self, text: &str, forward: bool, next: bool) {
        if let Some(host) = self.host() {
            host.find(Some(&CefString::from(text)), forward.into(), 0, next.into());
        }
    }

    /// Ends the page's search: `clear` takes the active match's selection away too.
    pub fn stop_find(self, clear: bool) {
        if let Some(host) = self.host() {
            host.stop_finding(clear.into());
        }
    }

    pub fn zoom(self, zoom: crate::command::Zoom) {
        if let Some(host) = self.host() {
            host.zoom(match zoom {
                crate::command::Zoom::In => ZoomCommand::IN,
                crate::command::Zoom::Out => ZoomCommand::OUT,
                crate::command::Zoom::Reset => ZoomCommand::RESET,
            });
        }
    }

    /// The page's zoom level: 0 at its actual size, each step 20% more or less.
    pub fn zoom_level(self) -> f64 {
        self.host().map_or(0.0, |host| host.zoom_level())
    }

    /// The page's history, in order.
    pub fn history(self) -> Vec<Entry> {
        let entries = Arc::new(Mutex::new(Vec::new()));
        // It visits every entry in order, at once on the UI thread.
        if let Some(host) = self.host() {
            host.navigation_entries(Some(&mut HistoryVisitor::new(entries.clone())), 0);
        }
        entries
            .lock()
            .map(|mut entries| std::mem::take(&mut *entries))
            .unwrap_or_default()
    }

    /// The history entry the page shows.
    pub fn visible_entry(self) -> Option<Entry> {
        let entry = self.host()?.visible_navigation_entry()?;
        Some(Entry::of(&entry, true))
    }

    /// The DER encoding of the certificate of the page shown and of the ones that issued it,
    /// the page's first.
    pub fn certificate_chain(self) -> Option<Vec<Vec<u8>>> {
        let certificate = self
            .host()?
            .visible_navigation_entry()?
            .sslstatus()?
            .x509_certificate()?;
        let mut issuers: Vec<Option<BinaryValue>> =
            (0..certificate.issuer_chain_size()).map(|_| None).collect();
        certificate.derencoded_issuer_chain(Some(&mut issuers));
        let chain = std::iter::once(certificate.derencoded())
            .chain(issuers)
            .flatten()
            .map(|der| {
                let mut bytes = vec![0; der.size()];
                der.data(Some(&mut bytes), 0);
                bytes
            })
            .collect();
        Some(chain)
    }

    /// Lays the page out in a PDF at `path`, on paper `width` by `height` (in inches; 0 for the
    /// default) with the date, title, URL and page numbers in the margins, like Chrome's
    /// defaults; `done` learns whether it was written.
    pub fn print_to_pdf(
        self,
        path: &str,
        width: f64,
        height: f64,
        done: impl FnOnce(bool) + Send + 'static,
    ) {
        let Some(host) = self.host() else {
            return;
        };
        let settings = PdfPrintSettings {
            paper_width: width,
            paper_height: height,
            display_header_footer: 1,
            ..Default::default()
        };
        let done: PrintDone = Arc::new(Mutex::new(Some(Box::new(done))));
        host.print_to_pdf(
            Some(&CefString::from(path)),
            Some(&settings),
            Some(&mut PrintLaidOut::new(done)),
        );
    }

    /// Whether the page can run Chromium's command `id`.
    pub fn can_run_command(self, id: i32) -> bool {
        self.host()
            .is_some_and(|host| host.can_execute_chrome_command(id) == 1)
    }

    /// Runs Chromium's command `id` in the page.
    pub fn run_command(self, id: i32) {
        if let Some(host) = self.host() {
            host.execute_chrome_command(id, WindowOpenDisposition::CURRENT_TAB);
        }
    }

    /// Lets the page size its view, between `min` and `max`.
    pub fn auto_resize(self, min: super::Size, max: super::Size) {
        if let Some(host) = self.host() {
            host.set_auto_resize_enabled(1, Some(&(&min).into()), Some(&(&max).into()));
        }
    }
}

/// A history entry of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub url: String,
    pub title: String,
    /// The one the page shows.
    pub current: bool,
}

impl Entry {
    fn of(entry: &NavigationEntry, current: bool) -> Self {
        Self {
            url: CefString::from(&entry.url()).to_string(),
            title: CefString::from(&entry.title()).to_string(),
            current,
        }
    }
}

wrap_navigation_entry_visitor! {
    struct HistoryVisitor {
        entries: Arc<Mutex<Vec<Entry>>>,
    }

    impl NavigationEntryVisitor {
        fn visit(&self, entry: Option<&mut NavigationEntry>, current: i32, _index: i32, _total: i32) -> i32 {
            if let (Some(entry), Ok(mut entries)) = (entry, self.entries.lock()) {
                entries.push(Entry::of(entry, current == 1));
            }
            1
        }
    }
}

type PrintDone = Arc<Mutex<Option<Box<dyn FnOnce(bool) + Send>>>>;

wrap_pdf_print_callback! {
    struct PrintLaidOut {
        done: PrintDone,
    }

    impl PdfPrintCallback {
        fn on_pdf_print_finished(&self, _path: Option<&CefString>, ok: ::std::os::raw::c_int) {
            let done = self.done.lock().ok().and_then(|mut done| done.take());
            if let Some(done) = done {
                done(ok == 1);
            }
        }
    }
}

/// What watches a page's DevTools messages, as long as it lives.
pub struct DevToolsObserver(#[allow(dead_code)] Registration);

type OnMessage = std::rc::Rc<dyn Fn(&[u8]) -> bool>;

wrap_dev_tools_message_observer! {
    struct MessageObserver {
        on_message: OnMessage,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_message(&self, _browser: Option<&mut Browser>, message: Option<&[u8]>) -> i32 {
            message.is_some_and(|message| (self.on_message)(message)).into()
        }
    }
}
