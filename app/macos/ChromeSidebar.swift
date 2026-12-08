import AppKit
import SwiftUI

// The sidebar of a window on the //chrome engine (decision 0020, step 4), over the column Chrome
// keeps for its vertical tabs: the CEF build's sidebar, SidebarView, with its events and commands
// (app/src/chrome/ui.rs). The rest of the window's interface (MainWindow, Panes) is not ported.

/// Each window's model, by the window's session id.
@MainActor private var chromeSidebars: [Int32: AppModel] = [:]

/// Fills `view`, the NSView Chromium keeps for the window `window`'s sidebar, which lives as long
/// as the window. `send` runs the sidebar's commands.
@_cdecl("arbalete_ui_chrome_sidebar")
public func chromeSidebar(_ window: Int32, _ view: UnsafeMutableRawPointer, _ send: Send) {
    // As an address: a pointer may not enter the main actor's closure.
    let address = UInt(bitPattern: view)
    MainActor.assumeIsolated {
        guard let pointer = UnsafeRawPointer(bitPattern: address) else { return }
        let parent = Unmanaged<NSView>.fromOpaque(pointer).takeUnretainedValue()
        let model = AppModel(window: UInt32(bitPattern: window), send: send)
        model.host = parent.window
        chromeSidebars[window] = model
        // As the CEF build's docked sidebar shows the window's blur.
        let effect = NSVisualEffectView(frame: parent.bounds)
        effect.material = .sidebar
        effect.blendingMode = .behindWindow
        effect.state = .active
        effect.autoresizingMask = [.width, .height]
        parent.addSubview(effect)
        let host = FirstClickHost(rootView: SidebarView(model: model))
        // Up to the window's top, its buttons in its own row: no room kept for a title bar.
        host.safeAreaRegions = []
        host.sizingOptions = []
        host.frame = parent.bounds
        host.autoresizingMask = [.width, .height]
        parent.addSubview(host)
        model.run("ready")
    }
}

/// An event for the window `window`'s sidebar, by its name and its JSON detail.
@_cdecl("arbalete_ui_chrome_event")
public func chromeEvent(
    _ window: Int32, _ name: UnsafePointer<CChar>, _ detail: UnsafePointer<CChar>
) {
    let (name, detail) = (String(cString: name), Data(String(cString: detail).utf8))
    MainActor.assumeIsolated {
        chromeSidebars[window]?.handle(name, detail)
    }
}

@_cdecl("arbalete_ui_chrome_sidebar_closed")
public func chromeSidebarClosed(_ window: Int32) {
    MainActor.assumeIsolated { _ = chromeSidebars.removeValue(forKey: window) }
}
