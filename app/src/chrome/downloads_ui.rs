//! Downloads on //chrome (decision 0020, step 4): Chrome's download core saves them, where its
//! settings say, and keeps them going once their page is gone; the app lists them as the CEF
//! build does (app/src/downloads.rs), in every window's sidebar, and keeps the list in
//! `ARBALETE_DATA_DIR`.
//!
//! Not ported yet: the profile's download location and the Web Store's packages kept out of the
//! list.

use crate::command::DownloadAction;
use crate::downloads::{self, Download, State};
use crate::engine::{self, Page, Window};
use crate::ui;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

thread_local! {
    /// The list, loaded with the first window.
    static LIST: RefCell<Option<Vec<Download>>> = const { RefCell::new(None) };
    /// The engine's ids of the downloads removed from the list, which Chrome still reports.
    static REMOVED: RefCell<HashSet<u32>> = RefCell::new(HashSet::new());
}

fn with_list<R>(f: impl FnOnce(&mut Vec<Download>) -> R) -> R {
    LIST.with_borrow_mut(|list| {
        let list = list.get_or_insert_with(|| {
            crate::tabs::data_dir()
                .map(|dir| downloads::load(&dir.join(downloads::FILE_NAME)))
                .unwrap_or_default()
        });
        f(list)
    })
}

/// How a download of this session goes, by the engine's id for it (engine::download_updated),
/// from `page`, whose tab's profile it is filed under.
pub fn updated(
    engine_id: u32,
    page: Option<Page>,
    url: String,
    path: PathBuf,
    progress: [i64; 3],
    state: State,
) {
    if REMOVED.with_borrow(|removed| removed.contains(&engine_id)) {
        return;
    }
    let [received, total, speed] = progress;
    let profile = crate::tabs::page_profile(page);
    let (changed, save_now) = with_list(|list| {
        let (index, new) = match list.iter().position(|d| d.engine_id == Some(engine_id)) {
            Some(index) => (index, false),
            // Listed once Chrome knows where it goes.
            None if path.as_os_str().is_empty() => return (false, false),
            None => {
                let id = downloads::next_id(list);
                let mut download = Download::new(id, engine_id, path.clone(), url, now());
                download.profile = Some(profile);
                list.push(download);
                (list.len() - 1, true)
            }
        };
        let download = &mut list[index];
        let before = download.clone();
        // Where Chrome saves it, which its Save As dialog may change.
        if !path.as_os_str().is_empty() && path != download.path {
            download.name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            download.path = path;
        }
        download.received = received;
        download.total = total;
        download.speed = if state == State::InProgress { speed } else { 0 };
        download.state = state;
        let moved = download.state != before.state || download.path != before.path;
        (new || *download != before, new || moved)
    });
    // Saved as it starts and ends, not at each step.
    if save_now {
        save();
    }
    if changed {
        send_all();
    }
}

/// What the user does with a download in a sidebar.
pub fn command(action: DownloadAction, id: u32) {
    let Some((path, engine_id)) = with_list(|list| {
        let download = list.iter().find(|download| download.id == id)?;
        Some((download.path.clone(), download.engine_id))
    }) else {
        return;
    };
    match action {
        DownloadAction::Cancel => {
            if let Some(engine_id) = engine_id {
                engine::cancel_download(engine_id);
            }
        }
        // A file deleted or moved since is shown missing.
        DownloadAction::Open | DownloadAction::Show if !path.exists() => {
            with_list(|list| {
                if let Some(download) = list.iter_mut().find(|download| download.id == id) {
                    download.missing = true;
                }
            });
            send_all();
        }
        DownloadAction::Open => crate::files::open_file(&path),
        DownloadAction::Show => crate::files::show_file(&path),
        DownloadAction::Remove => {
            if let Some(engine_id) = engine_id {
                REMOVED.with_borrow_mut(|removed| removed.insert(engine_id));
            }
            with_list(|list| list.retain(|download| download.id != id));
            save();
            send_all();
        }
    }
}

/// Keeps the capture `file` of `page` in the library's Media, like Arc's Save to Library, listed
/// with the downloads.
pub fn keep_capture(page: Page, file: &Path) {
    let Some(data) = crate::tabs::data_dir() else {
        return;
    };
    let title = crate::tabs::page_title(page).unwrap_or_else(|| "Capture".into());
    let path = match downloads::keep_capture(file, &data, &title) {
        Ok(path) => path,
        Err(error) => return eprintln!("cannot keep the capture: {error}"),
    };
    let url = crate::tabs::page_url(page).unwrap_or_default();
    with_list(|list| {
        let mut capture = Download::saved(downloads::next_id(list), path, url, now());
        capture.profile = Some(crate::tabs::page_profile(Some(page)));
        list.push(capture);
    });
    save();
    send_all();
}

/// Now, in milliseconds since the Unix epoch.
fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

/// Sends a window's sidebar the downloads, which it shows at its bottom and in the library.
pub fn send(window: Window) {
    let json = with_list(|list| serde_json::to_string(list).unwrap_or_default());
    ui::send(window, "arbalete:downloads", &json);
}

fn send_all() {
    for window in crate::tabs::windows() {
        send(window);
    }
}

/// Saves the list, in `ARBALETE_DATA_DIR` only. A list that cannot be written is not worth
/// stopping a download for.
fn save() {
    let Some(dir) = crate::tabs::data_dir() else {
        return;
    };
    let list = with_list(|list| list.clone());
    if let Err(error) = downloads::save(&list, &dir.join(downloads::FILE_NAME)) {
        eprintln!("cannot save the downloads: {error}");
    }
}
