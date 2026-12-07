// Copyright 2026 The Arbalete Authors
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.

#include "arbalete/browser/arbalete_window.h"

#import <AppKit/AppKit.h>
#include <dlfcn.h>

#include <map>
#include <memory>
#include <string>
#include <vector>

#include "arbalete/app.h"
#include "base/apple/bundle_locations.h"
#include "base/environment.h"
#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "chrome/browser/extensions/extension_action_runner.h"
#include "chrome/browser/extensions/extension_tab_util.h"
#include "chrome/browser/extensions/extension_view_host.h"
#include "chrome/browser/extensions/extension_view_host_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/extensions/extension_popup_types.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model_observer.h"
#include "chrome/browser/ui/tabs/vertical_tab_strip_state_controller.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/browser/ui/views/extensions/extension_popup.h"
#include "chrome/browser/ui/views/frame/tab_strip_region_view.h"
#include "chrome/common/pref_names.h"
#include "components/prefs/pref_service.h"
#include "components/signin/public/base/signin_pref_names.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"
#include "extensions/browser/extension_action.h"
#include "extensions/browser/extension_action_manager.h"
#include "extensions/browser/extension_registry.h"
#include "extensions/browser/extension_registry_observer.h"
#include "extensions/common/extension.h"
#include "ui/views/view_class_properties.h"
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
  decltype(&arbalete_engine_extension_actions) extension_actions;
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
        !find(app->page_closed, "arbalete_engine_page_closed") ||
        !find(app->extension_actions, "arbalete_engine_extension_actions")) {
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

// A window the app drives: its sidebar's view, its tabs' pages and its extensions' actions.
class Window : public TabStripModelObserver,
               public views::ViewObserver,
               public extensions::ExtensionRegistryObserver {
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
      // What extension popups hang from: Views anchors bubbles only to views.
      anchor_ = column_->AddChildView(std::make_unique<views::View>());
      anchor_->SetProperty(views::kViewIgnoredByLayoutKey, true);
    }
    Place();
    GetApp()->window_opened(id_, (__bridge void*)sidebar_);
    TabStripModel* tabs = browser_->GetTabStripModel();
    tabs->AddObserver(this);
    for (int i = 0; i < tabs->count(); ++i) {
      Opened(tabs->GetWebContentsAt(i));
    }
    registry_observation_.Observe(
        extensions::ExtensionRegistry::Get(browser_->GetProfile()));
    ReportActions();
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

  // What Chrome's toolbar button does: runs the action on the active tab, which grants the
  // extension the tab (activeTab), and shows its popup at the sidebar's right edge. Views only
  // takes a corner arrow for it: any other one fails a CHECK.
  void RunExtensionAction(const std::string& id, int32_t y) {
    Profile* profile = browser_->GetProfile();
    const extensions::Extension* extension =
        extensions::ExtensionRegistry::Get(profile)
            ->enabled_extensions()
            .GetByID(id);
    content::WebContents* contents =
        browser_->GetTabStripModel()->GetActiveWebContents();
    if (!extension || !contents || !anchor_) {
      return;
    }
    auto* runner =
        extensions::ExtensionActionRunner::GetForWebContents(contents);
    if (!runner ||
        runner->RunAction(extension, /*grant_tab_permissions=*/true) !=
            extensions::ExtensionAction::ShowAction::kShowPopup) {
      return;
    }
    GURL url = extensions::ExtensionActionManager::Get(profile)
                   ->GetExtensionAction(*extension)
                   ->GetPopupUrl(extensions::ExtensionTabUtil::GetTabId(contents));
    anchor_->SetBounds(column_->width(), y, 1, 1);
    ExtensionPopup::ShowPopup(
        browser_,
        extensions::ExtensionViewHostFactory::CreatePopupHost(*extension, url,
                                                              browser_),
        views::BubbleAnchor(anchor_.get()), views::BubbleBorder::TOP_LEFT,
        PopupShowAction::kShow, base::DoNothing());
  }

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

  void ReportActions() {
    Profile* profile = browser_->GetProfile();
    auto* manager = extensions::ExtensionActionManager::Get(profile);
    std::vector<std::string> ids, names;
    for (const auto& extension :
         extensions::ExtensionRegistry::Get(profile)->enabled_extensions()) {
      if (extension->is_extension() &&
          manager->GetExtensionAction(*extension)) {
        ids.push_back(extension->id());
        names.push_back(extension->name());
      }
    }
    std::vector<const char*> id_pointers, name_pointers;
    for (size_t i = 0; i < ids.size(); ++i) {
      id_pointers.push_back(ids[i].c_str());
      name_pointers.push_back(names[i].c_str());
    }
    GetApp()->extension_actions(id_, static_cast<int32_t>(ids.size()),
                                id_pointers.data(), name_pointers.data());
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
    anchor_ = nullptr;
  }

  // extensions::ExtensionRegistryObserver:
  void OnExtensionLoaded(content::BrowserContext*,
                         const extensions::Extension*) override {
    ReportActions();
  }
  void OnExtensionUnloaded(content::BrowserContext*,
                           const extensions::Extension*,
                           extensions::UnloadedExtensionReason) override {
    ReportActions();
  }

  raw_ptr<BrowserView> browser_view_;
  raw_ptr<BrowserWindowInterface> browser_;
  const int32_t id_;
  raw_ptr<views::View> column_ = nullptr;
  raw_ptr<views::View> anchor_ = nullptr;
  NSView* __strong sidebar_ = nil;
  base::ScopedObservation<extensions::ExtensionRegistry,
                          extensions::ExtensionRegistryObserver>
      registry_observation_{this};
};

// ArbaleteEngine (arbalete/app.h):

Window* Find(int32_t window) {
  for (auto& [browser, open] : Windows()) {
    if (open->id() == window) {
      return open.get();
    }
  }
  return nullptr;
}

int32_t OpenPage(int32_t window, const char* url) {
  Window* open = Find(window);
  if (!open) {
    return 0;
  }
  content::WebContents* contents =
      chrome::AddAndReturnTabAt(open->browser(), GURL(url), -1, false);
  return contents ? IdOf(contents) : 0;
}

void Post(void (*task)(void*), void* context, int64_t delay_ms) {
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
      FROM_HERE,
      base::BindOnce([](void (*task)(void*), void* context) { task(context); },
                     task, context),
      base::Milliseconds(delay_ms));
}

void RunExtensionAction(int32_t window, const char* extension, int32_t y) {
  if (Window* open = Find(window)) {
    open->RunExtensionAction(extension, y);
  }
}

constexpr ArbaleteEngine kEngine = {&OpenPage, &Post, &RunExtensionAction};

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
