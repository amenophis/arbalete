//! The find bar above the page, which finds text in it. Each page has its own, shown or not, with
//! its own text and matches: the window shows the one of the page it searches.

use super::*;

/// The find bar's size, and its margin from the page's top right corner (app/macos/Panels.swift):
/// Arc's, measured from a recording.
const FIND_SIZE: Size = Size {
    width: 300,
    height: 32,
};
const FIND_MARGIN: i32 = 10;

/// A page's find bar.
#[derive(Default)]
struct Find {
    shown: bool,
    /// The text last searched for, which ⌘G searches again.
    text: String,
    /// The matches found, and the active one.
    found: Option<(i32, i32)>,
}

thread_local! {
    /// Whether the search last sent is a new one, which CEF ends without an active match.
    static NEW_SEARCH: Cell<bool> = const { Cell::new(false) };
    /// Each page's find bar, by its browser: a tab's page's or Peek's.
    static FINDS: RefCell<HashMap<i32, Find>> = RefCell::default();
}

/// Shows the find bar with the keyboard, the text last searched for selected and, like Arc's,
/// searched for again.
pub(super) fn show_find() {
    let Some(browser) = find_page() else {
        return;
    };
    let id = browser.id();
    let text = FINDS.with_borrow_mut(|finds| {
        let find = finds.entry(id).or_default();
        find.shown = true;
        find.found = None;
        find.text.clone()
    });
    make_find();
    win().find_for.set(Some(id));
    place_find();
    if let Some(controller) = win().find.with_borrow(Clone::clone) {
        controller.set_visible(1);
    }
    send_find(&text, None, true);
    if !text.is_empty() {
        NEW_SEARCH.set(true);
        browser.find(&text, true, false);
    }
}

/// Tells the find bar what it shows: its text, its matches, and whether it takes the keyboard.
fn send_find(text: &str, found: Option<(i32, i32)>, focus: bool) {
    let detail = json!({
        "text": text,
        "found": found.map(|(count, active)| json!({ "count": count, "active": active })),
        "focus": focus,
    });
    send_surface("find", "arbalete:show", &detail.to_string());
}

/// Makes the find bar's place, once.
fn make_find() {
    if win().find.with_borrow(Option::is_none) {
        let controller = Spot::default();
        controller.set_visible(0);
        win().find.set(Some(controller));
    }
}

/// Shows the find bar of the page searched, or none, as another page comes to be searched: another
/// tab, a split's other page, Peek's; and keeps it in place. The page left keeps its bar, which
/// rests without highlights until it is searched again, as it shows.
pub(super) fn sync_find() {
    let Some(controller) = win().find.with_borrow(Clone::clone) else {
        return;
    };
    let browser = find_page();
    let page = browser.map(Page::id);
    let left = win().find_for.replace(page);
    if left == page {
        return place_find();
    }
    if let Some(left) = left.and_then(page_browser) {
        left.stop_find(true);
    }
    let shown = page.and_then(|id| {
        FINDS.with_borrow_mut(|finds| {
            let find = finds.get_mut(&id).filter(|find| find.shown)?;
            find.found = None;
            Some(find.text.clone())
        })
    });
    controller.set_visible(shown.is_some().into());
    if let Some(text) = shown {
        send_find(&text, None, false);
        if !text.is_empty()
            && let Some(browser) = browser
        {
            NEW_SEARCH.set(true);
            browser.find(&text, true, false);
        }
    }
    place_find();
}

/// The page whose browser is `id`: a tab's page or Peek's.
fn page_browser(id: i32) -> Option<Page> {
    let peek = PEEK.with_borrow(|peek| peek.as_ref().map(|peek| peek.browser));
    peek.filter(|browser| browser.id() == id).or_else(|| {
        PAGES.with_borrow(|pages| {
            pages
                .values()
                .map(|live| live.browser)
                .find(|browser| browser.id() == id)
        })
    })
}

/// Keeps the find bar at the top right corner of the page it searches: Peek's, under its bar, or
/// the shown page's, under the bar above it or its split's.
pub(super) fn place_find() {
    let Some(controller) = win().find.with_borrow(Clone::clone) else {
        return;
    };
    let page = if peek_shown() {
        let Some(size) = win()
            .window
            .with_borrow(|window| window.as_ref().map(|w| w.size()))
        else {
            return;
        };
        let frame = peek_frame(&size);
        Rect {
            y: frame.y + PEEK_BAR,
            height: frame.height - PEEK_BAR,
            ..frame
        }
    } else {
        let Some(frame) = page_frame() else {
            return;
        };
        frame
    };
    let width = FIND_SIZE.width.min(page.width - 2 * FIND_MARGIN);
    controller.set_bounds(Some(&Rect {
        x: page.x + page.width - width - FIND_MARGIN,
        y: page.y + FIND_MARGIN,
        width,
        height: FIND_SIZE.height,
    }));
}

/// The page find in page acts on: Peek's while it shows, or the shown one.
pub(super) fn find_page() -> Option<Page> {
    PEEK.with_borrow(|peek| peek.as_ref().map(|peek| peek.browser))
        .or_else(content)
}

/// Finds text in `browser`, find_page's; the same text again goes to the next match. `None`
/// searches the page's last text again, or shows the find bar when there is none.
pub(super) fn find(browser: Page, text: Option<String>, forward: bool) {
    let id = browser.id();
    let (text, next) = FINDS.with_borrow_mut(|finds| {
        let find = finds.entry(id).or_default();
        let text = text.unwrap_or_else(|| find.text.clone());
        let next = std::mem::replace(&mut find.text, text.clone()) == text;
        if text.is_empty() {
            find.found = None;
        }
        (text, next)
    });
    if text.is_empty() {
        browser.stop_find(true);
        return show_find_if_hidden(id);
    }
    NEW_SEARCH.set(!next);
    browser.find(&text, forward, next);
}

/// Tells `browser`'s find bar how many matches the search that ended found, and which one is
/// active; a new search goes to its first match first, like Arc's, rather than leaving none active.
pub(crate) fn found(browser: Page, count: i32, active: i32) {
    let id = browser.id();
    let searched = win().find_for.get() == Some(id);
    if searched && NEW_SEARCH.replace(false) && count > 0 && active == 0 {
        let text = FINDS.with_borrow(|finds| finds.get(&id).map(|find| find.text.clone()));
        let text = text.unwrap_or_default();
        return browser.find(&text, true, true);
    }
    FINDS.with_borrow_mut(|finds| {
        if let Some(find) = finds.get_mut(&id).filter(|find| !find.text.is_empty()) {
            find.found = Some((count, active));
        }
    });
    if searched {
        let found = json!({ "count": count, "active": active });
        send_surface("find", "arbalete:found", &found.to_string());
    }
}

/// From ⌘G with nothing to search again.
fn show_find_if_hidden(id: i32) {
    if !FINDS.with_borrow(|finds| finds.get(&id).is_some_and(|find| find.shown)) {
        show_find();
    }
}

/// Hides the find bar and the page's highlights, keeping the active match selected and the text,
/// which ⌘G searches again; the page gets the keyboard back.
pub(super) fn hide_find() {
    close_find();
    if let Some(browser) = PEEK.with_borrow(|peek| peek.as_ref().map(|peek| peek.browser)) {
        browser.focus(true);
    } else if let Some(tab) = win().shown.get() {
        focus_page(tab);
    }
}

/// Hides the find bar and the highlights of the page it searches, as Peek closes.
pub(super) fn close_find() {
    let Some(browser) = find_page() else {
        return;
    };
    FINDS.with_borrow_mut(|finds| {
        if let Some(find) = finds.get_mut(&browser.id()) {
            find.shown = false;
            find.found = None;
        }
    });
    if win().find_for.get() == Some(browser.id())
        && let Some(controller) = win().find.with_borrow(Clone::clone)
    {
        controller.set_visible(0);
    }
    browser.stop_find(false);
}
