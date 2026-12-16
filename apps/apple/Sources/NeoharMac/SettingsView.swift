// The settings: the server and the app token. Empty fields use cli.toml.

import NeoharKit
import SwiftUI

struct SettingsView: View {
    @Environment(SwarmStore.self) private var store
    @State private var server = ""
    @State private var token = ""
    @State private var appId = ""

    var body: some View {
        Form {
            Section {
                TextField("Server", text: $server, prompt: Text("ws://pi:7700/app"))
                SecureField("App token", text: $token)
                TextField("App id", text: $appId, prompt: Text("mac"))
            } footer: {
                Text(
                    "The token is an [[apps]] token of server.toml. With nothing saved, the app uses ~/.config/neohar/cli.toml, the file of nh tui."
                )
                .font(.caption)
                .foregroundStyle(.secondary)
            }
            HStack {
                Button("Use cli.toml") {
                    show(ConnectionSettings.reset())
                    store.apply(ConnectionSettings.load())
                }
                Spacer()
                Button("Connect") {
                    let config = SwarmConfig(server: server, token: token, appId: appId)
                    ConnectionSettings.save(config)
                    store.apply(ConnectionSettings.load())
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .formStyle(.grouped)
        .frame(width: 460)
        .onAppear { show(store.config) }
    }

    private func show(_ config: SwarmConfig) {
        server = config.server
        token = config.token
        appId = config.appId
    }
}
