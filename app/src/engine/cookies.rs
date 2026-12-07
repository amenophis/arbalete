//! A profile's cookies, as the cookies imported from other browsers are added to them.

use super::Context;
use arbalete_core::import::cookies::Cookie as Imported;
use cef::*;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Adds cookies to a profile's, but those it already has, the newer sign-in: false if its cookies
/// cannot be reached.
pub fn add_cookies(context: Context, cookies: Vec<Imported>) -> bool {
    let Context(context) = context;
    let Some(manager) = context.cookie_manager(None) else {
        return false;
    };
    // Visited once its storage is ready; the cookies are set once every one it has is seen, as
    // the visitor goes.
    let pending = Arc::new(Pending {
        context,
        manager: manager.clone(),
        cookies,
        existing: Mutex::default(),
    });
    manager.visit_all_cookies(Some(&mut ExistingCookies::new(pending)));
    true
}

/// Cookies waiting for the profile's own to be listed.
struct Pending {
    /// Kept until the cookies are stored: for a profile no page has opened yet, it is the only
    /// one keeping the profile's web data open.
    context: RequestContext,
    manager: CookieManager,
    cookies: Vec<Imported>,
    /// The name, domain and path of each cookie the profile has.
    existing: Mutex<HashSet<(String, String, String)>>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        let existing = std::mem::take(self.existing.get_mut().unwrap_or_else(|e| e.into_inner()));
        let failed = Arc::new(Failed(AtomicUsize::new(0)));
        for cookie in &self.cookies {
            let id = (
                cookie.name.clone(),
                cookie.host.clone(),
                cookie.path.clone(),
            );
            if existing.contains(&id) {
                continue;
            }
            let (url, cookie) = cef_cookie(cookie);
            self.manager.set_cookie(
                Some(&CefString::from(url.as_str())),
                Some(&cookie),
                Some(&mut CookieSet::new(failed.clone())),
            );
        }
        let mut flushed = Flushed::new(self.context.clone());
        self.manager.flush_store(Some(&mut flushed));
    }
}

// Keeps the profile's web data open until the cookies are written.
wrap_completion_callback! {
    struct Flushed {
        _context: RequestContext,
    }

    impl CompletionCallback {}
}

/// How many cookies CEF turned down, as a site's could be: counted once all are set.
struct Failed(AtomicUsize);

impl Drop for Failed {
    fn drop(&mut self) {
        let failed = self.0.load(Ordering::Relaxed);
        if failed > 0 {
            eprintln!("cannot import {failed} cookies");
        }
    }
}

wrap_cookie_visitor! {
    struct ExistingCookies {
        pending: Arc<Pending>,
    }

    impl CookieVisitor {
        fn visit(
            &self,
            cookie: Option<&Cookie>,
            _count: i32,
            _total: i32,
            _delete: Option<&mut i32>,
        ) -> i32 {
            if let (Some(cookie), Ok(mut existing)) = (cookie, self.pending.existing.lock()) {
                let id = (cookie.name.to_string(), cookie.domain.to_string(), cookie.path.to_string());
                existing.insert(id);
            }
            1
        }
    }
}

wrap_set_cookie_callback! {
    struct CookieSet {
        failed: Arc<Failed>,
    }

    impl SetCookieCallback {
        fn on_complete(&self, success: i32) {
            if success == 0 {
                self.failed.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// The cookie as CEF sets it, and the url it is set for: a host-only cookie has no domain, which
/// CEF takes from the url.
fn cef_cookie(cookie: &Imported) -> (String, Cookie) {
    let scheme = if cookie.secure { "https" } else { "http" };
    let host = cookie.host.trim_start_matches('.');
    let url = format!("{scheme}://{host}{}", cookie.path);
    let domain = if cookie.host.starts_with('.') {
        cookie.host.as_str()
    } else {
        ""
    };
    let cef = Cookie {
        name: CefString::from(cookie.name.as_str()),
        value: CefString::from(cookie.value.as_str()),
        domain: CefString::from(domain),
        path: CefString::from(cookie.path.as_str()),
        secure: cookie.secure.into(),
        httponly: cookie.http_only.into(),
        creation: Basetime {
            val: cookie.creation,
        },
        last_access: Basetime {
            val: cookie.last_access,
        },
        has_expires: cookie.expires.is_some().into(),
        expires: Basetime {
            val: cookie.expires.unwrap_or_default(),
        },
        same_site: match cookie.same_site {
            0 => CookieSameSite::NO_RESTRICTION,
            1 => CookieSameSite::LAX_MODE,
            2 => CookieSameSite::STRICT_MODE,
            _ => CookieSameSite::UNSPECIFIED,
        },
        priority: match cookie.priority {
            0 => CookiePriority::LOW,
            2 => CookiePriority::HIGH,
            _ => CookiePriority::MEDIUM,
        },
        ..Default::default()
    };
    (url, cef)
}
