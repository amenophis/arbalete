//! Printing with a preview of the pages, like Chrome's and Arc's. CEF's own print, without
//! Chromium's print preview, asks for the settings on a page it does not show: Chromium lays the
//! page out in a PDF instead, which the macOS print panel previews and prints.

use super::*;

thread_local! {
    /// The PDFs laid out so far, which name the next one.
    static PRINTS: Cell<u32> = const { Cell::new(0) };
}

/// Lays out the page of `browser` on the default paper, then shows the print panel with it.
pub(super) fn print(browser: &Browser) {
    let Some(host) = browser.host() else { return };
    let title = host
        .visible_navigation_entry()
        .map(|entry| CefString::from(&entry.title()).to_string())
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
    let settings = PdfPrintSettings {
        paper_width,
        paper_height,
        display_header_footer: 1,
        ..Default::default()
    };
    let path = CefString::from(path.to_string_lossy().as_ref());
    host.print_to_pdf(
        Some(&path),
        Some(&settings),
        Some(&mut PrintLaidOut::new(title)),
    );
}

// Shows the print panel once the PDF is written.
wrap_pdf_print_callback! {
    struct PrintLaidOut {
        title: String,
    }

    impl PdfPrintCallback {
        fn on_pdf_print_finished(&self, path: Option<&CefString>, ok: ::std::os::raw::c_int) {
            let Some(path) = path.map(CefString::to_string) else { return };
            if ok == 0 {
                let _ = std::fs::remove_file(&path);
                return;
            }
            #[cfg(target_os = "macos")]
            crate::native::print_pdf(&path, &self.title);
        }
    }
}
