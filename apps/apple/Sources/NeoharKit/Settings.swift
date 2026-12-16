// The connection settings of the app. With nothing saved, the app uses `cli.toml` (the file of
// `nh task` and `nh tui`), so a Mac where the CLI works needs no setup.

import Foundation

public enum ConnectionSettings {
    private static let serverKey = "server"
    private static let tokenKey = "token"
    private static let appIdKey = "appId"

    /// The saved settings, else the values of `cli.toml`.
    public static func load(_ defaults: UserDefaults = .standard) -> SwarmConfig {
        let file = loadConfig()
        func value(_ key: String, _ fallback: String) -> String {
            let saved = defaults.string(forKey: key)?.trimmingCharacters(in: .whitespaces) ?? ""
            return saved.isEmpty ? fallback : saved
        }
        return SwarmConfig(
            server: value(serverKey, file.server),
            token: value(tokenKey, file.token),
            appId: value(appIdKey, file.appId)
        )
    }

    /// Saves the settings. An empty value goes back to `cli.toml`.
    public static func save(_ config: SwarmConfig, _ defaults: UserDefaults = .standard) {
        defaults.set(config.server, forKey: serverKey)
        defaults.set(config.token, forKey: tokenKey)
        defaults.set(config.appId, forKey: appIdKey)
    }

    /// Forgets the saved settings, so that `cli.toml` gives them again.
    public static func reset(_ defaults: UserDefaults = .standard) -> SwarmConfig {
        for key in [serverKey, tokenKey, appIdKey] { defaults.removeObject(forKey: key) }
        return load(defaults)
    }
}
