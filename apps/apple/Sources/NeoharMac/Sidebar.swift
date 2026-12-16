// The sidebar: the filters by state and the nodes, with their state.

import NeoharKit
import SwiftUI

struct Sidebar: View {
    @Environment(SwarmStore.self) private var store
    @Binding var filter: Filter?
    @Binding var cardOf: String?

    var body: some View {
        List(selection: $filter) {
            Section("Tasks") {
                row(.all, systemImage: "tray.full", count: store.tasks.count)
                ForEach(TaskState.filters, id: \.self) { state in
                    row(
                        .state(state), systemImage: icon(state),
                        count: store.tasks.filter { $0.state == state }.count)
                }
            }
            Section("Nodes") {
                ForEach(store.nodes) { node in
                    NodeRow(node: node)
                        .tag(Filter.node(node.node))
                        .contextMenu {
                            Button("Show Card") { cardOf = node.node }
                        }
                }
            }
        }
        .listStyle(.sidebar)
    }

    private func row(_ filter: Filter, systemImage: String, count: Int) -> some View {
        Label(filter.title, systemImage: systemImage)
            .badge(count)
            .tag(filter)
    }

    private func icon(_ state: TaskState) -> String {
        switch state {
        case .inputRequired: "questionmark.bubble"
        case .working: "gearshape.2"
        case .submitted: "paperplane"
        case .completed: "checkmark.circle"
        case .failed: "xmark.octagon"
        case .canceled: "slash.circle"
        case .rejected: "hand.raised"
        case .other: "circle"
        }
    }
}

struct NodeRow: View {
    let node: SwarmNode

    var body: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(node.online ? Color.green : Color.secondary.opacity(0.5))
                .frame(width: 8, height: 8)
            VStack(alignment: .leading, spacing: 1) {
                Text(node.node)
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .help(node.description)
    }

    private var detail: String {
        var parts: [String] = []
        if !node.online { parts.append("offline") }
        if node.busy > 0 { parts.append("\(node.busy) running") }
        if node.queued > 0 { parts.append("\(node.queued) queued") }
        if parts.isEmpty { parts.append(node.harnesses.joined(separator: ", ")) }
        return parts.joined(separator: " · ")
    }
}
