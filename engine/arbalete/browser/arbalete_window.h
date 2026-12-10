// Copyright 2026 The Arbalete Authors
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.

// Arbalete in Chrome's window (decision 0020, option C): its sidebar over the column Chrome keeps
// for its vertical tabs, in place of the tab strip and toolbar, driven by the Rust app.

#ifndef ARBALETE_BROWSER_ARBALETE_WINDOW_H_
#define ARBALETE_BROWSER_ARBALETE_WINDOW_H_

#include <optional>

#include "ui/gfx/geometry/rect.h"

class BrowserView;
class BrowserWindowInterface;

namespace content {
class NavigationThrottleRegistry;
struct OpenURLParams;
class WebContents;
}  // namespace content

namespace arbalete {

// Whether Arbalete's interface replaces Chrome's in the window: in normal windows, not in
// incognito ones, popups or apps' windows.
bool IsArbaleteWindow(const BrowserWindowInterface* browser);

// Before the window's views exist: starts the app with the first window, and makes Chrome lay
// its tabs out vertically, which keeps a column for the sidebar.
void InitWindow(BrowserWindowInterface* browser);

// Once they exist: gives the app the window and its sidebar's view.
void AttachToBrowserView(BrowserView* browser_view);

// Whether the app hides the window's sidebar, whose column Chrome then does not keep.
bool IsSidebarHidden(const BrowserWindowInterface* browser);

// Where the window's active page shows in `area`, its contents' room, while the window shows a
// split of Arbalete's; none otherwise, where Chrome lays it out.
std::optional<gfx::Rect> ActivePane(const BrowserView* browser_view,
                                    const gfx::Rect& area);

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
