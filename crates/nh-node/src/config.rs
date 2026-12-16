//! `node.toml` (protocol section 3). Slice 1 reads the parts it uses; the rest of the file is
//! allowed and ignored.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nh_a2a::types::AgentSkill;
use serde::Deserialize;

/// The errors of a config file.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("{0}")]
    Invalid(String),
}

/// `node.toml`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeConfig {
    /// The node id: the tailnet name of the device (`mac-1`).
    pub id: String,
    #[serde(default)]
    pub description: String,
    /// Where the A2A server listens: `tailnet:7710` (the tailnet address of the device), or
    /// `<ip>:<port>`.
    #[serde(default = "default_listen")]
    pub listen: String,
    /// The URL that others use to reach this node; default `http://<id>:7710`.
    #[serde(default)]
    pub url: Option<String>,
    /// What callers send to this node.
    pub token: String,
    pub server: ServerLink,
    /// Tokens of other nodes, for delegation (slice 7).
    #[serde(default)]
    pub peers: BTreeMap<String, String>,
    #[serde(default)]
    pub skills: Vec<Skill>,
    #[serde(default)]
    pub projects: Vec<Project>,
    /// The project of a task that names none. When it is not set and the node has one project
    /// only, that project is the default.
    #[serde(default)]
    pub default_project: Option<String>,
    #[serde(default)]
    pub tools: Tools,
    #[serde(default)]
    pub profiles: Profiles,
    #[serde(default)]
    pub delegation: Delegation,
    #[serde(default)]
    pub permissions: Permissions,
    /// Where the CLIs of the harnesses are; default: the name on the `PATH`.
    #[serde(default)]
    pub harnesses: Harnesses,
    /// How many pushed events the log keeps; older ones are deleted. The server reads a node
    /// that it missed for longer with a full resync (`ListTasks`).
    #[serde(default = "default_log_keep")]
    pub log_keep: u64,
    /// The folder of `node.db`; default: the data folder of neohar.
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
}

fn default_listen() -> String {
    "tailnet:7710".into()
}

/// `[server]` of `node.toml`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerLink {
    pub url: String,
    /// What this node sends to the server.
    pub token: String,
}

/// `[[skills]]`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub examples: Vec<String>,
}

impl From<&Skill> for AgentSkill {
    fn from(skill: &Skill) -> Self {
        Self {
            id: skill.id.clone(),
            name: skill.name.clone(),
            description: skill.description.clone(),
            tags: skill.tags.clone(),
            examples: skill.examples.clone(),
        }
    }
}

/// `[[projects]]`: the allowlist of folders.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub id: String,
    pub path: PathBuf,
    #[serde(default)]
    pub description: String,
    /// Permission rules that every task in this project has (slice 9), for example
    /// `"Bash(cargo *)"`.
    #[serde(default)]
    pub allow: Vec<String>,
}

/// `[tools]`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tools {
    #[serde(default)]
    pub extra: Vec<String>,
}

/// `[profiles]`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    #[serde(default = "default_profile")]
    pub default: String,
    #[serde(default = "default_allowed")]
    pub allowed: Vec<String>,
    /// `[[profiles.custom]]`: profiles of this node on top of a built-in one (slice 9).
    #[serde(default)]
    pub custom: Vec<CustomProfile>,
}

impl Default for Profiles {
    fn default() -> Self {
        Self {
            default: default_profile(),
            allowed: default_allowed(),
            custom: Vec::new(),
        }
    }
}

/// `[[profiles.custom]]`: a built-in profile and the permission rules that it adds, for
/// example `desktop` = `edit-in-folder` and `"Bash(open -a *)"`.
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CustomProfile {
    pub id: String,
    /// `edit-in-folder` or `full`.
    pub base: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub allow: Vec<String>,
}

/// `[permissions]` (slice 9).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    /// How long an agent waits for an answer to a permission request before it ends its
    /// turn. The answer then resumes the task.
    #[serde(default = "default_wait_secs")]
    pub wait_secs: u64,
}

impl Default for Permissions {
    fn default() -> Self {
        Self {
            wait_secs: default_wait_secs(),
        }
    }
}

fn default_wait_secs() -> u64 {
    600
}

fn default_profile() -> String {
    nh_a2a::ext::profile::EDIT_IN_FOLDER.into()
}

fn default_allowed() -> Vec<String> {
    vec![nh_a2a::ext::profile::EDIT_IN_FOLDER.into()]
}

/// `[delegation]`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delegation {
    #[serde(default = "default_depth")]
    pub max_depth: u32,
}

impl Default for Delegation {
    fn default() -> Self {
        Self {
            max_depth: default_depth(),
        }
    }
}

fn default_depth() -> u32 {
    2
}

/// `[harnesses]`: the CLI of each harness.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Harnesses {
    #[serde(default = "default_claude")]
    pub claude: PathBuf,
    #[serde(default = "default_codex")]
    pub codex: PathBuf,
    /// The Antigravity CLI, for the harness `gemini`.
    #[serde(default = "default_gemini")]
    pub gemini: PathBuf,
    /// Whether `agy` loads the server `neohar` (`nh mcp`) from its own MCP config. Without it,
    /// a Gemini agent asks its questions in a JSON answer and has no other node tools.
    #[serde(default)]
    pub gemini_mcp: bool,
}

impl Default for Harnesses {
    fn default() -> Self {
        Self {
            claude: default_claude(),
            codex: default_codex(),
            gemini: default_gemini(),
            gemini_mcp: false,
        }
    }
}

fn default_log_keep() -> u64 {
    100_000
}

fn default_claude() -> PathBuf {
    "claude".into()
}

fn default_gemini() -> PathBuf {
    "agy".into()
}

fn default_codex() -> PathBuf {
    "codex".into()
}

impl NodeConfig {
    /// Reads and checks `node.toml`.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text).map_err(|error| match error {
            ConfigError::Parse { source, .. } => ConfigError::Parse {
                path: path.to_owned(),
                source,
            },
            other => other,
        })
    }

    /// Reads and checks the text of `node.toml`.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|source| ConfigError::Parse {
            path: PathBuf::from("node.toml"),
            source,
        })?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<(), ConfigError> {
        if self.id.is_empty()
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(ConfigError::Invalid(format!(
                "id {:?}: use letters, digits and '-'",
                self.id
            )));
        }
        if self.token.len() < 16 {
            return Err(ConfigError::Invalid(
                "token: make one with `nh token new`".into(),
            ));
        }
        if !self.profiles.allowed.contains(&self.profiles.default) {
            return Err(ConfigError::Invalid(format!(
                "profiles.default {:?} is not in profiles.allowed",
                self.profiles.default
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for project in &self.projects {
            if !seen.insert(&project.id) {
                return Err(ConfigError::Invalid(format!(
                    "project {:?} is there two times",
                    project.id
                )));
            }
            if !project.path.is_absolute() {
                return Err(ConfigError::Invalid(format!(
                    "project {:?}: the path must be absolute",
                    project.id
                )));
            }
        }
        let mut ids = std::collections::BTreeSet::new();
        for custom in &self.profiles.custom {
            if crate::permission::BUILT_IN.contains(&custom.id.as_str()) || !ids.insert(&custom.id)
            {
                return Err(ConfigError::Invalid(format!(
                    "profiles.custom {:?}: the id is used already",
                    custom.id
                )));
            }
            if !matches!(
                custom.base.as_str(),
                nh_a2a::ext::profile::EDIT_IN_FOLDER | nh_a2a::ext::profile::FULL
            ) {
                return Err(ConfigError::Invalid(format!(
                    "profiles.custom {:?}: base must be edit-in-folder or full",
                    custom.id
                )));
            }
        }
        for profile in &self.profiles.allowed {
            if self.base_profile(profile).is_none() {
                return Err(ConfigError::Invalid(format!(
                    "profiles.allowed: no profile {profile:?}"
                )));
            }
        }
        let rules = self
            .profiles
            .custom
            .iter()
            .flat_map(|custom| &custom.allow)
            .chain(self.projects.iter().flat_map(|project| &project.allow));
        for rule in rules {
            crate::permission::Rule::parse(rule).map_err(ConfigError::Invalid)?;
        }
        if let Some(id) = &self.default_project
            && self.project(id).is_none()
        {
            return Err(ConfigError::Invalid(format!(
                "default_project {id:?} is not in [[projects]]"
            )));
        }
        Ok(())
    }

    /// The URL that others use to reach this node.
    pub fn url(&self) -> String {
        self.url
            .clone()
            .unwrap_or_else(|| format!("http://{}:7710", self.id))
            .trim_end_matches('/')
            .to_owned()
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    /// The built-in profile of a profile: itself, or the base of a custom profile. `None` for
    /// a profile that the node does not have.
    pub fn base_profile<'a>(&'a self, id: &'a str) -> Option<&'a str> {
        if crate::permission::BUILT_IN.contains(&id) {
            return Some(id);
        }
        self.profiles
            .custom
            .iter()
            .find(|custom| custom.id == id)
            .map(|custom| custom.base.as_str())
    }

    /// The project of a task that names none: `default_project`, or the only project.
    pub fn default_project(&self) -> Option<&Project> {
        match &self.default_project {
            Some(id) => self.project(id),
            None if self.projects.len() == 1 => self.projects.first(),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An absolute path on this platform.
    const PROJECT: &str = if cfg!(windows) {
        r"C:\Users\n\neohar"
    } else {
        "/Users/n/neohar"
    };

    fn good() -> String {
        GOOD.replace("{PROJECT}", PROJECT)
    }

    const GOOD: &str = r#"
id = "mac-1"
description = "Main MacBook"
token = "nh_0123456789abcdef"

[server]
url = "http://pi:7700"
token = "nh_fedcba9876543210"

[[projects]]
id = "neohar"
path = '{PROJECT}'
description = "This repository"
"#;

    #[test]
    fn reads_a_good_file() {
        let config = NodeConfig::parse(&good()).unwrap();
        assert_eq!(config.listen, "tailnet:7710");
        assert_eq!(config.url(), "http://mac-1:7710");
        assert_eq!(config.profiles.default, "edit-in-folder");
        assert_eq!(config.project("neohar").unwrap().path, Path::new(PROJECT));
        assert_eq!(config.harnesses.claude, Path::new("claude"));
    }

    #[test]
    fn refuses_bad_files() {
        let good = good();
        assert!(NodeConfig::parse(&good.replace("nh_0123456789abcdef", "short")).is_err());
        assert!(NodeConfig::parse(&good.replace(PROJECT, "neohar")).is_err());
        assert!(NodeConfig::parse(&format!("{good}\nunknown = 1\n")).is_err());
        assert!(NodeConfig::parse(&good.replace("mac-1", "mac 1")).is_err());
        assert!(
            NodeConfig::parse(&good.replace("[server]", "default_project = \"x\"\n[server]"))
                .is_err()
        );
    }

    #[test]
    fn finds_the_default_project() {
        let good = good();
        let one = NodeConfig::parse(&good).unwrap();
        assert_eq!(one.default_project().unwrap().id, "neohar");

        let other = format!("{good}\n[[projects]]\nid = \"web\"\npath = '{PROJECT}'\n");
        let two = NodeConfig::parse(&other).unwrap();
        assert!(two.default_project().is_none());

        let chosen = other.replace("[server]", "default_project = \"web\"\n[server]");
        let chosen = NodeConfig::parse(&chosen).unwrap();
        assert_eq!(chosen.default_project().unwrap().id, "web");
    }
}
