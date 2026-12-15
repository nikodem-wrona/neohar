//! `server.toml` (protocol section 2, "Tokens").

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The errors of a config file.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("server.toml: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("server.toml: {0}")]
    Invalid(String),
}

/// `server.toml`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// Where the server listens: `tailnet:7700` or `<ip>:<port>`.
    #[serde(default = "default_listen")]
    pub listen: String,
    /// The folder of `server.db`; default: the data folder of neohar.
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
    #[serde(default)]
    pub nodes: Vec<NodeEntry>,
    #[serde(default)]
    pub apps: Vec<AppEntry>,
    /// The backup of the tables that only the server has, to a node.
    #[serde(default)]
    pub backup: Option<Backup>,
}

/// `[backup]`: where and how often the server sends its backup.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    /// The node that keeps the backups, for example `mac-1`.
    pub node: String,
    /// The hours between two backups.
    #[serde(default = "default_every_hours")]
    pub every_hours: u64,
    /// The seconds after the start of the server before the first backup.
    #[serde(default = "default_delay_secs")]
    pub delay_secs: u64,
}

fn default_every_hours() -> u64 {
    24
}

fn default_delay_secs() -> u64 {
    600
}

fn default_listen() -> String {
    "tailnet:7700".into()
}

/// `[[nodes]]`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeEntry {
    pub id: String,
    /// The base URL of the node, for example `http://mac-1:7710`.
    pub url: String,
    /// What the node sends to the server (`[server] token` in its `node.toml`).
    pub token: String,
    /// What the server sends to the node (`token` in its `node.toml`).
    pub call_token: String,
}

/// `[[apps]]`: the CLI and later the apps.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppEntry {
    pub id: String,
    pub token: String,
}

impl ServerConfig {
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text)?;
        let mut tokens = std::collections::BTreeSet::new();
        let mut ids = std::collections::BTreeSet::new();
        for node in &config.nodes {
            if !ids.insert(&node.id) {
                return Err(ConfigError::Invalid(format!(
                    "node {:?} is there two times",
                    node.id
                )));
            }
            for token in [&node.token, &node.call_token] {
                if token.len() < 16 {
                    return Err(ConfigError::Invalid(format!(
                        "node {:?}: make each token with `nh token new`",
                        node.id
                    )));
                }
            }
            if !tokens.insert(&node.token) {
                return Err(ConfigError::Invalid("two nodes have the same token".into()));
            }
        }
        for app in &config.apps {
            if app.token.len() < 16 {
                return Err(ConfigError::Invalid(format!(
                    "app {:?}: make the token with `nh token new`",
                    app.id
                )));
            }
            if !tokens.insert(&app.token) {
                return Err(ConfigError::Invalid(format!(
                    "app {:?}: each token must be different",
                    app.id
                )));
            }
        }
        if let Some(backup) = &config.backup
            && !config.nodes.iter().any(|node| node.id == backup.node)
        {
            return Err(ConfigError::Invalid(format!(
                "[backup] node {:?} is not a [[nodes]] entry",
                backup.node
            )));
        }
        Ok(config)
    }

    pub fn node(&self, id: &str) -> Option<&NodeEntry> {
        self.nodes.iter().find(|node| node.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_checks() {
        let good = r#"
[[nodes]]
id = "mac-1"
url = "http://mac-1:7710"
token = "nh_aaaaaaaaaaaaaaaa"
call_token = "nh_bbbbbbbbbbbbbbbb"
[[apps]]
id = "cli"
token = "nh_cccccccccccccccc"
"#;
        let config = ServerConfig::parse(good).unwrap();
        assert_eq!(config.listen, "tailnet:7700");
        assert!(config.node("mac-1").is_some());
        assert!(
            ServerConfig::parse(&good.replace("nh_cccccccccccccccc", "nh_aaaaaaaaaaaaaaaa"))
                .is_err()
        );
        assert!(ServerConfig::parse(&good.replace("nh_bbbbbbbbbbbbbbbb", "x")).is_err());
    }
}
