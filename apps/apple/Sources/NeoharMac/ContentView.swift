// The main window: the sidebar (filters and nodes), the task list and the open task.

import NeoharKit
import SwiftUI

/// What the sidebar selects: the tasks of a state, of a node, or all.
enum Filter: Hashable {
    case all
    case state(TaskState)
    case node(String)

    func matches(_ task: TaskItem) -> Bool {
        switch self {
        case .all: true
        case .state(let state): task.state == state
        case .node(let node): task.node == node
        }
    }

    var title: String {
        switch self {
        case .all: "All tasks"
        case .state(let state): state.label
        case .node(let node): node
        }
    }
}

struct ContentView: View {
    @Environment(SwarmStore.self) private var store
    @State private var filter: Filter? = .all
    @State private var newTask = false
    @State private var cardOf: String?

    var body: some View {
        @Bindable var store = store
        NavigationSplitView {
            Sidebar(filter: $filter, cardOf: $cardOf)
                .navigationSplitViewColumnWidth(min: 190, ideal: 220)
        } content: {
            TaskListView(filter: filter ?? .all)
                .navigationSplitViewColumnWidth(min: 300, ideal: 380)
        } detail: {
            if let detail = store.detail {
                TaskDetailView(info: detail)
            } else if store.openTask != nil {
                ProgressView()
            } else {
                ContentUnavailableView(
                    "No task open", systemImage: "list.bullet.rectangle",
                    description: Text("Select a task, or make one with ⌘N."))
            }
        }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    newTask = true
                } label: {
                    Label("New Task", systemImage: "plus")
                }
                .help("Send a new task to a node (⌘N)")
                .disabled(!store.connected)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            StatusBar()
        }
        .sheet(isPresented: $newTask) {
            NewTaskSheet(node: preferredNode)
        }
        .sheet(item: $cardOf) { node in
            NodeCardView(node: node)
        }
        .onReceive(NotificationCenter.default.publisher(for: .newTask)) { _ in
            if store.connected { newTask = true }
        }
    }

    /// The node of the filter, else the first node that is online.
    private var preferredNode: String? {
        if case .node(let node) = filter { return node }
        return store.nodes.first(where: \.online)?.node ?? store.nodes.first?.node
    }
}

extension String: @retroactive Identifiable {
    public var id: String { self }
}

struct StatusBar: View {
    @Environment(SwarmStore.self) private var store

    var body: some View {
        HStack(spacing: 6) {
            Circle()
                .fill(store.connected ? Color.green : Color.orange)
                .frame(width: 8, height: 8)
            Text(store.status)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer()
            if let version = store.serverVersion, store.connected {
                Text("server \(version)").foregroundStyle(.secondary)
            }
        }
        .font(.callout)
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.bar)
    }
}

/// The color of a state, as in `nh tui`.
extension TaskState {
    var color: Color {
        switch self {
        case .submitted: .gray
        case .working: .blue
        case .inputRequired: .purple
        case .completed: .green
        case .failed, .rejected: .red
        case .canceled: .secondary
        case .other: .gray
        }
    }
}

struct StateBadge: View {
    let task: TaskItem

    var body: some View {
        Text(task.stateLabel)
            .font(.caption.weight(.semibold))
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            // White on the full color, so that it stays clear on a selected row too.
            .foregroundStyle(.white)
            .background(task.state.color.opacity(0.85), in: Capsule())
    }
}
