//! Easels and captures on //chrome (decisions 0009 and 0020, step 4), as in the CEF build
//! (app/src/shell/easels.rs, capture.rs). An Easel is a tab at an Easel's address, whose page in
//! Chrome's tab strip stays blank: its board, the CEF build's view (app/macos/Easel.swift), shows
//! over the room while the window shows the tab. A capture of the shown page is the page's
//! picture through its DevTools session, framed, a part picked or all of it, in the CEF build's
//! veil (app/macos/Capture.swift); a part goes to an Easel.

use crate::devtools::ask;
use crate::engine::{Page, Window};
use crate::ui;
use arbalete_core::easel::{self, Easel};
use arbalete_core::favicon;
use arbalete_core::sidebar::{NodeId, Sidebar};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Like Arc's, until the user names it.
pub const UNTITLED: &str = "Untitled Easel";

/// The tallest picture of a whole page, in its points, which Chromium can draw at once.
const FULL_PAGE_MAX: f64 = 15_000.0;

/// Lists the page's blocks that show, which a capture of a part picks with a click, like Arc's,
/// as in the CEF build, with where the page's view is scrolled.
const BLOCKS_SCRIPT: &str = r#"(() => {
  const width = innerWidth, height = innerHeight, rects = [];
  const replaced = new Set(['IMG', 'SVG', 'svg', 'VIDEO', 'CANVAS', 'BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'PICTURE']);
  for (const element of document.querySelectorAll('body *')) {
    const r = element.getBoundingClientRect();
    if (r.width < 12 || r.height < 12 || r.bottom <= 0 || r.right <= 0 || r.top >= height || r.left >= width) continue;
    if (r.width >= width * 0.98 && r.height >= height * 0.98) continue;
    const style = getComputedStyle(element);
    if (style.visibility === 'hidden' || style.display === 'contents' || style.opacity === '0') continue;
    if (style.display === 'inline' && !replaced.has(element.tagName)) continue;
    rects.push([r.left, r.top, r.width, r.height]);
    if (rects.length >= 4000) break;
  }
  return { width, height, scrollX, scrollY, rects };
})()"#;

/// What a capture is for, as the interface knows them by these numbers: the page framed, like
/// Arc's Portrait Mode; a part of it to pick; or all of it.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Portrait = 0,
    Area = 1,
    Full = 2,
}

thread_local! {
    /// The tabs whose board the interface holds, and the board each window shows.
    static VIEWS: RefCell<HashSet<NodeId>> = RefCell::default();
    static SHOWN: RefCell<HashMap<Window, NodeId>> = RefCell::default();
    /// The capture under way: its picture and the page's blocks, once they come.
    static CAPTURING: RefCell<Option<Capturing>> = const { RefCell::new(None) };
    /// The scrolls of the page under a capture's veil: the last one takes the picture again.
    static SCROLLS: Cell<u32> = const { Cell::new(0) };
}

struct Capturing {
    window: Window,
    mode: Mode,
    picture: Option<String>,
    blocks: Option<String>,
}

/// The folder holding every Easel's, in the data directory.
fn easels_dir() -> Option<PathBuf> {
    Some(crate::tabs::data_dir()?.join("Easels"))
}

/// The folder of the Easel `number`'s board.
pub fn dir(number: u64) -> Option<PathBuf> {
    Some(easel::dir(&easels_dir()?, number))
}

/// A number for a new Easel: none of the tabs, open or archived, shows it.
pub fn new_number(sidebar: &Sidebar) -> Option<u64> {
    let open = sidebar.tabs().map(|(_, tab)| tab.url.as_str());
    let archived = sidebar.archive().iter().map(|a| a.tab.url.as_str());
    let used = open.chain(archived).filter_map(easel::number);
    Some(easel::new_number(&easels_dir()?, used))
}

/// Shows the board of `easel`, a tab and its Easel's number, over `window`'s room, or none.
pub fn show(window: Window, easel: Option<(NodeId, u64)>) {
    let tab = easel.map(|(tab, _)| tab);
    let before = SHOWN.with_borrow_mut(|shown| match tab {
        Some(tab) => shown.insert(window, tab),
        None => shown.remove(&window),
    });
    if before == tab {
        return;
    }
    let detail = easel.map(|(tab, number)| {
        // Loaded from its file the first time: a board shown keeps its own.
        let known = VIEWS.with_borrow_mut(|views| !views.insert(tab));
        if known { json!(null) } else { board(number) }
    });
    ui::easel(window, tab, detail.as_ref());
}

/// Takes away the boards whose tab closed or left its Easel's address: `easels`, the tabs
/// still at one.
pub fn prune(easels: &HashSet<NodeId>) {
    let gone: Vec<NodeId> = VIEWS.with_borrow_mut(|views| {
        let gone = views.difference(easels).copied().collect();
        views.retain(|tab| easels.contains(tab));
        gone
    });
    SHOWN.with_borrow_mut(|shown| shown.retain(|_, tab| easels.contains(tab)));
    for tab in gone {
        ui::easel_closed(tab);
    }
}

/// What the interface shows of the Easel `number`: its board, the folder of its pictures and the
/// board's width.
fn board(number: u64) -> serde_json::Value {
    let dir = easels_dir().map(|dir| easel::dir(&dir, number));
    let board = dir.as_deref().map_or_else(Easel::default, |dir| {
        easel::load(dir).unwrap_or_else(|error| {
            eprintln!("cannot load Easel {number}: {error:?}");
            Easel::default()
        })
    });
    json!({
        "number": number,
        "images": dir.as_deref().map(easel::images).unwrap_or_default(),
        "width": easel::WIDTH,
        "easel": board,
    })
}

pub fn save(number: u64, board: &Easel) {
    let Some(dir) = easels_dir() else { return };
    if let Err(error) = easel::save(board, &easel::dir(&dir, number)) {
        eprintln!("cannot save Easel {number}: {error:?}");
    }
}

pub fn add_image(number: u64, file: &Path, name: &str) {
    let Some(dir) = easels_dir() else { return };
    if let Err(error) = easel::add_image(&easel::dir(&dir, number), file, name) {
        eprintln!("cannot add a picture to Easel {number}: {error}");
    }
}

/// What a capture keeps of the page it comes from: its title, address and icon file.
pub struct Source {
    pub title: String,
    pub url: String,
    pub favicon: Option<PathBuf>,
}

/// Adds the capture at `file`, `size` points, to the Easel `number`, as `source`'s, with where it
/// was on the page. Its board, if shown, adds it itself (Easel.swift).
pub fn add_capture(
    number: u64,
    file: &Path,
    size: (f64, f64),
    source: &Source,
    page: Option<easel::PageView>,
) {
    let Some(dir) = easels_dir() else { return };
    let capture = easel::NewCapture {
        file,
        size,
        url: &source.url,
        title: &source.title,
        favicon: source.favicon.as_deref().filter(|icon| icon.is_file()),
        page,
    };
    if let Err(error) = easel::add_capture(&easel::dir(&dir, number), capture) {
        eprintln!("cannot add the capture to Easel {number}: {error:?}");
    }
}

/// The icon file of a page from the profile's folder `dir`, as the sidebar keeps it.
pub fn favicon_file(dir: &Path, source: &str) -> PathBuf {
    dir.join(favicon::DIR).join(favicon::file_name(source))
}

/// Captures `page`, which `window` shows: the interface frames it on a color, or shows it in a
/// veil where a drag picks the part to copy, save or add to an Easel; all of it is copied.
pub fn capture(window: Window, page: Page, mode: Mode) {
    let area = mode == Mode::Area;
    CAPTURING.set(Some(Capturing {
        window,
        mode,
        picture: None,
        // Only a part is picked among them.
        blocks: (!area).then(|| "null".to_string()),
    }));
    if mode == Mode::Full {
        // How tall it is first.
        ask(page, "Page.getLayoutMetrics", json!({}), move |answer| {
            let size = &answer["result"]["cssContentSize"];
            let width = size["width"].as_f64().unwrap_or(0.0);
            let height = size["height"].as_f64().unwrap_or(0.0).min(FULL_PAGE_MAX);
            let clip = json!({ "x": 0, "y": 0, "width": width, "height": height, "scale": 1 });
            let params = json!({ "format": "png", "captureBeyondViewport": true, "clip": clip });
            ask(page, "Page.captureScreenshot", params, picture);
        });
    } else {
        ask(
            page,
            "Page.captureScreenshot",
            json!({ "format": "png" }),
            picture,
        );
    }
    if area {
        let params = json!({ "expression": BLOCKS_SCRIPT, "returnByValue": true });
        ask(page, "Runtime.evaluate", params, |answer| {
            let blocks = answer["result"]["result"]["value"].to_string();
            answered(|capturing| capturing.blocks = Some(blocks));
        });
    }
}

fn picture(answer: &serde_json::Value) {
    let data = answer["result"]["data"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    answered(|capturing| capturing.picture = Some(data));
}

/// Keeps a part of the capture, and hands it to the interface over the page once it is whole.
fn answered(part: impl FnOnce(&mut Capturing)) {
    let whole = CAPTURING.with_borrow_mut(|capturing| {
        let capturing = capturing.as_mut()?;
        part(capturing);
        Some(capturing.picture.is_some() && capturing.blocks.is_some())
    });
    if whole != Some(true) {
        return;
    }
    let Some(Capturing {
        window,
        mode,
        picture: Some(picture),
        blocks: Some(blocks),
    }) = CAPTURING.take()
    else {
        return;
    };
    // A page that could not be drawn gives no picture.
    if picture.is_empty() {
        return;
    }
    if let Some(room) = ui::size(window) {
        let frame = [
            room.left,
            room.top,
            room.width - room.left,
            room.height - room.top,
        ];
        ui::captured(window, &picture, mode as u32, frame, &blocks);
    }
}

/// Scrolls `page` under a capture's veil, at `x` and `y` in its points, then takes its picture
/// again once the scroll stops.
pub fn scroll(window: Window, page: Page, [dx, dy, x, y]: [f64; 4]) {
    let params = json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy });
    crate::devtools::send(page, "Input.dispatchMouseEvent", params);
    let scroll = SCROLLS.get() + 1;
    SCROLLS.set(scroll);
    crate::engine::post_delayed(180, move || {
        if SCROLLS.get() == scroll && CAPTURING.with_borrow(Option::is_none) {
            capture(window, page, Mode::Area);
        }
    });
}
