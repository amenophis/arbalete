//! Requests the app makes itself, outside any page: a search engine's suggestions, GitHub's
//! searches.

use super::Context;
use cef::*;
use std::cell::RefCell;
use std::rc::Rc;

/// A GET request.
#[derive(Default)]
pub struct Fetch<'a> {
    pub url: &'a str,
    /// The Accept header, if any.
    pub accept: Option<&'a str>,
    /// Sends a profile's cookies, as a page of the site given would, and skips the cache: none
    /// sends no cookie.
    pub with_cookies: Option<(&'a Context, &'a str)>,
    /// How much of the answer is read, the rest ignored.
    pub limit: usize,
}

/// What a request answered.
pub struct Fetched {
    /// It succeeded, with HTTP's 200.
    pub ok: bool,
    pub body: Vec<u8>,
}

/// Starts a request, whose answer `done` gets: false if it could not start.
pub fn fetch(fetch: Fetch, done: impl FnOnce(Fetched) + 'static) -> bool {
    let Some(mut request) = request_create() else {
        return false;
    };
    request.set_url(Some(&CefString::from(fetch.url)));
    request.set_method(Some(&CefString::from("GET")));
    if let Some(accept) = fetch.accept {
        request.set_header_by_name(
            Some(&CefString::from("Accept")),
            Some(&CefString::from(accept)),
            1,
        );
    }
    let mut context = None;
    if let Some((profile, site)) = fetch.with_cookies {
        // So that the session's SameSite cookies go with it, as with a page of the site.
        request.set_first_party_for_cookies(Some(&CefString::from(site)));
        let flags = sys::cef_urlrequest_flags_t::UR_FLAG_ALLOW_STORED_CREDENTIALS.0
            | sys::cef_urlrequest_flags_t::UR_FLAG_SKIP_CACHE.0;
        request.set_flags(flags as i32);
        context = Some(profile.0.clone());
    }
    let mut client = FetchClient::new(
        fetch.limit,
        Rc::default(),
        Rc::new(RefCell::new(Some(Box::new(done)))),
    );
    urlrequest_create(Some(&mut request), Some(&mut client), context.as_mut()).is_some()
}

type Done = Rc<RefCell<Option<Box<dyn FnOnce(Fetched)>>>>;

wrap_urlrequest_client! {
    struct FetchClient {
        limit: usize,
        body: Rc<RefCell<Vec<u8>>>,
        done: Done,
    }

    impl UrlrequestClient {
        fn on_download_data(&self, _request: Option<&mut Urlrequest>, data: *const u8, data_length: usize) {
            if !data.is_null() {
                // SAFETY: CEF hands the chunk received, `data_length` bytes long.
                let chunk = unsafe { std::slice::from_raw_parts(data, data_length) };
                let mut body = self.body.borrow_mut();
                let room = self.limit.saturating_sub(body.len());
                body.extend_from_slice(&chunk[..chunk.len().min(room)]);
            }
        }

        fn on_request_complete(&self, request: Option<&mut Urlrequest>) {
            let ok = request.is_some_and(|request| {
                request.request_status() == UrlrequestStatus::SUCCESS
                    && request.response().is_some_and(|response| response.status() == 200)
            });
            let body = self.body.take();
            if let Some(done) = self.done.borrow_mut().take() {
                done(Fetched { ok, body });
            }
        }
    }
}
