// The form of a new task. The projects, profiles and harnesses come from the card of the node.

import NeoharKit
import SwiftUI

struct NewTaskSheet: View {
    @Environment(SwarmStore.self) private var store
    @Environment(\.dismiss) private var dismiss

    @State private var node: String
    @State private var card: NodeCard?
    @State private var project = ""
    @State private var profile = ""
    @State private var harness = "any"
    @State private var title = ""
    @State private var prompt = ""
    @State private var sending = false
    @State private var error: String?

    /// The harnesses when the card names none.
    private static let allHarnesses = ["claude", "codex", "gemini"]
    /// The built-in profiles when the card names none.
    private static let builtInProfiles = ["edit-in-folder", "read-only", "full"]

    init(node: String?) {
        _node = State(initialValue: node ?? "")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Form {
                Picker("Node", selection: $node) {
                    ForEach(store.nodes) { row in
                        Text(row.online ? row.node : "\(row.node) (offline, queued)")
                            .tag(row.node)
                    }
                }
                Picker("Project", selection: $project) {
                    Text("Default of the node").tag("")
                    ForEach(card?.projects ?? [], id: \.id) { project in
                        Text(project.id).tag(project.id)
                    }
                }
                Picker("Profile", selection: $profile) {
                    Text("Default of the node").tag("")
                    ForEach(profiles, id: \.self) { Text($0).tag($0) }
                }
                Picker("Harness", selection: $harness) {
                    Text("Any signed-in harness").tag("any")
                    ForEach(harnesses, id: \.self) { Text($0).tag($0) }
                }
                TextField("Title", text: $title, prompt: Text("Optional: the node makes one"))
                TextField("Prompt", text: $prompt, prompt: Text("What should the agent do?"),
                          axis: .vertical)
                    .lineLimit(6...16)
            }
            .formStyle(.grouped)
            if let error {
                Text(error)
                    .foregroundStyle(.red)
                    .padding(.horizontal, 20)
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Send Task") { send() }
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(!canSend)
            }
            .padding(20)
        }
        .frame(width: 520)
        .disabled(sending)
        .task(id: node) {
            card = nil
            project = ""
            profile = ""
            guard !node.isEmpty else { return }
            card = await store.card(node)
            if harness != "any", !harnesses.contains(harness) { harness = "any" }
        }
        .onAppear {
            if node.isEmpty { node = store.nodes.first?.node ?? "" }
        }
    }

    private var profiles: [String] {
        let names = card?.profiles ?? []
        return names.isEmpty ? Self.builtInProfiles : names
    }

    private var harnesses: [String] {
        let names = card?.harnesses ?? []
        return names.isEmpty ? Self.allHarnesses : names
    }

    private var canSend: Bool {
        !node.isEmpty && !prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func send() {
        guard canSend else { return }
        sending = true
        error = nil
        let task = NewTask(
            node: node, prompt: prompt, project: project.isEmpty ? nil : project,
            harness: harness, profile: profile.isEmpty ? nil : profile,
            title: title.isEmpty ? nil : title)
        Task {
            do {
                _ = try await store.create(task)
                dismiss()
            } catch {
                self.error = SwarmStore.message(error)
            }
            sending = false
        }
    }
}
