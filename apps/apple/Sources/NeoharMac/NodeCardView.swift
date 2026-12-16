// The page of a node: its card, as `nh nodes <node>` shows it.

import NeoharKit
import SwiftUI

struct NodeCardView: View {
    @Environment(SwarmStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let node: String
    @State private var card: NodeCard?
    @State private var loaded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let card {
                ScrollView {
                    Text(card.lines.joined(separator: "\n"))
                        .font(.body.monospaced())
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            } else if loaded {
                Text("The server has no card of \(node).").foregroundStyle(.secondary)
            } else {
                ProgressView()
            }
            HStack {
                Spacer()
                Button("Done") { dismiss() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 560, height: 460)
        .task {
            card = await store.card(node)
            loaded = true
        }
    }
}
