// The list of tasks of the filter, newest first as the server sorts them.

import NeoharKit
import SwiftUI

struct TaskListView: View {
    @Environment(SwarmStore.self) private var store
    let filter: Filter

    var body: some View {
        @Bindable var store = store
        let tasks = store.tasks.filter(filter.matches)
        List(tasks, selection: $store.openTask) { task in
            TaskRowView(task: task)
                .tag(task.id)
        }
        .overlay {
            if tasks.isEmpty {
                ContentUnavailableView(
                    store.connected ? "No tasks" : "Not connected",
                    systemImage: store.connected ? "tray" : "network.slash",
                    description: Text(
                        store.connected
                            ? "Tasks of \(filter.title.lowercased()) show here."
                            : store.status))
            }
        }
        .navigationTitle(filter.title)
    }
}

struct TaskRowView: View {
    let task: TaskItem

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text(task.title)
                    .font(.headline)
                    .lineLimit(2)
                Spacer(minLength: 8)
                TimelineView(.periodic(from: .now, by: 30)) { context in
                    Text(Time.relative(task.updated, to: context.date))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            HStack(spacing: 6) {
                StateBadge(task: task)
                Text(where_)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            // The last progress line of a completed task says less than its result.
            if let text = task.statusText, !text.isEmpty, task.state != .completed {
                Text(text)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 3)
    }

    private var where_: String {
        var parts = [task.node]
        if let project = task.project, !project.isEmpty { parts.append(project) }
        parts.append(task.harness)
        if task.queued { parts.append("queued") }
        return parts.joined(separator: " · ")
    }
}
