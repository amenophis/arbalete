//! Which tabs play sound and the sidebar's media players on //chrome (decision 0014, and decision
//! 0020, section 20): the CEF build's watch of each frame's media and its keeping of the page's
//! Media Session actions, the same scripts, through the app's DevTools session in each page.

use crate::engine::{self, Page, Window};
use serde::Deserialize;
use serde_json::json;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// The binding through which a page's frames tell what they play, and the world they watch from.
const BINDING: &str = "__arbaleteSound";
const WORLD: &str = "arbalete-sound";
/// The binding through which a page tells which of its Media Session's actions the sidebar offers.
const SESSION_BINDING: &str = "__arbaleteSession";

/// The CEF build's scripts (app/src/shell/sound.rs and media.rs say what each does).
const WATCH_SOUND: &str = include_str!("../shell/watch-sound.js");
const HAND_DETACHED: &str = include_str!("../shell/hand-detached.js");
const KEEP_ACTIONS: &str = include_str!("../shell/keep-actions.js");
const RUN_ACTION: &str = include_str!("../shell/run-action.js");

/// What a frame of a page plays.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
struct FrameMedia {
    /// Its row shows the speaker.
    audible: bool,
    /// It plays content worth a player, not a short sound, a call's stream or Web Audio.
    content: bool,
    title: Option<String>,
    artist: Option<String>,
    artwork: Option<String>,
}

/// What a frame tells of its media, by the name it gives itself.
#[derive(Deserialize)]
struct Said {
    frame: String,
    #[serde(flatten)]
    media: FrameMedia,
}

/// Which of a page's Media Session's track actions the sidebar offers. Its call's, which the
/// script tells too, wait for this engine to know which pages hold a call.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
struct Session {
    previous: bool,
    next: bool,
}

/// What a page plays.
#[derive(Default)]
struct Live {
    /// By frame: its session, empty for the page's own, and the name it gives itself.
    frames: HashMap<String, FrameMedia>,
    session: Option<Session>,
    /// It played content while hidden, or as it was hidden: its tab shows a player.
    played: bool,
    hidden: bool,
}

thread_local! {
    static PAGES: RefCell<HashMap<Page, Live>> = RefCell::default();
    /// The pages whose session gets the scripts once Chromium is done: a page restored is opened,
    /// then discarded, and asks twice for the same new contents.
    static READY: RefCell<HashSet<Page>> = RefCell::default();
    /// The pages each window shows.
    static SHOWN: RefCell<HashMap<Window, Vec<Page>>> = RefCell::default();
}

/// What a tab's player shows of its page.
pub struct Player {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub artwork: Option<String>,
    pub playing: bool,
    pub previous: bool,
    pub next: bool,
}

/// Starts watching a page's sound and keeping its Media Session actions, in its documents to
/// come and its current one, once Chromium is done with it: a new page, a page whose contents
/// Chrome replaced, or whose session Chromium let go.
pub fn page_ready(page: Page) {
    if !READY.with_borrow_mut(|ready| ready.insert(page)) {
        return;
    }
    engine::post(move || {
        READY.with_borrow_mut(|ready| ready.remove(&page));
        if crate::tabs::window_of(page).is_none() {
            return;
        }
        let hidden = !is_shown(page);
        PAGES.with_borrow_mut(|pages| {
            pages.insert(
                page,
                Live {
                    hidden,
                    ..Live::default()
                },
            )
        });
        let keep = json!({ "source": KEEP_ACTIONS, "runImmediately": true });
        crate::devtools::send(page, "Page.addScriptToEvaluateOnNewDocument", keep);
        watch(page, None);
        bind_session(page);
        crate::tabs::state_changed();
    });
}

/// Watches the sound of a page's frames, or of a frame of another site (`session`), which runs
/// apart and has a session of its own: a video embedded from another site plays there.
fn watch(page: Page, session: Option<&str>) {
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
        crate::devtools::send_in(page, session, method, params);
    }
    bind(page, session);
}

/// Gives the watch's world in the frames' current documents its binding, which a new document
/// gets only so (message). The Runtime domain, which would give it to them, stays disabled, as in
/// the CEF build: bot checks look for the console calls it reads.
fn bind(page: Page, session: Option<&str>) {
    let binding = json!({ "name": BINDING, "executionContextName": WORLD });
    crate::devtools::send_in(page, session, "Runtime.addBinding", binding);
}

/// Gives the page's current documents the binding through which they tell their Media Session's
/// actions, and has them tell again: they may have set them before.
fn bind_session(page: Page) {
    let tell = json!({ "expression": "navigator.mediaSession?.__arbaleteTell?.()" });
    crate::devtools::send(
        page,
        "Runtime.addBinding",
        json!({ "name": SESSION_BINDING }),
    );
    crate::devtools::send(page, "Runtime.evaluate", tell);
}

/// Learns from a message of a page's session what one of its frames plays, which actions its
/// Media Session offers, or that frames went; watches each frame of another site as it comes.
pub fn message(page: Page, message: &serde_json::Value) {
    let session = message["sessionId"].as_str().unwrap_or_default();
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    if method == "Page.frameNavigated" {
        bind(page, Some(session).filter(|session| !session.is_empty()));
        if session.is_empty() {
            bind_session(page);
        }
    }
    let payload = || params["payload"].as_str();
    let changed = PAGES.with_borrow_mut(|pages| {
        let live = pages.get_mut(&page)?;
        let before = (live.frames.clone(), live.session.clone(), live.played);
        match method {
            "Runtime.bindingCalled" if params["name"] == BINDING => {
                let said: Said = serde_json::from_str(payload()?).ok()?;
                live.frames
                    .insert(format!("{session}/{}", said.frame), said.media);
            }
            "Runtime.bindingCalled" if params["name"] == SESSION_BINDING && session.is_empty() => {
                live.session = payload().and_then(|said| serde_json::from_str(said).ok());
            }
            "Page.frameNavigated"
                if session.is_empty() && params["frame"]["parentId"].is_null() =>
            {
                live.frames.clear();
                live.session = None;
            }
            "Target.detachedFromTarget" => {
                let gone = format!("{}/", params["sessionId"].as_str().unwrap_or_default());
                live.frames.retain(|frame, _| !frame.starts_with(&gone));
            }
            _ => return None,
        }
        // Media playing while its page is hidden keeps its player, paused too; media paused while
        // its page shows has none once the page is left.
        live.played = live.content() || (live.played && live.hidden);
        Some(before != (live.frames.clone(), live.session.clone(), live.played))
    });
    if method == "Target.attachedToTarget"
        && params["targetInfo"]["type"] == "iframe"
        && let Some(frame) = params["sessionId"].as_str()
    {
        watch(page, Some(frame));
    }
    if changed == Some(true) {
        crate::tabs::state_changed();
    }
}

impl Live {
    fn content(&self) -> bool {
        self.frames.values().any(|media| media.content)
    }
}

/// The pages `window` shows, as it lays them out: those no window shows are hidden.
pub fn showing(window: Window, pages: Vec<Page>) {
    SHOWN.with_borrow_mut(|shown| shown.insert(window, pages));
    shown_again();
}

pub fn window_closed(window: Window) {
    SHOWN.with_borrow_mut(|shown| shown.remove(&window));
    shown_again();
}

/// Whether a window shows a page.
pub fn is_shown(page: Page) -> bool {
    SHOWN.with_borrow(|shown| shown.values().any(|pages| pages.contains(&page)))
}

/// Learns which pages are hidden: a page shown again has no player. The tab model sends the
/// sidebars their state as it lays the windows out.
fn shown_again() {
    let shown: HashSet<Page> =
        SHOWN.with_borrow(|shown| shown.values().flatten().copied().collect());
    PAGES.with_borrow_mut(|pages| {
        for (page, live) in pages.iter_mut() {
            let hidden = !shown.contains(page);
            if hidden != live.hidden {
                live.hidden = hidden;
                live.played = live.content();
                if hidden {
                    crate::picture::page_hidden(*page);
                }
            }
        }
    });
}

pub fn page_closed(page: Page) {
    PAGES.with_borrow_mut(|pages| pages.remove(&page));
}

/// Whether no window shows a page.
pub fn hidden(page: Page) -> bool {
    PAGES.with_borrow(|pages| pages.get(&page).is_some_and(|live| live.hidden))
}

/// Whether a page plays sound: its tab's row shows the speaker.
pub fn audible(page: Page) -> bool {
    PAGES.with_borrow(|pages| {
        pages
            .get(&page)
            .is_some_and(|live| live.frames.values().any(|media| media.audible))
    })
}

/// What the player of a page left playing media shows, if it has one.
pub fn player(page: Page) -> Option<Player> {
    PAGES.with_borrow(|pages| {
        let live = pages.get(&page).filter(|live| live.hidden && live.played)?;
        let media = live.frames.values().find(|media| media.title.is_some());
        let session = live.session.clone().unwrap_or_default();
        Some(Player {
            title: media.and_then(|media| media.title.clone()),
            artist: media.and_then(|media| media.artist.clone()),
            artwork: media.and_then(|media| media.artwork.clone()),
            playing: live.content(),
            previous: session.previous,
            next: session.next,
        })
    })
}

/// Hides a page's player until its media plays again.
pub fn dismiss(page: Page) {
    PAGES.with_borrow_mut(|pages| {
        if let Some(live) = pages.get_mut(&page) {
            live.played = false;
        }
    });
    crate::tabs::state_changed();
}

/// Runs a Media Session action in a page, from its player: playing and pausing in each frame
/// that played, of other sites too; the tracks' in the page's own. The click on the player
/// stands for the user's gesture, which playing asks for.
pub fn run(page: Page, action: &str) {
    let sessions: HashSet<String> = PAGES.with_borrow(|pages| match action {
        "play" | "pause" => pages
            .get(&page)
            .into_iter()
            .flat_map(|live| live.frames.keys())
            .filter_map(|frame| Some(frame.split_once('/')?.0.to_string()))
            .collect(),
        _ => HashSet::from([String::new()]),
    });
    let expression = RUN_ACTION.replace("(ACTION)", &format!("({})", json!(action)));
    let params = json!({ "expression": expression, "userGesture": true });
    for session in sessions {
        let session = Some(session.as_str()).filter(|session| !session.is_empty());
        crate::devtools::send_in(page, session, "Runtime.evaluate", params.clone());
    }
}
