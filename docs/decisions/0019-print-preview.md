# 0019 — Print preview

- Status: accepted
- Date: 2026-11-30

## Context

⌘P and Print… in the page's context menu should show a preview of the pages before printing, like Chrome's and
Arc's (issue #417).

What CEF and Chromium offer:

- In the Alloy runtime (decision 0001), `CefBrowserHost::Print` asks for the settings through Chromium's
  `PrintingContextMac`, which runs the macOS print panel on a bare `NSPrintInfo`: no pages to preview.
- Chromium's print preview, `chrome://print`, exists only in the Chrome runtime.
- `CefBrowserHost::PrintToPDF` lays the page out in a PDF, like DevTools' `Page.printToPDF`: paper size,
  margins, background graphics, and a header and footer with the date, title, URL and page numbers.
- PDFKit's `PDFDocument.printOperation` prints a PDF through `NSPrintOperation`, whose panel previews its pages.

A print preview carried in a CEF patch (amenophis/cef-builds) would rebuild CEF for each change and keep the patch
up to date with each CEF release.

## Decision

Printing lays the page out in a PDF, then prints the PDF through the macOS print panel.

- Chromium lays the page out on the paper the print panel starts on (`NSPrintInfo.shared`), with its default
  margins, without background graphics, and with Chrome's default header and footer.
- The panel previews the PDF's pages and offers the printer, copies, pages, paper size and orientation, and its
  PDF menu saves them.
- The context menu's Print… does the same as ⌘P.

## Consequences

- No CEF patch.
- The pages are laid out once: choosing another paper size or orientation in the panel scales or rotates them
  instead of laying the page out again, and the panel cannot turn background graphics or the header and footer
  on or off.
- A page's own `window.print()` still goes through CEF's print, without a preview: CEF offers no way to catch it
  on macOS.
