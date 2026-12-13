// Copyright 2026 The Arbalete Authors
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.

// Arbalete's own window (decision 0020, section 37): the sidebar, a view the app fills, and beside
// it the room where the pages show. Chromium's Browser sees it as its BrowserWindow, in place of
// Chrome's BrowserView; arbalete_window.mm drives it for the app.

#ifndef ARBALETE_BROWSER_ARBALETE_FRAME_H_
#define ARBALETE_BROWSER_ARBALETE_FRAME_H_

#import <AppKit/AppKit.h>

#include <map>
#include <memory>
#include <vector>

#include "base/callback_list.h"
#include "base/memory/raw_ptr.h"
#include "base/scoped_observation.h"
#include "chrome/browser/devtools/devtools_contents_resizing_strategy.h"
#include "components/infobars/core/infobar_container.h"
#include "ui/base/metadata/metadata_header_macros.h"
#include "ui/views/view.h"
#include "ui/views/widget/widget_delegate.h"
#include "ui/views/widget/widget_observer.h"

class BrowserWindowInterface;
class ContentsWebView;
class InfoBarContainerView;
class StatusBubble;

namespace content {
class WebContents;
}

namespace views {
class Widget;
}

namespace arbalete {

class Pane;

// Where the window's pages show: the active tab's, or the split's of up to four pages, as the app
// lays it out (app/src/chrome/tabs.rs), under Chrome's infobars.
class Room : public views::View, public infobars::InfoBarContainer::Delegate {
  METADATA_HEADER(Room, views::View)

 public:
  explicit Room(BrowserWindowInterface* browser);
  ~Room() override;

  // Shows the active tab's page: alone, unless the split shown has it.
  void ShowActive(content::WebContents* contents);
  // Shows `pages`, each taking its part of the room, side by side or one above the other; the
  // active tab must be one of them. Fewer than two shows the active tab alone.
  void ShowPanes(const std::vector<content::WebContents*>& pages,
                 std::vector<double> parts,
                 bool stacked);
  // A tab leaves the window, or swaps its page for another.
  void Forget(content::WebContents* contents);
  void Replace(content::WebContents* old_contents,
               content::WebContents* new_contents);

  // Those of a page leaving the window go with it.
  void ForgetInfoBars();

  // The pane that shows `contents`, null for none.
  Pane* PaneOf(const content::WebContents* contents) const;
  // The active tab's, or the first one while no tab shows.
  Pane* ActivePane() const;
  std::vector<StatusBubble*> GetStatusBubbles() const;

  // views::View:
  void Layout(PassKey) override;

 private:
  void Set(std::vector<content::WebContents*> pages);
  std::vector<gfx::Rect> Rects(const gfx::Rect& area) const;

  // infobars::InfoBarContainer::Delegate:
  void InfoBarContainerStateChanged(bool is_animating) override;

  const raw_ptr<BrowserWindowInterface> browser_;
  // The panes shown, in order, then those kept for later.
  std::vector<raw_ptr<Pane>> panes_;
  size_t shown_ = 0;
  std::vector<double> parts_;
  bool stacked_ = false;
  raw_ptr<InfoBarContainerView> infobars_;
};

// The window itself, around its sidebar and the room of the profile shown: one browser per profile
// of the window's Spaces, its pages in its own room (decision 0020, section 38).
class Frame : public views::WidgetDelegate, public views::WidgetObserver {
 public:
  explicit Frame(BrowserWindowInterface* browser);
  ~Frame() override;

  // The window the browser's pages show in, null when it is one of Chrome's.
  static Frame* From(const BrowserWindowInterface* browser);
  // The window a browser made now joins, rather than a window of its own.
  static Frame*& Joining();

  // The window's id for the app: its first browser's.
  int32_t id() const { return id_; }
  views::Widget* widget() const { return widget_.get(); }
  const std::vector<raw_ptr<BrowserWindowInterface>>& browsers() const { return browsers_; }
  // The browser of the profile shown, whose room shows.
  BrowserWindowInterface* shown() const { return shown_; }
  Room* room() const { return RoomOf(shown_); }
  Room* RoomOf(const BrowserWindowInterface* browser) const;
  NSView* sidebar() const { return sidebar_; }
  // What Chrome's bubbles hang from: the room's top right corner.
  views::View* corner() const { return corner_; }
  // What an extension's popup hangs from: the sidebar's right edge, `y` points from the top.
  views::View* AnchorAt(int y);

  // A browser joins the window, with its room, or leaves it.
  void Add(BrowserWindowInterface* browser);
  void Remove(BrowserWindowInterface* browser);
  // Shows the browser's room in place of the other's. False if it already showed.
  bool Show(BrowserWindowInterface* browser);
  // Closes the browsers, each page free to ask the user to stay.
  void Close(std::vector<raw_ptr<BrowserWindowInterface>> browsers);

  // Shows the sidebar beside the room, or hides it, laid out now: the app then shows its own over
  // the page.
  void ShowSidebar(bool shown);
  // Lays the window out now, rather than at the next frame, which a hidden window never draws.
  void LayOut();
  void Place();
  // Gives the active page its focus back, once the window is active: a page that takes the focus
  // brings its window in front.
  void RestoreFocus();

  // views::WidgetDelegate:
  std::u16string GetWindowTitle() const override;
  bool ShouldSaveWindowPlacement() const override;
  void SaveWindowPlacement(const gfx::Rect& bounds,
                           ui::mojom::WindowShowState show_state) override;
  bool GetSavedWindowPlacement(
      const views::Widget* widget,
      gfx::Rect* bounds,
      ui::mojom::WindowShowState* show_state) const override;

  // views::WidgetObserver:
  void OnWidgetActivationChanged(views::Widget* widget, bool active) override;

 private:
  void ActiveChanged();
  void CloseRequested(views::Widget::ClosedReason reason);

  const int32_t id_;
  std::vector<raw_ptr<BrowserWindowInterface>> browsers_;
  raw_ptr<BrowserWindowInterface> shown_ = nullptr;
  std::map<const BrowserWindowInterface*, raw_ptr<Room>> rooms_;
  std::unique_ptr<views::Widget> widget_;
  raw_ptr<views::View> body_ = nullptr;
  raw_ptr<views::View> corner_ = nullptr;
  raw_ptr<views::View> anchor_ = nullptr;
  NSView* __strong sidebar_ = nil;
  bool sidebar_shown_ = true;
  bool restores_focus_ = false;
  base::CallbackListSubscription active_changed_;
};

// Once the browser has its tabs and its features: what Chromium expects of every window, and this
// one shows none of.
void CompleteFrame(BrowserWindowInterface* browser);

}  // namespace arbalete

#endif  // ARBALETE_BROWSER_ARBALETE_FRAME_H_
