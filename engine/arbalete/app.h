// Copyright 2026 The Arbalete Authors
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.

// The C interface between Chromium and the Rust app (decision 0020, section 9). Chromium loads
// the app, libarbalete.dylib, and calls its arbalete_engine_* functions; the app calls back
// through the ArbaleteEngine it gets at startup. app/src/engine_chrome mirrors this file.
//
// Everything runs on the UI thread. Strings are UTF-8, NUL-terminated and lent for the call only.
// A window is its browser's SessionID; a page is its tab's handle, never 0.

#ifndef ARBALETE_APP_H_
#define ARBALETE_APP_H_

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Answers a question about history, once, on the main thread: `profile`, the directory of the
// page's or the window's profile, empty without one, and `pages`, a list.
typedef void (*ArbaleteHistoryAnswer)(void* context, const char* profile, const char* pages);

// What the app calls in Chromium. A window holds pages of several profiles, one browser of
// Chrome's for each, and shows one profile at a time: that of the page it last activated. A profile
// is named by its folder in Chrome's data folder, like "Default".
typedef struct {
  // Opens `url` in a new background tab at the end of the window's tabs of `profile`: its page, or
  // 0 for a window that is gone.
  int32_t (*open_page)(int32_t window, const char* profile, const char* url);
  // Runs `task(context)` on the main thread in `delay_ms` milliseconds, 0 for once the current
  // work is done. Called from any thread.
  void (*post)(void (*task)(void* context), void* context, int64_t delay_ms);
  // Runs the extension's action on the window's active tab, as Chrome's toolbar button does. Its
  // popup hangs beside the sidebar, `y` points from its top.
  void (*run_extension_action)(int32_t window, const char* extension, int32_t y);
  // Shows the page, its window's tab, and its profile in the window.
  void (*activate_page)(int32_t page);
  // Closes the page's tab: the page then reports it closed.
  void (*close_page)(int32_t page);
  // Orders the window's tabs of each profile: `pages`, `count` of them, first and in that order,
  // the first `pinned` of them pinned, the others not; the window's other tabs after them.
  void (*arrange_pages)(int32_t window,
                        const int32_t* pages,
                        int32_t count,
                        int32_t pinned);
  // Adds an unloaded tab at the end of the window's tabs of `profile`, on `url` with `title`,
  // discarded as Chrome discards a tab: its page, or 0 for a window that is gone. Showing it loads
  // it.
  int32_t (*restore_page)(int32_t window,
                          const char* profile,
                          const char* url,
                          const char* title);
  // Goes `offset` entries back in the page's history, if negative, or forward.
  void (*go_page)(int32_t page, int32_t offset);
  // Whether the page's history has an entry `offset` away.
  bool (*page_can_go)(int32_t page, int32_t offset);
  // Reloads the page, from the network rather than its cache if `bypass_cache`.
  void (*reload_page)(int32_t page, bool bypass_cache);
  // Stops loading the page.
  void (*stop_page)(int32_t page);
  // Loads `url` in the page.
  void (*load_page)(int32_t page, const char* url);
  // Gives the page the keyboard.
  void (*focus_page)(int32_t page);
  // Moves the page's tab to the end of the window's tabs of its profile, its active tab if it was
  // its own window's: the page then reports it opened there.
  void (*move_page)(int32_t page, int32_t window);
  // Cancels the download, as its state then reports.
  void (*cancel_download)(uint32_t download);
  // Gives the site the user's answer to the permission prompt, which then goes.
  void (*answer_permission)(uint32_t prompt, bool allow);
  // Shows the window's active page beside or above others, as a split: `count` pages in order,
  // the active one among them, each taking its part of the room, the parts adding up to 1. Fewer
  // than two pages shows the active one alone. Taken back as another tab activates.
  void (*show_panes)(int32_t window,
                     const int32_t* pages,
                     const double* parts,
                     int32_t count,
                     bool stacked);
  // Opens a Little Arbalete window on `url`, in the window's profile: Chrome's popup window,
  // which then reports it opened.
  void (*open_little)(int32_t window, const char* url);
  // Shows `url` in Peek over the window, in its profile, in place of what Peek showed: a page of
  // its own, outside the window's tabs, which then reports where its card shows.
  void (*open_peek)(int32_t window, const char* url);
  // Closes the window's Peek and its page, which then reports it went.
  void (*close_peek)(int32_t window);
  // Moves Peek's page back (0) or forward (1), reloads it (2) or stops it (3).
  void (*peek_page)(int32_t window, int32_t action);
  // Sends `message`, a DevTools protocol message, to the app's session in the page: its answer
  // and the events of the domains it enables come back through arbalete_engine_page_devtools. A
  // tab whose contents Chrome replaces, as it discards one (arbalete_engine_page_discarded), has a
  // new session.
  void (*send_devtools)(int32_t page, const char* message);
  // Mutes the page, or gives it its sound back, as Chrome's tab speaker does: it stays so as it
  // navigates. A tab whose contents Chrome replaces, as it discards one, is unmuted.
  void (*mute_page)(int32_t page, bool muted);
  // Adds pages imported from another browser to the profile's history: `json`, a list of {"url",
  // "title", "visits", "last"}, the last visit in milliseconds since the Unix epoch.
  void (*import_history)(const char* profile, const char* json);
  // Whether the extension `id` is installed in the profile, enabled or not.
  bool (*has_extension)(const char* profile, const char* id);
  // Installs the extension `id` from the Chrome Web Store into the profile, without Chrome's
  // prompt or bubble: an import found it and the user picked it (decision 0008).
  void (*install_extension)(const char* profile, const char* id);
  // Adds cookies imported from another browser to the profile, but those it has (same
  // name, domain and path): `json`, a list of {"host", "name", "value", "path", "creation",
  // "last_access", "expires" (null for a session cookie), "secure", "http_only", "same_site",
  // "priority"}, as Chromium stores them, times in microseconds since 1601. Secret: never logged.
  void (*import_cookies)(const char* profile, const char* json);
  // Adds passwords imported from another browser to the profile's store, but those it has for the
  // same site and user name: `json`, a list of {"url", "username", "password"}. Secret: never
  // logged.
  void (*import_passwords)(const char* profile, const char* json);
  // Opens a new window of the window's profile, as Chrome's New Window does.
  void (*open_window)(int32_t window);
  // Shows the developer tools of the page the window shows, or closes them, as Chrome's menu does.
  void (*toggle_devtools)(int32_t window);
  // Shows the window's sidebar beside its page, or hides it, the page filling the window: the app
  // then shows its own above the page.
  void (*show_sidebar)(int32_t window, bool shown);
  // Whether a page fills the window in full screen, as a video does.
  bool (*in_page_full_screen)(int32_t window);
  // Sets the settings Chrome applies itself: whether it warns before quitting, and whether its
  // Memory Saver unloads the tabs left aside.
  void (*apply_settings)(bool warn, bool suspend);
  // Adds `site`, a URL filter, to those whose tabs the profile keeps loaded, or takes it away. A
  // profile Chrome has not loaded is left as it is.
  void (*keep_awake)(const char* profile, const char* site, bool on);
  // The web pages the window's profile visited, or a Little Arbalete window's, whose address or title holds `text`, ignoring case, the
  // `count` most visited: a list of {"url", "title", "visits", "last"}, as `import_history` takes.
  void (*find_history)(int32_t window,
                       const char* text,
                       int32_t count,
                       ArbaleteHistoryAnswer answer,
                       void* context);
  // The page's own history, at once: a list of {"url", "title", "offset"} in order, each entry's
  // place from the current one, as `go_page` takes.
  void (*page_history)(int32_t page, ArbaleteHistoryAnswer answer, void* context);
  // Where the profile's downloads go, Chrome's Downloads folder if `folder` is empty, and whether
  // they ask where each time; Save Link As… and Save Image As… start from there. A profile Chrome
  // has not loaded is left as it is.
  void (*set_download_folder)(const char* profile, const char* folder, bool ask);
  // Deletes the profile, its tabs closed and its data gone: never "Default", Chrome's first one.
  void (*delete_profile)(const char* profile);
} ArbaleteEngine;

// What Chromium calls in the app.

// Once, before the first window. `engine` outlives the app.
void arbalete_engine_start(const ArbaleteEngine* engine);

// The window opened. `sidebar`, an NSView beside the page, lives as long as the window.
void arbalete_engine_window_opened(int32_t window, void* sidebar);
void arbalete_engine_window_closed(int32_t window);
// The window's keys ask for a command of the app's interface, by its name
// (app/src/command.rs): "show-overlay" for Chrome's new tab keys, "edit-url" for its address
// keys, which then open the Command Bar instead, "close" and "reopen" for those closing and
// reopening a tab. False if the app does not drive the window, whose keys stay Chrome's.
bool arbalete_engine_window_command(int32_t window, const char* command);

// The page shows in the window, in its profile's tabs: it opened there, or moved there from another
// window. `opener` is the page that opened it, 0 for none; `profile`, its profile's folder.
void arbalete_engine_page_opened(int32_t window, int32_t page, int32_t opener, const char* profile);
// The page became its window's active tab, in the profile the window shows.
void arbalete_engine_page_activated(int32_t window, int32_t page);
void arbalete_engine_page_title_changed(int32_t page, const char* title);
// The page's primary frame committed a navigation to `url`.
void arbalete_engine_page_url_changed(int32_t page, const char* url);
// The page started loading, or stopped.
void arbalete_engine_page_loading(int32_t page, bool loading);
// The page was unloaded as Chrome discards a tab, by Chrome, an extension or `restore_page`:
// showing it, or a reload, loads it again.
void arbalete_engine_page_discarded(int32_t page);
// The page's icon, from `url`: a PNG of `size` bytes.
void arbalete_engine_page_favicon(int32_t page,
                                  const char* url,
                                  const uint8_t* png,
                                  size_t size);
void arbalete_engine_page_closed(int32_t page);

// A download of a profile the app's windows show, started in this session, by an id unique in
// the session, from the page `page`, 0 for none: from `url`, saved at `path`, empty until Chrome picks it; `received` of `total` bytes, 0
// while unknown, at `speed` bytes a second. `state` is 0 in progress, 1 complete, 2 canceled, 3
// failed. Reported as it starts and at each change.
void arbalete_engine_download_updated(uint32_t download,
                                      int32_t page,
                                      const char* url,
                                      const char* path,
                                      int64_t received,
                                      int64_t total,
                                      int64_t speed,
                                      int32_t state);

// The user clicked in the page.
void arbalete_engine_page_clicked(int32_t page);

// The page asks the user, from its site `site`, for `asks`: Chromium's names for permissions,
// like "camera_stream", separated by commas. The prompt shows while its tab shows: Chrome takes
// it back as the tab hides, and asks again, with a new id, as it shows.
void arbalete_engine_permission_asked(int32_t page,
                                      uint32_t prompt,
                                      const char* site,
                                      const char* asks);
// The prompt went: answered, or taken back.
void arbalete_engine_permission_gone(uint32_t prompt);

// A Little Arbalete window opened: a popup window of a page or of the app. `bar`, an NSView,
// covers its toolbar and title bar, and lives as long as the window. Its keys ask for commands
// through arbalete_engine_window_command: "edit-url" and "open-little-in-space".
void arbalete_engine_little_opened(int32_t window, void* bar);
// The Little Arbalete window shows `page`, at `url`, titled `title`: as it opens, and as its page
// commits a navigation or changes its title.
void arbalete_engine_little_changed(int32_t window,
                                    int32_t page,
                                    const char* url,
                                    const char* title);
void arbalete_engine_little_closed(int32_t window);

// The window's Peek shows its card at `x`, `y`, `width` and `height`, in the window's points from
// its top left corner, its page below a bar 32 points tall that the app draws: as it opens and as
// the window changes size. It went, with `shown` false, closed by the app or by its page. Chrome's
// keys for closing a tab and opening a file ask for "close-peek" and "keep-peek" while it shows
// (arbalete_engine_window_command).
void arbalete_engine_peek_placed(int32_t window,
                                 bool shown,
                                 double x,
                                 double y,
                                 double width,
                                 double height);
// Peek's page is at `url`, and can go back, forward, and loads: at each change.
void arbalete_engine_peek_changed(int32_t window,
                                  const char* url,
                                  bool back,
                                  bool forward,
                                  bool loading);
// The page opens `url`, a web address: a link clicked with ⇧ (`shift`), which Chrome would open
// in a new window, or else a link the user follows to another site. True if the app shows it in
// Peek instead, and the page then does not go.
bool arbalete_engine_peek_link(int32_t page, const char* url, bool shift);

// A message of the app's DevTools session in the page: an answer or an event. The event
// {"method":"Inspector.detached"} tells that Chromium let the session go while the page stays: the
// app's next message starts a new one, which knows nothing of the old one.
void arbalete_engine_page_devtools(int32_t page, const char* message);

// The extensions with an action in the window's profile, each by its id and name.
void arbalete_engine_extension_actions(int32_t window,
                                       int32_t count,
                                       const char* const* ids,
                                       const char* const* names);

#ifdef __cplusplus
}  // extern "C"
#endif

#endif  // ARBALETE_APP_H_
