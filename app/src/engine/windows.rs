//! Chromium's own windows: the Chrome-style windows the app opens for Chromium's pages and
//! prompts, the browsers Chromium opens by itself, and the page drawn nowhere that the
//! extensions' DevTools sessions run in.

use super::{Context, Page, Rect, Size};
use crate::shell;
use arbalete_core::sidebar::ProfileId;
use cef::*;
use std::ffi::c_void;

/// What a Chrome-style window is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeWindowPurpose {
    /// Chromium's own pages that tabs do not show, in a profile.
    Pages(ProfileId),
    /// A page Chromium asks the user from, like an extension's permissions.
    Task,
}

/// A Chrome-style window to open.
#[derive(Clone)]
pub struct ChromeWindowOptions {
    pub purpose: ChromeWindowPurpose,
    pub title: String,
    pub url: String,
    pub context: Option<Context>,
    /// Its size, centered on the screen unless `bounds` place it.
    pub size: Size,
    pub bounds: Option<Rect>,
    /// It can be resized, maximized and minimized.
    pub resizable: bool,
    /// Invisible, without a title bar: only a sheet it shows, like Chromium's folder picker, is.
    pub hidden: bool,
}

/// An open Chrome-style window and its page.
#[derive(Clone)]
pub struct ChromeWindow {
    window: Window,
    view: BrowserView,
}

impl ChromeWindow {
    pub fn close(&self) {
        self.window.close();
    }

    pub fn is_active(&self) -> bool {
        self.window.is_active() == 1
    }

    pub fn activate(&self) {
        self.window.activate();
    }

    /// Its page, once made.
    pub fn page(&self) -> Option<Page> {
        self.view.browser().as_ref().map(Page::of)
    }

    /// The window's native handle.
    pub fn native_window(&self) -> *mut c_void {
        self.window.window_handle().cast()
    }
}

/// Opens a Chrome-style window: macOS has no Chrome style in a native view. The shell learns
/// it once open (shell::chrome_window_opened).
pub fn open_chrome_window(options: ChromeWindowOptions) {
    window_create_top_level(Some(&mut ChromeWindowDelegate::new(options)));
}

wrap_window_delegate! {
    struct ChromeWindowDelegate {
        options: ChromeWindowOptions,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> cef::Size {
            (&self.options.size).into()
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let options = &self.options;
            let window = window.expect("window").clone();
            window.set_title(Some(&CefString::from(options.title.as_str())));
            window.set_to_fill_layout();
            let mut context = options.context.as_ref().map(|context| context.0.clone());
            let view = browser_view_create(
                Some(&mut ChromeWindowClient::new(options.purpose)),
                Some(&CefString::from(options.url.as_str())),
                Some(&BrowserSettings::default()),
                None,
                context.as_mut(),
                Some(&mut ChromeViewDelegate::new()),
            )
            .expect("Chrome-style view");
            window.add_child_view(Some(&mut View::from(&view)));
            match &options.bounds {
                Some(bounds) => window.set_bounds(Some(&bounds.into())),
                None => window.center_window(Some(&(&options.size).into())),
            }
            let window = ChromeWindow { window, view };
            // Made invisible before it shows, then again once shown, in case showing undid it.
            #[cfg(target_os = "macos")]
            if options.hidden {
                crate::mac::hide_window(window.native_window());
            }
            window.window.show();
            #[cfg(target_os = "macos")]
            if options.hidden {
                crate::mac::hide_window(window.native_window());
            }
            shell::chrome_window_opened(options.purpose, window);
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            shell::chrome_window_closed(self.options.purpose);
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 { 1 }
        fn with_standard_window_buttons(&self, _window: Option<&mut Window>) -> i32 { 1 }
        fn can_minimize(&self, _window: Option<&mut Window>) -> i32 { self.options.resizable.into() }
        fn can_maximize(&self, _window: Option<&mut Window>) -> i32 { self.options.resizable.into() }
        fn can_resize(&self, _window: Option<&mut Window>) -> i32 { self.options.resizable.into() }
        // Hidden, it has no title bar to show.
        fn is_frameless(&self, _window: Option<&mut Window>) -> i32 { self.options.hidden.into() }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
    }
}

// A Chrome-style window's page: a task's tells once loaded.
wrap_client! {
    struct ChromeWindowClient {
        purpose: ChromeWindowPurpose,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(super::life_span(None, None, None))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            (self.purpose == ChromeWindowPurpose::Task).then(TaskLoad::new)
        }
    }
}

wrap_load_handler! {
    struct TaskLoad {}

    impl LoadHandler {
        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _http_status_code: i32) {
            if let (Some(browser), true) = (browser, frame.is_some_and(|frame| frame.is_main() == 1)) {
                shell::chrome_task_loaded(Page::of(browser));
            }
        }
    }
}

// A Chrome-style page, without Chromium's toolbar.
wrap_browser_view_delegate! {
    struct ChromeViewDelegate {}

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }

        fn chrome_toolbar_type(&self, _browser_view: Option<&mut BrowserView>) -> ChromeToolbarType {
            ChromeToolbarType::NONE
        }
    }
}

// The browsers Chromium opens by itself, outside the app's windows (shell::stray_opened).
wrap_client! {
    pub(super) struct StrayClient {}

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(StrayLifeSpan::new())
        }
    }
}

wrap_life_span_handler! {
    struct StrayLifeSpan {}

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            shell::stray_opened(browser.as_deref().map(Page::of));
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let page = browser.as_deref().map(Page::of);
            shell::stray_closed(page);
            if let Some(page) = page {
                page.forget();
            }
        }
    }
}

/// Opens the page drawn nowhere, on about:blank, which outlives every page and window: the
/// extensions' DevTools sessions run in it.
pub fn open_bridge() -> Option<Page> {
    let info = WindowInfo {
        windowless_rendering_enabled: 1,
        ..Default::default()
    };
    browser_host_create_browser_sync(
        Some(&info),
        Some(&mut BridgeClient::new()),
        Some(&CefString::from("about:blank")),
        Some(&BrowserSettings::default()),
        None,
        None,
    )
    .as_ref()
    .map(Page::of)
}

wrap_client! {
    struct BridgeClient {}

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(super::tools::TinyRender::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(super::life_span(None, None, None))
        }
    }
}
