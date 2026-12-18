//! A Space's theme picker, like Arc's, beside the sidebar or the Space's column.

use super::*;

/// Shows a Space's theme picker beside the sidebar, like Arc's, centered on the pointer, with the
/// Space's theme to edit.
pub(super) fn show_theme_picker(id: SpaceId, beside: Option<(i32, i32)>) {
    let theme = STATE.with_borrow(|state| {
        let space = state.sidebar.spaces().iter().find(|space| space.id == id)?;
        Some(space.theme.clone())
    });
    let (Some(theme), Some(controller)) = (theme, win().theme.with_borrow(Clone::clone)) else {
        return;
    };
    let detail = json!({ "space": id, "theme": theme });
    send_surface("theme", "arbalete:theme", &detail.to_string());
    #[cfg(target_os = "macos")]
    win().theme_at.set(crate::popup_menu::pointer_y());
    win().theme_beside.set(beside);
    controller.set_visible(1);
    place_theme_picker();
}

/// Puts the theme picker, if it shows, where it goes in the window (spaces::theme_frame).
pub(super) fn place_theme_picker() {
    let (Some(controller), Some(size)) = (
        win().theme.with_borrow(Clone::clone),
        win()
            .window
            .with_borrow(|window| window.as_ref().map(|w| w.size())),
    ) else {
        return;
    };
    if controller.is_visible() == 0 {
        return;
    }
    let card = win().sidebar_mode.get().layout(&size).card;
    let [x, y, width, height] = crate::spaces::theme_frame(
        (size.width, size.height),
        card.x,
        win().theme_beside.get(),
        win().theme_at.get(),
    );
    controller.set_bounds(Some(&Rect {
        x,
        y,
        width,
        height,
    }));
}
