import AppKit
import PDFKit

/// The paper the print panel starts on, in inches, which Chromium lays the page out on.
@_cdecl("arbalete_ui_paper_size")
public func paperSize(_ width: UnsafeMutablePointer<Double>, _ height: UnsafeMutablePointer<Double>) {
    let size = NSPrintInfo.shared.paperSize
    width.pointee = size.width / 72
    height.pointee = size.height / 72
}

/// Prints the page laid out in the PDF at `path`, which it deletes: the print panel previews its
/// pages, on the key window.
@_cdecl("arbalete_ui_print_pdf")
public func printPDF(_ path: UnsafePointer<CChar>, _ title: UnsafePointer<CChar>) {
    let url = URL(fileURLWithPath: String(cString: path))
    let title = String(cString: title)
    let data = try? Data(contentsOf: url)
    try? FileManager.default.removeItem(at: url)
    MainActor.assumeIsolated {
        guard let data, let document = PDFDocument(data: data) else { return }
        // The PDF has its margins already.
        let info = NSPrintInfo.shared.copy() as! NSPrintInfo
        info.topMargin = 0
        info.bottomMargin = 0
        info.leftMargin = 0
        info.rightMargin = 0
        guard
            let operation = document.printOperation(
                for: info, scalingMode: .pageScaleDownToFit, autoRotate: true)
        else { return }
        operation.jobTitle = title.isEmpty ? nil : title
        operation.printPanel.options.formUnion([
            .showsPreview, .showsCopies, .showsPageRange, .showsPaperSize, .showsOrientation,
        ])
        if let window = NSApp.keyWindow {
            operation.runModal(for: window, delegate: nil, didRun: nil, contextInfo: nil)
        } else {
            operation.run()
        }
    }
}
