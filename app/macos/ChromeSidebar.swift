import AppKit
import Combine
import SwiftUI
import WebKit

// The interface of a window on the //chrome engine (decision 0020, step 4): the CEF build's
// sidebar, SidebarView, over the column Chrome keeps for its vertical tabs, and its Command Bar,
// permission prompt and Boost editor above the page, with their events and commands
// (app/src/chrome/ui.rs).
// The rest of the window's interface (MainWindow, Panes) is not ported.

/// A window's interface.
@MainActor private struct ChromeWindow {
    let model: AppModel
    /// The view Chromium keeps over the column for the sidebar.
    let column: NSView
    let commandBar: CommandBar
    let permissionPrompt: PermissionPrompt
    /// The Boost editor's panel, over the shown page.
    let boostEditor: BoostEditorModel
    /// The import assistant, over the room.
    let importer: ImportModel
    let themePicker: ThemePickerModel
    /// The welcome flow, in a window of its own in front of this one.
    let onboarding: OnboardingModel
    /// The board of the Easel tab shown, over the room, and the capture veil over the page.
    let easel: ChromeEaselRoom
    let capture: CaptureChrome
    let toasts: Toasts
    /// Peek's card, bar and controls around the engine's page, and the room faded behind it.
    let peek: PeekChrome
    let scrim: Scrim
    /// The panels above the page, by name, like "overlay", the Command Bar's.
    let surfaces: [String: Surface]
    let appearance: SpaceAppearance
    /// Holds the panels, over the window: beside Chrome's content view rather than in it, whose
    /// hit test would keep their clicks.
    let layer: NSView
    /// Closes the Command Bar on a click out of it.
    let clicks: Any?
    /// Places what shows over the page again as the window or its sidebar changes size, and follows
    /// the window's full screen.
    let resizes: [NSObjectProtocol]
    /// Floats the sidebar above the page, or reveals it, while the column hides.
    let floating: SidebarHost
    let library: LibraryPanel
    /// The library's images and videos, over the window.
    let viewer: MediaViewer

    func close() {
        viewer.close()
        floating.close()
        onboarding.show(false)
        if let host = model.host { overlays[ObjectIdentifier(host)] = nil }
        if let clicks { NSEvent.removeMonitor(clicks) }
        resizes.forEach(NotificationCenter.default.removeObserver)
        surfaces.values.forEach { $0.close() }
        boostEditor.close()
        easel.close()
        capture.close()
        toasts.close()
        peek.close()
        layer.removeFromSuperview()
    }
}

/// Each window's interface, by the window's session id.
@MainActor private var chromeWindows: [Int32: ChromeWindow] = [:]

/// Each window's model, for AppleScript (Scripting.swift).
@MainActor var chromeModels: [UInt32: AppModel] {
    Dictionary(uniqueKeysWithValues: chromeWindows.map { (UInt32(bitPattern: $0.key), $0.value.model) })
}

/// Whether the app runs on the //chrome engine, which has windows here, rather than CEF.
@MainActor var onChromeEngine: Bool { !chromeWindows.isEmpty }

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
        parent.addSubview(BackdropView(frame: parent.bounds, model: model))
        let layer = Layer(frame: frame.bounds)
        layer.autoresizingMask = [.width, .height]
        frame.addSubview(layer, positioned: .above, relativeTo: parent)
        let floating = SidebarHost(window: host, model: model, docked: sidebarView(model))
        floating.parent = { [weak layer] in layer }
        floating.dock(in: parent)
        let library = LibraryPanel(model: model, sidebar: floating, column: parent, in: layer)
        overlays[ObjectIdentifier(host)] = { [weak layer] in layer }
        let viewer = MediaViewer(in: host, model: model)
        model.viewingChanged = { [weak viewer] in viewer?.update() }
        let bar = CommandBar(app: model)
        let overlay = commandBarSurface(for: bar, in: host)
        let permission = PermissionPrompt(app: model)
        let permissionSurface = Surface(in: host, radius: 14) { PermissionView(prompt: permission) }
        permissionSurface.pops = true
        let importer = ImportModel(app: model)
        let importSurface = Surface(in: host, radius: 16) { ImportView(model: importer) }
        importSurface.takesKeyboard = true
        let themePicker = ThemePickerModel(app: model)
        let surfaces = [
            "overlay": overlay, "permission": permissionSurface, "import": importSurface,
            "theme": themePickerSurface(for: themePicker, in: host),
        ]
        let boostEditor = BoostEditorModel(in: host, app: model)
        // The page's room, right of the sidebar, which the panel keeps to.
        let placeBoostEditor = { [weak parent, weak layer, weak boostEditor] in
            guard let parent, let layer, let boostEditor else { return }
            let room = roomFrame(parent, layer)
            let frame = ["x": room.minX, "y": 0, "width": room.width, "height": room.height]
            if let detail = try? JSONSerialization.data(withJSONObject: frame) {
                boostEditor.handle("arbalete:boost-frame", detail)
            }
        }
        placeBoostEditor()
        let easel = ChromeEaselRoom(model: model)
        let toasts = Toasts(in: host, model: model)
        let capture = CaptureChrome(in: host, model: model, toasts: toasts)
        let clicks = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) {
            [weak host, weak overlay, weak bar] event in
            if let host, let overlay, let bar { closeCommandBar(bar, overlay, host, event) }
            return event
        }
        let scrim = Scrim()
        var resizes = [
            (NSWindow.didResizeNotification, host as AnyObject),
            (NSView.frameDidChangeNotification, parent),
        ].map { name, object in
            NotificationCenter.default.addObserver(forName: name, object: object, queue: .main) {
                [
                    weak bar, weak permission, weak parent, weak layer, weak easel, weak scrim,
                    weak library
                ] _ in
                MainActor.assumeIsolated {
                    bar?.placeAgain()
                    permission?.placeAgain()
                    library?.resize()
                    placeBoostEditor()
                    if let parent, let layer {
                        easel?.place(roomFrame(parent, layer))
                        scrim?.place(left: roomFrame(parent, layer).minX)
                    }
                }
            }
        }
        // The window's buttons go in full screen, and a revealed sidebar with them.
        for (name, full) in [
            (NSWindow.willEnterFullScreenNotification, true),
            (NSWindow.willExitFullScreenNotification, false),
        ] {
            resizes.append(
                NotificationCenter.default.addObserver(forName: name, object: host, queue: .main) {
                    [weak model] _ in
                    MainActor.assumeIsolated {
                        model?.fullScreen = full
                        if full { model?.run("conceal-sidebar") }
                    }
                })
        }
        chromeWindows[window] = ChromeWindow(
            model: model, column: parent, commandBar: bar, permissionPrompt: permission,
            boostEditor: boostEditor, importer: importer, themePicker: themePicker, onboarding: OnboardingModel(app: model), easel: easel, capture: capture, toasts: toasts, peek: PeekChrome(in: host, model: model, pageUnder: true), scrim: scrim,
            surfaces: surfaces,
            appearance: SpaceAppearance(model: model, window: host, surfaces: Array(surfaces.values)),
            layer: layer, clicks: clicks, resizes: resizes, floating: floating,
            library: library, viewer: viewer)
        // ⌥⌘N asks the app, which knows the search engine, for the Command Bar opening a Little
        // Arbalete window.
        chromeNewLittle = { chromeWindows.values.first?.model.run("new-little") }
        if settingsModel == nil { settingsModel = SettingsModel(app: model) }
        MenuItems.shared.take()
        model.run("ready")
    }
}

/// Chrome's menu items that the sidebar takes, until the app has a menu of its own. Their keys
/// reach the menu once the page left them.
///
/// Undo and Redo, which undo typing only, are made the CEF build's (undoTypingOrEdit in
/// app/src/mac.rs): out of a text field, they undo and redo the sidebar's edits. Toggle Sidebar
/// joins the menu of the full screen item, with ⌘S, which Chrome's item saving a page leaves; that
/// item still runs in a window without a sidebar, like an incognito one.
@MainActor private final class MenuItems: NSObject {
    static let shared = MenuItems()
    private static let undo = Selector(("undo:"))
    private static let redo = Selector(("redo:"))

    /// Chrome's item that saves a page.
    private var save: NSMenuItem?
    /// What Chrome's item opening its settings does.
    private var settings: Selector?

    func take() {
        let items = (NSApp.mainMenu?.items ?? []).flatMap { $0.submenu?.items ?? [] }
        if let save = items.first(where: {
            $0.keyEquivalent == "s" && $0.keyEquivalentModifierMask == .command && $0.target !== self
        }) {
            save.keyEquivalent = ""
            self.save = save
            let toggle = NSMenuItem(
                title: "Toggle Sidebar", action: #selector(toggleSidebar), keyEquivalent: "s")
            toggle.target = self
            let fullScreen = items.first { $0.action == #selector(NSWindow.toggleFullScreen) }
            (fullScreen ?? save).menu?.insertItem(toggle, at: 0)
        }
        for item in items {
            switch item.action {
            case let action? where item.keyEquivalent == "," && item.target !== self:
                settings = action
                item.action = #selector(showSettings)
            // The settings have it.
            case Selector(("toggleConfirmToQuit:")):
                item.isHidden = true
                continue
            case Self.undo: item.action = #selector(undoTypingOrEdit)
            case Self.redo: item.action = #selector(redoTypingOrEdit)
            default: continue
            }
            item.target = self
        }
    }

    /// The window the keys go to, with its sidebar: another one, like Little Arbalete's, has none.
    private var open: ChromeWindow? {
        let key = NSApp.keyWindow
        return chromeWindows.values.first { key == nil || $0.model.host === key }
    }

    @objc func toggleSidebar(_ sender: Any?) {
        if let open {
            open.model.run("toggle-sidebar")
        } else if let save, let action = save.action {
            NSApp.sendAction(action, to: save.target, from: save)
        }
    }
    /// The app's settings, or Chrome's while the app has no window.
    @objc func showSettings(_ sender: Any?) {
        // The frontmost window with a sidebar.
        let windows = chromeWindows.values
        let front = NSApp.orderedWindows.lazy.compactMap { window in
            windows.first { $0.model.host === window }
        }.first
        if let open = front ?? windows.first {
            open.model.run("show-settings")
        } else if let settings {
            NSApp.sendAction(settings, to: nil, from: sender)
        }
    }
    @objc func undoTypingOrEdit(_ sender: Any?) { run("undo", typing: Self.undo, sender) }
    @objc func redoTypingOrEdit(_ sender: Any?) { run("redo", typing: Self.redo, sender) }

    private func run(_ name: String, typing: Selector, _ sender: Any?) {
        if let open, !undoes(open.model.host?.firstResponder, redo: name == "redo") {
            open.model.run(name)
        } else {
            NSApp.sendAction(typing, to: nil, from: sender)
        }
    }

    /// Whether the focused view has something of its own to undo, or to redo.
    private func undoes(_ responder: NSResponder?, redo: Bool) -> Bool {
        guard let view = responder as? NSView else { return false }
        if view is NSText {
            return (redo ? view.undoManager?.canRedo : view.undoManager?.canUndo) ?? false
        }
        // The Boost editor's code.
        if view is WKWebView { return true }
        // Chromium's view of a page tells the type of its focused field, 0 for none.
        let field = "textInputType"
        if view.responds(to: Selector(field)) { return view.value(forKey: field) as? Int != 0 }
        // An Easel's board; or Chrome's own interface, once in a text field, like its find bar's.
        return view.responds(to: Self.undo)
            && (!(view is NSTextInputClient) || view.inputContext != nil)
    }
}

/// Holds the docked sidebar while it shows the library, wider than the column, which Chrome keeps
/// under 400 points: over the edge of the page, or over all of it but a strip for the Spaces. The
/// CEF build moves the page aside instead. Floats the sidebar too, as wide.
@MainActor private final class LibraryPanel: BackdropView {
    /// How much wider than the sidebar the library is, and the page's strip its Spaces leave
    /// (LIBRARY_WIDTH and LIBRARY_STRIP in the CEF build's app/src/shell).
    private static let wider: CGFloat = 180
    private static let strip: CGFloat = 46
    private let sidebar: SidebarHost
    private weak var column: NSView?
    private var watch: [AnyCancellable] = []
    /// The docked sidebar is here rather than in the column.
    private var holds = false
    /// Whether the pointer revealed the sidebar that floats; nil while none does.
    private var floating: Bool?

    /// Under what shows later in `layer`.
    init(model: AppModel, sidebar: SidebarHost, column: NSView, in layer: NSView) {
        self.sidebar = sidebar
        self.column = column
        super.init(frame: .zero, model: model)
        autoresizingMask = []
        isHidden = true
        layer.addSubview(self, positioned: .below, relativeTo: nil)
        // Once they changed: their publishers tell before.
        model.$libraryShown.removeDuplicates().dropFirst().map { _ in }
            .merge(with: model.$section.removeDuplicates().dropFirst().map { _ in })
            .receive(on: DispatchQueue.main)
            .sink { [weak self] in self?.follow() }
            .store(in: &watch)
        // The column goes while a page fills the window in full screen, like a video.
        column.publisher(for: \.isHidden).removeDuplicates()
            .sink { [weak self] _ in self?.resize() }
            .store(in: &watch)
    }

    required init?(coder: NSCoder) { nil }

    /// Docks the sidebar here while it shows the library, else in the column.
    func dock() {
        floating = nil
        holds = model.libraryShown
        resize()
        if let home = holds ? self : column { sidebar.dock(in: home) }
    }

    /// Shows the sidebar above the page, or the strip that reveals it.
    func float(shown: Bool, revealed: Bool) {
        holds = false
        resize()
        floating = shown ? revealed : nil
        guard let column, let layer = superview else { return }
        let frame = NSRect(
            x: floatInset, y: floatInset,
            width: column.frame.width + (model.libraryShown ? Self.wider : 0),
            height: layer.bounds.height - 2 * floatInset)
        sidebar.place(shown ? frame : nil, floating: true, revealed: revealed)
    }

    /// Moves the sidebar as the library shows or goes, and takes its section's width.
    private func follow() {
        // They would show over each other (chromePeek).
        if model.libraryShown { model.run("close-peek") }
        if let floating {
            float(shown: true, revealed: floating)
        } else if model.sidebarBeside, holds != model.libraryShown {
            dock()
        } else {
            resize()
        }
    }

    func resize() {
        isHidden = !holds || column?.isHidden != false
        guard !isHidden, let column, let layer = superview else { return }
        let narrow = column.frame.width + Self.wider
        let width = model.section.wide ? layer.bounds.width - Self.strip : narrow
        frame = NSRect(x: 0, y: 0, width: max(narrow, width), height: layer.bounds.height)
    }
}

/// The room right of the window's sidebar, in its points from its top left corner.
@MainActor private func roomFrame(_ column: NSView, _ layer: NSView) -> NSRect {
    let left = column.isHidden ? 0 : column.frame.width
    return NSRect(x: left, y: 0, width: max(0, layer.bounds.width - left), height: layer.bounds.height)
}

/// Shows `board` over the room of the window `window`, or none.
@MainActor func chromeShowBoard(_ window: Int32, _ board: EaselView?) {
    guard let open = chromeWindows[window] else { return }
    open.easel.show(board, in: open.layer, frame: roomFrame(open.column, open.layer))
}

/// The model of the window `window`, or else of any window, which runs a board's commands.
@MainActor func chromeModel(_ window: Int32) -> AppModel? {
    (chromeWindows[window] ?? chromeWindows.values.first)?.model
}

/// The capture veil of the window `window`.
@MainActor func chromeCapture(_ window: Int32) -> CaptureChrome? { chromeWindows[window]?.capture }

/// Fades the room behind Peek's card, but the card, where the engine shows Peek's page.
@MainActor final class Scrim: NSView {
    private let shape = CAShapeLayer()
    private var card: NSRect?

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        shape.fillRule = .evenOdd
        layer?.addSublayer(shape)
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// Fades `layer` right of `left`, but `card`; or goes, without a card.
    func show(_ card: NSRect?, left: CGFloat, in layer: NSView) {
        self.card = card
        guard let card else { return removeFromSuperview() }
        if superview !== layer { layer.addSubview(self, positioned: .above, relativeTo: nil) }
        frame = layer.bounds
        shape.frame = bounds
        let path = CGMutablePath()
        path.addRect(NSRect(x: left, y: 0, width: max(0, bounds.width - left), height: bounds.height))
        path.addRoundedRect(in: card, cornerWidth: 10, cornerHeight: 10)
        shape.path = path
        // Like the CEF build's page faded back over the window's background.
        effectiveAppearance.performAsCurrentDrawingAppearance {
            shape.fillColor = NSColor.windowBackgroundColor.withAlphaComponent(0.7).cgColor
        }
    }

    /// Fades the room again, which now starts at `left`, while a card shows.
    func place(left: CGFloat) {
        if let superview { show(card, left: left, in: superview) }
    }
}

/// Shows Peek's card in the window `window` at a frame in its points from its top left corner,
/// around the engine's page, the room behind it faded; or takes them away.
@_cdecl("arbalete_ui_chrome_peek")
public func chromePeek(
    _ window: Int32, _ shown: Bool, _ x: Double, _ y: Double, _ width: Double, _ height: Double
) {
    MainActor.assumeIsolated {
        guard let open = chromeWindows[window] else { return }
        let card = shown ? NSRect(x: x, y: y, width: width, height: height) : nil
        open.scrim.show(card, left: open.column.isHidden ? 0 : open.column.frame.width, in: open.layer)
        open.peek.place(card)
        // Peek's page shows under the library.
        if shown, open.model.libraryShown { open.model.closeLibrary() }
    }
}

/// Gives Peek's bar in the window `window` its page's address and state.
@_cdecl("arbalete_ui_chrome_peek_bar")
public func chromePeekBar(
    _ window: Int32, _ url: UnsafePointer<CChar>, _ back: Bool, _ forward: Bool, _ loading: Bool
) {
    let url = String(cString: url)
    MainActor.assumeIsolated {
        guard let page = chromeWindows[window]?.peek.state else { return }
        if page.url != url { page.url = url }
        if page.back != back { page.back = back }
        if page.forward != forward { page.forward = forward }
        if page.loading != loading { page.loading = loading }
    }
}

/// Brings the window `window` to the front, with the keyboard.
@_cdecl("arbalete_ui_chrome_activate")
public func chromeActivate(_ window: Int32) {
    MainActor.assumeIsolated {
        guard let host = chromeWindows[window]?.model.host else { return }
        NSApp.activate()
        host.makeKeyAndOrderFront(nil)
    }
}

/// Shows the Command Bar opening a Little Arbalete window, searching with `search`, a search
/// engine as JSON, its commands run through the key window, or else any.
@_cdecl("arbalete_ui_chrome_little_bar")
public func chromeLittleBar(_ search: UnsafePointer<CChar>) {
    let detail = Data(String(cString: search).utf8)
    MainActor.assumeIsolated {
        let windows = chromeWindows.values
        guard let window = windows.first(where: { $0.model.host?.isKeyWindow == true })
            ?? windows.first,
            let search = try? JSONDecoder().decode(SearchEngine.self, from: detail)
        else { return }
        littleNewBar?.close()
        littleNewBar = LittleNewBar(app: window.model, search: search)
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
        if let little = chromeLittles[window], surface == "permission" {
            return little.permissionPrompt.handle(name, detail)
        }
        guard let open = chromeWindows[window] else { return }
        switch surface {
        case "sidebar": open.model.handle(name, detail)
        case "overlay": open.commandBar.handle(name, detail)
        case "permission": open.permissionPrompt.handle(name, detail)
        case "boost": open.boostEditor.handle(name, detail)
        case "import": open.importer.handle(name, detail)
        case "theme": open.themePicker.handle(name, detail)
        case "toast": open.toasts.show(json: detail, over: roomFrame(open.column, open.layer))
        // The welcome flow, in front of the window, which waits behind it.
        case "onboarding" where name == "arbalete:show":
            open.model.host?.orderOut(nil)
            open.onboarding.show(true)
        case "onboarding" where name == "arbalete:hide":
            open.onboarding.show(false)
            open.model.host?.makeKeyAndOrderFront(nil)
        case "onboarding": open.onboarding.handle(name, detail)
        // The Command Bar opening a Little Arbalete window, which the window's model runs.
        case "little": littleCommandBar?.handle(name, detail)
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
        let surfaces = chromeWindows[window]?.surfaces ?? chromeLittles[window]?.surfaces
        surfaces?[name]?.place(shown, NSRect(x: x, y: y, width: width, height: height))
    }
}

/// Shows the sidebar of the window `window` above its page, the CEF build's, or the strip that
/// reveals it along the window's left edge; or neither, once it is docked in Chrome's column.
@_cdecl("arbalete_ui_chrome_float_sidebar")
public func chromeFloatSidebar(_ window: Int32, _ docked: Bool, _ floating: Bool, _ revealed: Bool) {
    MainActor.assumeIsolated {
        guard let open = chromeWindows[window], let host = open.model.host else { return }
        // The window's buttons sit in the docked sidebar; a floating one draws its own.
        host.standardWindowButton(.closeButton)?.superview?.isHidden = !docked
        if docked {
            open.model.sidebarFloating = false
            open.model.sidebarBeside = true
            open.library.dock()
        } else {
            open.library.float(shown: floating, revealed: revealed)
        }
        // What shows over the page's room follows it, as when the column changes size.
        NotificationCenter.default.post(
            name: NSView.frameDidChangeNotification, object: open.column)
    }
}

/// The floating sidebar's distance from the window's edges (FLOAT_INSET in app/src/shell.rs).
private let floatInset: CGFloat = 5

/// The window `window`'s size, and where its page starts: after its sidebar, 0 while hidden, and
/// below a Little Arbalete window's bar; in points. False for a window gone.
@_cdecl("arbalete_ui_chrome_size")
public func chromeSize(
    _ window: Int32, _ width: UnsafeMutablePointer<Double>, _ height: UnsafeMutablePointer<Double>,
    _ left: UnsafeMutablePointer<Double>, _ top: UnsafeMutablePointer<Double>
) -> Bool {
    MainActor.assumeIsolated {
        if let little = chromeLittles[window], let frame = little.view.superview {
            width.pointee = frame.bounds.width
            height.pointee = frame.bounds.height
            left.pointee = 0
            top.pointee = little.view.frame.height
            return true
        }
        guard let open = chromeWindows[window], let layer = open.layer.superview else {
            return false
        }
        width.pointee = layer.bounds.width
        height.pointee = layer.bounds.height
        left.pointee = open.column.isHidden ? 0 : open.column.frame.width
        top.pointee = 0
        return true
    }
}

@_cdecl("arbalete_ui_chrome_sidebar_closed")
public func chromeSidebarClosed(_ window: Int32) {
    MainActor.assumeIsolated {
        let closed = chromeWindows.removeValue(forKey: window)
        closed?.close()
        guard let settingsModel, settingsModel.app === closed?.model else { return }
        if let next = chromeWindows.values.first {
            settingsModel.app = next.model
        } else {
            settingsModel.show(false)
        }
    }
}

/// Opens the settings window, which runs its commands from the window `window`, on the pane titled
/// `pane` if any.
@_cdecl("arbalete_ui_chrome_settings")
public func chromeSettings(_ window: Int32, _ pane: UnsafePointer<CChar>?) {
    MainActor.assumeIsolated {
        guard let open = chromeWindows[window] else { return }
        settingsModel?.app = open.model
        showSettings(true, pane)
    }
}

/// Gives the settings window its settings, as JSON (SettingsDetail).
@_cdecl("arbalete_ui_chrome_settings_detail")
public func chromeSettingsDetail(_ detail: UnsafePointer<CChar>) {
    let detail = Data(String(cString: detail).utf8)
    MainActor.assumeIsolated { settingsModel?.handle("arbalete:settings", detail) }
}
