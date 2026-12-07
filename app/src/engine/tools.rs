//! The clients of the app's own pages that show web content: a page's developer tools' front
//! end, an extension's popup, and the password manager the passwords are imported through.

use super::{Page, Size};
use crate::shell;
use arbalete_core::sidebar::{NodeId, ProfileId};
use cef::*;

/// The address of a frame, empty without one.
fn frame_url(frame: &Frame) -> String {
    CefString::from(&frame.url()).to_string()
}

fn text(text: Option<&CefString>) -> String {
    text.map(CefString::to_string).unwrap_or_default()
}

// The front end of a page's developer tools.
wrap_client! {
    pub(super) struct InspectorClient {
        tab: NodeId,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(InspectorDisplay::new(self.tab))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(InspectorLoad::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(ToolLifeSpan::new(Tool::Inspector))
        }
    }
}

wrap_display_handler! {
    struct InspectorDisplay {
        tab: NodeId,
    }

    impl DisplayHandler {
        fn on_console_message(&self, _browser: Option<&mut Browser>, _level: LogSeverity, message: Option<&CefString>, source: Option<&CefString>, _line: i32) -> i32 {
            shell::inspector_console(self.tab, &text(message), &text(source)).into()
        }
    }
}

wrap_load_handler! {
    struct InspectorLoad {}

    impl LoadHandler {
        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _transition_type: TransitionType) {
            if let (Some(browser), Some(_)) = (browser, frame.filter(|frame| frame.is_main() == 1)) {
                shell::inspector_loading(Page::of(browser));
            }
        }
    }
}

// An extension's popup, whose links open tabs.
wrap_client! {
    pub(super) struct ExtensionPopupClient {
        profile: ProfileId,
        url: String,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(ToolLifeSpan::new(Tool::ExtensionPopup))
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(ExtensionPopupDisplay::new())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(ExtensionPopupLoad::new(self.profile, self.url.clone()))
        }
    }
}

wrap_load_handler! {
    struct ExtensionPopupLoad {
        profile: ProfileId,
        url: String,
    }

    impl LoadHandler {
        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _http_status_code: i32) {
            let (Some(browser), Some(frame)) = (browser, frame.filter(|frame| frame.is_main() == 1)) else { return };
            shell::extension_popup_loaded(self.profile, Page::of(browser), &self.url, &frame_url(frame));
        }
    }
}

wrap_display_handler! {
    struct ExtensionPopupDisplay {}

    impl DisplayHandler {
        fn on_auto_resize(&self, _browser: Option<&mut Browser>, new_size: Option<&cef::Size>) -> i32 {
            if let Some(size) = new_size {
                shell::extension_popup_sized(&Size::from(size));
            }
            1
        }
    }
}

// The password manager the passwords are imported through, without a window.
wrap_client! {
    pub(super) struct PasswordsClient {
        id: u32,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(TinyRender::new())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(PasswordsLoad::new(self.id))
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(PasswordsDisplay::new())
        }
    }
}

wrap_render_handler! {
    pub(super) struct TinyRender {}

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut cef::Rect>) {
            if let Some(rect) = rect {
                *rect = cef::Rect { x: 0, y: 0, width: 1, height: 1 };
            }
        }
    }
}

wrap_load_handler! {
    struct PasswordsLoad {
        id: u32,
    }

    impl LoadHandler {
        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _http_status_code: i32) {
            let (Some(browser), Some(frame)) = (browser, frame.filter(|frame| frame.is_main() == 1)) else { return };
            shell::passwords_loaded(self.id, Page::of(browser), &frame_url(frame));
        }
    }
}

wrap_display_handler! {
    struct PasswordsDisplay {}

    impl DisplayHandler {
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(browser) = browser {
                shell::passwords_title(Page::of(browser), &text(title));
            }
        }
    }
}

/// Which of the app's pages a life span watches.
#[derive(Clone, Copy)]
enum Tool {
    Inspector,
    ExtensionPopup,
}

wrap_life_span_handler! {
    struct ToolLifeSpan {
        tool: Tool,
    }

    impl LifeSpanHandler {
        /// The front end's own windows, like its device mode's, which Chrome hosts apart, open
        /// nowhere; a popup's links open tabs.
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: i32,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            if let Tool::ExtensionPopup = self.tool {
                let page = frame.map(|frame| frame_url(frame)).unwrap_or_default();
                shell::extension_popup_opens(&page, text(target_url), target_disposition.into(), user_gesture == 1);
            }
            1
        }

        fn on_after_created(&self, _browser: Option<&mut Browser>) {
            shell::app_page_created();
        }

        /// The page closing leaves its view, which CEF would otherwise close the window of.
        fn do_close(&self, browser: Option<&mut Browser>) -> i32 {
            let Some(browser) = browser else { return 0 };
            let page = Page::of(browser);
            match self.tool {
                Tool::Inspector => shell::inspector_closing(page),
                Tool::ExtensionPopup => shell::extension_popup_closing(page),
            }
            .into()
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            shell::app_page_closed();
            if let Some(browser) = browser {
                Page::of(browser).forget();
            }
        }
    }
}
