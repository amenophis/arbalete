// Copyright 2026 The Arbalete Authors
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.

// What Chromium asks of Arbalete, through the patches (engine/patches): its own window, in place of
// Chrome's (decision 0020, section 37), driven by the Rust app.

#ifndef ARBALETE_BROWSER_ARBALETE_WINDOW_H_
#define ARBALETE_BROWSER_ARBALETE_WINDOW_H_

#include <memory>

class BrowserView;
class BrowserWindow;
class BrowserWindowInterface;
class ContentsWebView;
class ExclusiveAccessContext;
class FindBarOwner;

namespace content {
class NavigationThrottleRegistry;
struct OpenURLParams;
class WebContents;
}  // namespace content

namespace views {
class FocusManager;
class View;
}  // namespace views

namespace arbalete {

// Whether the browser shows in Arbalete's own window: the normal ones, not those incognito, the
// popups or the apps'.
bool IsArbaleteWindow(const BrowserWindowInterface* browser);

// That window, made before the browser's features.
BrowserWindow* CreateFrameWindow(BrowserWindowInterface* browser);

// What the browser's features take from it, null when it is one of Chrome's.
views::FocusManager* FocusManagerOf(BrowserWindowInterface* browser);
std::unique_ptr<ExclusiveAccessContext> CreateExclusiveAccessContext(
    BrowserWindowInterface* browser);
std::unique_ptr<FindBarOwner> CreateFindBarOwner(BrowserWindowInterface* browser);

// The view that shows `contents` in it, null for none.
ContentsWebView* ContentsViewOf(const BrowserWindowInterface* browser,
                                const content::WebContents* contents);

// What Chrome's toasts, like that of a link copied, hang from in it: the top of the active page.
views::View* ToastAnchorOf(const BrowserWindowInterface* browser);

// Docks the developer tools of `contents` beside it, or takes them away, as they ask.
void UpdateDevTools(const content::WebContents* contents);

// Before the window exists: starts the app with the first one.
void InitWindow(BrowserWindowInterface* browser);

// Once the browser has its window and features: gives the app the window and its sidebar's view.
void AttachToWindow(BrowserWindowInterface* browser);

// The same for a popup, which stays Chrome's window: a Little Arbalete one.
void AttachToBrowserView(BrowserView* browser_view);

// Whether the link the tab `source` opens in a new window, clicked with ⇧, shows in Peek instead,
// which the app then opens: Chrome's own navigation then stops.
bool OpenInPeek(content::WebContents* source,
                const content::OpenURLParams& params);

// Adds Arbalete's throttle to a navigation: the app shows a link the user follows from a pinned
// tab or a favorite to another site in Peek, rather than the tab following it.
void AddThrottles(content::NavigationThrottleRegistry& registry);

// Before the window goes.
void DetachFromWindow(BrowserWindowInterface* browser);

}  // namespace arbalete

#endif  // ARBALETE_BROWSER_ARBALETE_WINDOW_H_
