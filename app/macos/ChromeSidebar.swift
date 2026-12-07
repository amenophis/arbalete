import AppKit
import SwiftUI

// The sidebar of a window on the //chrome engine (decision 0020, step 4), until the window's
// interface (MainWindow, Panes) moves there: the window's extensions and tabs, as the app lists
// them.

/// Runs an extension's action, by its id, its popup at a height from the sidebar's top.
public typealias RunExtensionAction = @convention(c) (Int32, UnsafePointer<CChar>, Int32) -> Void

struct ChromeAction: Identifiable {
    let id: String
    let name: String
}

@MainActor final class ChromeSidebar: ObservableObject {
    @Published var titles: [String] = []
    @Published var actions: [ChromeAction] = []
    let window: Int32
    let runAction: RunExtensionAction

    init(window: Int32, runAction: RunExtensionAction) {
        self.window = window
        self.runAction = runAction
    }
}

@MainActor private var chromeSidebars: [Int32: ChromeSidebar] = [:]

struct ChromeSidebarView: View {
    @ObservedObject var sidebar: ChromeSidebar

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                ForEach(sidebar.actions) { action in
                    GeometryReader { geometry in
                        Button(action.name) {
                            // The hosting view fills the sidebar: its space is the sidebar's.
                            let y = geometry.frame(in: .global).minY
                            action.id.withCString { sidebar.runAction(sidebar.window, $0, Int32(y)) }
                        }
                        .lineLimit(1)
                    }
                    .frame(height: 24)
                }
            }
            ForEach(Array(sidebar.titles.enumerated()), id: \.offset) { _, title in
                Text(title).lineLimit(1)
            }
        }
        // Below the window's buttons.
        .padding(EdgeInsets(top: 44, leading: 12, bottom: 12, trailing: 12))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Color(nsColor: .windowBackgroundColor))
        // From the window's top, as the engine counts: not below the title bar's safe area.
        .ignoresSafeArea()
    }
}

/// Fills `view`, the NSView Chromium keeps for the window `window`'s sidebar.
@_cdecl("arbalete_ui_chrome_sidebar")
public func chromeSidebar(
    _ window: Int32, _ view: UnsafeMutableRawPointer, _ runAction: RunExtensionAction
) {
    // As an address: a pointer may not enter the main actor's closure.
    let address = UInt(bitPattern: view)
    MainActor.assumeIsolated {
        guard let pointer = UnsafeRawPointer(bitPattern: address) else { return }
        let parent = Unmanaged<NSView>.fromOpaque(pointer).takeUnretainedValue()
        let sidebar = ChromeSidebar(window: window, runAction: runAction)
        chromeSidebars[window] = sidebar
        let host = NSHostingView(rootView: ChromeSidebarView(sidebar: sidebar))
        host.frame = parent.bounds
        host.autoresizingMask = [.width, .height]
        parent.addSubview(host)
    }
}

/// The window `window`'s tabs, a title per line.
@_cdecl("arbalete_ui_chrome_tabs")
public func chromeTabs(_ window: Int32, _ titles: UnsafePointer<CChar>) {
    let titles = String(cString: titles)
    MainActor.assumeIsolated {
        chromeSidebars[window]?.titles = lines(titles)
    }
}

/// The extensions with an action in the window `window`, an id and a name per line.
@_cdecl("arbalete_ui_chrome_actions")
public func chromeActions(_ window: Int32, _ ids: UnsafePointer<CChar>, _ names: UnsafePointer<CChar>) {
    let actions = zip(lines(String(cString: ids)), lines(String(cString: names))).map {
        ChromeAction(id: $0, name: $1)
    }
    MainActor.assumeIsolated {
        chromeSidebars[window]?.actions = actions
    }
}

@_cdecl("arbalete_ui_chrome_sidebar_closed")
public func chromeSidebarClosed(_ window: Int32) {
    MainActor.assumeIsolated { _ = chromeSidebars.removeValue(forKey: window) }
}

private func lines(_ text: String) -> [String] {
    text.isEmpty ? [] : text.components(separatedBy: "\n")
}
