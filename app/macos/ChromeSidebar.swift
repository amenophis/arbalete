import AppKit
import SwiftUI

// The sidebar of a window on the //chrome engine (decision 0020, step 4), until the window's
// interface (MainWindow, Panes) moves there: the window's tabs, as the app lists them.

@MainActor final class ChromeTabs: ObservableObject {
    @Published var titles: [String] = []
}

@MainActor private var chromeSidebars: [Int32: ChromeTabs] = [:]

struct ChromeSidebarView: View {
    @ObservedObject var tabs: ChromeTabs

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(tabs.titles.enumerated()), id: \.offset) { _, title in
                Text(title).lineLimit(1)
            }
        }
        // Below the window's buttons.
        .padding(EdgeInsets(top: 44, leading: 12, bottom: 12, trailing: 12))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Color(nsColor: .windowBackgroundColor))
    }
}

/// Fills `view`, the NSView Chromium keeps for the window `window`'s sidebar.
@_cdecl("arbalete_ui_chrome_sidebar")
public func chromeSidebar(_ window: Int32, _ view: UnsafeMutableRawPointer) {
    // As an address: a pointer may not enter the main actor's closure.
    let address = UInt(bitPattern: view)
    MainActor.assumeIsolated {
        guard let pointer = UnsafeRawPointer(bitPattern: address) else { return }
        let parent = Unmanaged<NSView>.fromOpaque(pointer).takeUnretainedValue()
        let tabs = ChromeTabs()
        chromeSidebars[window] = tabs
        let host = NSHostingView(rootView: ChromeSidebarView(tabs: tabs))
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
        chromeSidebars[window]?.titles =
            titles.isEmpty ? [] : titles.components(separatedBy: "\n")
    }
}

@_cdecl("arbalete_ui_chrome_sidebar_closed")
public func chromeSidebarClosed(_ window: Int32) {
    MainActor.assumeIsolated { _ = chromeSidebars.removeValue(forKey: window) }
}
