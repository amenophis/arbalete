import AppKit
import SwiftUI

// A Little Arbalete window on the //chrome engine (decision 0020, step 4): Chrome's popup window,
// with the CEF build's bar, LittleBarView, in the view Chromium keeps over its toolbar, and a
// Command Bar of its own editing its page's address (app/src/chrome/little.rs), and the
// permission prompt below the bar.

@MainActor final class ChromeLittle {
    let bar: LittleBar
    let host: NSWindow
    let permissionPrompt: PermissionPrompt
    /// The panels above the page, by name: "permission", the permission prompt's.
    private(set) var surfaces: [String: Surface] = [:]
    /// The view Chromium keeps over the window's toolbar and title bar.
    let view: NSView
    private var command: Surface!
    private var resizes: [NSObjectProtocol] = []
    /// Holds the panels, over the window.
    private var layer: NSView?

    init(id: Int32, view: NSView, host: NSWindow, model: AppModel) {
        bar = LittleBar(id: Int(id), app: model)
        bar.showsExtensions = false
        permissionPrompt = PermissionPrompt(app: model)
        self.view = view
        self.host = host
        // Opaque, as the window's bar: Chrome's toolbar is under it.
        let effect = NSVisualEffectView(frame: view.bounds)
        effect.material = .titlebar
        effect.blendingMode = .behindWindow
        effect.state = .followsWindowActiveState
        effect.autoresizingMask = [.width, .height]
        view.addSubview(effect)
        let hosting = NSHostingView(
            rootView: LittleBarView(bar: bar, edit: { [weak self] in self?.edit() }))
        hosting.safeAreaRegions = []
        hosting.sizingOptions = []
        hosting.frame = view.bounds
        hosting.autoresizingMask = [.width, .height]
        view.addSubview(hosting)
        if let frame = view.superview {
            let layer = Layer(frame: frame.bounds)
            self.layer = layer
            layer.autoresizingMask = [.width, .height]
            frame.addSubview(layer, positioned: .above, relativeTo: view)
            overlays[ObjectIdentifier(host)] = { [weak layer] in layer }
        }
        command = littleCommandSurface(bar.command, in: host)
        let permission = Surface(in: host, radius: 14) { [permissionPrompt] in
            PermissionView(prompt: permissionPrompt)
        }
        permission.pops = true
        surfaces = ["permission": permission]
        bar.command.fit = { [weak self] height in self?.placeCommand(height: height) }
        bar.command.dismiss = { [weak self] in self?.closeCommand() }
        view.postsFrameChangedNotifications = true
        resizes = [
            (NSWindow.didResizeNotification, host as AnyObject),
            (NSView.frameDidChangeNotification, view),
        ].map { name, object in
            NotificationCenter.default.addObserver(forName: name, object: object, queue: .main) {
                [weak self] _ in
                MainActor.assumeIsolated {
                    self?.pinToTop()
                    self?.centerButtons()
                    self?.permissionPrompt.placeAgain()
                }
            }
        }
        centerButtons()
    }

    /// Keeps the bar at the window's top as the window changes size: Chromium places it from its
    /// layout, which may run before AppKit's is done.
    private func pinToTop() {
        guard let frame = view.superview, !frame.isFlipped else { return }
        let top = NSRect(
            x: 0, y: frame.bounds.height - view.frame.height, width: frame.bounds.width,
            height: view.frame.height)
        if view.frame != top { view.frame = top }
    }

    /// The window's buttons, centered in its bar, as the CEF build's.
    private func centerButtons() {
        guard view.frame.height > 0 else { return }
        centerWindowButtons(host, height: view.frame.height, leading: 10)
    }

    /// Edits its page's address in a Command Bar over its own, like Little Arc's.
    func edit() {
        guard let page = bar.page else { return }
        littleCommandBar = bar.command
        bar.command.littleShown = true
        bar.command.showLittle(url: page.url.isEmpty ? nil : page.url, search: page.search)
        placeCommand(height: 50)
    }

    private func placeCommand(height: CGFloat) {
        guard bar.command.littleShown else { return }
        let width = view.frame.width - 83 - 8
        command.place(true, NSRect(x: 83, y: 6, width: width, height: height))
    }

    private func closeCommand() {
        bar.command.littleShown = false
        command.place(false, .zero)
        if littleCommandBar === bar.command { littleCommandBar = nil }
    }

    func handle(_ name: String, _ detail: Data) {
        switch name {
        case "arbalete:little": bar.page = try? JSONDecoder().decode(LittleDetail.self, from: detail)
        case "arbalete:edit": edit()
        default: bar.command.handle(name, detail)
        }
    }

    func close() {
        closeCommand()
        command.close()
        surfaces.values.forEach { $0.close() }
        resizes.forEach(NotificationCenter.default.removeObserver)
        overlays[ObjectIdentifier(host)] = nil
        layer?.removeFromSuperview()
    }
}

/// Each Little Arbalete window, by its window's session id.
@MainActor var chromeLittles: [Int32: ChromeLittle] = [:]

/// Fills `view`, the NSView Chromium keeps over the Little Arbalete window `window`'s toolbar,
/// which lives as long as the window. `send` runs its bar's commands.
@_cdecl("arbalete_ui_chrome_little")
public func chromeLittle(_ window: Int32, _ view: UnsafeMutableRawPointer, _ send: Send) {
    let address = UInt(bitPattern: view)
    MainActor.assumeIsolated {
        guard let pointer = UnsafeRawPointer(bitPattern: address) else { return }
        let view = Unmanaged<NSView>.fromOpaque(pointer).takeUnretainedValue()
        guard let host = view.window else { return }
        let model = AppModel(window: UInt32(bitPattern: window), send: send)
        model.host = host
        chromeLittles[window] = ChromeLittle(id: window, view: view, host: host, model: model)
    }
}

@_cdecl("arbalete_ui_chrome_little_event")
public func chromeLittleEvent(
    _ window: Int32, _ name: UnsafePointer<CChar>, _ detail: UnsafePointer<CChar>
) {
    let name = String(cString: name)
    let detail = Data(String(cString: detail).utf8)
    MainActor.assumeIsolated { chromeLittles[window]?.handle(name, detail) }
}

@_cdecl("arbalete_ui_chrome_little_closed")
public func chromeLittleClosed(_ window: Int32) {
    MainActor.assumeIsolated { chromeLittles.removeValue(forKey: window)?.close() }
}

/// Opens the links other apps ask to open, `open` taking each one's address, or else Chrome's
/// application delegate, as AppKit's own handler would.
private final class LinkWatcher: NSObject {
    let open: @convention(c) (UnsafePointer<CChar>) -> Bool

    init(open: @escaping @convention(c) (UnsafePointer<CChar>) -> Bool) {
        self.open = open
    }

    @objc func getURL(_ event: NSAppleEventDescriptor, withReplyEvent reply: NSAppleEventDescriptor) {
        guard let url = event.paramDescriptor(forKeyword: AEKeyword(keyDirectObject))?.stringValue
        else { return }
        if url.withCString(open) { return }
        MainActor.assumeIsolated {
            if let link = URL(string: url) { NSApp.delegate?.application?(NSApp, open: [link]) }
        }
    }
}

@MainActor private var linkWatcher: LinkWatcher?

/// Takes the links other apps ask to open, which Chrome's own handler would open in a tab of its
/// last window. Once the app finished launching: AppKit installs its handler then, over any other.
@_cdecl("arbalete_ui_chrome_watch_links")
public func chromeWatchLinks(_ open: @escaping @convention(c) (UnsafePointer<CChar>) -> Bool) {
    MainActor.assumeIsolated {
        let watcher = LinkWatcher(open: open)
        linkWatcher = watcher
        let install = {
            NSAppleEventManager.shared().setEventHandler(
                watcher, andSelector: #selector(LinkWatcher.getURL(_:withReplyEvent:)),
                forEventClass: AEEventClass(kInternetEventClass), andEventID: AEEventID(kAEGetURL))
        }
        if NSRunningApplication.current.isFinishedLaunching {
            install()
            return
        }
        // Once the launch is done, whether its notification is still to come or going out now.
        DispatchQueue.main.async { install() }
        var launched: NSObjectProtocol?
        launched = NotificationCenter.default.addObserver(
            forName: NSApplication.didFinishLaunchingNotification, object: nil, queue: .main
        ) { _ in
            MainActor.assumeIsolated {
                install()
                if let launched { NotificationCenter.default.removeObserver(launched) }
            }
        }
    }
}
