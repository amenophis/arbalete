//! The site controls' panel, like Arc's, and the extensions' popups it and the pinned ones open.

use super::*;

/// An extension's popup, in a window of its own.
pub(super) struct ExtensionPopup {
    /// Its extension's id.
    id: String,
    browser: Page,
    /// Where the site controls' button is in the main window, which the popup opens under;
    /// without one, as for an options page, it opens over the main window's middle.
    button: Option<Rect>,
}

/// The gap between the site controls' button and the panel under it.
const PANEL_GAP: i32 = 6;
/// The site controls' panel's width, like Arc's (SiteView in app/macos/Panels.swift).
const SITE_WIDTH: i32 = 236;
/// The gap between the site controls' button and the tip of their panel's beak, like Arc's.
const BEAK_GAP: i32 = 2;

/// Where a panel `size` large stands under `button`, centered on it, within a window of `window`.
fn under(button: &Rect, size: &Size, window: &Size) -> Rect {
    let right = window.width - size.width - CARD_MARGIN;
    Rect {
        x: (button.x + button.width / 2 - size.width / 2)
            .min(right)
            .max(CARD_MARGIN),
        y: button.y + button.height + PANEL_GAP,
        width: size.width,
        height: size.height,
    }
}

/// Shows the selected tab's site controls in a panel under their button, like Arc's: actions on
/// its link and what the site keeps, and the profile's extensions. A click on the button while
/// the panel shows closes it, as the panel losing the focus does.
pub(super) fn show_site_controls(button: Button) {
    let shown = win()
        .site
        .with_borrow(|site| site.as_ref().is_some_and(|site| site.is_visible() == 1));
    if shown
        || win()
            .site_closed
            .get()
            .is_some_and(|at| at.elapsed() < Duration::from_millis(300))
    {
        hide_site_controls();
        return;
    }
    let (Some(button), Some(url)) = (button_in_window(button), selected_url()) else {
        return;
    };
    win().site_button.set(Some(button));
    extensions::reload(extensions_profile(displayed_profile()));
    send_site_controls(&url);
    place_site_controls();
    let Some(controller) = win().site.with_borrow(Clone::clone) else {
        return;
    };
    controller.set_visible(1);
}

/// Where a button of the interface is, in the window: the native interface gives it so.
pub(super) fn button_in_window(button: Button) -> Option<Rect> {
    Some(Rect {
        x: button.x,
        y: button.y,
        width: button.width,
        height: button.height,
    })
}

/// What the UI shows of an extension: its name, its icon and whether its button opens a popup.
pub(super) fn extension_json(
    profile: ProfileId,
    extension: &extensions::Installed,
) -> serde_json::Value {
    let icon = extensions::icon_path(profile, extension).map(|path| format!("{UI_ORIGIN}{path}"));
    json!({ "id": extension.id, "name": extension.name, "icon": icon, "popup": extension.popup.is_some() })
}

/// Sends the UI the pinned extensions again, after an extension was installed or removed.
pub fn extensions_changed() {
    send_state();
}

/// The ids of a profile's pinned extensions.
pub(super) fn pinned_extensions(profile: ProfileId) -> Vec<String> {
    STATE.with_borrow(|state| {
        let profiles = state.sidebar.profiles();
        let profile = profiles.iter().find(|p| p.id == profile);
        profile
            .map(|p| p.pinned_extensions.clone())
            .unwrap_or_default()
    })
}

/// Sends the site controls' panel the selected tab's address, `url`, and the displayed Space's
/// profile's extensions (shown_extensions).
pub(super) fn send_site_controls(url: &str) {
    let (profile, extensions) = shown_extensions(displayed_profile());
    let pinned = pinned_extensions(profile);
    let extensions: Vec<_> = extensions
        .iter()
        .map(|extension| {
            let mut json = extension_json(profile, extension);
            json["enabled"] = extension.enabled.into();
            json["pinned"] = pinned.contains(&extension.id).into();
            json
        })
        .collect();
    let settings = app_settings();
    let awake = settings.awake_sites.iter().any(|awake| awake == site(url));
    let detail = json!({ "url": shown_url(url), "site": site(url), "awake": awake, "developer": developer_mode(url), "suspends": settings.suspend_tabs, "picture": !settings.no_picture_sites.iter().any(|blocked| blocked == site(url)), "pictures": settings.picture_in_picture, "extensions": extensions, "permissions": site_permissions(url), "boosts": boosts::site_boosts(url) });
    send_surface("site", "arbalete:show", &detail.to_string());
}

/// What the shown page's site, at `url`, was allowed or blocked, unlike Chromium's default, for
/// its site controls.
fn site_permissions(url: &str) -> Vec<serde_json::Value> {
    let Some(page) = content() else {
        return Vec::new();
    };
    remembered()
        .into_iter()
        .filter_map(|permission| {
            let decision = page.decision(Some(url), permission)?;
            let default = page.decision(None, permission)?;
            let decided = [Decision::Allow, Decision::Block].contains(&decision);
            (decided && decision != default).then(|| {
                let capability = permissions::capability(permission);
                json!({
                    "setting": permission.id(),
                    "text": capability.asks,
                    "symbol": capability.symbol,
                    "allowed": decision == Decision::Allow,
                })
            })
        })
        .collect()
}

/// Allows or blocks a permission, by its id, for the shown page's site; without one, forgets
/// every permission the site was allowed or blocked. Its site controls show it.
pub(super) fn set_site_permissions(permission: Option<u32>, decision: Decision) {
    let (Some(page), Some(url)) = (content(), selected_url()) else {
        return;
    };
    let kept = remembered()
        .into_iter()
        .filter(|kept| permission.is_none_or(|id| Permission::from_id(id) == Some(*kept)));
    for kept in kept {
        page.decide(&url, kept, decision);
    }
    send_site_controls(&url);
}

/// Puts the site controls' panel under their button, as tall as its page asks, its beak pointing
/// at the button.
pub(super) fn place_site_controls() {
    let (Some(controller), Some(button), Some(window)) = (
        win().site.with_borrow(Clone::clone),
        win().site_button.with_borrow(Clone::clone),
        win()
            .window
            .with_borrow(|window| window.as_ref().map(|w| w.size())),
    ) else {
        return;
    };
    let size = Size {
        width: SITE_WIDTH,
        height: win().site_height.get(),
    };
    let mut bounds = under(&button, &size, &window);
    bounds.y += BEAK_GAP - PANEL_GAP;
    let beak = button.x + button.width / 2 - bounds.x;
    send_surface("site", "arbalete:beak", &beak.to_string());
    controller.set_bounds(Some(&bounds));
}

/// Shows the shown page's certificate and the ones that issued it, like Arc's, in place of the
/// site controls: macOS's certificate sheet on the window.
pub(super) fn show_certificate() {
    hide_site_controls();
    let Some(chain) = content().and_then(Page::certificate_chain) else {
        return;
    };
    #[cfg(target_os = "macos")]
    crate::native::certificate(win().id, &chain);
}

/// Hides the site controls' panel, if it shows.
pub(super) fn hide_site_controls() {
    if let Some(controller) = win().site.with_borrow(Clone::clone)
        && controller.is_visible() == 1
    {
        controller.set_visible(0);
        win().site_closed.set(Some(Instant::now()));
    }
}

/// Opens an extension's popup in a small window of its own under the site controls' button, like
/// Arc's, with a title bar to move or close it, in the displayed Space's profile, instead of the
/// site controls; or closes it, when it is the one open. The window takes the size its page asks
/// for. Like Chrome's popups, it closes as it loses the focus, a click on the extension's button
/// too: extensions open windows of their own for longer tasks, like Bitwarden's sign-in codes.
pub(super) fn open_extension_popup(id: &str) {
    hide_site_controls();
    let open = win()
        .extension_popup
        .with_borrow(|popup| popup.as_ref().map(|popup| popup.id.clone()));
    close_extension_popup();
    let just_closed = win().extension_popup_closed.with_borrow(|closed| {
        closed
            .as_ref()
            .is_some_and(|(closed, at)| closed == id && at.elapsed() < Duration::from_millis(300))
    });
    if open.as_deref() == Some(id) || just_closed {
        return;
    }
    // An incognito window's extensions run in its profile, their popups too, as in Chrome.
    let (profile, extensions) = shown_extensions(extension_profile());
    let (true, Some(url), Some(button)) = (
        extensions.iter().any(|extension| extension.id == id),
        extensions::popup_url(profile, id),
        win().site_button.with_borrow(Clone::clone),
    ) else {
        return;
    };
    open_extension_window(profile, id.to_string(), url, Some(button));
}

/// Opens an extension's page in a small window of its own, like its popup's: under
/// `button`, or without one over the main window's middle, once its page has a size
/// (show_extension_popup).
fn open_extension_window(profile: ProfileId, id: String, url: String, button: Option<Rect>) {
    #[cfg(target_os = "macos")]
    let Some(view) = crate::native::extension_popup_view(win().id) else {
        return;
    };
    #[cfg(not(target_os = "macos"))]
    let view = std::ptr::null_mut();
    let kind = engine::PageKind::ExtensionPopup { profile, url };
    let context = profile_context(profile);
    let Some(browser) = engine::open_page(view, "about:blank", kind, context.as_ref()) else {
        return;
    };
    win().extension_popup.set(Some(ExtensionPopup {
        id,
        browser,
        button,
    }));
}

/// Opens an extension's options page: in a tab when it asks for one, like Chrome; otherwise, as
/// Chrome shows it in a dialog, in a window like its popup's, over the main window's middle.
pub(super) fn open_extension_options(id: &str) {
    let (profile, extensions) = shown_extensions(displayed_profile());
    let extension = extensions.into_iter().find(|e| e.id == id);
    let (Some(extension), Some(url)) = (extension, extensions::options_url(profile, id)) else {
        return;
    };
    if extension.options_in_tab {
        open_tab(&url);
        return;
    }
    let key = format!("{id}/options");
    let open = win()
        .extension_popup
        .with_borrow(|popup| popup.as_ref().map(|popup| popup.id.clone()));
    close_extension_popup();
    if open != Some(key.clone()) {
        open_extension_window(profile, key, url, None);
    }
}

/// Shows the extension popup's window once its page has a size, under the button, with the focus.
fn show_extension_popup(size: &Size) {
    let Some((browser, button)) = win().extension_popup.with_borrow(|popup| {
        let popup = popup.as_ref()?;
        Some((popup.browser, popup.button.clone()))
    }) else {
        return;
    };
    #[cfg(target_os = "macos")]
    crate::native::extension_popup_show(win().id, button.as_ref(), size);
    browser.focus(true);
}

/// Closes the extension popup, if one is open: its window goes as its page closes
/// (PopupLifeSpan's do_close).
pub fn close_extension_popup() {
    let Some(popup) = win().extension_popup.take() else {
        return;
    };
    win()
        .extension_popup_closed
        .set(Some((popup.id.clone(), Instant::now())));
    extensions::popup_closed();
    popup.browser.close(true);
}

/// The popup's blank page has loaded: its own may be prepared, then loaded. Before, DevTools may
/// not keep the shim for the next document.
pub(crate) fn extension_popup_loaded(profile: ProfileId, browser: Page, url: &str, loaded: &str) {
    if loaded == "about:blank" {
        extensions::popup_created(profile, browser, url);
    }
}

/// The popup's page took its size.
pub(crate) fn extension_popup_sized(size: &Size) {
    show_extension_popup(size);
}

/// An extension's popup's links open tabs: one clicked with ⇧, which would open a window, shows
/// in Peek, like Arc's.
pub(crate) fn extension_popup_opens(
    page: &str,
    url: String,
    disposition: Disposition,
    user_gesture: bool,
) {
    if !(popup_allowed(user_gesture.into()) && page_may_open(page, &url)) {
        return;
    }
    if disposition == Disposition::NewWindow {
        post(Command::Peek(url));
    } else {
        open_tab(&url);
    }
}

/// The popup's window goes with it, which the engine would otherwise close through the window's
/// own close button, asking the app to close the popup again.
pub(crate) fn extension_popup_closing(browser: Page) -> bool {
    let view = if browser.is_open() {
        browser.native_view() as usize
    } else {
        0
    };
    let browser = browser.id();
    engine::post(move || remove_extension_popup(browser, view));
    true
}

/// Takes a closing extension popup's window away, which destroys its browser; the app
/// forgets it, when the extension closed it itself.
fn remove_extension_popup(browser: i32, view: usize) {
    let closing = win().extension_popup.with_borrow(|popup| {
        popup
            .as_ref()
            .is_some_and(|popup| popup.browser.id() == browser)
    });
    if closing {
        win().extension_popup.set(None);
        extensions::popup_closed();
    }
    #[cfg(target_os = "macos")]
    crate::native::extension_popup_closed(view as *mut std::ffi::c_void);
}

/// What a site may have been allowed or blocked: every permission Chromium keeps a decision for.
fn remembered() -> Vec<Permission> {
    Permission::all()
        .into_iter()
        .filter(|permission| permission.remembered())
        .collect()
}
