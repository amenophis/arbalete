//! The native menus of the sidebar's rows and Spaces, shown at the pointer (app/src/menu.rs builds
//! them), and the dialogs and the pasteboard their items use: for both engines.

use crate::menu::{Action, Entry};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSControlStateValueOn, NSEvent, NSImage,
    NSMenu, NSMenuItem, NSPasteboard, NSPasteboardTypeString, NSSharingServicePicker, NSTextField,
};
use objc2_foundation::{NSArray, NSRect, NSRectEdge, NSSize, NSString, NSURL, ns_string};
use std::cell::{Cell, RefCell};

thread_local! {
    /// The actions of the menu last shown, which its items' tags index, and what runs them.
    static ACTIONS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
    static PERFORM: Cell<Option<fn(Action)>> = const { Cell::new(None) };
    /// The share picker of the menu showing, whose Share submenu needs it.
    static SHARE_PICKER: RefCell<Option<Retained<NSSharingServicePicker>>> =
        const { RefCell::new(None) };
    static TARGET: RefCell<Option<Retained<MenuTarget>>> = const { RefCell::new(None) };
}

define_class!(
    /// What the menus' items are sent to.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct MenuTarget;

    impl MenuTarget {
        // The item's tag indexes the actions of the menu last shown.
        #[unsafe(method(arbaleteMenuItem:))]
        fn menu_item(&self, sender: Option<&NSMenuItem>) {
            let action = sender.and_then(|item| {
                let index = usize::try_from(item.tag()).ok()?;
                ACTIONS.with_borrow(|actions| actions.get(index).cloned())
            });
            if let (Some(action), Some(perform)) = (action, PERFORM.get()) {
                perform(action);
            }
        }
    }
);

fn target(mtm: MainThreadMarker) -> Retained<MenuTarget> {
    TARGET.with_borrow_mut(|target| {
        target
            .get_or_insert_with(|| unsafe { msg_send![MenuTarget::alloc(mtm), init] })
            .clone()
    })
}

/// Shows a menu at the pointer until an item is picked, which `perform` runs, or the menu is
/// dismissed.
pub fn pop_up(entries: Vec<Entry>, perform: fn(Action)) {
    let mtm = MainThreadMarker::new().expect("main thread");
    let mut actions = Vec::new();
    let menu = native_menu(mtm, entries, &mut actions);
    ACTIONS.set(actions);
    PERFORM.set(Some(perform));
    menu.popUpMenuPositioningItem_atLocation_inView(None, NSEvent::mouseLocation(), None);
}

/// How far down the main window the pointer is, in points, if over it.
pub fn pointer_y() -> Option<i32> {
    let mtm = MainThreadMarker::new()?;
    let window = NSApplication::sharedApplication(mtm).mainWindow()?;
    let point = window.mouseLocationOutsideOfEventStream();
    let height = window.frame().size.height;
    (0.0..=height)
        .contains(&point.y)
        .then_some((height - point.y) as i32)
}

fn native_menu(
    mtm: MainThreadMarker,
    entries: Vec<Entry>,
    actions: &mut Vec<Action>,
) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for entry in entries {
        if let Some(item) = native_item(mtm, entry, actions) {
            menu.addItem(&item);
        }
    }
    menu
}

/// A menu's item, its actions noted in `actions`; None for a share item without a valid link.
fn native_item(
    mtm: MainThreadMarker,
    entry: Entry,
    actions: &mut Vec<Action>,
) -> Option<Retained<NSMenuItem>> {
    Some(match entry {
        Entry::Item(entry) => {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(&entry.title),
                    Some(sel!(arbaleteMenuItem:)),
                    ns_string!(""),
                )
            };
            let target = target(mtm);
            unsafe { item.setTarget(Some(&target)) };
            item.setTag(isize::try_from(actions.len()).unwrap_or(isize::MAX));
            if entry.checked {
                item.setState(NSControlStateValueOn);
            }
            item.setEnabled(entry.enabled);
            actions.push(entry.action);
            item
        }
        Entry::Submenu(title, entries) => {
            let item = NSMenuItem::new(mtm);
            item.setTitle(&NSString::from_str(&title));
            item.setSubmenu(Some(&native_menu(mtm, entries, actions)));
            item
        }
        Entry::Icon(file, entry) => {
            let item = native_item(mtm, *entry, actions)?;
            item.setImage(resource_image(file).as_deref());
            item
        }
        Entry::Share(url) => {
            let link = NSURL::URLWithString(&NSString::from_str(&url))?;
            let items =
                NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(link))]);
            // SAFETY: the picker takes the items a share menu offers, like links.
            let picker = unsafe {
                NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items)
            };
            let item = picker.standardShareMenuItem(mtm);
            // Kept while the menu shows, which its item needs.
            SHARE_PICKER.set(Some(picker));
            item
        }
        Entry::Separator => NSMenuItem::separatorItem(mtm),
    })
}

/// An image of the app's resources, by its path there, sized for a menu, in the menu's color.
fn resource_image(file: &str) -> Option<Retained<NSImage>> {
    let resources = objc2_foundation::NSBundle::mainBundle().resourcePath()?;
    let path = NSString::from_str(&format!("{resources}/{file}"));
    let image = NSImage::initWithContentsOfFile(NSImage::alloc(), &path)?;
    image.setTemplate(true);
    image.setSize(NSSize::new(16.0, 16.0));
    Some(image)
}

/// Asks the user to confirm an action named by `button`, which may destroy data.
pub fn confirm(question: &str, detail: &str, button: &str) -> bool {
    let mtm = MainThreadMarker::new().expect("main thread");
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(question));
    alert.setInformativeText(&NSString::from_str(detail));
    alert
        .addButtonWithTitle(&NSString::from_str(button))
        .setHasDestructiveAction(true);
    alert.addButtonWithTitle(ns_string!("Cancel"));
    alert.runModal() == NSAlertFirstButtonReturn
}

/// Asks for a text in a dialog, its field holding `value`, selected: what was entered, unless the
/// dialog was cancelled.
pub fn prompt(question: &str, detail: &str, value: &str, button: &str) -> Option<String> {
    let mtm = MainThreadMarker::new().expect("main thread");
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(question));
    alert.setInformativeText(&NSString::from_str(detail));
    alert.addButtonWithTitle(&NSString::from_str(button));
    alert.addButtonWithTitle(ns_string!("Cancel"));
    let field = NSTextField::textFieldWithString(&NSString::from_str(value), mtm);
    field.setFrameSize(NSSize::new(300.0, 24.0));
    alert.setAccessoryView(Some(&field));
    alert.window().setInitialFirstResponder(Some(&field));
    (alert.runModal() == NSAlertFirstButtonReturn).then(|| field.stringValue().to_string())
}

/// Shows the system's share menu for a link at the pointer, over the window that has it.
pub fn share(url: &str) {
    let mtm = MainThreadMarker::new().expect("main thread");
    let Some(window) = NSApplication::sharedApplication(mtm).keyWindow() else {
        return;
    };
    let Some(view) = window.contentView() else {
        return;
    };
    let Some(link) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return;
    };
    let items = NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(link))]);
    // SAFETY: the picker takes the items a share menu offers, like links.
    let picker =
        unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };
    let point = view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    let rect = NSRect::new(point, NSSize::new(1.0, 1.0));
    picker.showRelativeToRect_ofView_preferredEdge(rect, &view, NSRectEdge::MinY);
}

/// Puts a link on the clipboard.
pub fn copy(url: &str) {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    pasteboard.setString_forType(&NSString::from_str(url), unsafe { NSPasteboardTypeString });
}
