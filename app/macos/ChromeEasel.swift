import AppKit
import SwiftUI

// Easels and captures in a window on the //chrome engine (decision 0020, step 4): an Easel tab's
// board, the CEF build's EaselView, over the room while the window shows the tab, its page in
// Chrome's tab strip staying blank; and the CEF build's capture veil over the page
// (app/src/chrome/easels.rs).

/// The boards the interface holds, by their tab's number, wherever they show.
@MainActor private var chromeBoards: [Int64: EaselView] = [:]

/// Holds the board a window shows, over its room: right of the sidebar, its Space's color
/// behind the board, as in the CEF build's window.
@MainActor final class ChromeEaselRoom {
    let view = NSView()
    private weak var model: AppModel?

    init(model: AppModel) {
        self.model = model
        view.wantsLayer = true
        view.isHidden = true
    }

    /// Shows `board` in `frame`, in the window's points from its top left corner, or nothing.
    func show(_ board: EaselView?, in layer: NSView, frame: NSRect) {
        view.subviews.filter { $0 !== board }.forEach { $0.removeFromSuperview() }
        guard let board else {
            view.isHidden = true
            return
        }
        if view.superview !== layer { layer.addSubview(view, positioned: .below, relativeTo: nil) }
        view.frame = frame
        if let model {
            view.layer?.backgroundColor =
                NSColor(color(model.space?.theme.colors.first ?? model.cardColor)).cgColor
        }
        if board.superview !== view {
            board.removeFromSuperview()
            view.addSubview(board)
            // Up to the window's top, as Chrome's page: no room kept for a title bar.
            board.automaticallyAdjustsContentInsets = false
            board.contentInsets = NSEdgeInsetsZero
        }
        board.frame = view.bounds
        board.autoresizingMask = [.width, .height]
        view.isHidden = false
    }

    /// Lays the room out again, as the window or its sidebar changes size.
    func place(_ frame: NSRect) {
        if !view.isHidden { view.frame = frame }
    }

    func close() { view.removeFromSuperview() }
}

/// The board the interface holds for the tab `tab` on the //chrome engine, which a capture adds to
/// itself, as it saves its marks over the file.
@MainActor func chromeBoard(_ tab: Int64) -> EaselView? { chromeBoards[tab] }

/// Shows the board of the tab `tab` over the room of the window `window`, made from `json`
/// (EaselShown) if the interface holds none yet; or none, for the tab 0.
@_cdecl("arbalete_ui_chrome_easel")
public func chromeEasel(_ window: Int32, _ tab: Int64, _ json: UnsafePointer<CChar>) {
    let data = Data(String(cString: json).utf8)
    MainActor.assumeIsolated {
        guard tab != 0 else { return chromeShowBoard(window, nil) }
        if chromeBoards[tab] == nil, let shown = try? JSONDecoder().decode(EaselShown.self, from: data) {
            chromeBoards[tab] = EaselView(shown) { name, args in
                chromeModel(window)?.run(command: command(name, args: args))
            }
        }
        chromeShowBoard(window, chromeBoards[tab])
    }
}

/// Takes away the board of the tab `tab`, which closed or left its Easel's address, saved.
@_cdecl("arbalete_ui_chrome_easel_closed")
public func chromeEaselClosed(_ tab: Int64) {
    MainActor.assumeIsolated {
        guard let board = chromeBoards.removeValue(forKey: tab) else { return }
        board.canvas.save()
        board.removeFromSuperview()
    }
}

/// Gives the window `window` a capture of its page at a frame in its points from its top left
/// corner: in the veil to pick a part of (mode 1), framed (0), or copied whole (2).
@_cdecl("arbalete_ui_chrome_captured")
public func chromeCaptured(
    _ window: Int32, _ base64: UnsafePointer<CChar>, _ mode: UInt32, _ x: Double, _ y: Double,
    _ width: Double, _ height: Double, _ blocks: UnsafePointer<CChar>
) {
    guard let png = Data(base64Encoded: String(cString: base64)) else { return }
    let blocks = try? JSONDecoder().decode(PageBlocks.self, from: Data(String(cString: blocks).utf8))
    MainActor.assumeIsolated {
        let frame = NSRect(x: x, y: y, width: width, height: height)
        guard let capture = chromeCapture(window) else { return }
        if mode == 2 {
            capture.copyWhole(png, frame: frame)
        } else {
            capture.show(png, area: mode == 1, frame: frame, blocks: blocks)
        }
    }
}
