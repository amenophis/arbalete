// Copyright 2026 The Arbalete Authors
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.

#include "arbalete/browser/arbalete_window.h"

#import <AppKit/AppKit.h>
#include <dlfcn.h>

#include <map>
#include <memory>
#include <string>

#include "arbalete/app.h"
#include "base/apple/bundle_locations.h"
#include "base/environment.h"
#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/no_destructor.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model_observer.h"
#include "chrome/browser/ui/tabs/vertical_tab_strip_state_controller.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/browser/ui/views/frame/tab_strip_region_view.h"
#include "chrome/common/pref_names.h"
#include "components/prefs/pref_service.h"
#include "components/signin/public/base/signin_pref_names.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"
#include "ui/views/view.h"
#include "ui/views/view_observer.h"
#include "ui/views/widget/widget.h"

namespace arbalete {

namespace {

// The Rust app's arbalete_engine_* functions (arbalete/app.h).
struct App {
  decltype(&arbalete_engine_start) start;
  decltype(&arbalete_engine_window_opened) window_opened;
  decltype(&arbalete_engine_window_closed) window_closed;
  decltype(&arbalete_engine_page_opened) page_opened;
  decltype(&arbalete_engine_page_title_changed) page_title_changed;
  decltype(&arbalete_engine_page_url_changed) page_url_changed;
  decltype(&arbalete_engine_page_closed) page_closed;
};

// The app, loaded rather than linked, as Chromium links its own Rust standard library: from the
// framework's Libraries, or ARBALETE_LIBRARY in development. Null without it: Chrome then runs
// with an empty column for a sidebar.
const App* GetApp() {
  static const App* app = []() -> const App* {
    std::string path =
        base::Environment::Create()->GetVar("ARBALETE_LIBRARY").value_or(
            base::apple::FrameworkBundlePath()
                .Append("Libraries/libarbalete.dylib")
                .value());
    void* library = dlopen(path.c_str(), RTLD_NOW | RTLD_LOCAL);
    if (!library) {
      LOG(ERROR) << "Arbalete: cannot load the app: " << dlerror();
      return nullptr;
    }
    auto find = [library](auto& function, const char* name) {
      function = reinterpret_cast<std::remove_reference_t<decltype(function)>>(
          dlsym(library, name));
      return function != nullptr;
    };
    auto* app = new App;
    if (!find(app->start, "arbalete_engine_start") ||
        !find(app->window_opened, "arbalete_engine_window_opened") ||
        !find(app->window_closed, "arbalete_engine_window_closed") ||
        !find(app->page_opened, "arbalete_engine_page_opened") ||
        !find(app->page_title_changed, "arbalete_engine_page_title_changed") ||
        !find(app->page_url_changed, "arbalete_engine_page_url_changed") ||
        !find(app->page_closed, "arbalete_engine_page_closed")) {
      LOG(ERROR) << "Arbalete: " << path << " is not the app this Chromium takes";
      delete app;
      return nullptr;
    }
    return app;
  }();
  return app;
}

int32_t IdOf(content::WebContents* contents) {
  return tabs::TabInterface::GetFromContents(contents)->GetHandle().raw_value();
}

// What a tab's page tells the app, for as long as the page lives.
class PageObserver : public content::WebContentsObserver,
                     public content::WebContentsUserData<PageObserver> {
 public:
  ~PageObserver() override = default;

 private:
  friend class content::WebContentsUserData<PageObserver>;

  explicit PageObserver(content::WebContents* contents)
      : content::WebContentsObserver(contents),
        content::WebContentsUserData<PageObserver>(*contents),
        id_(IdOf(contents)) {}

  // content::WebContentsObserver:
  void TitleWasSet(content::NavigationEntry*) override {
    GetApp()->page_title_changed(
        id_, base::UTF16ToUTF8(web_contents()->GetTitle()).c_str());
  }
  void DidFinishNavigation(content::NavigationHandle* navigation) override {
    if (navigation->IsInPrimaryMainFrame() && navigation->HasCommitted()) {
      GetApp()->page_url_changed(id_, navigation->GetURL().spec().c_str());
    }
  }
  void WebContentsDestroyed() override { GetApp()->page_closed(id_); }

  const int32_t id_;

  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(PageObserver);

class Window;

std::map<BrowserWindowInterface*, std::unique_ptr<Window>>& Windows() {
  static base::NoDestructor<
      std::map<BrowserWindowInterface*, std::unique_ptr<Window>>>
      windows;
  return *windows;
}

// A window the app drives: its sidebar's view, and its tabs' pages.
class Window : public TabStripModelObserver, public views::ViewObserver {
 public:
  explicit Window(BrowserView* browser_view)
      : browser_view_(browser_view),
        browser_(browser_view->browser()),
        id_(browser_->GetSessionID().id()) {
    HideGoogleUi(browser_->GetProfile()->GetPrefs());
    sidebar_ = [[NSView alloc] init];
    NSView* content = Content();
    // Beside Views' content view, not in it: the content view turns clicks on the empty vertical
    // tab strip into window drags before its subviews see them. Just above it, so the window's
    // buttons stay on top.
    [content.superview addSubview:sidebar_
                       positioned:NSWindowAbove
                       relativeTo:content];
    column_ = browser_view_->tab_strip_view();
    if (column_) {
      column_->AddObserver(this);
    }
    Place();
    GetApp()->window_opened(id_, (__bridge void*)sidebar_);
    TabStripModel* tabs = browser_->GetTabStripModel();
    tabs->AddObserver(this);
    for (int i = 0; i < tabs->count(); ++i) {
      Opened(tabs->GetWebContentsAt(i));
    }
  }

  ~Window() override {
    browser_->GetTabStripModel()->RemoveObserver(this);
    if (column_) {
      column_->RemoveObserver(this);
    }
    GetApp()->window_closed(id_);
    [sidebar_ removeFromSuperview];
  }

  int32_t id() const { return id_; }
  BrowserWindowInterface* browser() { return browser_; }

 private:
  // Google's UI that prefs turn off, with no patch: the Google New Tab page and sign-in.
  static void HideGoogleUi(PrefService* prefs) {
    prefs->SetString(prefs::kNewTabPageLocationOverride, "about:blank");
    prefs->SetBoolean(prefs::kSigninAllowed, false);
  }

  NSView* Content() {
    return browser_view_->GetWidget()
        ->GetNativeWindow()
        .GetNativeNSWindow()
        .contentView;
  }

  // Lays the sidebar over the column Chrome keeps for its vertical tabs.
  void Place() {
    if (!column_) {
      sidebar_.hidden = YES;
      return;
    }
    NSView* content = Content();
    gfx::Rect r = column_->ConvertRectToWidget(column_->GetLocalBounds());
    sidebar_.hidden = !column_->GetVisible();
    sidebar_.frame = [content
        convertRect:NSMakeRect(r.x(), content.bounds.size.height - r.bottom(),
                               r.width(), r.height())
             toView:content.superview];
  }

  void Opened(content::WebContents* contents) {
    PageObserver::CreateForWebContents(contents);
    GetApp()->page_opened(id_, IdOf(contents));
  }

  // TabStripModelObserver:
  void OnTabStripModelChanged(TabStripModel*,
                              const TabStripModelChange& change,
                              const TabStripSelectionChange&) override {
    if (change.type() != TabStripModelChange::kInserted) {
      return;
    }
    for (const auto& inserted : change.GetInsert()->contents) {
      Opened(inserted.contents);
    }
  }

  // views::ViewObserver:
  void OnViewBoundsChanged(views::View*) override { Place(); }
  void OnViewVisibilityChanged(views::View*, views::View*, bool) override {
    Place();
  }
  void OnViewIsDeleting(views::View* view) override {
    view->RemoveObserver(this);
    column_ = nullptr;
  }

  raw_ptr<BrowserView> browser_view_;
  raw_ptr<BrowserWindowInterface> browser_;
  const int32_t id_;
  raw_ptr<views::View> column_ = nullptr;
  NSView* __strong sidebar_ = nil;
};

// ArbaleteEngine (arbalete/app.h):

int32_t OpenPage(int32_t window, const char* url) {
  for (auto& [browser, open] : Windows()) {
    if (open->id() == window) {
      content::WebContents* contents =
          chrome::AddAndReturnTabAt(browser, GURL(url), -1, false);
      return contents ? IdOf(contents) : 0;
    }
  }
  return 0;
}

void Post(void (*task)(void*), void* context, int64_t delay_ms) {
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
      FROM_HERE,
      base::BindOnce([](void (*task)(void*), void* context) { task(context); },
                     task, context),
      base::Milliseconds(delay_ms));
}

constexpr ArbaleteEngine kEngine = {&OpenPage, &Post};

// Waits for the browser view to be in its window, which Chrome makes once the view exists.
class Pending : public views::ViewObserver {
 public:
  explicit Pending(BrowserView* browser_view) {
    browser_view->AddObserver(this);
  }

  void OnViewAddedToWidget(views::View* view) override {
    view->RemoveObserver(this);
    Attach(static_cast<BrowserView*>(view));
    delete this;
  }
  void OnViewIsDeleting(views::View* view) override {
    view->RemoveObserver(this);
    delete this;
  }

  static void Attach(BrowserView* browser_view) {
    Windows()[browser_view->browser()] = std::make_unique<Window>(browser_view);
  }
};

}  // namespace

bool IsArbaleteWindow(const BrowserWindowInterface* browser) {
  return browser->GetType() == BrowserWindowInterface::TYPE_NORMAL;
}

void InitWindow(BrowserWindowInterface* browser) {
  if (!IsArbaleteWindow(browser) || !GetApp()) {
    return;
  }
  static bool started = false;
  if (!started) {
    started = true;
    GetApp()->start(&kEngine);
  }
  if (auto* controller = tabs::VerticalTabStripStateController::From(browser)) {
    controller->SetVerticalTabsEnabled(true);
  }
}

void AttachToBrowserView(BrowserView* browser_view) {
  if (!IsArbaleteWindow(browser_view->browser()) || !GetApp()) {
    return;
  }
  if (browser_view->GetWidget()) {
    Pending::Attach(browser_view);
    return;
  }
  new Pending(browser_view);
}

void DetachFromWindow(BrowserWindowInterface* browser) {
  Windows().erase(browser);
}

}  // namespace arbalete
