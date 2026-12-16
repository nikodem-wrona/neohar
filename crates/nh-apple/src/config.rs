//! Where the app finds the server: the same `cli.toml` as `nh task` and `nh tui`, so an app on
//! a device where the CLI works needs no setup.

use std::path::PathBuf;

use serde::Deserialize;

/// The server to connect to and the app token (an `[[apps]]` token of `server.toml`).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct SwarmConfig {
    /// For example `ws://pi:7700/app`.
    pub server: String,
    /// Empty when no token is known yet: the app asks for one.
    pub token: String,
    pub app_id: String,
}

/// The server of the protocol (section 2) when nothing else names one.
pub const DEFAULT_SERVER: &str = "ws://pi:7700/app";
/// The app id that the app sends in `hello`.
pub const DEFAULT_APP_ID: &str = "mac";

/// `cli.toml`, as the CLI reads it.
#[derive(Debug, Default, Deserialize)]
struct CliConfig {
    server: Option<String>,
    token: Option<String>,
    app_id: Option<String>,
}

/// Reads `cli.toml` in the config folder of neohar (`NEOHAR_CONFIG_DIR`, else
/// `$XDG_CONFIG_HOME/neohar`, else `~/.config/neohar`). `NEOHAR_SERVER`, `NEOHAR_TOKEN` and
/// `NEOHAR_APP_ID` replace its values, as for the CLI. A missing or bad file gives the
/// defaults and an empty token.
#[uniffi::export]
pub fn load_config() -> SwarmConfig {
    let file = config_dir()
        .map(|dir| dir.join("cli.toml"))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| toml::from_str::<CliConfig>(&text).ok())
        .unwrap_or_default();
    resolve(file, |name| std::env::var(name).ok())
}

fn resolve(file: CliConfig, env: impl Fn(&str) -> Option<String>) -> SwarmConfig {
    let env = |name: &str| env(name).filter(|value| !value.is_empty());
    SwarmConfig {
        server: env("NEOHAR_SERVER")
            .or(file.server)
            .unwrap_or_else(|| DEFAULT_SERVER.into()),
        token: env("NEOHAR_TOKEN").or(file.token).unwrap_or_default(),
        app_id: env("NEOHAR_APP_ID")
            .or(file.app_id)
            .unwrap_or_else(|| DEFAULT_APP_ID.into()),
    }
}

fn config_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    var("NEOHAR_CONFIG_DIR")
        .or_else(|| var("XDG_CONFIG_HOME").map(|dir| dir.join("neohar")))
        .or_else(|| std::env::home_dir().map(|home| home.join(".config/neohar")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_wins_over_the_file() {
        let file: CliConfig =
            toml::from_str("server = \"ws://pi:7700/app\"\ntoken = \"from-file\"\n").expect("toml");
        let config = resolve(file, |name| {
            (name == "NEOHAR_TOKEN").then(|| "from-env".to_owned())
        });
        assert_eq!(
            config,
            SwarmConfig {
                server: "ws://pi:7700/app".into(),
                token: "from-env".into(),
                app_id: DEFAULT_APP_ID.into(),
            }
        );
    }

    #[test]
    fn no_file_gives_the_defaults() {
        let config = resolve(CliConfig::default(), |_| Some(String::new()));
        assert_eq!(config.server, DEFAULT_SERVER);
        assert!(config.token.is_empty());
    }
}
