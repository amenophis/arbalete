// Copyright 2026 The Arbalete Authors
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.

#include "arbalete/browser/arbalete_window.h"

#import <AppKit/AppKit.h>
#include <dlfcn.h>

#include <algorithm>
#include <map>
#include <memory>
#include <string>
#include <vector>

#include "arbalete/app.h"
#include "base/apple/bundle_locations.h"
#include "base/compiler_specific.h"
#include "base/containers/span.h"
#include "base/environment.h"
#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/i18n/case_conversion.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/functional/callback_helpers.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_multi_source_observation.h"
#include "base/scoped_observation.h"
#include "base/strings/string_view_util.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/bind_post_task.h"
#include "base/task/single_thread_task_runner.h"
#include "base/task/thread_pool.h"
#include "base/time/time.h"
#include "components/history/core/browser/history_service.h"
#include "components/history/core/browser/url_database.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/extensions/extension_action_runner.h"
#include "chrome/browser/extensions/webstore_install_with_prompt.h"
#include "chrome/browser/extensions/extension_tab_util.h"
#include "chrome/browser/extensions/extension_view_host.h"
#include "chrome/browser/extensions/extension_view_host_factory.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/file_select_helper.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/resource_coordinator/lifecycle_unit_state.mojom.h"
#include "chrome/browser/resource_coordinator/tab_lifecycle_unit_external.h"
#include "chrome/browser/sessions/exit_type_service.h"
#include "chrome/browser/tab_list/tab_removed_reason.h"
#include "chrome/browser/ui/browser_commands.h"
#include "chrome/browser/ui/browser_tabrestore.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/cocoa/accelerators_cocoa.h"
#include "chrome/browser/ui/extensions/extension_popup_types.h"
#include "chrome/browser/ui/fullscreen_util_mac.h"
#include "chrome/browser/ui/navigator/browser_navigator.h"
#include "chrome/browser/ui/navigator/browser_navigator_params.h"
#include "chrome/browser/history/history_service_factory.h"
#include "chrome/browser/ui/tabs/tab_muted_utils.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model_observer.h"
#include "chrome/browser/ui/tabs/vertical_tab_strip_state_controller.h"
#include "chrome/browser/ui/views/extensions/extension_popup.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/browser/ui/views/frame/multi_contents_view.h"
#include "chrome/browser/ui/views/frame/tab_strip_region_view.h"
#include "chrome/browser/ui/views/toolbar/toolbar_view.h"
#include "chrome/common/pref_names.h"
#include "components/download/public/common/download_item.h"
#include "components/favicon/content/content_favicon_driver.h"
#include "components/favicon/core/favicon_driver_observer.h"
#include "components/performance_manager/public/user_tuning/prefs.h"
#include "components/permissions/permission_prompt.h"
#include "components/permissions/permission_request.h"
#include "components/permissions/permission_request_manager.h"
#include "components/permissions/request_type.h"
#include "components/permissions/resolvers/permission_prompt_options.h"
#include "components/prefs/pref_service.h"
#include "components/prefs/scoped_user_pref_update.h"
#include "components/sessions/core/serialized_navigation_entry.h"
#include "components/sessions/core/serialized_user_agent_override.h"
#include "components/signin/public/base/signin_pref_names.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/browser_thread.h"
#include "base/strings/string_util.h"
#include "services/network/public/mojom/cookie_manager.mojom.h"
#include "net/cookies/cookie_options.h"
#include "net/cookies/canonical_cookie.h"
#include "content/public/browser/storage_partition.h"
#include "components/password_manager/core/browser/password_string.h"
#include "components/password_manager/core/browser/password_store/stored_credential.h"
#include "components/password_manager/core/browser/password_store/password_store_interface.h"
#include "components/password_manager/core/browser/password_store/password_store_consumer.h"
#include "chrome/browser/password_manager/factories/profile_password_store_factory.h"
#include "content/public/browser/devtools_agent_host.h"
#include "content/public/browser/devtools_agent_host_client.h"
#include "content/public/browser/download_item_utils.h"
#include "content/public/browser/download_manager.h"
#include "content/public/browser/file_select_listener.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/navigation_entry.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/navigation_throttle.h"
#include "content/public/browser/navigation_throttle_registry.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/reload_type.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_delegate.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"
#include "extensions/browser/extension_action.h"
#include "extensions/browser/extension_action_manager.h"
#include "extensions/browser/extension_registry.h"
#include "extensions/browser/extension_registry_observer.h"
#include "extensions/common/extension.h"
#include "third_party/blink/public/common/input/web_input_event.h"
#include "third_party/blink/public/mojom/choosers/file_chooser.mojom.h"
#include "third_party/blink/public/mojom/window_features/window_features.mojom.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/base/page_transition_types.h"
#include "ui/compositor/layer.h"
#include "ui/gfx/image/image.h"
#include "ui/views/controls/webview/webview.h"
#include "ui/views/focus/focus_manager.h"
#include "ui/views/view.h"
#include "ui/views/view_class_properties.h"
#include "ui/views/view_observer.h"
#include "ui/views/widget/widget.h"
#include "url/origin.h"

namespace arbalete {

namespace {

// The Rust app's arbalete_engine_* functions (arbalete/app.h).
struct App {
  decltype(&arbalete_engine_start) start;
  decltype(&arbalete_engine_window_opened) window_opened;
  decltype(&arbalete_engine_window_closed) window_closed;
  decltype(&arbalete_engine_window_command) window_command;
  decltype(&arbalete_engine_page_opened) page_opened;
  decltype(&arbalete_engine_page_activated) page_activated;
  decltype(&arbalete_engine_page_title_changed) page_title_changed;
  decltype(&arbalete_engine_page_url_changed) page_url_changed;
  decltype(&arbalete_engine_page_loading) page_loading;
  decltype(&arbalete_engine_page_discarded) page_discarded;
  decltype(&arbalete_engine_page_favicon) page_favicon;
  decltype(&arbalete_engine_page_closed) page_closed;
  decltype(&arbalete_engine_extension_actions) extension_actions;
  decltype(&arbalete_engine_download_updated) download_updated;
  decltype(&arbalete_engine_permission_asked) permission_asked;
  decltype(&arbalete_engine_permission_gone) permission_gone;
  decltype(&arbalete_engine_page_clicked) page_clicked;
  decltype(&arbalete_engine_little_opened) little_opened;
  decltype(&arbalete_engine_little_changed) little_changed;
  decltype(&arbalete_engine_little_closed) little_closed;
  decltype(&arbalete_engine_peek_placed) peek_placed;
  decltype(&arbalete_engine_peek_changed) peek_changed;
  decltype(&arbalete_engine_peek_link) peek_link;
  decltype(&arbalete_engine_page_devtools) page_devtools;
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
        !find(app->window_command, "arbalete_engine_window_command") ||
        !find(app->page_opened, "arbalete_engine_page_opened") ||
        !find(app->page_activated, "arbalete_engine_page_activated") ||
        !find(app->page_title_changed, "arbalete_engine_page_title_changed") ||
        !find(app->page_url_changed, "arbalete_engine_page_url_changed") ||
        !find(app->page_loading, "arbalete_engine_page_loading") ||
        !find(app->page_discarded, "arbalete_engine_page_discarded") ||
        !find(app->page_favicon, "arbalete_engine_page_favicon") ||
        !find(app->page_closed, "arbalete_engine_page_closed") ||
        !find(app->extension_actions, "arbalete_engine_extension_actions") ||
        !find(app->download_updated, "arbalete_engine_download_updated") ||
        !find(app->permission_asked, "arbalete_engine_permission_asked") ||
        !find(app->permission_gone, "arbalete_engine_permission_gone") ||
        !find(app->page_clicked, "arbalete_engine_page_clicked") ||
        !find(app->little_opened, "arbalete_engine_little_opened") ||
        !find(app->little_changed, "arbalete_engine_little_changed") ||
        !find(app->little_closed, "arbalete_engine_little_closed") ||
        !find(app->peek_placed, "arbalete_engine_peek_placed") ||
        !find(app->peek_changed, "arbalete_engine_peek_changed") ||
        !find(app->peek_link, "arbalete_engine_peek_link") ||
        !find(app->page_devtools, "arbalete_engine_page_devtools")) {
      LOG(ERROR) << "Arbalete: " << path << " is not the app this Chromium takes";
      delete app;
      return nullptr;
    }
    return app;
  }();
  return app;
}

int32_t IdOf(const tabs::TabInterface* tab) {
  return tab ? tab->GetHandle().raw_value() : 0;
}

int32_t IdOf(content::WebContents* contents) {
  return IdOf(tabs::TabInterface::GetFromContents(contents));
}

// A page's tab, by its id; null once it closed.
tabs::TabInterface* TabOf(int32_t page) {
  return tabs::TabHandle(page).Get();
}

// The app's permission prompt, in place of Chrome's bubble, which would hang from the location
// bar the window hides (app/src/chrome/permission_prompt.rs). Chrome destroys it as its tab hides
// and makes it again as the tab shows, so the app shows the prompts of the tabs its windows show.
class Prompt : public permissions::PermissionPrompt {
 public:
  static std::unique_ptr<PermissionPrompt> Create(content::WebContents* contents,
                                                  Delegate* delegate) {
    return std::make_unique<Prompt>(contents, delegate);
  }

  Prompt(content::WebContents* contents, Delegate* delegate)
      : delegate_(delegate) {
    static uint32_t next = 0;
    id_ = ++next;
    All()[id_] = this;
    // Chromium's own names for what is asked, like "camera_stream".
    std::string asks;
    for (const auto& request : delegate->Requests()) {
      const char* key =
          permissions::PermissionKeyForRequestType(request->request_type());
      // One with no name, which the app turns down.
      key = key ? key : "unknown";
      asks += asks.empty() ? key : std::string(",") + key;
    }
    GetApp()->permission_asked(IdOf(contents), id_,
                               std::string(delegate->GetRequestingOrigin().host()).c_str(),
                               asks.c_str());
  }

  ~Prompt() override {
    All().erase(id_);
    GetApp()->permission_gone(id_);
  }

  // Gives the site the user's answer, which destroys the prompt.
  static void Answer(uint32_t id, bool allow) {
    auto prompt = All().find(id);
    if (prompt == All().end()) {
      return;
    }
    Delegate* delegate = prompt->second->delegate_;
    if (!allow) {
      delegate->Deny(std::monostate());
      return;
    }
    // A location request with options takes the accuracy Chrome offers first.
    if (delegate->Requests()[0]->GetContentSettingsType() ==
        ContentSettingsType::GEOLOCATION_WITH_OPTIONS) {
      delegate->Accept(GeolocationPromptOptions{
          delegate->GetInitialGeolocationAccuracySelection()});
    } else {
      delegate->Accept(std::monostate());
    }
  }

  // permissions::PermissionPrompt:
  bool UpdateAnchor() override { return true; }
  TabSwitchingBehavior GetTabSwitchingBehavior() override {
    return kDestroyPromptButKeepRequestPending;
  }
  permissions::PermissionPromptDisposition GetPromptDisposition()
      const override {
    return permissions::PermissionPromptDisposition::ANCHORED_BUBBLE;
  }
  bool IsAskPrompt() const override { return true; }
  std::optional<gfx::Rect> GetViewBoundsInScreen() const override {
    return std::nullopt;
  }
  std::vector<permissions::ElementAnchoredBubbleVariant> GetPromptVariants()
      const override {
    return {};
  }
  std::optional<permissions::feature_params::PermissionElementPromptPosition>
  GetPromptPosition() const override {
    return std::nullopt;
  }

 private:
  static std::map<uint32_t, Prompt*>& All() {
    static base::NoDestructor<std::map<uint32_t, Prompt*>> all;
    return *all;
  }

  const raw_ptr<Delegate> delegate_;
  uint32_t id_;
};

// The app's session in a page's DevTools, as the CEF build's (decision 0020, section 2): Boosts
// speak the DevTools protocol through it. Made as the app first sends the page a message, it lives
// as long as the page: a tab whose contents Chrome replaces, as it discards one, has a new one.
class Session : public content::DevToolsAgentHostClient {
 public:
  explicit Session(int32_t page) : page_(page) {}

  ~Session() override {
    if (host_) {
      host_->DetachClient(this);
    }
  }

  void Send(content::WebContents* contents, std::string_view message) {
    if (!host_) {
      host_ = content::DevToolsAgentHost::GetOrCreateFor(contents);
      if (!host_->AttachClient(this)) {
        host_ = nullptr;
        return;
      }
    }
    host_->DispatchProtocolMessage(this, base::as_byte_span(message));
  }

  // content::DevToolsAgentHostClient:
  // Once the current work is done, as the app may be sending a message as its answer comes.
  void DispatchProtocolMessage(content::DevToolsAgentHost*,
                               base::span<const uint8_t> message) override {
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE,
        base::BindOnce(
            [](int32_t page, std::string message) {
              GetApp()->page_devtools(page, message.c_str());
            },
            page_, std::string(base::as_string_view(message))));
  }
  // Chromium let the session go while the page stays: the app's next message starts a new one,
  // and an event of the app's own tells it, as DevTools tells its own front end.
  void AgentHostClosed(content::DevToolsAgentHost*) override {
    host_ = nullptr;
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(
                       [](int32_t page) {
                         GetApp()->page_devtools(
                             page, R"({"method":"Inspector.detached"})");
                       },
                       page_));
  }

 private:
  const int32_t page_;
  scoped_refptr<content::DevToolsAgentHost> host_;
};

// What a tab's page tells the app, for as long as the page lives. A tab keeps its id when
// Chrome discards its page for a new one.
class PageObserver : public content::WebContentsObserver,
                     public favicon::FaviconDriverObserver,
                     public content::WebContentsUserData<PageObserver> {
 public:
  ~PageObserver() override = default;

  // Sends the app's DevTools session in the page a message.
  void SendDevTools(std::string_view message) {
    if (!session_) {
      session_ = std::make_unique<Session>(id_);
    }
    session_->Send(web_contents(), message);
  }

 private:
  friend class content::WebContentsUserData<PageObserver>;

  explicit PageObserver(content::WebContents* contents)
      : content::WebContentsObserver(contents),
        content::WebContentsUserData<PageObserver>(*contents),
        id_(IdOf(contents)) {
    if (auto* manager =
            permissions::PermissionRequestManager::FromWebContents(contents)) {
      // Chrome's hook for tests is the one way to put another prompt in, without a patch.
      manager->set_view_factory_for_testing(
          base::BindRepeating(&Prompt::Create));
    }
    if (auto* driver =
            favicon::ContentFaviconDriver::FromWebContents(contents)) {
      favicon_observation_.Observe(driver);
    }
  }

  void SendTitle() {
    GetApp()->page_title_changed(
        id_, base::UTF16ToUTF8(web_contents()->GetTitle()).c_str());
  }

  // content::WebContentsObserver:
  void TitleWasSet(content::NavigationEntry*) override { SendTitle(); }
  void DidFinishNavigation(content::NavigationHandle* navigation) override {
    if (navigation->IsInPrimaryMainFrame() && navigation->HasCommitted()) {
      // The address as Chrome's address bar shows it: a page's source keeps `view-source:`.
      content::NavigationEntry* entry =
          web_contents()->GetController().GetLastCommittedEntry();
      const GURL& url = entry ? entry->GetVirtualURL() : navigation->GetURL();
      GetApp()->page_url_changed(id_, url.spec().c_str());
      // Chrome reports a title only as it changes: going back to an entry, whose title is
      // already known, reports none.
      SendTitle();
    }
  }
  void DidStartLoading() override { GetApp()->page_loading(id_, true); }
  // A click in a page of a split shown, which the app then makes the active one: a click, not
  // the keyboard's focus, which a page takes as it moves between views.
  void DidGetUserInteraction(const blink::WebInputEvent& event) override {
    if (event.GetType() == blink::WebInputEvent::Type::kMouseDown) {
      ClickedOnceUp(id_);
    }
  }

  // Tells the app once the button is up: selecting the page moves it to another view, which
  // would keep the mouse-up from it, and a link would not open.
  static void ClickedOnceUp(int32_t page) {
    if ([NSEvent pressedMouseButtons] != 0) {
      base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
          FROM_HERE, base::BindOnce(&PageObserver::ClickedOnceUp, page),
          base::Milliseconds(30));
      return;
    }
    GetApp()->page_clicked(page);
  }
  // Before the page's other data goes, its icon's driver among them, and its DevTools.
  void WebContentsDestroyed() override {
    favicon_observation_.Reset();
    session_.reset();
  }
  void DidStopLoading() override { GetApp()->page_loading(id_, false); }
  // Every discard: in place (features::kWebContentsDiscard), or, on macOS, by new contents,
  // whose observer Window::OnTabStripModelChanged makes first.
  void WasDiscarded() override { GetApp()->page_discarded(id_); }

  // favicon::FaviconDriverObserver:
  void OnFaviconUpdated(favicon::FaviconDriver*,
                        NotificationIconType type,
                        const GURL& icon_url,
                        bool,
                        const gfx::Image& image) override {
    if (type != NON_TOUCH_16_DIP || image.IsEmpty()) {
      return;
    }
    scoped_refptr<base::RefCountedMemory> png = image.As1xPNGBytes();
    if (png->size() == 0) {
      return;
    }
    GetApp()->page_favicon(id_, icon_url.spec().c_str(), png->data(),
                           png->size());
  }

  const int32_t id_;
  std::unique_ptr<Session> session_;
  base::ScopedObservation<favicon::FaviconDriver,
                          favicon::FaviconDriverObserver>
      favicon_observation_{this};

  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(PageObserver);

// The downloads of a profile, reported to the app as they go: those started in this session,
// by ids of the app's own, as each profile counts its downloads from 1. Chrome's own core keeps
// them going once their page is gone.
class Downloads : public content::DownloadManager::Observer,
                  public download::DownloadItem::Observer {
 public:
  Downloads(Profile* profile, content::DownloadManager* manager)
      : profile_(profile) {
    manager_observation_.Observe(manager);
  }

  // The profile's, watched from its first window on.
  static void Watch(Profile* profile) {
    std::unique_ptr<Downloads>& downloads = All()[profile];
    if (!downloads) {
      downloads =
          std::make_unique<Downloads>(profile, profile->GetDownloadManager());
    }
  }

  static void Cancel(uint32_t id) {
    for (auto& [profile, downloads] : All()) {
      for (auto& [item, item_id] : downloads->ids_) {
        if (item_id == id) {
          // Its update may come back here: nothing is used after it.
          item->Cancel(/*user_cancel=*/true);
          return;
        }
      }
    }
  }

  // content::DownloadManager::Observer:
  void OnDownloadCreated(content::DownloadManager*,
                         download::DownloadItem* item) override {
    // Chrome's history loads past downloads as done ones: the app keeps its own list. Transient
    // ones are Chrome's own, not the user's, as are an extension's package Chrome installs from
    // the Web Store. Save Page As's are listed, as the user's.
    if (item->GetState() != download::DownloadItem::IN_PROGRESS || item->IsTransient() ||
        item->GetDownloadSource() == download::DownloadSource::EXTENSION_INSTALLER) {
      return;
    }
    static uint32_t next = 0;
    ids_[item] = ++next;
    item_observations_.AddObservation(item);
    Report(item);
  }
  void ManagerGoingDown(content::DownloadManager*) override {
    item_observations_.RemoveAllObservations();
    manager_observation_.Reset();
    // The profile goes too, and another may come at its address: last, as it deletes this.
    All().erase(profile_);
  }

  // download::DownloadItem::Observer:
  void OnDownloadUpdated(download::DownloadItem* item) override { Report(item); }
  void OnDownloadDestroyed(download::DownloadItem* item) override {
    item_observations_.RemoveObservation(item);
    ids_.erase(item);
  }

 private:
  static std::map<Profile*, std::unique_ptr<Downloads>>& All() {
    static base::NoDestructor<std::map<Profile*, std::unique_ptr<Downloads>>> all;
    return *all;
  }

  void Report(download::DownloadItem* item) {
    int32_t state = 0;
    switch (item->GetState()) {
      case download::DownloadItem::COMPLETE:
        state = 1;
        break;
      case download::DownloadItem::CANCELLED:
        state = 2;
        break;
      case download::DownloadItem::INTERRUPTED:
        state = 3;
        break;
      default:
        break;
    }
    content::WebContents* page = content::DownloadItemUtils::GetWebContents(item);
    GetApp()->download_updated(ids_[item], page ? IdOf(page) : 0,
                               item->GetURL().spec().c_str(),
                               item->GetTargetFilePath().value().c_str(),
                               item->GetReceivedBytes(),
                               std::max<int64_t>(item->GetTotalBytes(), 0),
                               item->CurrentSpeed(), state);
  }

  const raw_ptr<Profile> profile_;
  std::map<download::DownloadItem*, uint32_t> ids_;
  base::ScopedObservation<content::DownloadManager,
                          content::DownloadManager::Observer>
      manager_observation_{this};
  base::ScopedMultiSourceObservation<download::DownloadItem,
                                     download::DownloadItem::Observer>
      item_observations_{this};
};

// Arbalete's split, of up to four pages, as the app lays it out (app/src/chrome/tabs.rs): Chrome
// shows the active page, in its place (ActivePane, through a patch to MultiContentsView), and the
// others show in web views of the engine's own, over the same room. Chrome attaches a page to its
// own view as it activates it, so a page hosted here leaves first: every hosted page leaves as the
// active tab will deactivate, and as a hosted tab leaves the window or swaps its contents, until
// the app shows the split again.
class Panes : public views::ViewObserver {
 public:
  Panes(BrowserWindowInterface* browser, MultiContentsView* room)
      : browser_(browser), room_(room) {
    if (room_) {
      room_->AddObserver(this);
    }
  }

  ~Panes() override {
    Leave();
    if (room_) {
      room_->RemoveObserver(this);
    }
  }

  // Shows `pages`, each taking its part of the room, side by side or one above the other; the
  // active tab must be one of them. Fewer than two shows the active tab alone.
  void Show(std::vector<int32_t> pages, std::vector<double> parts,
            bool stacked) {
    if (!room_) {
      return;
    }
    tabs::TabInterface* active = browser_->GetTabStripModel()->GetActiveTab();
    auto at = std::find(pages.begin(), pages.end(), IdOf(active));
    active_index_ = at - pages.begin();
    // Chrome's own split, if one shows still, lays its pages out alone.
    if (pages.size() < 2 || at == pages.end() || room_->IsInSplitView()) {
      pages.clear();
    }
    parts_ = std::move(parts);
    stacked_ = stacked;
    // The other pages, in order, each in a view of its own.
    std::vector<content::WebContents*> hosted;
    for (int32_t page : pages) {
      tabs::TabInterface* tab = TabOf(page);
      if (page != IdOf(active) && tab &&
          tab->GetBrowserWindowInterface() == browser_) {
        hosted.push_back(tab->GetContents());
      }
    }
    if (hosted.size() + 1 != pages.size()) {
      hosted.clear();
      pages.clear();
    }
    count_ = pages.size();
    // Out of the views that hold another page first: one page in two views would be torn out of
    // the first by the second.
    for (size_t i = 0; i < views_.size(); ++i) {
      if (i >= hosted.size() || views_[i]->web_contents() != hosted[i]) {
        views_[i]->SetWebContents(nullptr);
        views_[i]->SetVisible(false);
      }
    }
    subscriptions_.clear();
    for (size_t i = 0; i < hosted.size(); ++i) {
      if (i == views_.size()) {
        auto view = std::make_unique<views::WebView>(browser_->GetProfile());
        view->SetProperty(views::kViewIgnoredByLayoutKey, true);
        views_.push_back(room_->AddChildView(std::move(view)));
      }
      views_[i]->SetWebContents(hosted[i]);
      views_[i]->SetVisible(true);
      // A discarded page loads as it shows, as Chrome loads one as it activates it.
      hosted[i]->GetController().LoadIfNecessary();
      tabs::TabInterface* tab = tabs::TabInterface::GetFromContents(hosted[i]);
      subscriptions_.push_back(tab->RegisterWillDetach(base::BindRepeating(
          [](Panes* panes, tabs::TabInterface*, tabs::TabInterface::DetachReason) {
            panes->Leave();
          },
          base::Unretained(this))));
      subscriptions_.push_back(tab->RegisterWillDiscardContents(
          base::BindRepeating(
              [](Panes* panes, tabs::TabInterface*, content::WebContents*,
                 content::WebContents*) { panes->Leave(); },
              base::Unretained(this))));
    }
    if (count_ > 0) {
      subscriptions_.push_back(active->RegisterWillDeactivate(base::BindRepeating(
          [](Panes* panes, tabs::TabInterface*) { panes->Leave(); },
          base::Unretained(this))));
    }
    Relayout();
    Place();
  }

  // Where the active page shows in `area`, while a split shows.
  std::optional<gfx::Rect> ActiveRect(const gfx::Rect& area) {
    // Chrome measures the room empty too, as it asks for sizes: the last real one stays.
    if (count_ < 2 || area.IsEmpty()) {
      return std::nullopt;
    }
    if (area != area_) {
      area_ = area;
      // Once Chrome is done laying the room out.
      base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
          FROM_HERE,
          base::BindOnce(&Panes::Place, weak_factory_.GetWeakPtr()));
    }
    return Rects()[active_index_];
  }

 private:
  // The hosted pages leave their views, and the active page fills the room again.
  void Leave() {
    subscriptions_.clear();
    count_ = 0;
    for (views::WebView* view : views_) {
      view->SetWebContents(nullptr);
      view->SetVisible(false);
    }
    // At the next frame: the split shows again first, as a pane is selected.
    if (room_) {
      room_->InvalidateLayout();
    }
  }

  // Lays the room out now, rather than at the next frame, which a hidden window never draws.
  void Relayout() {
    if (!room_) {
      return;
    }
    room_->InvalidateLayout();
    if (views::Widget* widget = room_->GetWidget()) {
      widget->LayoutRootViewIfNecessary();
    }
  }

  // Each page's place in the room, 10 points apart: the last takes what is left.
  std::vector<gfx::Rect> Rects() const {
    constexpr int kGap = 10;
    int room = stacked_ ? area_.height() : area_.width();
    int shared = room - kGap * (static_cast<int>(count_) - 1);
    std::vector<gfx::Rect> rects;
    int start = 0;
    for (size_t i = 0; i < count_; ++i) {
      double part = i < parts_.size() ? parts_[i] : 1.0 / count_;
      int length = i + 1 == count_ ? room - start
                                   : static_cast<int>(std::lround(shared * part));
      length = std::max(length, 1);
      rects.push_back(stacked_ ? gfx::Rect(area_.x(), area_.y() + start,
                                           area_.width(), length)
                               : gfx::Rect(area_.x() + start, area_.y(),
                                           length, area_.height()));
      start += length + kGap;
    }
    return rects;
  }

  // The hosted pages' views, in the places the active page leaves them.
  void Place() {
    if (count_ < 2) {
      return;
    }
    std::vector<gfx::Rect> rects = Rects();
    size_t view = 0;
    for (size_t i = 0; i < count_ && view < views_.size(); ++i) {
      if (i != active_index_) {
        views_[view++]->SetBoundsRect(rects[i]);
      }
    }
  }

  // views::ViewObserver:
  // Before the room's children go, the hosted views among them.
  void OnViewHierarchyWillBeDeleted(views::View*) override { views_.clear(); }
  void OnViewIsDeleting(views::View* view) override {
    view->RemoveObserver(this);
    room_ = nullptr;
    views_.clear();
  }

  raw_ptr<BrowserWindowInterface> browser_;
  raw_ptr<MultiContentsView> room_;
  std::vector<raw_ptr<views::WebView>> views_;
  std::vector<base::CallbackListSubscription> subscriptions_;
  std::vector<double> parts_;
  bool stacked_ = false;
  size_t count_ = 0;
  size_t active_index_ = 0;
  gfx::Rect area_;
  base::WeakPtrFactory<Panes> weak_factory_{this};
};

// Peek, like Arc's: a link's page over the window, in a card the app draws around it. The page is
// no tab: a WebContents of the window's profile outside the tab strip, hosted in a view of its own
// over the room, as the split's other pages (Panes).
class Peek : public content::WebContentsDelegate, public views::ViewObserver {
 public:
  // `close` closes it, as its page asks.
  Peek(BrowserView* browser_view, int32_t window, const GURL& url,
       base::RepeatingClosure close)
      : browser_view_(browser_view),
        window_(window),
        close_(std::move(close)),
        room_(browser_view->multi_contents_view()),
        contents_(content::WebContents::Create(content::WebContents::CreateParams(
            browser_view->browser()->GetProfile()))) {
    contents_->SetDelegate(this);
    if (room_) {
      room_->AddObserver(this);
      auto view = std::make_unique<views::WebView>(
          browser_view->browser()->GetProfile());
      view->SetProperty(views::kViewIgnoredByLayoutKey, true);
      view->SetWebContents(contents_.get());
      view_ = room_->AddChildView(std::move(view));
    }
    content::NavigationController::LoadURLParams params(url);
    params.transition_type = ui::PAGE_TRANSITION_LINK;
    contents_->GetController().LoadURLWithParams(params);
    Place();
    contents_->Focus();
  }

  ~Peek() override {
    contents_->SetDelegate(nullptr);
    if (room_) {
      room_->RemoveObserver(this);
      view_->SetWebContents(nullptr);
      room_->RemoveChildViewT(view_.ExtractAsDangling());
    }
  }

  // It goes from the window and tells the app at once; its page is destroyed later, as this may
  // run within one of its page's own calls, like a key that shows another tab.
  static void Close(std::unique_ptr<Peek> peek) {
    if (!peek) {
      return;
    }
    peek->contents_->SetDelegate(nullptr);
    if (peek->view_) {
      peek->view_->SetVisible(false);
    }
    GetApp()->peek_placed(peek->window_, false, 0, 0, 0, 0);
    base::SingleThreadTaskRunner::GetCurrentDefault()->DeleteSoon(FROM_HERE,
                                                                  std::move(peek));
  }

  // Back, forward, reload or stop, from its bar (arbalete/app.h's peek_page).
  void Go(int32_t action) {
    content::NavigationController& history = contents_->GetController();
    switch (action) {
      case 0:
      case 1:
        if (history.CanGoToOffset(action == 0 ? -1 : 1)) {
          history.GoToOffset(action == 0 ? -1 : 1);
        }
        break;
      case 2:
        history.Reload(content::ReloadType::NORMAL, /*check_for_repost=*/true);
        break;
      case 3:
        contents_->Stop();
        break;
    }
  }

 private:
  // Like Arc's: 80% of the room's width, centered on it, 12 points from the window's top and
  // bottom, its page below the app's bar.
  void Place() {
    if (!room_ || !room_->GetWidget()) {
      return;
    }
    constexpr int kMargin = 12;
    constexpr int kBar = 32;
    gfx::Rect room = room_->ConvertRectToWidget(room_->GetLocalBounds());
    int height = room_->GetWidget()->GetRootView()->height();
    gfx::Rect card(room.x() + room.width() / 10, kMargin, room.width() * 4 / 5,
                   std::max(height - 2 * kMargin, kBar));
    view_->SetBoundsRect(gfx::Rect(card.x() - room.x(),
                                   card.y() + kBar - room.y(), card.width(),
                                   card.height() - kBar));
    GetApp()->peek_placed(window_, true, card.x(), card.y(), card.width(),
                          card.height());
  }

  void Report() {
    content::NavigationController& history = contents_->GetController();
    GetApp()->peek_changed(window_, contents_->GetVisibleURL().spec().c_str(),
                           history.CanGoBack(), history.CanGoForward(),
                           contents_->IsLoading());
  }

  // content::WebContentsDelegate:
  // What loads in it loads there; its links elsewhere open as a tab's would, from the window.
  content::WebContents* OpenURLFromTab(
      content::WebContents* source,
      const content::OpenURLParams& params,
      base::OnceCallback<void(content::NavigationHandle&)> callback) override {
    if (params.disposition == WindowOpenDisposition::kCurrentTab) {
      source->GetController().LoadURLWithParams(
          content::NavigationController::LoadURLParams(params));
      return source;
    }
    NavigateParams navigate(browser_view_->browser(), params.url,
                            params.transition);
    navigate.FillNavigateParamsFromOpenURLParams(params);
    Navigate(&navigate);
    return navigate.navigated_or_inserted_contents;
  }
  // Its popups, like a sign-in's, open as a tab's would; those the user did not ask for go.
  content::WebContents* AddNewContents(
      content::WebContents*,
      std::unique_ptr<content::WebContents> new_contents,
      const GURL& target_url,
      WindowOpenDisposition disposition,
      const blink::mojom::WindowFeatures& window_features,
      bool user_gesture,
      bool* was_blocked) override {
    if (!user_gesture) {
      if (was_blocked) {
        *was_blocked = true;
      }
      return nullptr;
    }
    NavigateParams navigate(browser_view_->browser(), std::move(new_contents));
    navigate.source_contents = contents_.get();
    navigate.url = target_url;
    navigate.disposition = disposition;
    navigate.window_features = window_features;
    navigate.user_gesture = user_gesture;
    Navigate(&navigate);
    return nullptr;
  }
  void RunFileChooser(content::RenderFrameHost* frame,
                      scoped_refptr<content::FileSelectListener> listener,
                      const blink::mojom::FileChooserParams& params) override {
    FileSelectHelper::RunFileChooser(frame, std::move(listener), params);
  }
  // The page closes itself.
  void CloseContents(content::WebContents*) override { close_.Run(); }
  void NavigationStateChanged(content::WebContents*,
                              content::InvalidateTypes) override {
    Report();
  }
  void LoadingStateChanged(content::WebContents*, bool) override { Report(); }
  // The window's keys, Chrome's and the app's, as from a tab's page.
  content::KeyboardEventProcessingResult PreHandleKeyboardEvent(
      content::WebContents*,
      const input::NativeWebKeyboardEvent& event) override {
    return browser_view_->PreHandleKeyboardEvent(event);
  }
  bool HandleKeyboardEvent(content::WebContents*,
                           const input::NativeWebKeyboardEvent& event) override {
    return browser_view_->HandleKeyboardEvent(event);
  }

  // views::ViewObserver:
  void OnViewBoundsChanged(views::View*) override {
    if (view_ && view_->GetVisible()) {
      Place();
    }
  }
  void OnViewIsDeleting(views::View* view) override {
    view->RemoveObserver(this);
    room_ = nullptr;
    view_ = nullptr;
  }

  raw_ptr<BrowserView> browser_view_;
  const int32_t window_;
  base::RepeatingClosure close_;
  raw_ptr<MultiContentsView> room_;
  std::unique_ptr<content::WebContents> contents_;
  raw_ptr<views::WebView> view_ = nullptr;
};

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
               public extensions::ExtensionRegistryObserver,
               public ui::AcceleratorTarget {
 public:
  explicit Window(BrowserView* browser_view)
      : browser_view_(browser_view),
        browser_(browser_view->browser()),
        id_(browser_->GetSessionID().id()) {
    HideGoogleUi(browser_->GetProfile()->GetPrefs());
    // Chrome waits for the user to answer its bubble after a crash, which Arbalete does not show:
    // letting a lock go answers it.
    if (auto* exits = ExitTypeService::GetInstanceForProfile(browser_->GetProfile())) {
      exits->CreateCrashedLock().reset();
    }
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
      // Chrome's tabs under the sidebar never draw, not even the frame it hides at, before the page
      // takes their place.
      if (column_->layer()) {
        column_->layer()->SetOpacity(0);
      }
      // What extension popups hang from: Views anchors bubbles only to views.
      anchor_ = column_->AddChildView(std::make_unique<views::View>());
      anchor_->SetProperty(views::kViewIgnoredByLayoutKey, true);
    }
    Place();
    GetApp()->window_opened(id_, (__bridge void*)sidebar_);
    TabStripModel* tabs = browser_->GetTabStripModel();
    tabs->AddObserver(this);
    for (int i = 0; i < tabs->count(); ++i) {
      Opened(tabs->GetTabAtIndex(i));
    }
    if (tabs->GetActiveTab()) {
      GetApp()->page_activated(id_, IdOf(tabs->GetActiveTab()));
    }
    registry_observation_.Observe(
        extensions::ExtensionRegistry::Get(browser_->GetProfile()));
    ReportActions();
    TakeKeys();
  }

  ~Window() override {
    Peek::Close(std::move(peek_));
    if (views::FocusManager* focus = browser_view_->GetFocusManager()) {
      focus->UnregisterAccelerators(this);
    }
    browser_->GetTabStripModel()->RemoveObserver(this);
    if (column_) {
      column_->RemoveObserver(this);
    }
    GetApp()->window_closed(id_);
    [sidebar_ removeFromSuperview];
  }

  int32_t id() const { return id_; }
  BrowserWindowInterface* browser() { return browser_; }
  Panes& panes() { return panes_; }

  // Shows `url` in Peek, in place of what it showed.
  void OpenPeek(const GURL& url) {
    Peek::Close(std::move(peek_));
    peek_ = std::make_unique<Peek>(
        browser_view_, id_, url,
        base::BindRepeating(&Window::ClosePeek, weak_factory_.GetWeakPtr()));
  }

  // Closes Peek, the keyboard going back to the page under it.
  void ClosePeek() {
    if (!peek_) {
      return;
    }
    Peek::Close(std::move(peek_));
    if (content::WebContents* active =
            browser_->GetTabStripModel()->GetActiveWebContents()) {
      active->Focus();
    }
  }

  Peek* peek() { return peek_.get(); }

  bool sidebar_shown() const { return sidebar_shown_; }

  // Laid out now, rather than at the next frame: the app then shows its own over the page.
  void ShowSidebar(bool shown) {
    sidebar_shown_ = shown;
    browser_view_->InvalidateLayout();
    browser_view_->GetWidget()->LayoutRootViewIfNecessary();
  }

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
    anchor_->SetBounds(sidebar_.frame.size.width, y, 1, 1);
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
    // Chrome's own split, of two pages, which a link dropped on the page's edge makes: the app's
    // split, of up to four, takes its place (Panes).
    prefs->SetBoolean(prefs::kSplitViewDragAndDropEnabled, false);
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
    // Chrome empties the column, then hides it. Hidden, the sidebar keeps the width the app gives
    // the one above the page.
    sidebar_.hidden = !column_->GetVisible() || column_->size().IsEmpty();
    if (sidebar_.hidden) {
      return;
    }
    NSView* content = Content();
    gfx::Rect r = column_->ConvertRectToWidget(column_->GetLocalBounds());
    sidebar_.frame = [content
        convertRect:NSMakeRect(r.x(), content.bounds.size.height - r.bottom(),
                               r.width(), r.height())
             toView:content.superview];
  }

  // Chrome's keys for a new tab and for its address open the Command Bar instead, those for closing
  // a tab and reopening one go through the app's sidebar, and while Peek shows, those for closing a
  // tab and opening a file close Peek and keep its page in a tab: taken before Chrome's, which go
  // through the same focus manager at normal priority.
  void TakeKeys() {
    views::FocusManager* focus = browser_view_->GetFocusManager();
    if (!focus) {
      return;
    }
    for (auto [command, name] : {std::pair{IDC_NEW_TAB, "show-overlay"},
                                 std::pair{IDC_FOCUS_LOCATION, "edit-url"},
                                 std::pair{IDC_CLOSE_TAB, "close"},
                                 std::pair{IDC_RESTORE_TAB, "reopen"},
                                 std::pair{IDC_OPEN_FILE, "keep-peek"}}) {
      const ui::Accelerator* accelerator =
          AcceleratorsCocoa::GetInstance()->GetAcceleratorForCommand(command);
      if (accelerator) {
        keys_[*accelerator] = name;
        focus->RegisterAccelerator(*accelerator,
                                   ui::AcceleratorManager::kHighPriority, this);
      }
    }
  }

  // ui::AcceleratorTarget:
  bool AcceleratorPressed(const ui::Accelerator& accelerator) override {
    auto key = keys_.find(accelerator);
    if (key == keys_.end()) {
      return false;
    }
    if (key->second == "keep-peek" && !peek_) {
      return false;
    }
    // Held down, the key would open the Command Bar again and again, clearing what is typed.
    if (accelerator.IsRepeat()) {
      return true;
    }
    const std::string name =
        key->second == "close" && peek_ ? "close-peek" : key->second;
    return GetApp()->window_command(id_, name.c_str());
  }
  bool CanHandleAccelerators() const override { return true; }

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

  void Opened(tabs::TabInterface* tab) {
    PageObserver::CreateForWebContents(tab->GetContents());
    GetApp()->page_opened(
        id_, IdOf(tab),
        IdOf(browser_->GetTabStripModel()->GetOpenerOfTab(tab->GetHandle())));
  }

  // TabStripModelObserver:
  void OnTabStripModelChanged(TabStripModel* tabs,
                              const TabStripModelChange& change,
                              const TabStripSelectionChange& selection) override {
    // The window closes, every tab first: they stay the app's, as the window closing tells it.
    if (tabs->closing_all()) {
      return;
    }
    bool active_closed = false;
    switch (change.type()) {
      case TabStripModelChange::kInserted:
        for (const auto& inserted : change.GetInsert()->contents) {
          Opened(inserted.tab);
        }
        break;
      case TabStripModelChange::kRemoved:
        // A tab moved to another window opens there.
        for (const auto& removed : change.GetRemove()->contents) {
          if (TabRemoveReasonUtils::WillDeleteTab(removed.remove_reason)) {
            GetApp()->page_closed(IdOf(removed.tab));
            active_closed |= removed.tab == selection.old_tab;
          }
        }
        break;
      case TabStripModelChange::kReplaced:
        // Chrome discarded the tab's page: the new one tells the app in its place.
        PageObserver::CreateForWebContents(change.GetReplace()->new_contents);
        break;
      default:
        break;
    }
    // Peek goes as another page shows: Chrome would show that one over it.
    if (selection.active_tab_changed()) {
      ClosePeek();
    }
    // When the active tab closes, the app shows the tab its sidebar picks, not Chrome's.
    if (selection.active_tab_changed() && selection.new_tab && !active_closed) {
      GetApp()->page_activated(id_, IdOf(selection.new_tab));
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
  bool sidebar_shown_ = true;
  Panes panes_{browser_, browser_view_->multi_contents_view()};
  std::unique_ptr<Peek> peek_;
  // The app's commands Chrome's keys run instead of Chrome's own (TakeKeys).
  std::map<ui::Accelerator, std::string> keys_;
  base::ScopedObservation<extensions::ExtensionRegistry,
                          extensions::ExtensionRegistryObserver>
      registry_observation_{this};
  base::WeakPtrFactory<Window> weak_factory_{this};
};

// A Little Arbalete window: Chrome's popup window, which a page or the app opens, with the app's
// bar over its toolbar. The toolbar stays under the bar: Chrome lays the page out below it, and
// hangs its bubbles from it.
class Little : public TabStripModelObserver,
               public content::WebContentsObserver,
               public views::ViewObserver,
               public ui::AcceleratorTarget {
 public:
  explicit Little(BrowserView* browser_view)
      : browser_view_(browser_view),
        browser_(browser_view->browser()),
        id_(browser_->GetSessionID().id()) {
    NSWindow* window =
        browser_view_->GetWidget()->GetNativeWindow().GetNativeNSWindow();
    // The bar takes the title bar's room too, its window buttons in it, as the CEF build's.
    window.styleMask |= NSWindowStyleMaskFullSizeContentView;
    window.titlebarAppearsTransparent = YES;
    window.titleVisibility = NSWindowTitleHidden;
    bar_ = [[NSView alloc] init];
    // Beside Views' content view, as the sidebar is, below the window's buttons.
    [window.contentView.superview addSubview:bar_
                                  positioned:NSWindowAbove
                                  relativeTo:window.contentView];
    toolbar_ = browser_view_->toolbar();
    if (toolbar_) {
      toolbar_->AddObserver(this);
    }
    Place();
    GetApp()->little_opened(id_, (__bridge void*)bar_);
    browser_->GetTabStripModel()->AddObserver(this);
    Show(browser_->GetTabStripModel()->GetActiveWebContents());
    TakeKeys();
  }

  ~Little() override {
    if (views::FocusManager* focus = browser_view_->GetFocusManager()) {
      focus->UnregisterAccelerators(this);
    }
    browser_->GetTabStripModel()->RemoveObserver(this);
    if (toolbar_) {
      toolbar_->RemoveObserver(this);
    }
    GetApp()->little_closed(id_);
    [bar_ removeFromSuperview];
  }

  int32_t id() const { return id_; }

 private:
  // Lays the bar over the toolbar, from the window's top, where AppKit keeps it as the window
  // changes size.
  void Place() {
    if (!browser_view_->GetWidget()) {
      return;
    }
    NSView* frame = browser_view_->GetWidget()
                        ->GetNativeWindow()
                        .GetNativeNSWindow()
                        .contentView.superview;
    int bottom = toolbar_ && toolbar_->GetVisible()
                     ? toolbar_->ConvertRectToWidget(toolbar_->GetLocalBounds()).bottom()
                     : 0;
    bar_.hidden = bottom == 0;
    bar_.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
    bar_.frame = NSMakeRect(0, frame.bounds.size.height - bottom,
                            frame.bounds.size.width, bottom);
  }

  // Tells the app the page the window shows, its address and its title. Its permission prompts
  // are the app's, below the bar: Chrome's would show in the toolbar under it.
  void Show(content::WebContents* contents) {
    Observe(contents);
    if (auto* manager = contents ? permissions::PermissionRequestManager::FromWebContents(
                                       contents)
                                 : nullptr) {
      manager->set_view_factory_for_testing(base::BindRepeating(&Prompt::Create));
    }
    Report();
  }

  void Report() {
    content::WebContents* contents = web_contents();
    if (!contents) {
      return;
    }
    GetApp()->little_changed(id_, IdOf(contents),
                             contents->GetLastCommittedURL().spec().c_str(),
                             base::UTF16ToUTF8(contents->GetTitle()).c_str());
  }

  // Chrome's keys for its address and for opening a file edit the page's address and move the
  // page into a Space instead, as in the CEF build's.
  void TakeKeys() {
    views::FocusManager* focus = browser_view_->GetFocusManager();
    if (!focus) {
      return;
    }
    for (auto [command, name] :
         {std::pair{IDC_FOCUS_LOCATION, "edit-url"},
          std::pair{IDC_OPEN_FILE, "open-little-in-space"}}) {
      const ui::Accelerator* accelerator =
          AcceleratorsCocoa::GetInstance()->GetAcceleratorForCommand(command);
      if (accelerator) {
        keys_[*accelerator] = name;
        focus->RegisterAccelerator(*accelerator,
                                   ui::AcceleratorManager::kHighPriority, this);
      }
    }
  }

  // ui::AcceleratorTarget:
  bool AcceleratorPressed(const ui::Accelerator& accelerator) override {
    auto key = keys_.find(accelerator);
    if (key == keys_.end()) {
      return false;
    }
    if (accelerator.IsRepeat()) {
      return true;
    }
    return GetApp()->window_command(id_, key->second.c_str());
  }
  bool CanHandleAccelerators() const override { return true; }

  // TabStripModelObserver:
  void OnTabStripModelChanged(TabStripModel* tabs,
                              const TabStripModelChange& change,
                              const TabStripSelectionChange& selection) override {
    if (change.type() == TabStripModelChange::kReplaced ||
        selection.active_tab_changed()) {
      Show(tabs->GetActiveWebContents());
    }
  }

  // content::WebContentsObserver:
  void TitleWasSet(content::NavigationEntry*) override { Report(); }
  void DidFinishNavigation(content::NavigationHandle* navigation) override {
    if (navigation->IsInPrimaryMainFrame() && navigation->HasCommitted()) {
      Report();
    }
  }

  // views::ViewObserver:
  void OnViewBoundsChanged(views::View*) override { Place(); }
  void OnViewVisibilityChanged(views::View*, views::View*, bool) override {
    Place();
  }
  void OnViewIsDeleting(views::View* view) override {
    view->RemoveObserver(this);
    toolbar_ = nullptr;
  }

  raw_ptr<BrowserView> browser_view_;
  raw_ptr<BrowserWindowInterface> browser_;
  const int32_t id_;
  raw_ptr<views::View> toolbar_ = nullptr;
  NSView* __strong bar_ = nil;
  std::map<ui::Accelerator, std::string> keys_;
};

std::map<BrowserWindowInterface*, std::unique_ptr<Little>>& Littles() {
  static base::NoDestructor<
      std::map<BrowserWindowInterface*, std::unique_ptr<Little>>>
      littles;
  return *littles;
}

// ArbaleteEngine (arbalete/app.h):

Window* Find(int32_t window) {
  for (auto& [browser, open] : Windows()) {
    if (open->id() == window) {
      return open.get();
    }
  }
  return nullptr;
}

// The profile of a window the app drives, or of a Little Arbalete window.
Profile* ProfileOf(int32_t window) {
  if (Window* open = Find(window)) {
    return open->browser()->GetProfile();
  }
  for (auto& [browser, little] : Littles()) {
    if (little->id() == window) {
      return browser->GetProfile();
    }
  }
  return nullptr;
}

// A window closing all its tabs takes no new one and keeps its order.
bool Closing(BrowserWindowInterface* browser) {
  return browser->GetTabStripModel()->closing_all();
}

int32_t OpenPage(int32_t window, const char* url) {
  Window* open = Find(window);
  if (!open || Closing(open->browser())) {
    return 0;
  }
  content::WebContents* contents =
      chrome::AddAndReturnTabAt(open->browser(), GURL(url), -1, false);
  return contents ? IdOf(contents) : 0;
}

void Post(void (*task)(void*), void* context, int64_t delay_ms) {
  // From any thread: an import reads on a thread of its own.
  content::GetUIThreadTaskRunner({})->PostDelayedTask(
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

void ActivatePage(int32_t page) {
  tabs::TabInterface* tab = TabOf(page);
  if (!tab || !tab->GetBrowserWindowInterface() ||
      Closing(tab->GetBrowserWindowInterface())) {
    return;
  }
  TabStripModel* tabs = tab->GetBrowserWindowInterface()->GetTabStripModel();
  int index = tabs->GetIndexOfTab(tab);
  if (index != TabStripModel::kNoTab) {
    tabs->ActivateTabAt(index);
  }
}

void ClosePage(int32_t page) {
  if (tabs::TabInterface* tab = TabOf(page)) {
    tab->Close();
  }
}

// Unloads the page's tab, as Chrome discards a tab, unless it is its window's active one.
void DiscardPage(int32_t page) {
  tabs::TabInterface* tab = TabOf(page);
  if (!tab || tab->IsActivated()) {
    return;
  }
  if (auto* unit = resource_coordinator::TabLifecycleUnitExternal::FromWebContents(
          tab->GetContents())) {
    unit->DiscardTab(mojom::LifecycleUnitDiscardReason::EXTERNAL);
  }
}

void ArrangePages(int32_t window,
                  const int32_t* pages,
                  int32_t count,
                  int32_t pinned) {
  Window* open = Find(window);
  if (!open || Closing(open->browser())) {
    return;
  }
  TabStripModel* tabs = open->browser()->GetTabStripModel();
  // SAFETY: the app passes `count` pages.
  base::span<const int32_t> ids =
      UNSAFE_BUFFERS(base::span(pages, static_cast<size_t>(count)));
  int to = 0;
  for (size_t i = 0; i < ids.size(); ++i) {
    tabs::TabInterface* tab = TabOf(ids[i]);
    int index = tab ? tabs->GetIndexOfTab(tab) : TabStripModel::kNoTab;
    if (index == TabStripModel::kNoTab) {
      continue;
    }
    // Pinned tabs come first in a tab strip: pinning moves the tab to the end of them.
    bool pin = i < static_cast<size_t>(pinned);
    if (tabs->IsTabPinned(index) != pin) {
      index = tabs->SetTabPinned(index, pin);
    }
    if (index != to) {
      tabs->MoveWebContentsAt(index, to, /*select_after_move=*/false);
    }
    ++to;
  }
}

// Like a tab session restore leaves in the background, the page is not loaded; discarded, the
// extensions see it as such, and showing it loads it.
int32_t RestorePage(int32_t window, const char* url, const char* title) {
  Window* open = Find(window);
  if (!open || Closing(open->browser())) {
    return 0;
  }
  sessions::SerializedNavigationEntry entry;
  entry.set_index(0);
  entry.set_virtual_url(GURL(url));
  entry.set_title(base::UTF8ToUTF16(title));
  entry.set_transition_type(ui::PAGE_TRANSITION_AUTO_TOPLEVEL);
  std::vector<sessions::SerializedNavigationEntry> navigations = {entry};
  content::WebContents* contents = chrome::AddRestoredTab(
      open->browser(), navigations, open->browser()->GetTabStripModel()->count(),
      /*selected_navigation=*/0, /*extension_app_id=*/std::string(),
      /*group=*/std::nullopt, /*select=*/false, /*pin=*/false, base::TimeTicks(), base::Time(),
      /*storage_namespace=*/nullptr, sessions::SerializedUserAgentOverride(),
      /*extra_data=*/{}, /*from_session_restore=*/false, /*is_active_browser=*/std::nullopt);
  if (!contents) {
    return 0;
  }
  int32_t page = IdOf(contents);
  DiscardPage(page);
  return page;
}

// The page's contents, if its tab is open; a discarded tab's too, which navigating loads.
content::WebContents* ContentsOf(int32_t page) {
  tabs::TabInterface* tab = TabOf(page);
  return tab ? tab->GetContents() : nullptr;
}

void GoPage(int32_t page, int32_t offset) {
  content::WebContents* contents = ContentsOf(page);
  if (contents && contents->GetController().CanGoToOffset(offset)) {
    contents->GetController().GoToOffset(offset);
  }
}

bool PageCanGo(int32_t page, int32_t offset) {
  content::WebContents* contents = ContentsOf(page);
  return contents && contents->GetController().CanGoToOffset(offset);
}

void ReloadPage(int32_t page, bool bypass_cache) {
  if (content::WebContents* contents = ContentsOf(page)) {
    contents->GetController().Reload(bypass_cache
                                         ? content::ReloadType::BYPASSING_CACHE
                                         : content::ReloadType::NORMAL,
                                     /*check_for_repost=*/true);
  }
}

void StopPage(int32_t page) {
  if (content::WebContents* contents = ContentsOf(page)) {
    contents->Stop();
  }
}

// As typed in an address bar: the Command Bar's.
void LoadPage(int32_t page, const char* url) {
  content::WebContents* contents = ContentsOf(page);
  if (!contents) {
    return;
  }
  content::NavigationController::LoadURLParams params((GURL(url)));
  params.transition_type = ui::PageTransitionFromInt(
      ui::PAGE_TRANSITION_TYPED | ui::PAGE_TRANSITION_FROM_ADDRESS_BAR);
  contents->GetController().LoadURLWithParams(params);
}

void FocusPage(int32_t page) {
  if (content::WebContents* contents = ContentsOf(page)) {
    contents->Focus();
  }
}

void MovePage(int32_t page, int32_t window) {
  tabs::TabInterface* tab = TabOf(page);
  Window* open = Find(window);
  if (!tab || !open || !tab->GetBrowserWindowInterface() ||
      tab->GetBrowserWindowInterface() == open->browser() ||
      Closing(tab->GetBrowserWindowInterface()) || Closing(open->browser())) {
    return;
  }
  BrowserWindowInterface* from = tab->GetBrowserWindowInterface();
  // A tab stays in its profile's windows.
  if (from->GetProfile() != open->browser()->GetProfile()) {
    return;
  }
  int index = from->GetTabStripModel()->GetIndexOfTab(tab);
  if (index != TabStripModel::kNoTab) {
    chrome::MoveTabsToExistingWindow(from, open->browser(), {index});
  }
}

void CancelDownload(uint32_t download) {
  Downloads::Cancel(download);
}

void AnswerPermission(uint32_t prompt, bool allow) {
  Prompt::Answer(prompt, allow);
}

void ShowPanes(int32_t window,
               const int32_t* pages,
               const double* parts,
               int32_t count,
               bool stacked) {
  Window* open = Find(window);
  if (!open || count < 0 || Closing(open->browser())) {
    return;
  }
  // SAFETY: the app passes `count` of each.
  base::span<const int32_t> ids =
      UNSAFE_BUFFERS(base::span(pages, static_cast<size_t>(count)));
  base::span<const double> shares =
      UNSAFE_BUFFERS(base::span(parts, static_cast<size_t>(count)));
  open->panes().Show(std::vector<int32_t>(ids.begin(), ids.end()),
                     std::vector<double>(shares.begin(), shares.end()),
                     stacked);
}

void OpenLittle(int32_t window, const char* url) {
  Window* open = Find(window);
  if (!open) {
    return;
  }
  NavigateParams params(open->browser()->GetProfile(), GURL(url),
                        ui::PAGE_TRANSITION_AUTO_TOPLEVEL);
  params.disposition = WindowOpenDisposition::kNewPopup;
  // The CEF build's size for a Little Arbalete window's page.
  params.window_features.bounds = gfx::Rect(768, 554);
  Navigate(&params);
}

void OpenPeek(int32_t window, const char* url) {
  Window* open = Find(window);
  if (open && !Closing(open->browser())) {
    open->OpenPeek(GURL(url));
  }
}

void ClosePeek(int32_t window) {
  if (Window* open = Find(window)) {
    open->ClosePeek();
  }
}

void PeekPage(int32_t window, int32_t action) {
  Window* open = Find(window);
  if (open && open->peek()) {
    open->peek()->Go(action);
  }
}

void SendDevTools(int32_t page, const char* message) {
  content::WebContents* contents = ContentsOf(page);
  PageObserver* observer =
      contents ? PageObserver::FromWebContents(contents) : nullptr;
  if (observer) {
    observer->SendDevTools(message);
  }
}

void MutePage(int32_t page, bool muted) {
  if (content::WebContents* contents = ContentsOf(page)) {
    // As the tab's speaker does: Chrome's sound setting leaves such a tab muted as it navigates.
    SetTabAudioMuted(contents, muted, TabMutedReason::kAudioIndicator, std::string());
  }
}

// The pages of an import's JSON list, on a worker thread: a large history takes long to parse.
history::URLRows HistoryRows(const std::string& json) {
  history::URLRows rows;
  std::optional<base::ListValue> list =
      base::JSONReader::ReadList(json, base::JSON_PARSE_RFC);
  if (!list) {
    return rows;
  }
  for (const base::Value& entry : *list) {
    const base::DictValue* page = entry.GetIfDict();
    const std::string* url = page ? page->FindString("url") : nullptr;
    if (!url || !GURL(*url).is_valid()) {
      continue;
    }
    history::URLRow row{GURL(*url)};
    if (const std::string* title = page->FindString("title")) {
      row.set_title(base::UTF8ToUTF16(*title));
    }
    row.set_visit_count(page->FindInt("visits").value_or(1));
    row.set_last_visit(base::Time::FromMillisecondsSinceUnixEpoch(
        static_cast<int64_t>(page->FindDouble("last").value_or(0))));
    rows.push_back(std::move(row));
  }
  return rows;
}

void ImportHistory(int32_t window, const char* json) {
  Window* open = Find(window);
  if (!open) {
    return;
  }
  base::ThreadPool::PostTaskAndReplyWithResult(
      FROM_HERE, {base::TaskPriority::USER_VISIBLE},
      base::BindOnce(&HistoryRows, std::string(json)),
      base::BindOnce(
          [](base::WeakPtr<Profile> profile, history::URLRows rows) {
            history::HistoryService* service =
                profile ? HistoryServiceFactory::GetForProfile(
                              profile.get(), ServiceAccessType::EXPLICIT_ACCESS)
                        : nullptr;
            if (service && !rows.empty()) {
              // An import's visits, as Chrome's own importers add them, all under Firefox's
              // source.
              service->AddPagesWithDetails(rows, history::SOURCE_FIREFOX_IMPORTED);
            }
          },
          open->browser()->GetProfile()->GetWeakPtr()));
}

// The `count` most visited web pages whose address or title holds `text`, its case folded, but
// those Chrome hides from its own lists, like the redirects of frames.
base::ListValue VisitedPages(const std::u16string& text,
                             size_t count,
                             history::URLDatabase* database) {
  history::URLRows rows;
  history::URLDatabase::URLEnumerator all;
  if (database && database->InitURLEnumeratorForEverything(&all)) {
    for (history::URLRow row; all.GetNextURL(&row);) {
      if (!row.hidden() && row.url().SchemeIsHTTPOrHTTPS() &&
          (base::i18n::FoldCase(base::UTF8ToUTF16(row.url().spec())).contains(text) ||
           base::i18n::FoldCase(row.title()).contains(text))) {
        rows.push_back(row);
      }
    }
  }
  std::ranges::sort(rows, std::greater(), [](const history::URLRow& row) {
    return std::pair(row.visit_count(), row.last_visit());
  });
  base::ListValue pages;
  for (const history::URLRow& row : rows) {
    if (pages.size() == count) {
      break;
    }
    pages.Append(base::DictValue()
                     .Set("url", row.url().spec())
                     .Set("title", row.title())
                     .Set("visits", row.visit_count())
                     .Set("last", row.last_visit().InMillisecondsFSinceUnixEpoch()));
  }
  return pages;
}

void FindHistory(int32_t window,
                 const char* text,
                 int32_t count,
                 ArbaleteHistoryAnswer answer,
                 void* context) {
  Profile* profile = ProfileOf(window);
  history::HistoryService* service =
      profile ? HistoryServiceFactory::GetForProfile(profile, ServiceAccessType::EXPLICIT_ACCESS)
              : nullptr;
  if (!service) {
    answer(context, "", "[]");
    return;
  }
  auto reply = base::BindPostTaskToCurrentDefault(base::BindOnce(
      [](ArbaleteHistoryAnswer answer, void* context, const std::string& directory,
         const std::string& pages) { answer(context, directory.c_str(), pages.c_str()); },
      answer, context, profile->GetPath().value()));
  service->ScheduleDBTaskForUI(base::BindOnce(
      [](const std::u16string& text, size_t count,
         base::OnceCallback<void(const std::string&)> reply, history::HistoryBackend*,
         history::URLDatabase* database) {
        std::move(reply).Run(
            base::WriteJson(VisitedPages(text, count, database)).value_or("[]"));
      },
      base::i18n::FoldCase(base::UTF8ToUTF16(text)), base::saturated_cast<size_t>(count),
      std::move(reply)));
}

void PageHistory(int32_t page, ArbaleteHistoryAnswer answer, void* context) {
  content::WebContents* contents = ContentsOf(page);
  if (!contents) {
    answer(context, "", "[]");
    return;
  }
  content::NavigationController& history = contents->GetController();
  base::ListValue pages;
  for (int i = 0; i < history.GetEntryCount(); ++i) {
    content::NavigationEntry* entry = history.GetEntryAtIndex(i);
    pages.Append(base::DictValue()
                     .Set("url", entry->GetVirtualURL().spec())
                     .Set("title", entry->GetTitle())
                     .Set("offset", i - history.GetCurrentEntryIndex()));
  }
  answer(context, contents->GetBrowserContext()->GetPath().value().c_str(),
         base::WriteJson(pages).value_or("[]").c_str());
}

void OpenWindow(int32_t window) {
  if (Window* open = Find(window)) {
    chrome::NewWindow(open->browser());
  }
}

void ToggleDevTools(int32_t window) {
  if (Window* open = Find(window)) {
    chrome::ExecuteCommand(open->browser(), IDC_DEV_TOOLS_TOGGLE);
  }
}

void ShowSidebar(int32_t window, bool shown) {
  if (Window* open = Find(window)) {
    open->ShowSidebar(shown);
  }
}

bool InPageFullScreen(int32_t window) {
  Window* open = Find(window);
  return open && fullscreen_utils::IsInContentFullscreen(open->browser());
}

namespace tuning = performance_manager::user_tuning::prefs;

void ApplySettings(bool warn, bool suspend) {
  PrefService* state = g_browser_process->local_state();
  state->SetBoolean(prefs::kConfirmToQuitEnabled, warn);
  state->SetInteger(tuning::kMemorySaverModeState,
                    static_cast<int>(suspend ? tuning::MemorySaverModeState::kEnabled
                                             : tuning::MemorySaverModeState::kDisabled));
}

void KeepAwake(int32_t window, const char* site, bool on) {
  Window* open = Find(window);
  if (!open) {
    return;
  }
  PrefService* profile = open->browser()->GetProfile()->GetPrefs();
  if (on) {
    tuning::AddSiteToTabDiscardExceptionsList(profile, site);
  } else {
    ScopedDictPrefUpdate(profile, tuning::kTabDiscardingExceptionsWithTime)->Remove(site);
  }
}

bool HasExtension(int32_t window, const char* id) {
  Window* open = Find(window);
  return open && extensions::ExtensionRegistry::Get(open->browser()->GetProfile())
                     ->GetInstalledExtension(id);
}

// Chrome's Web Store install without its prompt, as the user already picked the extension:
// it still checks the store's signature, its blocklist and the manifest the store gives.
class SilentWebstoreInstall : public extensions::WebstoreInstallWithPrompt {
 public:
  SilentWebstoreInstall(const std::string& id, Profile* profile)
      : WebstoreInstallWithPrompt(id,
                                  profile,
                                  gfx::NativeWindow(),
                                  base::BindOnce(&SilentWebstoreInstall::Done, id)) {
    set_show_post_install_ui(false);
  }

 private:
  ~SilentWebstoreInstall() override = default;

  std::unique_ptr<extensions::InstallPromptData> CreateInstallPrompt() const override {
    return nullptr;
  }

  static void Done(const std::string& id,
                   bool success,
                   const std::string& error,
                   extensions::webstore_install::Result result) {
    if (!success) {
      LOG(WARNING) << "cannot install the extension " << id << ": " << error;
    }
  }
};

void InstallExtension(int32_t window, const char* id) {
  if (Window* open = Find(window)) {
    base::MakeRefCounted<SilentWebstoreInstall>(id, open->browser()->GetProfile())
        ->BeginInstall();
  }
}

base::Time SinceWindowsEpoch(const base::Value* micros) {
  return base::Time::FromDeltaSinceWindowsEpoch(
      base::Microseconds(static_cast<int64_t>(micros && micros->is_double() ? micros->GetDouble()
                                              : micros && micros->is_int()  ? micros->GetInt()
                                                                            : 0)));
}

void ImportCookies(int32_t window, const char* json) {
  Window* open = Find(window);
  std::optional<base::ListValue> list = base::JSONReader::ReadList(json, base::JSON_PARSE_RFC);
  if (!open || !list) {
    return;
  }
  std::vector<net::CanonicalCookie> cookies;
  for (const base::Value& entry : *list) {
    const base::DictValue* cookie = entry.GetIfDict();
    const std::string* host = cookie ? cookie->FindString("host") : nullptr;
    const std::string* name = cookie ? cookie->FindString("name") : nullptr;
    const std::string* value = cookie ? cookie->FindString("value") : nullptr;
    const std::string* path = cookie ? cookie->FindString("path") : nullptr;
    if (!host || !name || !value || !path) {
      continue;
    }
    bool secure = cookie->FindBool("secure").value_or(false);
    base::Time last_access = SinceWindowsEpoch(cookie->Find("last_access"));
    std::unique_ptr<net::CanonicalCookie> made = net::CanonicalCookie::FromStorage(
        *name, *value, *host, *path, SinceWindowsEpoch(cookie->Find("creation")),
        // A session cookie has none.
        cookie->Find("expires") && !cookie->Find("expires")->is_none()
            ? SinceWindowsEpoch(cookie->Find("expires"))
            : base::Time(),
        last_access, last_access, secure, cookie->FindBool("http_only").value_or(false),
        static_cast<net::CookieSameSite>(cookie->FindInt("same_site").value_or(-1)),
        static_cast<net::CookiePriority>(cookie->FindInt("priority").value_or(1)),
        std::nullopt,
        secure ? net::CookieSourceScheme::kSecure : net::CookieSourceScheme::kNonSecure,
        url::PORT_UNSPECIFIED, net::CookieSourceType::kOther,
        net::CanonicalCookieFromStorageCallSite::kCookieManager);
    if (made) {
      cookies.push_back(std::move(*made));
    }
  }
  if (cookies.size() < list->size()) {
    LOG(WARNING) << "cannot import " << list->size() - cookies.size() << " cookies";
  }
  network::mojom::CookieManager* manager = open->browser()
                                               ->GetProfile()
                                               ->GetDefaultStoragePartition()
                                               ->GetCookieManagerForBrowserProcess();
  // The profile's own come first: a sign-in there is the newer one.
  manager->GetAllCookies(base::BindOnce(
      [](base::WeakPtr<Profile> profile, std::vector<net::CanonicalCookie> imported,
         const std::vector<net::CanonicalCookie>& had) {
        if (!profile) {
          return;
        }
        network::mojom::CookieManager* manager =
            profile->GetDefaultStoragePartition()->GetCookieManagerForBrowserProcess();
        std::set<std::tuple<std::string, std::string, std::string>> kept;
        for (const net::CanonicalCookie& cookie : had) {
          kept.emplace(cookie.Name(), cookie.Domain(), cookie.Path());
        }
        // The first browser's cookie too, when two browsers have one.
        for (net::CanonicalCookie& cookie : imported) {
          if (!kept.emplace(cookie.Name(), cookie.Domain(), cookie.Path()).second) {
            continue;
          }
          GURL url(std::string(cookie.SecureAttribute() ? "https://" : "http://") +
                   std::string(base::TrimString(cookie.Domain(), ".", base::TRIM_LEADING)) +
                   cookie.Path());
          manager->SetCanonicalCookie(std::move(cookie), url,
                                      net::CookieOptions::MakeAllInclusive(), base::DoNothing());
        }
        manager->FlushCookieStore(base::DoNothing());
      },
      open->browser()->GetProfile()->GetWeakPtr(), std::move(cookies)));
}

// Adds an import's passwords once it has the store's, to leave out those it has.
class PasswordImport : public password_manager::PasswordStoreConsumer {
 public:
  PasswordImport(scoped_refptr<password_manager::PasswordStoreInterface> store,
                 std::vector<password_manager::StoredCredential> imported)
      : store_(std::move(store)), imported_(std::move(imported)) {
    store_->GetAutofillableLogins(weak_factory_.GetWeakPtr());
  }

 private:
  void OnGetPasswordStoreResultsOrErrorFrom(
      password_manager::PasswordStoreInterface*,
      base::expected<std::vector<password_manager::StoredCredential>,
                     password_manager::PasswordStoreBackendError> had) override {
    // Unread, the store's could be replaced: none is added.
    if (had.has_value()) {
      // The first browser's password too, when two browsers have one.
      std::set<std::pair<std::string, std::u16string>> kept;
      for (const password_manager::StoredCredential& login : *had) {
        kept.emplace(login.signon_realm, login.username_value);
      }
      std::vector<password_manager::StoredCredential> added;
      for (password_manager::StoredCredential& login : imported_) {
        if (kept.emplace(login.signon_realm, login.username_value).second) {
          added.push_back(std::move(login));
        }
      }
      store_->AddLogins(std::move(added));
    } else {
      LOG(WARNING) << "cannot import passwords: the store could not be read";
    }
    // Once the store has run what it was given; it outlives this.
    base::SingleThreadTaskRunner::GetCurrentDefault()->DeleteSoon(FROM_HERE, this);
  }

  scoped_refptr<password_manager::PasswordStoreInterface> store_;
  std::vector<password_manager::StoredCredential> imported_;
  base::WeakPtrFactory<PasswordImport> weak_factory_{this};
};

void ImportPasswords(int32_t window, const char* json) {
  Window* open = Find(window);
  std::optional<base::ListValue> list = base::JSONReader::ReadList(json, base::JSON_PARSE_RFC);
  scoped_refptr<password_manager::PasswordStoreInterface> store =
      open ? ProfilePasswordStoreFactory::GetForProfile(open->browser()->GetProfile(),
                                                        ServiceAccessType::EXPLICIT_ACCESS)
           : nullptr;
  if (!store || !list) {
    return;
  }
  std::vector<password_manager::StoredCredential> imported;
  for (const base::Value& entry : *list) {
    const base::DictValue* login = entry.GetIfDict();
    const std::string* url = login ? login->FindString("url") : nullptr;
    const std::string* username = login ? login->FindString("username") : nullptr;
    const std::string* password = login ? login->FindString("password") : nullptr;
    GURL page = url ? GURL(*url) : GURL();
    if (!page.is_valid() || !username || !password) {
      continue;
    }
    password_manager::StoredCredential credential;
    credential.scheme = password_manager::PasswordForm::Scheme::kHtml;
    credential.url = page;
    credential.signon_realm = page.DeprecatedGetOriginAsURL().spec();
    credential.username_value = base::UTF8ToUTF16(*username);
    credential.password_value = password_manager::PasswordString(base::UTF8ToUTF16(*password));
    credential.date_created = base::Time::Now();
    credential.date_password_modified = credential.date_created;
    credential.type = password_manager::PasswordForm::Type::kImported;
    imported.push_back(std::move(credential));
  }
  new PasswordImport(std::move(store), std::move(imported));
}

constexpr ArbaleteEngine kEngine = {
    &OpenPage,    &Post,     &RunExtensionAction, &ActivatePage, &ClosePage,
    &ArrangePages, &RestorePage, &GoPage,         &PageCanGo,    &ReloadPage,
    &StopPage,    &LoadPage, &FocusPage,          &MovePage,     &CancelDownload,
    &AnswerPermission, &ShowPanes, &OpenLittle, &OpenPeek, &ClosePeek,
    &PeekPage, &SendDevTools, &MutePage, &ImportHistory, &HasExtension, &InstallExtension,
    &ImportCookies, &ImportPasswords, &OpenWindow,
    &ToggleDevTools, &ShowSidebar, &InPageFullScreen, &ApplySettings,
    &KeepAwake, &FindHistory, &PageHistory};

// Whether the app started, with the first window it drives.
bool& Started() {
  static bool started = false;
  return started;
}

// A popup window of a page or of the app, not incognito, once the app started: a Little Arbalete
// window.
bool IsLittleWindow(const BrowserWindowInterface* browser) {
  return browser->GetType() == BrowserWindowInterface::TYPE_POPUP &&
         !browser->GetProfile()->IsOffTheRecord() && Started();
}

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
    BrowserWindowInterface* browser = browser_view->browser();
    if (IsArbaleteWindow(browser)) {
      Windows()[browser] = std::make_unique<Window>(browser_view);
    } else {
      Littles()[browser] = std::make_unique<Little>(browser_view);
    }
  }
};

// Whether the app shows `url` in Peek, rather than the tab of `contents` opening it: a link clicked
// with ⇧ (`shift`), or one the user follows to another site, which the app shows in Peek from a
// pinned tab or a favorite.
bool AskPeek(content::WebContents* contents, const GURL& url, bool shift) {
  tabs::TabInterface* tab = tabs::TabInterface::MaybeGetFromContents(contents);
  if (!tab || !GetApp() || !url.SchemeIsHTTPOrHTTPS() ||
      !Windows().contains(tab->GetBrowserWindowInterface())) {
    return false;
  }
  return GetApp()->peek_link(IdOf(tab), url.spec().c_str(), shift);
}

// A link the user follows to another site, which the app may show in Peek instead.
class PeekThrottle : public content::NavigationThrottle {
 public:
  using content::NavigationThrottle::NavigationThrottle;

  ThrottleCheckResult WillStartRequest() override {
    content::NavigationHandle& navigation = *navigation_handle();
    content::WebContents* contents = navigation.GetWebContents();
    const url::Origin& current =
        contents->GetPrimaryMainFrame()->GetLastCommittedOrigin();
    bool link = navigation.IsInPrimaryMainFrame() &&
                navigation.IsRendererInitiated() &&
                navigation.HasUserGesture() &&
                ui::PageTransitionCoreTypeIs(navigation.GetPageTransition(),
                                             ui::PAGE_TRANSITION_LINK) &&
                !(navigation.GetPageTransition() &
                  ui::PAGE_TRANSITION_FORWARD_BACK);
    if (!link || current.opaque() ||
        current.IsSameOriginWith(navigation.GetURL()) ||
        !AskPeek(contents, navigation.GetURL(), /*shift=*/false)) {
      return PROCEED;
    }
    return CANCEL_AND_IGNORE;
  }

  const char* GetNameForLogging() override { return "ArbaletePeekThrottle"; }
};

}  // namespace

bool OpenInPeek(content::WebContents* source,
                const content::OpenURLParams& params) {
  // Not the context menu's "Open Link in New Window", which the browser starts.
  return source && params.is_renderer_initiated &&
         params.disposition == WindowOpenDisposition::kNewWindow &&
         params.user_gesture && AskPeek(source, params.url, /*shift=*/true);
}

void AddThrottles(content::NavigationThrottleRegistry& registry) {
  if (Started()) {
    registry.AddThrottle(std::make_unique<PeekThrottle>(registry));
  }
}

bool IsArbaleteWindow(const BrowserWindowInterface* browser) {
  // An incognito window stays Chrome's: nothing of it goes into the app's model.
  return browser->GetType() == BrowserWindowInterface::TYPE_NORMAL &&
         !browser->GetProfile()->IsOffTheRecord();
}

void InitWindow(BrowserWindowInterface* browser) {
  if (!IsArbaleteWindow(browser) || !GetApp()) {
    return;
  }
  if (!Started()) {
    Started() = true;
    GetApp()->start(&kEngine);
  }
  // From the first window on, before its view shows: a page it opens at once may download.
  Downloads::Watch(browser->GetProfile());
  if (auto* controller = tabs::VerticalTabStripStateController::From(browser)) {
    controller->SetVerticalTabsEnabled(true);
  }
}

void AttachToBrowserView(BrowserView* browser_view) {
  BrowserWindowInterface* browser = browser_view->browser();
  if (!(IsArbaleteWindow(browser) || IsLittleWindow(browser)) || !GetApp()) {
    return;
  }
  if (browser_view->GetWidget()) {
    Pending::Attach(browser_view);
    return;
  }
  new Pending(browser_view);
}

bool IsSidebarHidden(const BrowserWindowInterface* browser) {
  auto open = Windows().find(const_cast<BrowserWindowInterface*>(browser));
  return open != Windows().end() && !open->second->sidebar_shown();
}

std::optional<gfx::Rect> ActivePane(const BrowserView* browser_view,
                                    const gfx::Rect& area) {
  auto open = Windows().find(
      const_cast<BrowserView*>(browser_view)->browser());
  if (open == Windows().end()) {
    return std::nullopt;
  }
  return open->second->panes().ActiveRect(area);
}

void DetachFromWindow(BrowserWindowInterface* browser) {
  Windows().erase(browser);
  Littles().erase(browser);
}

}  // namespace arbalete
