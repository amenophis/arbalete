import AppKit
import SwiftUI

// The interface of a window on the //chrome engine (decision 0020, step 4): the CEF build's
// sidebar, SidebarView, over the column Chrome keeps for its vertical tabs, and its Command Bar
// and permission prompt above the page, with their events and commands (app/src/chrome/ui.rs).
// The rest of the window's interface (MainWindow, Panes) is not ported.

/// A window's interface.
@MainActor private struct ChromeWindow {
    let model: AppModel
    /// The view Chromium keeps over the column for the sidebar.
    let column: NSView
    let commandBar: CommandBar
    let permissionPrompt: PermissionPrompt
    /// The panels above the page, by name, like "overlay", the Command Bar's.
    let surfaces: [String: Surface]
    /// Holds the panels, over the window: beside Chrome's content view rather than in it, whose
    /// hit test would keep their clicks.
    let layer: NSView
    /// Closes the Command Bar on a click out of it.
    let clicks: Any?
    /// Places the Command Bar and the permission prompt again as the window or its sidebar
    /// changes size.
    let resizes: [NSObjectProtocol]

    func close() {
        if let host = model.host { overlays[ObjectIdentifier(host)] = nil }
        if let clicks { NSEvent.removeMonitor(clicks) }
        resizes.forEach(NotificationCenter.default.removeObserver)
        surfaces.values.forEach { $0.close() }
        layer.removeFromSuperview()
    }
}

/// Each window's interface, by the window's session id.
@MainActor private var chromeWindows: [Int32: ChromeWindow] = [:]

/// Fills `view`, the NSView Chromium keeps for the window `window`'s sidebar, which lives as long
/// as the window. `send` runs the sidebar's commands.
@_cdecl("arbalete_ui_chrome_sidebar")
public func chromeSidebar(_ window: Int32, _ view: UnsafeMutableRawPointer, _ send: Send) {
    // As an address: a pointer may not enter the main actor's closure.
    let address = UInt(bitPattern: view)
    MainActor.assumeIsolated {
        guard let pointer = UnsafeRawPointer(bitPattern: address) else { return }
        let parent = Unmanaged<NSView>.fromOpaque(pointer).takeUnretainedValue()
        guard let host = parent.window, let frame = parent.superview else { return }
        let model = AppModel(window: UInt32(bitPattern: window), send: send)
        model.host = host
        // As the CEF build's docked sidebar shows the window's blur.
        let effect = NSVisualEffectView(frame: parent.bounds)
        effect.material = .sidebar
        effect.blendingMode = .behindWindow
        effect.state = .active
        effect.autoresizingMask = [.width, .height]
        parent.addSubview(effect)
        let sidebar = FirstClickHost(rootView: SidebarView(model: model))
        // Up to the window's top, its buttons in its own row: no room kept for a title bar.
        sidebar.safeAreaRegions = []
        sidebar.sizingOptions = []
        sidebar.frame = parent.bounds
        sidebar.autoresizingMask = [.width, .height]
        parent.addSubview(sidebar)
        let layer = Layer(frame: frame.bounds)
        layer.autoresizingMask = [.width, .height]
        frame.addSubview(layer, positioned: .above, relativeTo: parent)
        overlays[ObjectIdentifier(host)] = { [weak layer] in layer }
        let bar = CommandBar(app: model)
        let overlay = commandBarSurface(for: bar, in: host)
        let permission = PermissionPrompt(app: model)
        let permissionSurface = Surface(in: host, radius: 14) { PermissionView(prompt: permission) }
        permissionSurface.pops = true
        let clicks = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) {
            [weak host, weak overlay, weak bar] event in
            if let host, let overlay, let bar { closeCommandBar(bar, overlay, host, event) }
            return event
        }
        let resizes = [
            (NSWindow.didResizeNotification, host as AnyObject),
            (NSView.frameDidChangeNotification, parent),
        ].map { name, object in
            NotificationCenter.default.addObserver(forName: name, object: object, queue: .main) {
                [weak bar, weak permission] _ in
                MainActor.assumeIsolated {
                    bar?.placeAgain()
                    permission?.placeAgain()
                }
            }
        }
        chromeWindows[window] = ChromeWindow(
            model: model, column: parent, commandBar: bar, permissionPrompt: permission,
            surfaces: ["overlay": overlay, "permission": permissionSurface],
            layer: layer, clicks: clicks, resizes: resizes)
        model.run("ready")
    }
}

/// An event for a view of the window `window`'s interface, "sidebar" or a panel's name like
/// "overlay", by its name and its JSON detail.
@_cdecl("arbalete_ui_chrome_event")
public func chromeEvent(
    _ window: Int32, _ surface: UnsafePointer<CChar>, _ name: UnsafePointer<CChar>,
    _ detail: UnsafePointer<CChar>
) {
    let (surface, name) = (String(cString: surface), String(cString: name))
    let detail = Data(String(cString: detail).utf8)
    MainActor.assumeIsolated {
        guard let open = chromeWindows[window] else { return }
        switch surface {
        case "sidebar": open.model.handle(name, detail)
        case "overlay": open.commandBar.handle(name, detail)
        case "permission": open.permissionPrompt.handle(name, detail)
        default: break
        }
    }
}

/// Shows the panel `name` of the window `window` at a frame in its points from its top left
/// corner, or hides it.
@_cdecl("arbalete_ui_chrome_surface")
public func chromeSurface(
    _ window: Int32, _ name: UnsafePointer<CChar>, _ shown: Bool, _ x: Double, _ y: Double,
    _ width: Double, _ height: Double
) {
    let name = String(cString: name)
    MainActor.assumeIsolated {
        chromeWindows[window]?.surfaces[name]?.place(
            shown, NSRect(x: x, y: y, width: width, height: height))
    }
}

/// The window `window`'s size and its sidebar's width, in points; false for a window gone.
@_cdecl("arbalete_ui_chrome_size")
public func chromeSize(
    _ window: Int32, _ width: UnsafeMutablePointer<Double>, _ height: UnsafeMutablePointer<Double>,
    _ sidebar: UnsafeMutablePointer<Double>
) -> Bool {
    MainActor.assumeIsolated {
        guard let open = chromeWindows[window], let layer = open.layer.superview else {
            return false
        }
        width.pointee = layer.bounds.width
        height.pointee = layer.bounds.height
        sidebar.pointee = open.column.isHidden ? 0 : open.column.frame.width
        return true
    }
}

@_cdecl("arbalete_ui_chrome_sidebar_closed")
public func chromeSidebarClosed(_ window: Int32) {
    MainActor.assumeIsolated { chromeWindows.removeValue(forKey: window)?.close() }
}
