//! Files handed to macOS: opened with their app, or shown in Finder. For both engines.

use objc2::rc::Retained;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};
use std::path::Path;

/// Opens a file with its default app.
pub fn open_file(path: &Path) {
    NSWorkspace::sharedWorkspace().openURL(&file_url(path));
}

/// Shows a file selected in a Finder window.
pub fn show_file(path: &Path) {
    let urls = NSArray::from_retained_slice(&[file_url(path)]);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
}

fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}
