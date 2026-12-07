//! Printing with a preview of the pages, like Chrome's and Arc's. CEF's own print, without
//! Chromium's print preview, asks for the settings on a page it does not show: Chromium lays the
//! page out in a PDF instead, which the macOS print panel previews and prints.

use super::*;

thread_local! {
    /// The PDFs laid out so far, which name the next one.
    static PRINTS: Cell<u32> = const { Cell::new(0) };
}

/// Lays out the page of `browser` on the default paper, then shows the print panel with it.
pub(super) fn print(browser: Page) {
    let title = browser
        .visible_entry()
        .map(|entry| entry.title)
        .unwrap_or_default();
    let count = PRINTS.get() + 1;
    PRINTS.set(count);
    let path =
        std::env::temp_dir().join(format!("arbalete-print-{}-{count}.pdf", std::process::id()));
    #[cfg(target_os = "macos")]
    let (paper_width, paper_height) = crate::native::paper_size();
    #[cfg(not(target_os = "macos"))]
    let (paper_width, paper_height) = (0.0, 0.0);
    // Like Chrome's defaults: no background graphics, and the date, title, URL and page numbers
    // in the margins.
    let path = path.to_string_lossy().to_string();
    let written = path.clone();
    browser.print_to_pdf(&path, paper_width, paper_height, move |ok| {
        laid_out(&written, &title, ok)
    });
}

/// Shows the print panel once the PDF is written.
fn laid_out(path: &str, title: &str, ok: bool) {
    if !ok {
        let _ = std::fs::remove_file(path);
        return;
    }
    #[cfg(target_os = "macos")]
    crate::native::print_pdf(path, title);
}
