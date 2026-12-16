// The Mac app of neohar (slice 10): everything of `nh tui` in a native window.

import AppKit
import NeoharKit
import SwiftUI

@main
struct NeoharApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var store: SwarmStore
    @State private var notifier: Notifier

    init() {
        let store = SwarmStore(config: ConnectionSettings.load())
        let notifier = Notifier(store: store)
        store.onAlerts = { alerts in notifier.post(alerts) }
        _store = State(initialValue: store)
        _notifier = State(initialValue: notifier)
    }

    var body: some Scene {
        Window("neohar", id: "main") {
            ContentView()
                .environment(store)
                .onAppear {
                    notifier.start()
                    delegate.notifier = notifier
                }
                .onChange(of: store.waiting.count) { _, count in
                    NSApp.dockTile.badgeLabel = count > 0 ? "\(count)" : nil
                }
        }
        .defaultSize(width: 1100, height: 700)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("New Task…") {
                    NotificationCenter.default.post(name: .newTask, object: nil)
                }
                .keyboardShortcut("n")
            }
            CommandGroup(after: .toolbar) {
                Button("Reload") { store.reloadAll() }
                    .keyboardShortcut("r")
            }
        }

        Settings {
            SettingsView()
                .environment(store)
        }
    }
}

extension Notification.Name {
    static let newTask = Notification.Name("neohar.newTask")
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    var notifier: Notifier?

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        // Keep the app (and its notifications) while the window is closed.
        false
    }
}
