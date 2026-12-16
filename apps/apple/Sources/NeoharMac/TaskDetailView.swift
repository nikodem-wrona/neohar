// One task: what it is, its question, its history and its result. The toolbar cancels or
// retries it.

import NeoharKit
import SwiftUI

struct TaskDetailView: View {
    @Environment(SwarmStore.self) private var store
    let info: TaskInfo
    @State private var confirmCancel = false
    @State private var retrying = false
    @State private var retryText = ""

    private var key: TaskKey { info.item.id }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                header
                if let question = info.question {
                    QuestionBox(key: key, question: question)
                }
                section("Prompt") {
                    Text(info.prompt).textSelection(.enabled)
                }
                if !info.children.isEmpty {
                    section("Delegated tasks") {
                        ForEach(info.children) { child in
                            Button {
                                store.openTask = child.id
                            } label: {
                                HStack {
                                    StateBadge(task: child)
                                    Text("\(child.node) · \(child.title)")
                                }
                            }
                            .buttonStyle(.link)
                        }
                    }
                }
                if let summary = info.summary {
                    section("Result") {
                        Text(summary).textSelection(.enabled)
                    }
                }
                if let files = info.changedFiles {
                    section("Changed files") {
                        if files.isEmpty {
                            Text("None").foregroundStyle(.secondary)
                        }
                        ForEach(files, id: \.path) { file in
                            HStack(alignment: .firstTextBaseline) {
                                Text(file.change)
                                    .font(.caption.monospaced())
                                    .foregroundStyle(changeColor(file.change))
                                    .frame(width: 70, alignment: .leading)
                                Text(file.path)
                                    .font(.body.monospaced())
                                    .textSelection(.enabled)
                            }
                        }
                    }
                }
                if !info.history.isEmpty {
                    section("History") {
                        ForEach(Array(info.history.enumerated()), id: \.offset) { _, line in
                            HStack(alignment: .firstTextBaseline) {
                                Text(line.text).textSelection(.enabled)
                                if let reason = line.reason, reason != "progress" {
                                    Text(reason)
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(20)
        }
        .navigationTitle(info.item.title)
        .toolbar {
            ToolbarItemGroup {
                if info.item.state == .failed {
                    Button {
                        retryText = ""
                        retrying = true
                    } label: {
                        Label("Retry", systemImage: "arrow.clockwise")
                    }
                    .help("Run the failed task again")
                }
                if !info.item.ended {
                    Button(role: .destructive) {
                        confirmCancel = true
                    } label: {
                        Label("Cancel Task", systemImage: "stop.circle")
                    }
                    .help("Cancel the task: the node stops the agent")
                }
            }
        }
        .confirmationDialog(
            "Cancel “\(info.item.title)”?", isPresented: $confirmCancel
        ) {
            Button("Cancel Task", role: .destructive) {
                Task { await store.cancel(key) }
            }
            Button("Keep Running", role: .cancel) {}
        } message: {
            Text("The node stops the agent of the task on \(info.item.node).")
        }
        .sheet(isPresented: $retrying) {
            VStack(alignment: .leading, spacing: 12) {
                Text("Retry the task").font(.headline)
                Text("What to tell the agent. Empty sends “continue”.")
                    .foregroundStyle(.secondary)
                TextField("continue", text: $retryText, axis: .vertical)
                    .lineLimit(3...8)
                HStack {
                    Spacer()
                    Button("Cancel", role: .cancel) { retrying = false }
                        .keyboardShortcut(.cancelAction)
                    Button("Retry") {
                        retrying = false
                        let text = retryText
                        Task { await store.retry(key, text: text.isEmpty ? nil : text) }
                    }
                    .keyboardShortcut(.defaultAction)
                }
            }
            .padding(20)
            .frame(width: 420)
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(info.item.title)
                .font(.title2.weight(.semibold))
                .textSelection(.enabled)
            HStack(spacing: 8) {
                StateBadge(task: info.item)
                Text("\(info.item.node)/\(info.item.taskId)")
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            Text(facts)
                .font(.callout)
                .foregroundStyle(.secondary)
            if let status = info.item.statusText, !status.isEmpty, !info.item.ended {
                Text(status).font(.callout)
            }
            if let parent = info.parent {
                let parts = parent.split(separator: "/", maxSplits: 1).map(String.init)
                if parts.count == 2 {
                    Button("Delegated by \(parent)") {
                        store.openTask = TaskKey(node: parts[0], taskId: parts[1])
                    }
                    .buttonStyle(.link)
                }
            }
        }
    }

    private var facts: String {
        var parts: [String] = []
        parts.append("project \(info.item.project ?? "default")")
        parts.append("harness \(info.item.harness)")
        if let created = info.item.created {
            parts.append("started \(created.formatted(date: .abbreviated, time: .shortened))")
        }
        if info.item.queued { parts.append("queued on the server") }
        return parts.joined(separator: " · ")
    }

    private func section<Content: View>(
        _ title: String, @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.headline)
            content()
        }
    }

    private func changeColor(_ change: String) -> Color {
        switch change {
        case "added": .green
        case "deleted": .red
        default: .orange
        }
    }
}

/// The open question: the options as buttons, or a field for the answer. A permission request
/// has Allow, Always allow and Deny.
struct QuestionBox: View {
    @Environment(SwarmStore.self) private var store
    let key: TaskKey
    let question: TaskQuestion
    @State private var text = ""
    @State private var sending = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(
                question.permission == nil ? "The agent asks" : "The agent asks for a permission",
                systemImage: question.permission == nil ? "questionmark.bubble" : "lock.shield"
            )
            .font(.headline)
            .foregroundStyle(.purple)
            Text(question.text).textSelection(.enabled)
            if let permission = question.permission {
                if !permission.detail.isEmpty {
                    Text("\(permission.tool): \(permission.detail)")
                        .font(.body.monospaced())
                        .padding(8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(.yellow.opacity(0.15), in: RoundedRectangle(cornerRadius: 6))
                        .textSelection(.enabled)
                }
                HStack {
                    Button("Allow") { send("Allow") }
                        .keyboardShortcut(.defaultAction)
                    Button("Always Allow") { send("Always allow") }
                    Button("Deny", role: .destructive) { send("Deny") }
                }
            } else if !question.options.isEmpty {
                HStack {
                    ForEach(Array(question.options.enumerated()), id: \.offset) { number, option in
                        Button(option) { send(option) }
                            .help("Answer “\(option)” (or type \(number + 1))")
                    }
                }
            }
            HStack {
                TextField(
                    question.permission == nil ? "Your answer" : "Or tell the agent what to do",
                    text: $text, axis: .vertical
                )
                .lineLimit(1...6)
                .onSubmit { send(text) }
                Button("Send") { send(text) }
                    .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .disabled(sending)
        .padding(14)
        .background(.purple.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(.purple.opacity(0.35)))
    }

    private func send(_ answer: String) {
        let answer = answer.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !answer.isEmpty else { return }
        sending = true
        Task {
            await store.answer(key, question: question, text: answer)
            text = ""
            sending = false
        }
    }
}
