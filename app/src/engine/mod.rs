//! The web engine, CEF today: the only code that names `cef` (decision 0020, section 9).
//!
//! The `cef` crate's default callbacks return 0, which means "no" or "cancel": every callback the
//! app relies on is implemented explicitly.

use cef::{ImplTask, Task, WrapTask, rc::Rc as _, wrap_task};
use std::sync::{Arc, Mutex};

mod content;
mod cookies;
mod extensions;
mod net;
mod page;
mod permissions;
mod process;
mod profiles;
mod tools;
mod windows;

use content::life_span;
pub use content::{
    Auth, Disposition, DownloadControl, DownloadInfo, Menu, MenuParams, PageKind, Popup,
    PopupRequest, open_hidden_page, open_page,
};
pub use cookies::add_cookies;
pub use extensions::{install_silently, installs_silently};
pub use net::{Fetch, fetch};
pub use page::{DevToolsObserver, Page};
pub use permissions::{Decision, MediaRequest, Permission, PromptRequest};
pub use process::{load, quit};
pub use profiles::{Context, context, new_context};
pub use profiles::{close_profile, open_profile, profile_open, set_dark, set_preference};
pub use windows::{
    ChromeWindow, ChromeWindowOptions, ChromeWindowPurpose, open_bridge, open_chrome_window,
};

/// The protocols the engine needs the app's NSApplication subclass to adopt (mac.rs).
#[cfg(target_os = "macos")]
pub use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};

/// A rectangle in a window, in points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl From<&Rect> for cef::Rect {
    fn from(rect: &Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

impl From<&cef::Rect> for Rect {
    fn from(rect: &cef::Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

impl From<&cef::Size> for Size {
    fn from(size: &cef::Size) -> Self {
        Self {
            width: size.width,
            height: size.height,
        }
    }
}

impl From<&Size> for cef::Size {
    fn from(size: &Size) -> Self {
        Self {
            width: size.width,
            height: size.height,
        }
    }
}

/// The version of Chromium the engine embeds, like 140.0.7339.80.
pub fn chromium_version() -> String {
    use cef::sys::{
        CHROME_VERSION_BUILD, CHROME_VERSION_MAJOR, CHROME_VERSION_MINOR, CHROME_VERSION_PATCH,
    };
    format!(
        "{CHROME_VERSION_MAJOR}.{CHROME_VERSION_MINOR}.{CHROME_VERSION_BUILD}.{CHROME_VERSION_PATCH}"
    )
}

/// Runs `task` on the UI thread, once the current work is done.
pub fn post(task: impl FnOnce() + Send + 'static) {
    cef::post_task(cef::ThreadId::UI, Some(&mut Closure::of(task)));
}

/// Runs `task` on the UI thread in `ms` milliseconds.
pub fn post_delayed(ms: i64, task: impl FnOnce() + Send + 'static) {
    cef::post_delayed_task(cef::ThreadId::UI, Some(&mut Closure::of(task)), ms);
}

type Job = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

wrap_task! {
    struct Closure {
        job: Job,
    }

    impl Task {
        fn execute(&self) {
            let job = self.job.lock().ok().and_then(|mut job| job.take());
            if let Some(job) = job {
                job();
            }
        }
    }
}

impl Closure {
    fn of(task: impl FnOnce() + Send + 'static) -> Task {
        Self::new(Arc::new(Mutex::new(Some(Box::new(task)))))
    }
}
