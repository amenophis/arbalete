//! The prompt asking the user before a site uses the camera, the microphone or the like, or opens
//! another app (shell::app_links).

use super::*;

/// A site's request for permissions, waiting for the user's answer in the permission prompt.
pub(super) struct PermissionRequest {
    /// What the prompt's answer names it by.
    id: u64,
    browser: Page,
    /// The window in front as it came, which shows its prompt unless the page is a tab's.
    window: u32,
    /// The origin asking, like `https://meet.google.com/`, and its site, `meet.google.com`.
    origin: String,
    site: String,
    asks: Vec<Permission>,
    callback: PermissionCallback,
}

/// What learns the user's answer to a permission request.
enum PermissionCallback {
    /// For the camera or the microphone.
    Media(MediaRequest),
    /// For sharing the screen, a window or a tab, which the picker asks (screen_share), its sound
    /// maybe.
    Screen(MediaRequest),
    /// For anything else, Chromium's prompt.
    Prompt(PromptRequest),
    /// For another app's link: the link, the app's name, and whether its page opened only for it.
    AppLink {
        url: String,
        app: String,
        blank: bool,
    },
}

thread_local! {
    /// The origin and the prompt being answered, while Chromium learns the answer.
    static ANSWERING: RefCell<Option<(String, PromptRequest)>> = const { RefCell::new(None) };
}

/// A page asks for media: whether the app answers. Sharing the screen asks what to share, each
/// time, over the asking tab, in front: from a Picture in Picture window, like Google Meet's
/// button, the user is back on the call. The camera and the microphone ask the user, like Arc,
/// unless the profile keeps a decision.
pub(crate) fn media_requested(browser: Page, origin: String, request: MediaRequest) -> bool {
    let asks = request.asks();
    if asks.is_empty() {
        return false;
    }
    if request.screen() {
        #[cfg(target_os = "macos")]
        if let Some(tab) = owning_tab(browser) {
            back_to_tab(tab, browser);
        }
        send_share_snapshots(browser);
        ask_permission(browser, &origin, asks, PermissionCallback::Screen(request));
        return true;
    }
    // Chromium keeps no decision for media requests: the profile's content settings do, where
    // the page's permission queries read it too.
    if let Some(allow) = kept_decision(browser, &origin, &asks) {
        request.allow(allow);
        return true;
    }
    ask_permission(browser, &origin, asks, PermissionCallback::Media(request));
    true
}

/// Chromium asks for other permissions: whether the app answers.
pub(crate) fn permission_prompt(browser: Page, origin: String, request: PromptRequest) -> bool {
    let asks = request.asks();
    if asks.is_empty() {
        return false;
    }
    // Once allowed, a page's permission button, like Meet's for the camera and the microphone,
    // shows Chromium's next screen for the same request, like the one waiting for macOS's own
    // prompt: the request is decided, and accepting it again would crash.
    let follows = ANSWERING.with_borrow(|answering| {
        answering
            .as_ref()
            .is_some_and(|(answered, prompt)| *answered == origin && request.within(prompt))
    });
    if follows {
        request.answer(None);
        return true;
    }
    ask_permission(browser, &origin, asks, PermissionCallback::Prompt(request));
    true
}

/// Chromium took the prompt back, as its page navigated or closed.
pub(crate) fn permission_prompt_dismissed(prompt_id: u64) {
    PERMISSION_REQUESTS.with_borrow_mut(|requests| {
        requests.retain(|request| {
            !matches!(&request.callback, PermissionCallback::Prompt(prompt) if prompt.id() == prompt_id)
        });
    });
    surfaces_changed();
}

/// Keeps a site's request until the user answers it in the permission prompt.
fn ask_permission(
    browser: Page,
    origin: &str,
    asks: Vec<Permission>,
    callback: PermissionCallback,
) {
    let id = NEXT_PERMISSION_REQUEST.get();
    NEXT_PERMISSION_REQUEST.set(id + 1);
    let request = PermissionRequest {
        id,
        browser,
        window: FOCUSED.get(),
        origin: origin.to_string(),
        site: site(origin).to_string(),
        asks,
        callback,
    };
    PERMISSION_REQUESTS.with_borrow_mut(|requests| requests.push(request));
    surfaces_changed();
}

/// Asks the user before `browser`'s page, from `origin`, opens `url` in `app`: once at a time per
/// page, which a page asking again and again cannot pile up.
pub(super) fn ask_app_link(browser: Page, origin: &str, url: String, app: String, blank: bool) {
    let asking = PERMISSION_REQUESTS.with_borrow(|requests| {
        requests
            .iter()
            .any(|request| request.browser.id() == browser.id())
    });
    if asking {
        return;
    }
    let callback = PermissionCallback::AppLink { url, app, blank };
    ask_permission(browser, origin, Vec::new(), callback);
}

/// Gives the site the user's answer to its request `id`, from the permission prompt.
pub(super) fn answer_permission(id: u64, allow: bool) {
    let request = PERMISSION_REQUESTS.with_borrow_mut(|requests| {
        let index = requests.iter().position(|request| request.id == id)?;
        Some(requests.remove(index))
    });
    let Some(request) = request else { return };
    match request.callback {
        PermissionCallback::Media(media) => {
            keep_decision(request.browser, &request.origin, &request.asks, allow);
            media.allow(allow);
        }
        // Shared only once picked (share_screen).
        PermissionCallback::Screen(media) => media.allow(false),
        PermissionCallback::Prompt(prompt) => {
            ANSWERING.set(Some((request.origin, prompt.clone())));
            prompt.answer(Some(allow));
            ANSWERING.set(None);
        }
        PermissionCallback::AppLink { url, blank, .. } => {
            #[cfg(target_os = "macos")]
            if allow {
                crate::mac::open_in_app(&url);
            }
            if blank {
                close_blank_page(request.browser);
            }
        }
    }
    surfaces_changed();
}

/// Gives each window's picker the pictures of the tabs it offers to share, once as it opens: the
/// prompt's state, sent again and again, leaves them out.
fn send_share_snapshots(asking: Page) {
    let ids: Vec<NodeId> = screen_share::shareable_tabs(asking)
        .iter()
        .filter_map(|tab| serde_json::from_value(tab["id"].clone()).ok())
        .collect();
    let snapshots: serde_json::Map<_, _> = SNAPSHOTS.with_borrow(|snapshots| {
        ids.iter()
            .filter_map(|id| {
                let jpeg = snapshots.get(id)?;
                Some((serde_json::to_string(id).ok()?, json!(jpeg)))
            })
            .collect()
    });
    let detail = serde_json::Value::Object(snapshots).to_string();
    in_each_window(|| send_surface("permission", "arbalete:share-snapshots", &detail));
}

/// Gives the site the source the user picked to share for its request `id`, from the picker, and
/// whether with its sound; or turns the request down, without a source.
pub(super) fn share_screen(id: u64, source: Option<String>, sound: bool) {
    let request = PERMISSION_REQUESTS.with_borrow_mut(|requests| {
        let index = requests.iter().position(|request| {
            request.id == id && matches!(request.callback, PermissionCallback::Screen(..))
        })?;
        Some(requests.remove(index))
    });
    let Some(PermissionRequest {
        browser,
        site,
        callback: PermissionCallback::Screen(media),
        ..
    }) = request
    else {
        return;
    };
    let chosen = source.is_some_and(|source| screen_share::choose(browser, &site, &source));
    if chosen {
        media.share(sound);
    } else {
        media.allow(false);
    }
    surfaces_changed();
}

/// The decision the profile keeps on `origin` using all of `asks`: allowed once each is, blocked
/// once any is; none while one is undecided, or asked each time, like sharing the screen.
fn kept_decision(browser: Page, origin: &str, asks: &[Permission]) -> Option<bool> {
    let mut allowed = true;
    for ask in asks {
        let decision = browser.decision(Some(origin), *ask)?;
        if decision == Decision::Block {
            return Some(false);
        }
        allowed &= decision == Decision::Allow;
    }
    allowed.then_some(true)
}

/// Keeps the user's decision on `origin` using `asks`, where the profile keeps one.
fn keep_decision(browser: Page, origin: &str, asks: &[Permission], allow: bool) {
    let decision = if allow {
        Decision::Allow
    } else {
        Decision::Block
    };
    for ask in asks {
        browser.decide(origin, *ask, decision);
    }
}

/// Whether the window shows the picker of what to share, which the sharing bar gives way to.
pub(super) fn picker_shown() -> bool {
    PERMISSION_REQUESTS.with_borrow(|requests| {
        requests.iter().any(|request| {
            matches!(request.callback, PermissionCallback::Screen(..)) && shows_request(request)
        })
    })
}

/// Whether the window shows a request's page: its tab's, shown alone or in a split; else, a page
/// that is no tab's, like Peek's, in the window in front as the request came.
fn shows_request(request: &PermissionRequest) -> bool {
    shows_page(request.browser, request.window)
}

/// Whether the window shows `browser`'s page: its tab's, shown alone or in a split; else, a page
/// that is no tab's, like Peek's, in the window `window`.
pub(super) fn shows_page(browser: Page, window: u32) -> bool {
    match owning_tab(browser) {
        Some(tab) => win().shown.get() == Some(tab) || win().split.borrow().0.contains(&tab),
        None => win().id == window,
    }
}

/// Shows the window the first request of a page it shows in the permission prompt, at the top
/// left of the card, over the page; or hides it. The requests of closed pages go.
#[cfg(target_os = "macos")]
pub(super) fn sync_permission_prompt() {
    PERMISSION_REQUESTS.with_borrow_mut(|requests| {
        requests.retain(|request| request.browser.is_open());
    });
    let shown = PERMISSION_REQUESTS.with_borrow(|requests| {
        let request = requests.iter().find(|request| shows_request(request))?;
        if let PermissionCallback::AppLink { app, .. } = &request.callback {
            let asks = [json!({ "text": format!("Open {app}"), "symbol": "arrow.up.forward.app" })];
            let site = Some(request.site.as_str()).filter(|site| !site.is_empty());
            let site = site.unwrap_or("A page");
            return Some(json!({ "id": request.id, "site": site, "asks": asks, "app": true }));
        }
        if let PermissionCallback::Screen(media) = &request.callback {
            let sound = media.screen_sound();
            let tabs = screen_share::shareable_tabs(request.browser);
            let screen = json!({ "tabs": tabs, "sound": sound });
            return Some(
                json!({ "id": request.id, "site": request.site, "asks": [], "screen": screen }),
            );
        }
        let asks: Vec<_> = request
            .asks
            .iter()
            .map(|ask| permissions::capability(*ask))
            .map(|ask| json!({ "text": ask.asks, "symbol": ask.symbol }))
            .collect();
        Some(json!({ "id": request.id, "site": request.site, "asks": asks }))
    });
    let card = card_rect().unwrap_or_default();
    // The picker of what to share, wider, shows in the middle.
    let picker = shown
        .as_ref()
        .is_some_and(|shown| shown.get("screen").is_some());
    let width = if picker {
        SCREEN_PICKER_WIDTH.min(card.width - 2 * PERMISSION_INSET)
    } else {
        PERMISSION_WIDTH
    };
    let frame = Rect {
        x: if picker {
            card.x + (card.width - width) / 2
        } else {
            card.x + PERMISSION_INSET
        },
        y: card.y + PERMISSION_INSET,
        width,
        height: win().permission_height.get(),
    };
    let detail = shown.clone().unwrap_or_default();
    crate::native::event(
        win().id,
        "permission",
        "arbalete:permission",
        &detail.to_string(),
    );
    crate::native::surface(win().id, "permission", shown.is_some(), &frame);
}

/// The permission prompt's width, and how far inside the card's top left corner it shows.
pub(super) const PERMISSION_WIDTH: i32 = 300;
pub(super) const PERMISSION_INSET: i32 = 10;
/// The width of the picker of what to share.
const SCREEN_PICKER_WIDTH: i32 = 640;
