//! Which tabs play sound: like Arc's, their rows show a speaker after the icon, which mutes them,
//! and a tab left while it plays shows a player in the sidebar (media.rs).
//!
//! CEF tells nothing of it (Chromium's audible state stays inside), so each frame of a page
//! watches its media elements, in a world of its own, and tells whether one plays with sound:
//! those of its document, and those it plays without adding them to it, like Spotify's player
//! or a call's voices, and whether its Web Audio plays to the speakers, like a call's mix.

use super::*;

/// The binding through which a page's frames tell, and the world they watch from.
const BINDING: &str = "__arbaleteSound";
const WORLD: &str = "arbalete-sound";

/// Tells, as it changes, whether a media element of the frame plays with sound and what its
/// Media Session says it plays, from the first time one does, and that none does as the frame's
/// document goes.
const WATCH_SOUND: &str = include_str!("watch-sound.js");

/// Hands the sound's watch, in its world, each media element the page plays without adding it to
/// its document, as the related target of an event on the document, and tells it whether a
/// running audio context of the page plays to the speakers: only the page's world sees them.
const HAND_DETACHED: &str = include_str!("hand-detached.js");

/// Starts watching a tab's page's sound, in its documents to come and its current one.
pub(super) fn sound_page_created(browser: Page) {
    watch(browser, None);
}

/// Watches the sound of a page's frames, or of a frame of another site (`session`), which runs
/// apart and has a DevTools session of its own: a video embedded from another site, like
/// YouTube's, plays there.
fn watch(host: Page, session: Option<&str>) {
    // New documents run the scripts added for them only while the Page domain is enabled.
    let script = json!({ "source": WATCH_SOUND, "worldName": WORLD, "runImmediately": true });
    let hand = json!({ "source": HAND_DETACHED, "runImmediately": true });
    let attach = json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true });
    for (method, params) in [
        ("Page.enable", json!({})),
        ("Page.addScriptToEvaluateOnNewDocument", script),
        ("Page.addScriptToEvaluateOnNewDocument", hand),
        ("Target.setAutoAttach", attach),
    ] {
        send(host, session, method, params);
    }
    bind(host, session);
}

/// Gives the watch's world in the frames' current documents its binding, which a new document
/// gets only so (page_sound). The Runtime domain, which would give it to them, stays disabled:
/// with it, the page's console calls read their arguments for DevTools, which bot checks like
/// DataDome's look for, turning the page away as automated.
fn bind(host: Page, session: Option<&str>) {
    let binding = json!({ "name": BINDING, "executionContextName": WORLD });
    send(host, session, "Runtime.addBinding", binding);
}

/// Sends a page's DevTools session a message, or a session of one of its frames.
fn send(host: Page, session: Option<&str>, method: &str, params: serde_json::Value) {
    let mut message = json!({ "id": unanswered_id(), "method": method, "params": params });
    if let Some(session) = session {
        message["sessionId"] = json!(session);
    }
    host.send_devtools(&message.to_string());
}

/// Learns from a message of a page's DevTools session what one of its frames plays, or that
/// frames went: its main frame's document, whose frames play none yet, or a frame of another
/// site. Watches each frame of another site as it comes, and hands what the page tells of its
/// Media Session's actions to media.rs.
pub fn page_sound(browser: Page, message: &serde_json::Value) {
    // Frames are told apart by their session and the name each gives itself.
    let session = message["sessionId"].as_str().unwrap_or_default();
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    if method == "Page.frameNavigated" {
        bind(browser, Some(session).filter(|session| !session.is_empty()));
        if session.is_empty() {
            bind_session(browser);
        }
    }
    let told = match method {
        "Runtime.bindingCalled" if params["name"] == BINDING => {
            let Some(Said { frame, media }) = payload(params) else {
                return;
            };
            Told::Frame(format!("{session}/{frame}"), media)
        }
        "Runtime.bindingCalled" if params["name"] == SESSION_BINDING && session.is_empty() => {
            return session_told(browser, payload(params));
        }
        "Page.frameNavigated" if session.is_empty() && params["frame"]["parentId"].is_null() => {
            Told::Gone(String::new())
        }
        "Target.detachedFromTarget" => Told::Gone(format!(
            "{}/",
            params["sessionId"].as_str().unwrap_or_default()
        )),
        "Target.attachedToTarget" => {
            if params["targetInfo"]["type"] == "iframe"
                && let Some(session) = params["sessionId"].as_str()
            {
                watch(browser, Some(session));
            }
            return;
        }
        _ => return,
    };
    let page = browser.id();
    let changed = PAGES.with_borrow_mut(|pages| {
        let live = pages.values_mut().find(|live| live.browser.id() == page)?;
        let before = (live.frames.clone(), live.played);
        match told {
            Told::Frame(frame, media) => {
                live.frames.insert(frame, media);
            }
            Told::Gone(prefix) => {
                live.frames.retain(|frame, _| !frame.starts_with(&prefix));
                if prefix.is_empty() {
                    live.session = None;
                }
            }
        }
        // Media playing while its page is hidden keeps its player, paused too; media paused while
        // its page shows has none once the page is left.
        let content = live.frames.values().any(|media| media.content);
        live.played = content || (live.played && live.hidden_since.is_some());
        Some(before != (live.frames.clone(), live.played))
    });
    // Its row shows the speaker, or no longer, and its player what it plays.
    if changed == Some(true) {
        send_state();
    }
}

/// What a binding was called with.
fn payload<T: serde::de::DeserializeOwned>(params: &serde_json::Value) -> Option<T> {
    serde_json::from_str(params["payload"].as_str()?).ok()
}

/// What a frame tells of its media, by the name it gives itself.
#[derive(Deserialize)]
struct Said {
    frame: String,
    #[serde(flatten)]
    media: FrameMedia,
}

/// What a page's DevTools session tells of its sound.
enum Told {
    /// What a frame plays, by its session and its name.
    Frame(String, FrameMedia),
    /// The frames whose names start so went.
    Gone(String),
}

/// Whether a tab's page plays sound: its row shows the speaker.
pub(super) fn audible(tab: NodeId) -> bool {
    PAGES.with_borrow(|pages| {
        pages
            .get(&tab)
            .is_some_and(|live| live.frames.values().any(|media| media.audible))
    })
}
