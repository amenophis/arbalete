//! Boosts on //chrome (decisions 0010 and 0020, step 4), as in the CEF build
//! (app/src/shell/boosts.rs): each page's DevTools session gives every new document the scripts
//! of its profile's active Boosts, before the page's own, and the open pages of a site take a
//! Boost's changes as they are made. The editor is the CEF build's panel, over the window's
//! shown page (app/macos/BoostEditor.swift), with its zap picker.

use crate::command::{BoostEditorAction, Command};
use crate::devtools::{ask, send};
use crate::engine::{self, Page, Window};
use crate::ui;
use arbalete_core::boosts::{self, Boost, Boosts, Editing};
use arbalete_core::sidebar::ProfileId;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// A page that gets Boosts, with the scripts its session runs in its new documents.
struct BoostPage {
    profile: ProfileId,
    scripts: Vec<String>,
    /// How many times its scripts were replaced: those added before the last time are taken back
    /// as their names come, rather than kept.
    generation: u64,
}

/// The Boost the editor shows, in its profile, and the window it shows in, over that window's
/// shown page.
struct Editor {
    profile: ProfileId,
    window: Window,
    editing: Editing,
    /// The page the zap picker runs in.
    zapping: Option<Page>,
    /// The picker gives a selector to the code instead of zapping.
    picking: bool,
}

impl Editor {
    /// Whether it edits `profile`'s Boost `id`: each profile numbers its own.
    fn edits(&self, profile: ProfileId, id: boosts::BoostId) -> bool {
        self.profile == profile && self.editing.boost.id == id
    }
}

thread_local! {
    /// Each profile's Boosts, read from its directory the first time they are needed.
    static BOOSTS: RefCell<HashMap<ProfileId, Boosts>> = RefCell::default();
    /// The list each window's library was last sent (send_changed).
    static SENT: RefCell<HashMap<Window, String>> = RefCell::default();
    static PAGES: RefCell<HashMap<Page, BoostPage>> = RefCell::default();
    static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
    /// The zap picker's world in the edited page, while it runs.
    static ZAP_CONTEXT: Cell<Option<i64>> = const { Cell::new(None) };
    /// How many times the zap picker started or stopped: a start answered after another is
    /// dropped.
    static ZAP_RUN: Cell<u64> = const { Cell::new(0) };
}

/// The zap picker's world, apart from the page's scripts, and its binding to the app.
const ZAP_WORLD_NAME: &str = "arbalete-zap";
const ZAP_BINDING: &str = "__arbaleteZap";
const ZAP_PICKER: &str = include_str!("../shell/zap.js");

/// The page's own globals, which the DOM's types leave out: those a blank frame's window has not.
const PAGE_GLOBALS: &str = "(() => { const frame = document.createElement('iframe'); \
     frame.style.display = 'none'; document.documentElement.append(frame); \
     const standard = new Set(Object.getOwnPropertyNames(frame.contentWindow)); frame.remove(); \
     return Object.getOwnPropertyNames(window) \
     .filter((name) => !standard.has(name) && /^[A-Za-z_$][\\w$]*$/.test(name)).slice(0, 500); })()";

/// A profile's Boosts, kept in its directory; none without a data directory.
fn with_boosts<T>(profile: ProfileId, read: impl FnOnce(&Boosts) -> T) -> T {
    BOOSTS.with_borrow_mut(|all| {
        let boosts = all.entry(profile).or_insert_with(|| {
            let Some(dir) = crate::tabs::profile_dir(profile) else {
                return Boosts::default();
            };
            boosts::load(&dir.join(boosts::FILE_NAME)).unwrap_or_else(|error| {
                eprintln!("cannot read the Boosts: {error}");
                Boosts::default()
            })
        });
        read(boosts)
    })
}

/// Changes a profile's Boosts, saves them, and gives the pages the change: those of `site`
/// restyle at once, and, if `reload`, reload when a script changed, which cannot be taken back;
/// otherwise the script runs from their next load.
fn apply_boosts(profile: ProfileId, site: &str, reload: bool, change: impl FnOnce(&mut Boosts)) {
    let scripts_before = with_boosts(profile, Boosts::scripts);
    let boosts = BOOSTS.with_borrow_mut(|all| {
        let boosts = all.get_mut(&profile).expect("read above");
        change(boosts);
        boosts.clone()
    });
    if let Some(dir) = crate::tabs::profile_dir(profile) {
        let saved = std::fs::create_dir_all(&dir)
            .and_then(|()| boosts::save(&boosts, &dir.join(boosts::FILE_NAME)));
        if let Err(error) = saved {
            eprintln!("cannot save the Boosts: {error}");
        }
    }
    send_changed();
    let reload = reload && boosts.scripts() != scripts_before;
    let pages: Vec<Page> = PAGES.with_borrow(|pages| {
        pages
            .iter()
            .filter(|(_, page)| page.profile == profile)
            .map(|(&page, _)| page)
            .collect()
    });
    for page in pages {
        add_scripts(page, &boosts, false);
        let on_site = crate::tabs::page_url(page)
            .and_then(|url| boosts::site(&url))
            .is_some_and(|shown| shown == site);
        if !on_site {
            continue;
        }
        if reload {
            // A tab not loaded gets the scripts as it loads.
            if !crate::tabs::is_discarded(page) {
                page.reload(false);
            }
        } else {
            send(
                page,
                "Runtime.evaluate",
                json!({ "expression": boosts.restyle(site) }),
            );
        }
    }
}

/// Starts giving a page of the app's windows its profile's Boosts; again once Chrome replaced its
/// contents, as it discards a tab, which comes with a new session.
pub fn page_ready(page: Page) {
    // Once Chromium no longer calls the app, as the page may be gone by then.
    engine::post(move || {
        if crate::tabs::window_of(page).is_none() {
            return;
        }
        let profile = crate::tabs::page_profile(Some(page));
        PAGES.with_borrow_mut(|pages| {
            // A new session knows none of the old one's scripts.
            let (scripts, generation) = (Vec::new(), 0);
            pages.insert(
                page,
                BoostPage {
                    profile,
                    scripts,
                    generation,
                },
            );
        });
        // New documents run the scripts added for them only while the Page domain is enabled.
        send(page, "Page.enable", json!({}));
        // The page's document may already be there: they run in it too.
        with_boosts(profile, |boosts| add_scripts(page, boosts, true));
    });
}

/// Forgets a page as it closes.
pub fn page_closed(page: Page) {
    PAGES.with_borrow_mut(|pages| pages.remove(&page));
}

/// Replaces the scripts a page's new documents run with those of `boosts`, and runs them in its
/// current one `immediately`.
fn add_scripts(page: Page, boosts: &Boosts, immediately: bool) {
    let Some((old, generation)) = PAGES.with_borrow_mut(|pages| {
        let page = pages.get_mut(&page)?;
        page.generation += 1;
        Some((std::mem::take(&mut page.scripts), page.generation))
    }) else {
        return;
    };
    for identifier in old {
        remove_script(page, identifier);
    }
    for source in std::iter::once(boosts.stylesheet_script()).chain(boosts.scripts()) {
        let params = json!({ "source": source, "runImmediately": immediately });
        // Its name, to take it back.
        ask(
            page,
            "Page.addScriptToEvaluateOnNewDocument",
            params,
            move |answer| {
                let Some(identifier) = answer["result"]["identifier"].as_str() else {
                    return;
                };
                let identifier = identifier.to_string();
                let stale = PAGES.with_borrow_mut(|pages| match pages.get_mut(&page) {
                    Some(boosted) if boosted.generation == generation => {
                        boosted.scripts.push(identifier.clone());
                        false
                    }
                    _ => true,
                });
                // Replaced while its name was on the way: a page not loaded answers once it loads.
                if stale {
                    remove_script(page, identifier);
                }
            },
        );
    }
}

/// What the window's library lists: the Boosts of the profile of the Space it shows.
fn library_list(window: Window) -> String {
    let profile = crate::tabs::shown_profile(window);
    let list: Vec<_> = with_boosts(profile, |boosts| {
        boosts
            .list()
            .iter()
            .map(|b| json!({ "id": b.id, "site": b.site, "title": b.title, "active": b.active }))
            .collect()
    });
    json!(list).to_string()
}

/// Sends the windows' libraries their Boosts, where they changed or another profile shows.
pub fn send_changed() {
    let lists: HashMap<_, _> = crate::tabs::windows()
        .into_iter()
        .map(|window| (window, library_list(window)))
        .collect();
    let sent = SENT.replace(lists.clone());
    for (window, list) in lists {
        if sent.get(&window) != Some(&list) {
            ui::send(window, "arbalete:boosts", &list);
        }
    }
}

fn remove_script(page: Page, identifier: String) {
    let params = json!({ "identifier": identifier });
    send(page, "Page.removeScriptToEvaluateOnNewDocument", params);
}

/// An event of a page's DevTools session: the zap picker's, while it runs there.
pub fn devtools_message(page: Page, message: &serde_json::Value) {
    let zapping = EDITOR.with_borrow(|editor| {
        editor
            .as_ref()
            .is_some_and(|editor| editor.zapping == Some(page))
    });
    if zapping {
        zap_message(message);
    }
}

/// What the editor, its menus and the Command Bar ask of the Boosts, from `window`.
pub fn command(window: Window, command: Command) {
    match command {
        Command::NewBoost => new_boost(window),
        // From the library too, whose Boosts the CEF build opens in Peek.
        Command::EditBoost(id) | Command::PeekBoost(id) => open_boost(window, id),
        Command::SendBoosts => ui::send(window, "arbalete:boosts", &library_list(window)),
        Command::ChangeBoost(boost, gesture) => change_boost(*boost, gesture),
        Command::BoostEditor(action) => editor_action(action),
        Command::SetBoostActive(id, active) => {
            let profile = crate::tabs::shown_profile(window);
            let Some(site) = site_of(profile, id) else {
                return;
            };
            apply_boosts(profile, &site, true, |boosts| boosts.set_active(id, active));
            // Turning one on turns the site's others off, the edited one maybe.
            EDITOR.with_borrow_mut(|editor| {
                if let Some(editor) = editor.as_mut().filter(|e| e.profile == profile) {
                    let kept = with_boosts(profile, |boosts| {
                        boosts.get(editor.editing.boost.id).map(|b| b.active)
                    });
                    editor.editing.boost.active = kept.unwrap_or(false);
                }
            });
            send_editor();
        }
        Command::RenameBoost(id, title) => {
            let profile = crate::tabs::shown_profile(window);
            let title = title.trim();
            let Some(mut boost) = with_boosts(profile, |boosts| boosts.get(id).cloned())
                .filter(|_| !title.is_empty())
            else {
                return;
            };
            boost.title = title.to_string();
            let site = boost.site.clone();
            apply_boosts(profile, &site, true, |boosts| boosts.update(boost));
            EDITOR.with_borrow_mut(|editor| {
                if let Some(editor) = editor.as_mut().filter(|e| e.edits(profile, id)) {
                    editor.editing.boost.title = title.to_string();
                }
            });
            send_editor();
        }
        Command::DeleteBoost(id) => {
            let profile = crate::tabs::shown_profile(window);
            let Some(site) = site_of(profile, id) else {
                return;
            };
            if EDITOR.with_borrow(|e| e.as_ref().is_some_and(|e| e.edits(profile, id))) {
                close_editor();
            }
            apply_boosts(profile, &site, true, |boosts| boosts.delete(id));
        }
        _ => {}
    }
}

fn site_of(profile: ProfileId, id: boosts::BoostId) -> Option<String> {
    with_boosts(profile, |boosts| boosts.get(id).map(|b| b.site.clone()))
}

/// Makes a Boost for the window's shown page's site and opens the editor on it.
fn new_boost(window: Window) {
    let Some(page) = crate::tabs::shown_page(window) else {
        return;
    };
    let Some(site) = crate::tabs::page_url(page)
        .as_deref()
        .and_then(boosts::site)
    else {
        return;
    };
    let profile = crate::tabs::shown_profile(window);
    let mut id = 0;
    apply_boosts(profile, &site, true, |boosts| id = boosts.create(&site));
    open_boost(window, id);
}

/// Opens the editor on a Boost of the displayed profile, which turns it on, over a page of its
/// site: the window's shown one, or a new tab.
fn open_boost(window: Window, id: boosts::BoostId) {
    let profile = crate::tabs::shown_profile(window);
    let Some(site) = site_of(profile, id) else {
        return;
    };
    close_editor();
    apply_boosts(profile, &site, true, |boosts| boosts.set_active(id, true));
    let Some(boost) = with_boosts(profile, |boosts| boosts.get(id).cloned()) else {
        return;
    };
    if edited_site(window).as_deref() != Some(site.as_str()) {
        crate::tabs::command(window, Command::Open(format!("https://{site}/")));
    }
    EDITOR.set(Some(Editor {
        profile,
        window,
        editing: Editing::new(boost),
        zapping: None,
        picking: false,
    }));
    send_editor();
}

/// The site of the page the editor works on, the window's shown one.
fn edited_site(window: Window) -> Option<String> {
    let page = crate::tabs::shown_page(window)?;
    boosts::site(&crate::tabs::page_url(page)?)
}

fn edited_page() -> Option<Page> {
    let window = EDITOR.with_borrow(|editor| editor.as_ref().map(|e| e.window))?;
    crate::tabs::shown_page(window)
}

/// Takes the editor's change to its Boost; a gesture's changes undo as one.
fn change_boost(boost: Boost, gesture: bool) {
    let Some(profile) = EDITOR.with_borrow_mut(|editor| {
        let editor = editor
            .as_mut()
            .filter(|editor| editor.editing.boost.id == boost.id)?;
        editor.editing.change(boost.clone(), gesture);
        Some(editor.profile)
    }) else {
        return;
    };
    // Code typed is saved as it goes, its JavaScript running once the page reloads, like Arc's.
    let site = boost.site.clone();
    apply_boosts(profile, &site, !gesture, |boosts| boosts.update(boost));
    send_editor();
}

/// What the editor's header asks of its Boost.
fn editor_action(action: BoostEditorAction) {
    match action {
        BoostEditorAction::Close => return close_editor(),
        BoostEditorAction::Zap(on) => {
            set_picking(false);
            return zap(on);
        }
        BoostEditorAction::Pick => {
            set_picking(true);
            return zap(true);
        }
        BoostEditorAction::Globals => {
            if let Some(page) = edited_page() {
                let params = json!({ "expression": PAGE_GLOBALS, "returnByValue": true });
                ask(page, "Runtime.evaluate", params, |answer| {
                    if let Some(names) = answer["result"]["result"]["value"].as_array() {
                        send_editor_event("arbalete:boost-globals", &json!(names).to_string());
                    }
                });
            }
            return;
        }
        BoostEditorAction::Reload => {
            if let Some(page) = edited_page() {
                page.reload(false);
            }
            return;
        }
        BoostEditorAction::Undo | BoostEditorAction::Redo | BoostEditorAction::Reset => {}
    }
    let Some((profile, boost)) = EDITOR.with_borrow_mut(|editor| {
        let editor = editor.as_mut()?;
        match action {
            BoostEditorAction::Undo => editor.editing.undo(),
            BoostEditorAction::Redo => editor.editing.redo(),
            _ => {
                let reset = Boost {
                    zaps: Vec::new(),
                    colors: None,
                    font: None,
                    text_case: None,
                    text_size: None,
                    css: String::new(),
                    js: String::new(),
                    ..editor.editing.boost.clone()
                };
                editor.editing.change(reset, false);
            }
        }
        Some((editor.profile, editor.editing.boost.clone()))
    }) else {
        return;
    };
    let site = boost.site.clone();
    apply_boosts(profile, &site, true, |boosts| boosts.update(boost));
    send_editor();
}

/// Closes the editor; a Boost that changes nothing goes with it.
fn close_editor() {
    let Some(editor) = EDITOR.take() else { return };
    if let Some(page) = editor.zapping {
        stop_zap(page);
    }
    let boost = editor.editing.boost;
    let kept = with_boosts(editor.profile, |boosts| boosts.get(boost.id).cloned());
    if kept.is_some_and(|kept| kept.is_empty()) {
        apply_boosts(editor.profile, &boost.site, true, |boosts| {
            boosts.delete(boost.id);
        });
    }
    ui::send_surface(editor.window, "boost", "arbalete:boost-editor", "null");
}

/// Adds Boosts imported from Arc to a profile's.
pub fn import(profile: ProfileId, imported: Vec<Boost>) {
    if !imported.is_empty() {
        apply_boosts(profile, "", false, |boosts| boosts.import(imported));
    }
}

/// Closes the editor once its window shows a page of another site, or its window went; after
/// each change to the windows.
pub fn check_editor() {
    let Some((window, profile, site)) = EDITOR.with_borrow(|editor| {
        editor
            .as_ref()
            .map(|e| (e.window, e.profile, e.editing.boost.site.clone()))
    }) else {
        return;
    };
    let gone = !crate::tabs::windows().contains(&window);
    let left = gone || crate::tabs::shown_profile(window) != profile;
    if left || edited_site(window).is_some_and(|shown| shown != site) {
        close_editor();
    }
}

/// Gives the editor's window's panel an event.
fn send_editor_event(name: &str, detail: &str) {
    if let Some(window) = EDITOR.with_borrow(|editor| editor.as_ref().map(|e| e.window)) {
        ui::send_surface(window, "boost", name, detail);
    }
}

fn send_editor() {
    let detail = EDITOR.with_borrow(|editor| {
        editor.as_ref().map(|editor| {
            json!({
                "boost": editor.editing.boost,
                "canUndo": editor.editing.can_undo(),
                "canRedo": editor.editing.can_redo(),
                "zapping": editor.zapping.is_some(),
            })
        })
    });
    if let Some(detail) = detail {
        send_editor_event("arbalete:boost-editor", &detail.to_string());
    }
    send_zaps();
}

/// Gives the zap picker, while it runs, the Boost's zaps, which its bar lists to restore them.
fn send_zaps() {
    let Some((page, zaps)) = EDITOR.with_borrow(|editor| {
        let editor = editor.as_ref()?;
        Some((editor.zapping?, editor.editing.boost.zaps.clone()))
    }) else {
        return;
    };
    if let Some(context) = ZAP_CONTEXT.get() {
        let expression = format!("globalThis.arbaleteZap?.zaps({})", json!(zaps));
        send(
            page,
            "Runtime.evaluate",
            json!({ "expression": expression, "contextId": context }),
        );
    }
}

/// Starts the zap picker in the edited page, in a world of its own, or stops it.
fn zap(on: bool) {
    let page = EDITOR.with_borrow_mut(|editor| editor.as_mut().map(|editor| editor.zapping.take()));
    let Some(page) = page else { return };
    if let Some(page) = page {
        stop_zap(page);
    }
    let run = ZAP_RUN.get() + 1;
    ZAP_RUN.set(run);
    if on && let Some(page) = edited_page() {
        ask(page, "Page.getFrameTree", json!({}), move |answer| {
            if let Some(frame) = answer["result"]["frameTree"]["frame"]["id"].as_str() {
                let params = json!({ "frameId": frame, "worldName": ZAP_WORLD_NAME });
                ask(page, "Page.createIsolatedWorld", params, move |answer| {
                    if let Some(context) = answer["result"]["executionContextId"].as_i64()
                        && ZAP_RUN.get() == run
                    {
                        start_picker(page, context);
                    }
                });
            }
        });
        EDITOR.with_borrow_mut(|editor| {
            if let Some(editor) = editor.as_mut() {
                editor.zapping = Some(page);
            }
        });
    }
    send_editor();
}

/// Stops the zap picker in a page: its world stays until the next document.
fn stop_zap(page: Page) {
    if let Some(context) = ZAP_CONTEXT.take() {
        send(
            page,
            "Runtime.evaluate",
            json!({ "expression": "globalThis.arbaleteZap?.stop()", "contextId": context }),
        );
    }
    send(
        page,
        "Runtime.removeBinding",
        json!({ "name": ZAP_BINDING }),
    );
}

/// Runs the zap picker in its world of the page, `context`, once made: unless it stopped since.
fn start_picker(page: Page, context: i64) {
    if EDITOR.with_borrow(|editor| editor.as_ref().and_then(|e| e.zapping)) != Some(page) {
        return;
    }
    ZAP_CONTEXT.set(Some(context));
    // To this world alone, as the Runtime domain stays disabled.
    send(
        page,
        "Runtime.addBinding",
        json!({ "name": ZAP_BINDING, "executionContextId": context }),
    );
    send(
        page,
        "Runtime.evaluate",
        json!({ "expression": ZAP_PICKER, "contextId": context }),
    );
    if EDITOR.with_borrow(|editor| editor.as_ref().is_some_and(|e| e.picking)) {
        send(
            page,
            "Runtime.evaluate",
            json!({ "expression": "globalThis.arbaleteZap.pick()", "contextId": context }),
        );
    }
    send_zaps();
}

/// The zap picker spoke, or its page's document went.
fn zap_message(message: &serde_json::Value) {
    if message["method"] == "Runtime.bindingCalled" && message["params"]["name"] == ZAP_BINDING {
        let payload: serde_json::Value = message["params"]["payload"]
            .as_str()
            .and_then(|p| serde_json::from_str(p).ok())
            .unwrap_or_default();
        if let Some(selector) = payload["zap"].as_str() {
            edit_zaps(|zaps| {
                if !zaps.iter().any(|zap| zap == selector) {
                    zaps.push(selector.to_string());
                }
            });
        } else if let Some(selector) = payload["pick"].as_str() {
            send_editor_event("arbalete:boost-pick", &json!(selector).to_string());
            set_picking(false);
            zap(false);
        } else if let Some(index) = payload["unzap"].as_u64() {
            edit_zaps(|zaps| {
                if let Some(index) = usize::try_from(index).ok().filter(|&i| i < zaps.len()) {
                    zaps.remove(index);
                }
            });
        } else if payload["cancel"] == true {
            zap(false);
        }
    } else if message["method"] == "Page.frameNavigated"
        && message["params"]["frame"]["parentId"].is_null()
    {
        // The picker went with the document.
        ZAP_CONTEXT.set(None);
        zap(false);
    }
}

fn set_picking(on: bool) {
    EDITOR.with_borrow_mut(|editor| {
        if let Some(editor) = editor.as_mut() {
            editor.picking = on;
        }
    });
}

/// Changes the edited Boost's zaps.
fn edit_zaps(change: impl FnOnce(&mut Vec<String>)) {
    let Some(mut boost) =
        EDITOR.with_borrow(|editor| editor.as_ref().map(|e| e.editing.boost.clone()))
    else {
        return;
    };
    let before = boost.zaps.clone();
    change(&mut boost.zaps);
    if boost.zaps != before {
        change_boost(boost, false);
    }
}
