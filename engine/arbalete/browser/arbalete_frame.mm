// Copyright 2026 The Arbalete Authors
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.

#include "arbalete/browser/arbalete_frame.h"

#include <algorithm>
#include <cmath>
#include <map>
#include <string>

#import "chrome/browser/ui/cocoa/browser_window_command_handler.h"
#import "chrome/browser/ui/cocoa/chrome_command_dispatcher_delegate.h"
#import "components/remote_cocoa/app_shim/native_widget_ns_window_bridge.h"
#include "arbalete/browser/arbalete_window.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/observer_list.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/app_controller_mac.h"
#include "chrome/browser/devtools/devtools_ui_controller.h"
#include "chrome/browser/devtools/devtools_window.h"
#include "chrome/browser/global_keyboard_shortcuts_mac.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/themes/theme_service.h"
#include "chrome/browser/translate/chrome_translate_client.h"
#include "chrome/browser/ui/accelerator_table.h"
#include "chrome/browser/ui/browser_active_state_manager/browser_active_state_manager.h"
#include "chrome/browser/ui/browser_command_controller.h"
#include "chrome/browser/ui/browser_commands.h"
#include "chrome/browser/ui/browser_window.h"
#include "chrome/browser/ui/browser_window/public/browser_window_features.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window_state.h"
#include "chrome/browser/ui/cocoa/accelerators_cocoa.h"
#include "chrome/browser/ui/color/chrome_color_id.h"
#include "chrome/browser/ui/exclusive_access/exclusive_access_manager.h"
#include "chrome/browser/ui/exclusive_access/fullscreen_controller.h"
#include "chrome/browser/ui/find_bar/find_bar.h"
#include "chrome/browser/ui/find_bar/find_bar_controller.h"
#include "chrome/browser/ui/fullscreen_util_mac.h"
#include "chrome/browser/ui/interaction/browser_elements.h"
#include "chrome/browser/ui/location_bar/location_bar.h"
#include "chrome/browser/ui/sad_tab_helper.h"
#include "chrome/browser/ui/side_panel/side_panel_entry.h"
#include "chrome/browser/ui/side_panel/side_panel_ui_base.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/translate/translate_controller.h"
#include "chrome/browser/ui/unload_controller.h"
#include "chrome/browser/ui/views/autofill/autofill_bubble_handler_impl.h"
#include "chrome/browser/ui/views/bubble_anchor_util_views.h"
#include "chrome/browser/ui/views/download/download_in_progress_dialog_view.h"
#include "chrome/browser/ui/views/extensions/extension_keybinding_registry_views.h"
#include "chrome/browser/ui/views/eye_dropper/eye_dropper.h"
#include "chrome/browser/ui/views/find_bar_host.h"
#include "chrome/browser/ui/views/find_bar_owner.h"
#include "chrome/browser/ui/views/frame/contents_web_view.h"
#include "chrome/browser/ui/views/frame/toolbar_button_provider.h"
#include "chrome/browser/ui/views/infobars/infobar_container_view.h"
#include "chrome/browser/ui/views/interaction/browser_elements_views_impl.h"
#include "chrome/browser/ui/views/status_bubble_views.h"
#include "chrome/browser/ui/webui_browser/webui_browser_exclusive_access_context.h"
#include "chrome/browser/ui/window_metadata/window_metadata_controller.h"
#include "chrome/grit/generated_resources.h"
#include "components/infobars/content/content_infobar_manager.h"
#include "components/input/native_web_keyboard_event.h"
#include "components/tabs/public/tab_interface.h"
#include "components/translate/core/browser/language_state.h"
#include "components/translate/core/browser/translate_manager.h"
#include "components/web_modal/modal_dialog_host.h"
#include "components/web_modal/web_contents_modal_dialog_host.h"
#include "content/public/browser/eye_dropper.h"
#include "content/public/browser/keyboard_event_processing_result.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/web_contents.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/base/l10n/l10n_util.h"
#include "ui/base/metadata/metadata_impl_macros.h"
#include "ui/content_accelerators/accelerator_util.h"
#include "ui/gfx/scrollbar_size.h"
#include "ui/native_theme/native_theme.h"
#include "ui/views/background.h"
#include "ui/views/bubble/bubble_anchor.h"
#include "ui/views/cocoa/native_widget_mac_ns_window_host.h"
#include "ui/views/controls/webview/unhandled_keyboard_event_handler.h"
#include "ui/views/controls/webview/webview.h"
#include "ui/views/focus/focus_manager.h"
#include "ui/views/widget/native_widget_mac.h"
#include "ui/views/widget/widget.h"

namespace arbalete {

// A page of the room, with its developer tools while they are docked, and its dialogs over it.
class Pane : public views::View, public web_modal::WebContentsModalDialogHost {
  METADATA_HEADER(Pane, views::View)

 public:
  explicit Pane(Profile* profile) {
    tools_ = AddChildView(std::make_unique<views::WebView>(profile));
    tools_->SetVisible(false);
    page_ = AddChildView(std::make_unique<ContentsWebView>(profile));
    toast_ = AddChildView(std::make_unique<views::View>());
  }
  ~Pane() override {
    observers_.Notify(&web_modal::ModalDialogHostObserver::OnHostDestroying);
  }

  ContentsWebView* page() const { return page_; }
  views::View* toast_anchor() const { return toast_; }
  content::WebContents* contents() const { return page_->web_contents(); }

  void Show(content::WebContents* contents) {
    if (contents == page_->web_contents()) {
      return;
    }
    page_->SetWebContents(contents);
    UpdateTools();
    tabs::TabInterface* tab =
        contents ? tabs::TabInterface::MaybeGetFromContents(contents) : nullptr;
    if (auto* sad_tab = tab ? SadTabHelper::From(tab) : nullptr) {
      sad_tab->ReinstallInWebView();
    }
  }

  // Docks the page's developer tools, places them or takes them away, as they ask.
  void UpdateTools() {
    content::WebContents* tools = nullptr;
    strategy_.CopyFrom(DevToolsContentsResizingStrategy());
    if (contents()) {
      tools = DevToolsWindow::GetInTabWebContents(contents(), &strategy_);
    }
    if (tools_->web_contents() != tools) {
      const bool focused = GetFocusManager() && tools_->Contains(
          GetFocusManager()->GetFocusedView());
      tools_->SetWebContents(tools);
      // The keyboard goes back to the page under them.
      if (focused && !tools && contents()) {
        contents()->Focus();
      }
    }
    tools_->SetVisible(tools);
    // They cover the page while they show it as a phone would.
    ReorderChildView(page_, strategy_.hide_inspected_contents() ? 0 : 1);
    InvalidateLayout();
  }

  void Moved() {
    observers_.Notify(
        &web_modal::ModalDialogHostObserver::OnPositionRequiresUpdate);
  }

  // views::View:
  void Layout(PassKey) override {
    gfx::Rect tools, page;
    ApplyDevToolsContentsResizingStrategy(strategy_, GetLocalBounds(), &tools, &page);
    tools_->SetBoundsRect(tools);
    page_->SetBoundsRect(page);
    // Chrome centers a toast on its anchor's bottom edge.
    constexpr int kToastCenter = 36;
    toast_->SetBounds(page.x(), kToastCenter, page.width(), 0);
    LayoutSuperclass<views::View>(this);
  }

  // web_modal::WebContentsModalDialogHost:
  gfx::NativeView GetHostView() const override { return GetWidget()->GetNativeView(); }
  // Centered on the page, at its top, and within the window.
  gfx::Point GetDialogPosition(const gfx::Size& size) override {
    gfx::Rect pane = ConvertRectToWidget(GetLocalBounds());
    int widest = GetWidget()->GetRootView()->width() - size.width();
    int x = pane.x() + (pane.width() - size.width()) / 2;
    return gfx::Point(std::max(0, std::min(x, widest)), pane.y());
  }
  gfx::Size GetMaximumDialogSize() override {
    gfx::Size window = GetWidget()->GetRootView()->size();
    return gfx::Size(window.width(),
                     window.height() - ConvertRectToWidget(GetLocalBounds()).y());
  }
  bool ShouldActivateDialog() const override { return GetWidget()->IsActive(); }
  void AddObserver(web_modal::ModalDialogHostObserver* observer) override {
    observers_.AddObserver(observer);
  }
  void RemoveObserver(web_modal::ModalDialogHostObserver* observer) override {
    observers_.RemoveObserver(observer);
  }

 private:
  raw_ptr<ContentsWebView> page_;
  raw_ptr<views::View> toast_;
  raw_ptr<views::WebView> tools_;
  DevToolsContentsResizingStrategy strategy_;
  base::ObserverList<web_modal::ModalDialogHostObserver> observers_;
};

BEGIN_METADATA(Pane)
END_METADATA

BEGIN_METADATA(Room)
END_METADATA

Room::Room(BrowserWindowInterface* browser) : browser_(browser) {
  panes_.push_back(AddChildView(std::make_unique<Pane>(browser->GetProfile())));
  shown_ = 1;
  infobars_ = AddChildView(std::make_unique<InfoBarContainerView>(this));
}

Room::~Room() = default;

void Room::ShowActive(content::WebContents* contents) {
  infobars_->ChangeInfoBarManager(
      infobars::ContentInfoBarManager::FromWebContents(contents));
  if (!PaneOf(contents)) {
    Set({contents});
  }
}

void Room::ShowPanes(const std::vector<content::WebContents*>& pages,
                     std::vector<double> parts,
                     bool stacked) {
  content::WebContents* active = browser_->GetTabStripModel()->GetActiveWebContents();
  if (pages.size() < 2 || !std::ranges::contains(pages, active)) {
    if (active) {
      Set({active});
    }
    return;
  }
  parts_ = std::move(parts);
  stacked_ = stacked;
  Set(pages);
  for (content::WebContents* page : pages) {
    // A discarded page loads as it shows, as Chrome loads one as it activates it.
    if (page != active) {
      page->GetController().LoadIfNecessary();
    }
  }
}

void Room::Forget(content::WebContents* contents) {
  Pane* pane = contents ? PaneOf(contents) : nullptr;
  if (!pane) {
    return;
  }
  pane->Show(nullptr);
  // The others share its place until the app lays the split out again.
  if (shown_ > 1) {
    auto at = std::ranges::find(panes_, pane);
    std::rotate(at, at + 1, panes_.end());
    parts_.clear();
    --shown_;
    InvalidateLayout();
  }
}

void Room::Replace(content::WebContents* old_contents,
                   content::WebContents* new_contents) {
  if (Pane* pane = PaneOf(old_contents)) {
    pane->Show(new_contents);
  }
}

void Room::ForgetInfoBars() {
  infobars_->ChangeInfoBarManager(nullptr);
}

Pane* Room::PaneOf(const content::WebContents* contents) const {
  for (Pane* pane : panes_) {
    if (contents && pane->contents() == contents) {
      return pane;
    }
  }
  return nullptr;
}

Pane* Room::ActivePane() const {
  Pane* pane = PaneOf(browser_->GetTabStripModel()->GetActiveWebContents());
  return pane ? pane : panes_.front().get();
}

std::vector<StatusBubble*> Room::GetStatusBubbles() const {
  std::vector<StatusBubble*> bubbles;
  for (Pane* pane : panes_) {
    if (StatusBubble* bubble = pane->page()->GetStatusBubble()) {
      bubbles.push_back(bubble);
    }
  }
  return bubbles;
}

// Gives each page a pane, in order. One already shown keeps its own, so that it never leaves the
// screen; the others go first, as a page in two views would be torn out of the first by the second.
void Room::Set(std::vector<content::WebContents*> pages) {
  std::vector<raw_ptr<Pane>> free, next;
  for (Pane* pane : panes_) {
    if (!pane->contents() || !std::ranges::contains(pages, pane->contents())) {
      pane->Show(nullptr);
      free.push_back(pane);
    }
  }
  for (content::WebContents* page : pages) {
    Pane* pane = PaneOf(page);
    if (!pane && free.empty()) {
      // Under Peek's page, if it shows.
      pane = AddChildViewAt(std::make_unique<Pane>(browser_->GetProfile()), 0);
    } else if (!pane) {
      pane = free.front();
      free.erase(free.begin());
    }
    pane->Show(page);
    next.push_back(pane);
  }
  next.insert(next.end(), free.begin(), free.end());
  panes_ = std::move(next);
  shown_ = pages.size();
  InvalidateLayout();
  if (GetWidget()) {
    GetWidget()->LayoutRootViewIfNecessary();
  }
}

// Each shown page's place in `area`, 10 points apart: the last takes what is left.
std::vector<gfx::Rect> Room::Rects(const gfx::Rect& area) const {
  constexpr int kGap = 10;
  const bool stacked = stacked_ && shown_ > 1;
  const int room = stacked ? area.height() : area.width();
  const int shared = room - kGap * (static_cast<int>(shown_) - 1);
  std::vector<gfx::Rect> rects;
  int start = 0;
  for (size_t i = 0; i < shown_; ++i) {
    const double part = i < parts_.size() ? parts_[i] : 1.0 / shown_;
    int length = i + 1 == shown_ ? room - start
                                 : static_cast<int>(std::lround(shared * part));
    length = std::max(length, 1);
    rects.push_back(stacked ? gfx::Rect(area.x(), area.y() + start, area.width(), length)
                            : gfx::Rect(area.x() + start, area.y(), length, area.height()));
    start += length + kGap;
  }
  return rects;
}

void Room::Layout(PassKey) {
  gfx::Rect area = GetLocalBounds();
  // A page in full screen, like a video, shows alone.
  const bool fills = fullscreen_utils::IsInContentFullscreen(browser_);
  const int height = fills ? 0 : infobars_->GetPreferredSize().height();
  infobars_->SetVisible(height > 0);
  infobars_->SetBounds(0, 0, area.width(), height);
  area.Inset(gfx::Insets::TLBR(std::min(height, area.height()), 0, 0, 0));
  const std::vector<gfx::Rect> rects = Rects(area);
  Pane* active = ActivePane();
  for (size_t i = 0; i < panes_.size(); ++i) {
    const bool shows = fills ? panes_[i] == active : i < shown_;
    panes_[i]->SetVisible(shows);
    if (shows) {
      panes_[i]->SetBoundsRect(fills ? area : rects[i]);
    }
  }
  LayoutSuperclass<views::View>(this);
  for (Pane* pane : panes_) {
    pane->Moved();
  }
  auto* find = FindBarController::From(browser_);
  if (find && find->HasFindBar()) {
    find->find_bar()->MoveWindowIfNecessary();
  }
}

void Room::InfoBarContainerStateChanged(bool) {
  InvalidateLayout();
}

namespace {

// Like the CEF build's (SIDEBAR_WIDTH and MIN_WINDOW_WIDTH in app/src).
constexpr int kSidebarWidth = 228;
constexpr gfx::Size kMinimumSize(470, 385);
// How tall AppKit's title bar is, its buttons centered in it: twice windowButtonsCenter in
// app/macos/Bridge.swift.
constexpr int kTitleBar = 51;

std::map<const BrowserWindowInterface*, Frame*>& Frames() {
  static base::NoDestructor<std::map<const BrowserWindowInterface*, Frame*>> frames;
  return *frames;
}

// All of the window but the sidebar's view, which is AppKit's, beside it.
class Body : public views::View {
 public:
  explicit Body(Frame* frame) : frame_(frame) {}

  gfx::Size GetMinimumSize() const override { return kMinimumSize; }
  void Layout(PassKey) override {
    frame_->Place();
    LayoutSuperclass<views::View>(this);
  }

 private:
  const raw_ptr<Frame> frame_;
};

// The window as macOS sees it: Chrome's menu and keys run in the browser of the profile shown.
class FrameNativeWidget : public views::NativeWidgetMac {
 public:
  FrameNativeWidget(Frame* frame, views::Widget* widget)
      : NativeWidgetMac(widget), frame_(frame) {}

 private:
  BrowserWindowInterface* browser() const { return frame_ ? frame_->shown() : nullptr; }
  void OnWidgetDestroyed(views::Widget* widget) override {
    frame_ = nullptr;
    NativeWidgetMac::OnWidgetDestroyed(widget);
  }
  void PopulateCreateWindowParams(
      const views::Widget::InitParams&,
      remote_cocoa::mojom::CreateWindowParams* params) override {
    params->style_mask = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                         NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable |
                         NSWindowStyleMaskFullSizeContentView;
    params->window_class = remote_cocoa::mojom::WindowClass::kBrowser;
    params->titlebar_appears_transparent = true;
    params->window_title_hidden = true;
    params->animation_enabled = true;
  }
  void GetWindowFrameTitlebarHeight(bool* override_height, float* height) override {
    *override_height = true;
    *height = kTitleBar;
  }
  void OnWindowInitialized() override {
    GetInProcessNSWindowBridge()->SetCommandDispatcher(
        [[ChromeCommandDispatcherDelegate alloc] init],
        [[BrowserWindowCommandHandler alloc] init]);
  }
  // From the page, Chrome's menu or the window's green button, which the page's own full screen
  // then ends with.
  void OnWindowFullscreenTransitionStart() override {
    auto* access = browser() ? ExclusiveAccessManager::From(browser()) : nullptr;
    if (access) {
      access->fullscreen_controller()->WindowFullscreenStateChanging();
    }
    LayOut();
  }
  void OnWindowFullscreenTransitionComplete() override {
    auto* access = browser() ? ExclusiveAccessManager::From(browser()) : nullptr;
    if (access) {
      access->fullscreen_controller()->WindowFullscreenStateChanged();
    }
    LayOut();
  }
  void LayOut() {
    if (frame_) {
      frame_->LayOut();
    }
  }
  void ValidateUserInterfaceItem(
      int32_t command,
      remote_cocoa::mojom::ValidateUserInterfaceItemResult* result) override {
    result->enable = browser() && chrome::IsCommandEnabled(browser(), command) &&
                     !AppController.sharedController.keyWindowIsModal;
    if (browser() && command == IDC_FULLSCREEN) {
      result->new_title = l10n_util::GetStringUTF16(
          GetWidget()->IsFullscreen() ? IDS_EXIT_FULLSCREEN_MAC : IDS_ENTER_FULLSCREEN_MAC);
    }
  }
  bool WillExecuteCommand(int32_t command,
                          ui::mojom::WindowOpenDisposition,
                          bool is_before_first_responder) override {
    if (!browser()) {
      return false;
    }
    // The page gets the key first, but for those Chrome reserves.
    input::NativeWebKeyboardEvent event(blink::WebInputEvent::Type::kKeyDown, 0,
                                        base::TimeTicks());
    return !is_before_first_responder ||
           chrome::BrowserCommandController::From(browser())->IsReservedCommandOrKey(
               command, event);
  }
  bool ExecuteCommand(int32_t command,
                      ui::mojom::WindowOpenDisposition disposition,
                      bool is_before_first_responder) override {
    if (!WillExecuteCommand(command, disposition, is_before_first_responder)) {
      return false;
    }
    // Every profile's browser, rather than the one shown.
    if (command == IDC_CLOSE_WINDOW) {
      GetWidget()->Close();
      return true;
    }
    chrome::ExecuteCommandWithDisposition(browser(), command, disposition);
    return true;
  }

  raw_ptr<Frame> frame_;
};

// The address bar Chromium expects of every window: this one has none, and its page bubbles hang
// from the room's corner.
class NoLocationBar : public LocationBar {
 public:
  NoLocationBar(BrowserWindowInterface* browser, views::View* corner)
      : LocationBar(/*command_updater=*/nullptr), browser_(browser), corner_(corner) {}
  ~NoLocationBar() override = default;

  void FocusLocation(bool is_user_initiated, bool clear_focus_if_failed) override {}
  void FocusSearch() override {}
  void UpdateFocusBehavior(bool toolbar_visible) override {}
  void UpdateContentSettingsIcons() override {}
  void SaveStateToContents(content::WebContents* contents) override {}
  void Revert() override {}
  OmniboxView* GetOmniboxView() override { return {}; }
  OmniboxPopupView* GetOmniboxPopupView() override { return {}; }
  OmniboxController* GetOmniboxController() override { return {}; }
  bool ShouldCloseOmniboxPopup(ui::MouseEvent* event) override { return false; }
  ChipController* GetChipController() override { return {}; }
  PermissionDashboardController* GetPermissionDashboardController() override { return {}; }
  content::WebContents* GetWebContents() override {
    return browser_->GetTabStripModel()->GetActiveWebContents();
  }
  LocationBarModel* GetLocationBarModel() override { return {}; }
  std::optional<bubble_anchor_util::AnchorConfiguration> GetChipAnchor() override {
    return bubble_anchor_util::AnchorConfiguration{
        views::BubbleAnchor(corner_.get()), std::nullopt, views::BubbleBorder::TOP_RIGHT};
  }
  ui::TrackedElement* GetAnchorOrNull() override { return {}; }
  BrowserWindowInterface* GetBrowser() override { return browser_; }
  Profile* GetProfile() override { return browser_->GetProfile(); }
  void OnChanged() override {}
  void UpdateWithoutTabRestore() override {}
  bool IsInitialized() const override { return true; }
  bool IsVisible() const override { return false; }
  bool IsDrawn() const override { return false; }
  bool IsFullscreen() const override { return false; }
  bool IsEditingOrEmpty() const override { return false; }
  bool IsMouseHovered() const override { return false; }
  bool IsFocusWithin() const override { return false; }
  void InvalidateLayout() override {}
  gfx::Rect Bounds() const override { return {}; }
  gfx::Rect BoundsInScreen() const override { return {}; }
  gfx::Size MinimumSize() const override { return {}; }
  gfx::Size PreferredSize() const override { return {}; }
  void Update(content::WebContents* contents) override {}
  void ResetTabState(content::WebContents* contents) override {}
  bool HasSecurityStateChanged() override { return false; }
  LocationBarTesting* GetLocationBarForTesting() override { return {}; }
  void AnnounceAlert(const std::u16string& announcement) override {}

 private:
  const raw_ptr<BrowserWindowInterface> browser_;
  const raw_ptr<views::View> corner_;
};

// The side panel Chromium expects of every window: this one shows none.
class NoSidePanel : public SidePanelUIBase {
 public:
  explicit NoSidePanel(BrowserWindowInterface* browser) : SidePanelUIBase(browser) {}
  ~NoSidePanel() override = default;

  void Close(SidePanelEntryHideReason, bool) override {}
  void Toggle(SidePanelEntryKey, SidePanelOpenTrigger) override {}
  void ShowFrom(SidePanelEntryKey, gfx::Rect) override {}
  void OverrideContentsWidth(int) override {}
  void ResetContentsWidthOverride() override {}
  content::WebContents* GetWebContentsForTest(SidePanelEntryId) override {
    return nullptr;
  }
  void DisableAnimationsForTesting() override {}
  void SetNoDelaysForTesting(bool) override {}

 private:
  void Show(const UniqueKey&, std::optional<SidePanelOpenTrigger>, bool) override {}
  void PopulateSidePanel(bool,
                         const UniqueKey&,
                         std::optional<SidePanelOpenTrigger>,
                         SidePanelEntry*,
                         std::optional<std::unique_ptr<views::View>>) override {}
  void MaybeShowEntryOnTabStripModelChanged(SidePanelRegistry*,
                                            SidePanelRegistry*) override {}
};

// The toolbar Chromium hangs its bubbles from, like a password's: here, the room's corner. Nothing
// else of one shows.
class NoToolbar : public ToolbarButtonProvider {
 public:
  NoToolbar(BrowserWindowInterface* browser, views::View* corner)
      : corner_(corner), data_(browser->GetUnownedUserDataHost(), *this) {}
  ~NoToolbar() override = default;

  ExtensionsContainerViews* GetExtensionsContainerViews() override { return nullptr; }
  PinnedToolbarActions* GetPinnedToolbarActions() override { return nullptr; }
  gfx::Size GetToolbarButtonSize() const override { return {}; }
  views::BubbleAnchor GetDefaultExtensionDialogAnchor() override { return Corner(); }
  page_actions::PageActionViewInterface* GetPageActionViewInterface(
      actions::ActionId) override {
    return nullptr;
  }
  AppMenuControl* GetAppMenuControl() override { return nullptr; }
  gfx::Rect GetFindBarBoundingBox(int) override { return {}; }
  void FocusToolbar() override {}
  views::AccessiblePaneView* GetAsAccessiblePaneView() override { return nullptr; }
  views::BubbleAnchor GetBubbleAnchor(std::optional<actions::ActionId>) override {
    return Corner();
  }
  views::BubbleAnchor GetPageActionBubbleAnchor(actions::ActionId) override {
    return Corner();
  }
  void ZoomChangedForActiveTab(bool) override {}
  AvatarToolbarButtonInterface* GetAvatarToolbarButtonInterface() override {
    return nullptr;
  }
  ToolbarButton* GetBackButton() override { return nullptr; }
  ReloadControl* GetReloadButton() override { return nullptr; }
  WebUIToolbarWebView* GetWebUIToolbarViewForTesting() override { return nullptr; }

 private:
  views::BubbleAnchor Corner() { return views::BubbleAnchor(corner_.get()); }

  const raw_ptr<views::View> corner_;
  ui::ScopedUnownedUserData<ToolbarButtonProvider> data_;
};

// Keeps the browser in its window, and leaves it last: the window goes with its last browser.
class FrameMember {
 public:
  explicit FrameMember(BrowserWindowInterface* browser)
      : browser_(browser),
        frame_(Frame::Joining() ? Frame::Joining() : new Frame(browser)) {
    frame_->Add(browser);
  }
  ~FrameMember() {
    frame_->Remove(browser_);
    if (frame_->browsers().empty()) {
      delete frame_.ExtractAsDangling();
    }
  }

  Frame* operator->() const { return frame_; }
  Frame* get() const { return frame_; }

 private:
  const raw_ptr<BrowserWindowInterface> browser_;
  raw_ptr<Frame> frame_;
};

// The browser's window, as Chromium drives it: the window of its profile's Spaces, shared with the
// window's other browsers.
class FrameWindow : public BrowserWindow,
                    public ui::AcceleratorProvider,
                    public ui::AcceleratorTarget {
 public:
  explicit FrameWindow(BrowserWindowInterface* browser)
      : browser_(browser),
        frame_(browser),
        location_bar_(browser, frame_->corner()),
        toolbar_(browser, frame_->corner()),
        bubbles_(browser, &toolbar_),
        // Without Chrome's containers: the room docks the tools (UpdateDevTools).
        tools_(browser, {}) {
    // Those without a modifier, like ⎋: the others are the menu's.
    for (const AcceleratorMapping& key : GetAcceleratorList()) {
      ui::Accelerator accelerator(key.keycode, key.modifiers);
      commands_[accelerator] = key.command_id;
      widget()->GetFocusManager()->RegisterAccelerator(
          accelerator, ui::AcceleratorManager::kNormalPriority, this);
    }
  }
  ~FrameWindow() override {
    // Its bubbles and popups go first: they use the browser.
    views::Widget::ForEachOwnedWidget(widget()->GetNativeView(), [this](views::Widget* owned) {
      if (owned != widget()) {
        owned->CloseNow();
      }
    });
    widget()->GetFocusManager()->UnregisterAccelerators(this);
    side_panel_.reset();
    browser_->GetFeatures().TearDownPreBrowserWindowDestruction();
  }

  void Complete() {
    side_panel_ = std::make_unique<NoSidePanel>(browser_);
    BrowserElements::From(browser_)->AsA<BrowserElementsViewsImpl>()->Init(room());
    // Chrome's own split, of two pages: the app's, of up to four, takes its place.
    chrome::BrowserCommandController::From(browser_)->UpdateCommandEnabled(IDC_NEW_SPLIT_TAB,
                                                                           false);
  }

  // ui::AcceleratorTarget:
  bool AcceleratorPressed(const ui::Accelerator& accelerator) override {
    // ⎋ held leaves full screen.
    if (ExclusiveAccessManager::From(browser_)->HandleUserKeyEvent(
            input::NativeWebKeyboardEvent(accelerator.ToKeyEvent()))) {
      return true;
    }
    auto command = commands_.find(accelerator);
    return command != commands_.end() &&
           chrome::ExecuteCommand(browser_, command->second, accelerator.time_stamp());
  }
  // Only the profile shown takes the window's keys.
  bool CanHandleAccelerators() const override { return frame_->shown() == browser_; }

  // ui::AcceleratorProvider:
  bool GetAcceleratorForCommandId(int command, ui::Accelerator* accelerator) const override {
    const ui::Accelerator* found =
        AcceleratorsCocoa::GetInstance()->GetAcceleratorForCommand(command);
    if (found) {
      *accelerator = *found;
    }
    return found;
  }

  // BrowserWindow, whose bars this window does not have:
  gfx::NativeWindow GetNativeWindow() const override { return widget()->GetNativeWindow(); }
  bool IsOnCurrentWorkspace() const override {
    return GetNativeWindow().GetNativeNSWindow().onActiveSpace;
  }
  bool IsVisibleOnScreen() const override { return IsVisible(); }
  std::vector<StatusBubble*> GetStatusBubbles() override {
    return room()->GetStatusBubbles();
  }
  ui::NativeTheme* GetNativeTheme() override {
    return ui::NativeTheme::GetInstanceForNativeUi();
  }
  const ui::ThemeProvider* GetThemeProvider() const override {
    return &ThemeService::GetThemeProviderForProfile(browser_->GetProfile());
  }
  const ui::ColorProvider* GetColorProvider() const override {
    return widget()->GetColorProvider();
  }
  void UpdateTitleBar() override { widget()->UpdateWindowTitle(); }
  void OnActiveTabChanged(content::WebContents* old_contents,
                          content::WebContents* new_contents,
                          int,
                          int reason) override {
    if (old_contents && !old_contents->IsBeingDestroyed()) {
      old_contents->StoreFocus();
    }
    if (reason & TabStripModelObserver::CHANGE_REASON_REPLACED) {
      room()->Replace(old_contents, new_contents);
    }
    room()->ShowActive(new_contents);
    if (!browser_->GetTabStripModel()->closing_all() && frame_->shown() == browser_) {
      frame_->RestoreFocus();
    }
    UpdateTitleBar();
    TranslateController::From(browser_)->CloseBubble();
  }
  void OnTabDetached(content::WebContents* contents, bool was_active) override {
    room()->Forget(contents);
    if (was_active) {
      room()->ForgetInfoBars();
    }
  }
  gfx::Size GetContentsSize() const override { return room()->size(); }
  autofill::AutofillBubbleHandler* GetAutofillBubbleHandler() override { return &bubbles_; }
  LocationBar* GetLocationBar() const override {
    return const_cast<NoLocationBar*>(&location_bar_);
  }
  ui::AcceleratorProvider* GetAcceleratorProvider() override { return this; }
  bool IsTabStripEditable() const override { return true; }
  ShowTranslateBubbleResult ShowTranslateBubble(content::WebContents* contents,
                                                translate::TranslateStep step,
                                                const std::string& source_language,
                                                const std::string& target_language,
                                                translate::TranslateErrors error,
                                                bool is_user_gesture) override {
    if (contents->IsFocusedElementEditable()) {
      return ShowTranslateBubbleResult::kEditableFieldIsActive;
    }
    ChromeTranslateClient::FromWebContents(contents)
        ->GetTranslateManager()
        ->GetLanguageState()
        ->SetTranslateEnabled(true);
    if (IsMinimized()) {
      return ShowTranslateBubbleResult::kBrowserWindowMinimized;
    }
    TranslateController::From(browser_)->ShowTranslateBubble(
        contents, views::BubbleAnchor(frame_->corner()), std::nullopt, step,
        source_language, target_language, error, is_user_gesture);
    return ShowTranslateBubbleResult::kSuccess;
  }
  void ConfirmBrowserCloseWithPendingDownloads(
      int count,
      UnloadController::DownloadCloseType type,
      base::OnceCallback<void(bool)> callback) override {
    DownloadInProgressDialogView::Show(GetNativeWindow(), count, type,
                                       std::move(callback));
  }
  content::KeyboardEventProcessingResult PreHandleKeyboardEvent(
      const input::NativeWebKeyboardEvent& event) override;
  bool HandleKeyboardEvent(const input::NativeWebKeyboardEvent& event) override;
  std::unique_ptr<FindBar> CreateFindBar() override {
    return std::make_unique<FindBarHost>(FindBarOwner::From(browser_));
  }
  web_modal::WebContentsModalDialogHost* GetWebContentsModalDialogHost() override {
    return room()->ActivePane();
  }
  web_modal::WebContentsModalDialogHost* GetWebContentsModalDialogHostFor(
      content::WebContents* contents) override {
    Pane* pane = room()->PaneOf(contents);
    return pane ? pane : room()->ActivePane();
  }
  void ShowEmojiPanel() override { widget()->ShowEmojiPanel(); }
  std::unique_ptr<content::EyeDropper> OpenEyeDropper(
      content::RenderFrameHost* frame,
      content::EyeDropperListener* listener) override {
    return ShowEyeDropper(frame, listener);
  }
  bool GetCanResize() override { return true; }
  ui::mojom::WindowShowState GetWindowShowState() const override {
    return IsMinimized()    ? ui::mojom::WindowShowState::kMinimized
           : IsFullscreen() ? ui::mojom::WindowShowState::kFullscreen
           : IsMaximized()  ? ui::mojom::WindowShowState::kMaximized
                            : ui::mojom::WindowShowState::kDefault;
  }
  BrowserView* AsBrowserView() override { return nullptr; }
  void SetTopControlsShownRatio(content::WebContents*, float) override {}
  bool DoBrowserControlsShrinkRendererSize(const content::WebContents*) const override {
    return false;
  }
  int GetTopControlsHeight() const override { return 0; }
  void SetTopControlsGestureScrollInProgress(bool) override {}
  void UpdateLoadingAnimations(bool) override {}
  void SetContentsSize(const gfx::Size&) override {}
  PinnedToolbarActions* GetPinnedToolbarActions() override { return nullptr; }
  void SetFocusToLocationBar(bool) override {}
  void UpdateReloadStopState(bool, bool) override {}
  void UpdateToolbar(content::WebContents*) override {}
  bool UpdateToolbarSecurityState() override { return false; }
  void UpdateCustomTabBarVisibility(bool, bool) override {}
  void ResetToolbarTabState(content::WebContents*) override {}
  void FocusToolbar() override {}
  void ToolbarSizeChanged(bool) override {}
  void TabDraggingStatusChanged(bool) override {}
  void LinkOpeningFromGesture(ui::mojom::WindowOpenDisposition) override {}
  void FocusAppMenu() override {}
  void DisableTabStripEditingForTesting() override {}
  bool IsToolbarVisible() const override { return false; }
  bool IsToolbarShowing() const override { return false; }
  bool IsLocationBarVisible() const override { return false; }
  void ShowUpdateChromeDialog() override {}
  void ShowIntentPickerBubble(std::vector<apps::IntentPickerAppInfo>,
                              bool,
                              bool,
                              apps::IntentPickerBubbleType,
                              const std::optional<url::Origin>&,
                              IntentPickerResponse) override {}
  void ShowBookmarkBubble(const GURL&, bool) override {}
  DownloadBubbleUIController* GetDownloadBubbleUIController() override { return nullptr; }
  void ShowAppMenu() override {}
  void PreHandleDragUpdate(const content::DropData&, const gfx::PointF&) override {}
  void PreHandleDragExit() override {}
  void HandleDragEnded() override {}
  void ShowAvatarBubbleFromAvatarButton(bool) override {}
  void ShowHatsDialog(const std::string&,
                      const std::optional<std::string>&,
                      const std::optional<uint64_t>,
                      base::OnceClosure,
                      base::OnceClosure,
                      const SurveyBitsData&,
                      const SurveyStringData&) override {}
  std::string GetWorkspace() const override { return widget()->GetWorkspace(); }
  bool IsVisibleOnAllWorkspaces() const override {
    return widget()->IsVisibleOnAllWorkspaces();
  }
  void ShowCaretBrowsingDialog() override {}
  void CreateTabSearchBubble() override {}
  void CloseTabSearchBubble() override {}
  void ShowIncognitoClearBrowsingDataDialog() override {}
  void ShowIncognitoHistoryDisclaimerDialog() override {}
  bool IsUnframedModeEnabled() const override { return false; }
  void ShowChromeLabs() override {}

  // ui::BaseWindow:
  void Show() override {
    if (IsVisible()) {
      Activate();
      return;
    }
    if (frame_->shown() == browser_) {
      BrowserActiveStateManager::From(browser_)->DidBecomeActive();
    }
    widget()->Show();
    content::WebContents* contents = browser_->GetTabStripModel()->GetActiveWebContents();
    if (contents && frame_->shown() == browser_) {
      contents->Focus();
    }
  }
  void ShowInactive() override { widget()->ShowInactive(); }
  void Hide() override { widget()->Hide(); }
  bool IsVisible() const override { return widget()->IsVisible(); }
  void SetBounds(const gfx::Rect& bounds) override {
    ExclusiveAccessManager::From(browser_)->context()->ExitFullscreen();
    widget()->SetBounds(bounds);
  }
  // The browser leaves the window, which goes with the last one: with its last tab, or as its
  // profile is deleted. Close Window closes the window itself (FrameNativeWidget).
  void Close() override { frame_->Close({browser_}); }
  // At once for Chromium, which macOS tells later.
  void Activate() override {
    if (frame_->shown() == browser_) {
      BrowserActiveStateManager::From(browser_)->DidBecomeActive();
    }
    widget()->Activate();
  }
  void Deactivate() override { widget()->Deactivate(); }
  bool IsActive() const override { return widget()->IsActive(); }
  gfx::Rect GetBounds() const override { return widget()->GetWindowBoundsInScreen(); }
  bool IsMaximized() const override { return widget()->IsMaximized(); }
  bool IsMinimized() const override { return widget()->IsMinimized(); }
  bool IsFullscreen() const override { return widget()->IsFullscreen(); }
  gfx::Rect GetRestoredBounds() const override { return widget()->GetRestoredBounds(); }
  ui::mojom::WindowShowState GetRestoredState() const override {
    return IsMaximized() ? ui::mojom::WindowShowState::kMaximized
                         : ui::mojom::WindowShowState::kNormal;
  }
  void Maximize() override { widget()->Maximize(); }
  void Minimize() override { widget()->Minimize(); }
  void Restore() override { widget()->Restore(); }
  void FlashFrame(bool flash) override { widget()->FlashFrame(flash); }
  ui::ZOrderLevel GetZOrderLevel() const override { return widget()->GetZOrderLevel(); }
  void SetZOrderLevel(ui::ZOrderLevel level) override { widget()->SetZOrderLevel(level); }

 protected:
  void DeleteBrowserWindow() final { delete this; }

 private:
  views::Widget* widget() const { return frame_->widget(); }
  Room* room() const { return frame_->RoomOf(browser_); }

  const raw_ptr<BrowserWindowInterface> browser_;
  FrameMember frame_;
  NoLocationBar location_bar_;
  NoToolbar toolbar_;
  autofill::AutofillBubbleHandlerImpl bubbles_;
  DevtoolsUIController tools_;
  std::unique_ptr<NoSidePanel> side_panel_;
  std::map<ui::Accelerator, int> commands_;
  views::UnhandledKeyboardEventHandler unhandled_;
};

// Like BrowserView's, for a browser window of macOS: a key with a modifier is the menu's, which
// takes it once the page left it; the page sees the others first, but for those no command has.
content::KeyboardEventProcessingResult FrameWindow::PreHandleKeyboardEvent(
    const input::NativeWebKeyboardEvent& event) {
  using Result = content::KeyboardEventProcessingResult;
  views::FocusManager* focus = widget()->GetFocusManager();
  if ((event.GetType() != blink::WebInputEvent::Type::kRawKeyDown &&
       event.GetType() != blink::WebInputEvent::Type::kKeyUp) ||
      focus->shortcut_handling_suspended()) {
    return Result::NOT_HANDLED;
  }
  NSEvent* key = event.os_event.Get();
  if (EventUsesPerformKeyEquivalent(key) &&
      (CommandForKeyEvent(key).chrome_command != -1 ||
       DelayedWebContentsCommandForKeyEvent(key) != -1)) {
    return Result::NOT_HANDLED_IS_SHORTCUT;
  }
  ui::Accelerator accelerator = ui::GetAcceleratorFromNativeWebKeyboardEvent(event);
  if (commands_.contains(accelerator)) {
    return Result::NOT_HANDLED_IS_SHORTCUT;
  }
  return focus->ProcessAccelerator(accelerator) ? Result::HANDLED : Result::NOT_HANDLED;
}

bool FrameWindow::HandleKeyboardEvent(const input::NativeWebKeyboardEvent& event) {
  if (!event.skip_if_unhandled &&
      event.GetType() != blink::WebInputEvent::Type::kChar && event.os_event &&
      event.os_event.Get().type == NSEventTypeKeyDown &&
      views::NativeWidgetMacNSWindowHost::GetFromNativeWindow(GetNativeWindow())
          ->RedispatchKeyEvent(event.os_event.Get())) {
    return true;
  }
  return unhandled_.HandleKeyboardEvent(event, widget()->GetFocusManager());
}

// Full screen, of a page or of the window, with Chrome's bubble that tells how to leave it.
class FrameExclusiveAccess : public WebUIBrowserExclusiveAccessContext {
 public:
  FrameExclusiveAccess(BrowserWindowInterface* browser, Frame* frame)
      : WebUIBrowserExclusiveAccessContext(
            browser->GetProfile(), browser, browser->GetTabStripModel(),
            frame->widget(),
            BrowserWindow::FromBrowser(browser)->GetAcceleratorProvider()),
        frame_(frame) {}

  void EnterFullscreen(const url::Origin&,
                       ExclusiveAccessBubbleType,
                       FullscreenTabParams params) override {
    frame_->widget()->SetFullscreen(true, params.display_id);
    frame_->LayOut();
  }
  void ExitFullscreen() override {
    frame_->widget()->SetFullscreen(false);
    frame_->LayOut();
  }
  void UpdateUIForTabFullscreen() override { frame_->LayOut(); }

 private:
  const raw_ptr<Frame> frame_;
};

// Where Chrome's find bar shows: at the top right of the active page.
class FrameFindBarOwner : public FindBarOwner {
 public:
  FrameFindBarOwner(BrowserWindowInterface* browser, Frame* frame)
      : FindBarOwner(browser->GetUnownedUserDataHost()), browser_(browser), frame_(frame) {}

  views::Widget* GetOwnerWidget() override { return frame_->widget(); }
  gfx::Rect GetFindBarBoundingBox() override {
    ContentsWebView* page = frame_->RoomOf(browser_)->ActivePane()->page();
    gfx::Rect bounds = page->ConvertRectToWidget(page->GetLocalBounds());
    // Clear of the scroll bar, as in Chrome's window.
    bounds.Inset(gfx::Insets::TLBR(0, 0, 0, gfx::scrollbar_size()));
    return bounds;
  }
  gfx::Rect GetFindBarClippingBox() override { return GetFindBarBoundingBox(); }
  bool IsOffTheRecord() const override { return browser_->GetProfile()->IsOffTheRecord(); }
  views::Widget* GetWidgetForAnchoring() override { return frame_->widget(); }
  std::u16string GetFindBarAccessibleWindowTitle() override {
    return frame_->GetWindowTitle();
  }
  void OnFindBarVisibilityChanged(gfx::Rect) override {
    FindBarController::From(browser_)->OnFindBarVisibilityChanged();
  }
  void CloseOverlappingBubbles() override {}

 private:
  const raw_ptr<BrowserWindowInterface> browser_;
  const raw_ptr<Frame> frame_;
};

}  // namespace

Frame::Frame(BrowserWindowInterface* browser)
    : id_(browser->GetSessionID().id()), shown_(browser) {
  SetCanResize(true);
  SetCanMaximize(true);
  SetCanMinimize(true);
  SetCanFullscreen(true);
  widget_ = std::make_unique<views::Widget>();
  widget_->AddObserver(this);
  views::Widget::InitParams params(views::Widget::InitParams::CLIENT_OWNS_WIDGET);
  params.name = "Arbalete";
  chrome::GetSavedWindowBoundsAndShowState(browser, &params.bounds, &params.show_state);
  params.delegate = this;
  params.native_widget = new FrameNativeWidget(this, widget_.get());
  widget_->Init(std::move(params));
  widget_->MakeCloseSynchronous(
      base::BindOnce(&Frame::CloseRequested, base::Unretained(this)));
  widget_->SetBackgroundColor(kColorToolbar);
  active_changed_ = widget_->RegisterPaintAsActiveChangedCallback(
      base::BindRepeating(&Frame::ActiveChanged, base::Unretained(this)));

  // Beside Views' content view, not in it, which would take the sidebar's clicks first. Just above
  // it, so the window's buttons stay on top.
  NSView* content = widget_->GetNativeWindow().GetNativeNSWindow().contentView;
  sidebar_ = [[NSView alloc] init];
  [content.superview addSubview:sidebar_ positioned:NSWindowAbove relativeTo:content];

  body_ = widget_->SetClientContentsView(std::make_unique<Body>(this));
  // Between a split's pages.
  body_->SetBackground(views::CreateSolidBackground(kColorToolbar));
  corner_ = body_->AddChildView(std::make_unique<views::View>());
  anchor_ = body_->AddChildView(std::make_unique<views::View>());
}

Frame::~Frame() {
  active_changed_ = {};
  widget_->RemoveObserver(this);
  [sidebar_ removeFromSuperview];
  body_ = nullptr;
  corner_ = nullptr;
  anchor_ = nullptr;
  widget_.reset();
}

Frame* Frame::From(const BrowserWindowInterface* browser) {
  auto found = Frames().find(browser);
  return found == Frames().end() ? nullptr : found->second;
}

Frame*& Frame::Joining() {
  static Frame* joining = nullptr;
  return joining;
}

Room* Frame::RoomOf(const BrowserWindowInterface* browser) const {
  auto found = rooms_.find(browser);
  return found == rooms_.end() ? nullptr : found->second.get();
}

views::View* Frame::AnchorAt(int y) {
  anchor_->SetBounds(kSidebarWidth, y, 1, 1);
  return anchor_;
}

void Frame::Add(BrowserWindowInterface* browser) {
  Frames()[browser] = this;
  browsers_.push_back(browser);
  // Under the corner and the anchor.
  Room* room = body_->AddChildViewAt(std::make_unique<Room>(browser), 0);
  room->SetVisible(browser == shown_);
  rooms_[browser] = room;
  if (browser == shown_) {
    widget_->SetNativeWindowProperty(Profile::kProfileKey, browser->GetProfile());
  }
  LayOut();
}

// Another profile's room shows in its place, without the steps of Show: the browser leaving is
// being destroyed, and the app shows the profile it wants next.
void Frame::Remove(BrowserWindowInterface* browser) {
  Frames().erase(browser);
  std::erase(browsers_, browser);
  Room* room = RoomOf(browser);
  rooms_.erase(browser);
  body_->RemoveChildViewT(room);
  if (shown_ == browser) {
    shown_ = browsers_.empty() ? nullptr : browsers_.front().get();
    if (shown_) {
      RoomOf(shown_)->SetVisible(true);
      widget_->SetNativeWindowProperty(Profile::kProfileKey, shown_->GetProfile());
      ActiveChanged();
    }
  }
  LayOut();
}

bool Frame::Show(BrowserWindowInterface* browser) {
  if (shown_ == browser || !RoomOf(browser)) {
    return false;
  }
  BrowserWindowInterface* old = shown_;
  shown_ = browser;
  for (auto& [of, room] : rooms_) {
    room->SetVisible(of == browser);
  }
  // What Chromium reads from the window itself, like its context menus, follows the profile shown.
  widget_->SetNativeWindowProperty(Profile::kProfileKey, browser->GetProfile());
  if (old && widget_->ShouldPaintAsActive()) {
    BrowserActiveStateManager::From(old)->DidBecomeInactive();
    if (auto* keys = ExtensionKeybindingRegistryViews::From(old)) {
      keys->OnHostActivationChanged(false);
    }
    if (auto* keys = ExtensionKeybindingRegistryViews::From(browser)) {
      keys->OnHostActivationChanged(true);
    }
  }
  ActiveChanged();
  widget_->UpdateWindowTitle();
  LayOut();
  RestoreFocus();
  return true;
}

void Frame::ShowSidebar(bool shown) {
  sidebar_shown_ = shown;
  LayOut();
}

void Frame::LayOut() {
  if (body_) {
    body_->InvalidateLayout();
    widget_->LayoutRootViewIfNecessary();
  }
}

void Frame::Place() {
  if (!body_ || !shown_) {
    return;
  }
  gfx::Rect room = body_->GetLocalBounds();
  // A page in full screen, like a video, fills the window.
  const bool beside = sidebar_shown_ && !fullscreen_utils::IsInContentFullscreen(shown_);
  sidebar_.hidden = !beside;
  if (beside) {
    NSView* content = widget_->GetNativeWindow().GetNativeNSWindow().contentView;
    sidebar_.frame = [content
        convertRect:NSMakeRect(0, 0, kSidebarWidth, content.bounds.size.height)
             toView:content.superview];
    room.Inset(gfx::Insets::TLBR(0, std::min(kSidebarWidth, room.width()), 0, 0));
  }
  for (auto& [of, each] : rooms_) {
    each->SetBoundsRect(room);
    each->InvalidateLayout();
  }
  corner_->SetBounds(room.right() - 12, room.y() + 4, 1, 1);
}

std::u16string Frame::GetWindowTitle() const {
  auto* titles = shown_ ? WindowMetadataController::From(shown_) : nullptr;
  return titles ? titles->GetWindowTitleForCurrentTab(/*include_app_name=*/true)
                : std::u16string();
}

bool Frame::ShouldSaveWindowPlacement() const {
  return shown_ && !widget_->IsFullscreen() && chrome::ShouldSaveWindowPlacement(shown_);
}

void Frame::SaveWindowPlacement(const gfx::Rect& bounds,
                                ui::mojom::WindowShowState show_state) {
  if (shown_) {
    chrome::SaveWindowPlacement(shown_, bounds, show_state);
  }
}

bool Frame::GetSavedWindowPlacement(const views::Widget*,
                                    gfx::Rect* bounds,
                                    ui::mojom::WindowShowState* show_state) const {
  if (!shown_) {
    return false;
  }
  chrome::GetSavedWindowBoundsAndShowState(shown_, bounds, show_state);
  return true;
}

void Frame::RestoreFocus() {
  restores_focus_ = !widget_->IsActive();
  content::WebContents* contents =
      shown_ ? shown_->GetTabStripModel()->GetActiveWebContents() : nullptr;
  if (contents && !restores_focus_) {
    contents->RestoreFocus();
  } else {
    widget_->GetFocusManager()->SetStoredFocusView(nullptr);
  }
}

void Frame::OnWidgetActivationChanged(views::Widget*, bool active) {
  if (active && restores_focus_) {
    RestoreFocus();
  }
  if (auto* keys = shown_ ? ExtensionKeybindingRegistryViews::From(shown_) : nullptr) {
    keys->OnHostActivationChanged(active);
  }
}

// The window is active, or one of its bubbles: for Chromium, the browser of the profile shown.
void Frame::ActiveChanged() {
  if (!shown_ || shown_->IsDeleteScheduled()) {
    return;
  }
  auto* state = BrowserActiveStateManager::From(shown_);
  if (widget_->ShouldPaintAsActive()) {
    state->DidBecomeActive();
  } else {
    state->DidBecomeInactive();
  }
}

// Its tabs close first, each page free to ask the user to stay: the window goes with the last one.
void Frame::CloseRequested(views::Widget::ClosedReason) {
  // Taken again at each request, which uses it up.
  widget_->MakeCloseSynchronous(
      base::BindOnce(&Frame::CloseRequested, base::Unretained(this)));
  widget_->SaveWindowPlacementIfNeeded();
  Close(browsers_);
}

// None closes while Chrome warns the user, of downloads under way say: the first to warn stops the
// others, untouched. A page asking the user to stay keeps only its own browser.
void Frame::Close(std::vector<raw_ptr<BrowserWindowInterface>> browsers) {
  for (BrowserWindowInterface* browser : browsers) {
    if (!UnloadController::From(browser)->HandleBeforeClose()) {
      return;
    }
  }
  // At once for the user, while the pages end.
  const bool tabs = std::ranges::any_of(browsers, [](BrowserWindowInterface* browser) {
    return !browser->GetTabStripModel()->empty();
  });
  if (browsers.size() == browsers_.size() && tabs) {
    widget_->Hide();
  }
  for (BrowserWindowInterface* browser : browsers) {
    UnloadController::From(browser)->OnWindowClosing();
  }
}

void CompleteFrame(BrowserWindowInterface* browser) {
  static_cast<FrameWindow*>(BrowserWindow::FromBrowser(browser))->Complete();
}

BrowserWindow* CreateFrameWindow(BrowserWindowInterface* browser) {
  return new FrameWindow(browser);
}

// Only for the window's first browser: the focus manager takes one extensions' registry for each
// key, so the extensions' own keys, their actions' aside (Keys), are those of its profile.
views::FocusManager* FocusManagerOf(BrowserWindowInterface* browser) {
  Frame* frame = Frame::From(browser);
  return frame && !frame->browsers().empty() && frame->browsers().front() == browser
             ? frame->widget()->GetFocusManager()
             : nullptr;
}

std::unique_ptr<ExclusiveAccessContext> CreateExclusiveAccessContext(
    BrowserWindowInterface* browser) {
  Frame* frame = Frame::From(browser);
  return frame ? std::make_unique<FrameExclusiveAccess>(browser, frame) : nullptr;
}

std::unique_ptr<FindBarOwner> CreateFindBarOwner(BrowserWindowInterface* browser) {
  Frame* frame = Frame::From(browser);
  return frame ? std::make_unique<FrameFindBarOwner>(browser, frame) : nullptr;
}

ContentsWebView* ContentsViewOf(const BrowserWindowInterface* browser,
                                const content::WebContents* contents) {
  Frame* frame = Frame::From(browser);
  Pane* pane = frame ? frame->RoomOf(browser)->PaneOf(contents) : nullptr;
  return pane ? pane->page() : nullptr;
}

views::View* ToastAnchorOf(const BrowserWindowInterface* browser) {
  Frame* frame = Frame::From(browser);
  return frame ? frame->RoomOf(browser)->ActivePane()->toast_anchor() : nullptr;
}

void UpdateDevTools(const content::WebContents* contents) {
  for (auto& [browser, frame] : Frames()) {
    if (Pane* pane = frame->RoomOf(browser)->PaneOf(contents)) {
      pane->UpdateTools();
    }
  }
}

}  // namespace arbalete
