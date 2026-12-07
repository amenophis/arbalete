//! The browser process: the engine's library, its own processes, its start and its message loop.

use cef::{args::Args, *};
use std::path::{Path, PathBuf};

/// The engine's library, loaded for as long as the app runs.
pub struct Engine {
    args: Args,
    #[cfg(target_os = "macos")]
    _loader: library_loader::LibraryLoader,
}

/// Loads the engine's library.
pub fn load() -> Engine {
    #[cfg(target_os = "macos")]
    let _loader = {
        let loader = library_loader::LibraryLoader::new(&std::env::current_exe().unwrap(), false);
        assert!(loader.load());
        loader
    };
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    Engine {
        args: Args::new(),
        #[cfg(target_os = "macos")]
        _loader,
    }
}

impl Engine {
    /// Runs this process as one of the engine's own (a renderer, the GPU…) when it is one: whether
    /// it was.
    pub fn run_subprocess(&self) -> bool {
        execute_process(Some(self.args.as_main_args()), None, std::ptr::null_mut()) >= 0
    }

    /// Starts the engine on the app's data in `data_dir`, Chromium's own menus, pages and dialogs
    /// in `locale`, then runs its message loop until the app quits. `started` runs once the engine
    /// has started, before the loop.
    pub fn run(self, data_dir: &Path, locale: Option<&str>, started: impl FnOnce()) {
        // The global context, under `Default`, serves only the app's own UI: each profile's pages
        // use their own context (app/src/shell/profiles.rs).
        let settings = Settings {
            root_cache_path: CefString::from(data_dir.to_str().unwrap()),
            cache_path: CefString::from(data_dir.join("Default").to_str().unwrap()),
            // The extensions' bridge runs in a page without a window (make_bridge in
            // app/src/shell/chrome_pages.rs).
            windowless_rendering_enabled: 1,
            locale: locale.map(CefString::from).unwrap_or_default(),
            ..Default::default()
        };
        let mut app = ArbaleteApp::new(data_dir.to_path_buf());
        assert_eq!(
            initialize(
                Some(self.args.as_main_args()),
                Some(&settings),
                Some(&mut app),
                std::ptr::null_mut()
            ),
            1
        );
        started();
        run_message_loop();
        shutdown();
    }
}

/// Ends the message loop: the app quits.
pub fn quit() {
    quit_message_loop();
}

wrap_app! {
    struct ArbaleteApp {
        data_dir: PathBuf,
    }

    impl App {
        fn on_before_command_line_processing(&self, _process_type: Option<&CefString>, command_line: Option<&mut CommandLine>) {
            let Some(command_line) = command_line else { return };
            #[cfg(target_os = "macos")]
            if crate::mac::mock_keychain() {
                command_line.append_switch(Some(&CefString::from("use-mock-keychain")));
            }
            // Chromium keeps its key in Arbalete's own keychain item (mac::ensure_keychain_access).
            // A switch of amenophis/cef-codecs' CEF, from build 10.
            #[cfg(target_os = "macos")]
            command_line.append_switch_with_value(
                Some(&CefString::from("keychain-name")),
                Some(&CefString::from(crate::mac::KEYCHAIN_NAME)),
            );
            // Sites asking to sign in reach the sign-in prompt (auth_credentials): Chrome's own
            // prompt has no tab to show in.
            command_line.append_switch(Some(&CefString::from("disable-chrome-login-prompt")));
            // Sites see Arbalete next to Chromium in the client hints' brands, like Brave, and
            // Chrome's own User-Agent, which WhatsApp Web checks. A switch of
            // amenophis/cef-codecs' CEF, client hints only from build 6.
            command_line.append_switch_with_value(
                Some(&CefString::from("user-agent-brand")),
                Some(&CefString::from(concat!("Arbalete/", env!("CARGO_PKG_VERSION")))),
            );
            // Opens DevTools to the editor's debug launch (.vscode/launch.json). Development builds
            // only: the port gives full control of every profile to anything on this machine.
            if cfg!(debug_assertions)
                && let Ok(port) = std::env::var("ARBALETE_DEBUG_PORT")
            {
                command_line.append_switch_with_value(
                    Some(&CefString::from("remote-debugging-port")),
                    Some(&CefString::from(port.as_str())),
                );
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(ArbaleteBrowserProcessHandler::new(self.data_dir.clone()))
        }
    }
}

wrap_browser_process_handler! {
    struct ArbaleteBrowserProcessHandler {
        data_dir: PathBuf,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            crate::shell::engine_started(&self.data_dir);
        }

        /// Each profile keeps the source a screen sharing picked, for CEF (shell::screen_share).
        fn on_register_custom_preferences(&self, type_: PreferencesType, registrar: Option<&mut PreferenceRegistrar>) {
            if let (PreferencesType::REQUEST_CONTEXT, Some(registrar), Some(mut empty)) = (type_, registrar, value_create()) {
                empty.set_string(Some(&CefString::from("")));
                registrar.add_preference(Some(&CefString::from(crate::shell::SCREEN_SOURCE)), Some(&mut empty));
            }
        }

        fn default_client(&self) -> Option<Client> {
            Some(super::windows::StrayClient::new())
        }
    }
}
