//! Profiles' web data: a request context each, in its own directory.

use arbalete_core::sidebar::ProfileId;
use cef::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

thread_local! {
    /// Each profile's web data, `None` while CEF opens it (open_profile).
    static CONTEXTS: RefCell<HashMap<ProfileId, Option<RequestContext>>> = RefCell::default();
    /// The string preferences the app gave each profile, which every context of it takes.
    static PREFERENCES: RefCell<HashMap<ProfileId, Vec<(String, String)>>> = RefCell::default();
}

/// Whether a profile's web data is open: none until it is asked to open, false while it opens.
pub fn profile_open(profile: ProfileId) -> Option<bool> {
    CONTEXTS.with_borrow(|contexts| contexts.get(&profile).map(Option::is_some))
}

/// Opens a profile's web data in `dir`, which Chromium only accepts directly in the data
/// directory, then tells the app (shell::profile_opened): CEF needs it open before a page can use
/// it.
pub fn open_profile(profile: ProfileId, dir: &Path) {
    CONTEXTS.with_borrow_mut(|contexts| contexts.insert(profile, None));
    request_context_create_context(
        Some(&context_settings(dir)),
        Some(&mut ProfileContextHandler::new(profile)),
    );
}

/// Forgets a profile's web data, deleted or an incognito window's, closed.
pub fn close_profile(profile: ProfileId) {
    CONTEXTS.with_borrow_mut(|contexts| contexts.remove(&profile));
    PREFERENCES.with_borrow_mut(|preferences| preferences.remove(&profile));
}

/// Sets a string preference of a profile's web data, now if it is open and in every context of
/// it made later.
pub fn set_preference(profile: ProfileId, name: &str, text: &str) {
    PREFERENCES.with_borrow_mut(|preferences| {
        let list = preferences.entry(profile).or_default();
        list.retain(|(kept, _)| kept != name);
        list.push((name.to_string(), text.to_string()));
    });
    if let Some(Context(context)) = context(profile) {
        set_string_preference(&context, name, text);
    }
}

/// Shows a profile's pages dark, like Arc's incognito windows.
pub fn set_dark(profile: ProfileId) {
    if let Some(Context(context)) = context(profile) {
        context.set_chrome_color_scheme(ColorVariant::DARK, 0);
    }
}

/// A profile's web data, which pages open in: its storage, cookies and preferences.
#[derive(Clone)]
pub struct Context(pub(super) RequestContext);

/// A profile's open web data.
pub fn context(profile: ProfileId) -> Option<Context> {
    CONTEXTS.with_borrow(|contexts| contexts.get(&profile).cloned().flatten().map(Context))
}

/// A request context of its own for a profile's web data in `dir`, sharing its storage with the
/// profile's pages: contexts with the same cache path share it.
pub fn new_context(profile: ProfileId, dir: &Path) -> Option<Context> {
    let context = request_context_create_context(Some(&context_settings(dir)), None)?;
    let preferences = PREFERENCES.with_borrow(|preferences| preferences.get(&profile).cloned());
    for (name, text) in preferences.unwrap_or_default() {
        set_string_preference(&context, &name, &text);
    }
    Some(Context(context))
}

fn context_settings(dir: &Path) -> RequestContextSettings {
    RequestContextSettings {
        cache_path: CefString::from(dir.to_str().expect("a UTF-8 path")),
        // The app restores its tabs at launch, so it keeps the cookies without an expiry date
        // too, like Chrome when it continues where it left off: many sites keep a sign-in in one.
        persist_session_cookies: 1,
        ..Default::default()
    }
}

/// Sets a string preference of a context, telling when CEF turns it down.
fn set_string_preference(context: &RequestContext, name: &str, text: &str) -> bool {
    let Some(mut value) = value_create() else {
        return false;
    };
    value.set_string(Some(&CefString::from(text)));
    // Not empty: cef passes an empty string as none, which CEF turns down.
    let mut error = CefString::from(" ");
    let set = context.set_preference(
        Some(&CefString::from(name)),
        Some(&mut value),
        Some(&mut error),
    ) == 1;
    if !set {
        eprintln!("cannot set {name}: {error}");
    }
    set
}

impl super::Page {
    /// Sets a string preference of the page's profile's web data: whether it was.
    pub fn set_preference(self, name: &str, text: &str) -> bool {
        self.host()
            .and_then(|host| host.request_context())
            .is_some_and(|context| set_string_preference(&context, name, text))
    }
}

wrap_request_context_handler! {
    struct ProfileContextHandler {
        profile: ProfileId,
    }

    impl RequestContextHandler {
        fn on_request_context_initialized(&self, context: Option<&mut RequestContext>) {
            let Some(context) = context else { return };
            CONTEXTS.with_borrow_mut(|contexts| contexts.insert(self.profile, Some(context.clone())));
            crate::shell::profile_opened(self.profile);
        }
    }
}
