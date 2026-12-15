//! What the end-to-end tests share: a server, a node with a fake `claude`, and the CLI, each a
//! real `nh` process on `127.0.0.1`, with their config in a temporary directory.

#![allow(dead_code, clippy::unwrap_used)]

use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::BufReader;
use tokio::process::{Child, Command};

pub const NH: &str = env!("CARGO_BIN_EXE_nh");
pub const NODE_TOKEN: &str = "nh_callers_to_node_0000";
pub const SERVER_TOKEN: &str = "nh_node_to_server_0000";
pub const APP_TOKEN: &str = "nh_cli_to_server_00000";

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Writes an executable script.
pub fn script(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
    drop(file);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

pub struct Setup {
    pub dir: tempfile::TempDir,
    pub server_port: u16,
}

impl Setup {
    pub fn new(claude: &str) -> Self {
        Self::with(claude, &["mac-1"], "")
    }

    /// A server and the nodes `ids`. `mac-1` reads `config/node.toml` and works in `neohar/`;
    /// another node reads `config/node-<id>.toml` and works in `neohar-<id>/`. `node_extra`
    /// goes at the top of each `node.toml`.
    pub fn with(claude: &str, ids: &[&str], node_extra: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let claude = script(root, "claude", claude);
        let server_port = free_port();
        for name in ["config", "data", "server-data"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        let mut server = format!(
            r#"listen = "127.0.0.1:{server_port}"
data_dir = "{data}"
[[apps]]
id = "cli"
token = "{APP_TOKEN}"
"#,
            data = root.join("server-data").display()
        );
        for id in ids {
            let node_port = free_port();
            let (config, data, project) = if *id == "mac-1" {
                (
                    "node.toml".to_owned(),
                    "node-data".to_owned(),
                    "neohar".to_owned(),
                )
            } else {
                (
                    format!("node-{id}.toml"),
                    format!("node-data-{id}"),
                    format!("neohar-{id}"),
                )
            };
            let project = root.join(project);
            std::fs::create_dir(&project).unwrap();
            std::fs::create_dir(root.join(&data)).unwrap();
            let init = std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(&project)
                .status()
                .unwrap();
            assert!(init.success());
            // Each node has its own token to the server.
            let server_token = format!("{SERVER_TOKEN}_{}", id.replace('-', "_"));
            server.push_str(&format!(
                r#"[[nodes]]
id = "{id}"
url = "http://127.0.0.1:{node_port}"
token = "{server_token}"
call_token = "{NODE_TOKEN}"
"#
            ));
            std::fs::write(
                root.join("config").join(config),
                format!(
                    r#"id = "{id}"
description = "test node"
listen = "127.0.0.1:{node_port}"
url = "http://127.0.0.1:{node_port}"
token = "{NODE_TOKEN}"
data_dir = "{data}"
{node_extra}
[server]
url = "http://127.0.0.1:{server_port}"
token = "{server_token}"
[[projects]]
id = "neohar"
path = "{project}"
[harnesses]
claude = "{claude}"
"#,
                    data = root.join(data).display(),
                    project = project.display(),
                    claude = claude.display()
                ),
            )
            .unwrap();
        }
        std::fs::write(root.join("config/server.toml"), server).unwrap();
        std::fs::write(
            root.join("config/cli.toml"),
            format!("server = \"ws://127.0.0.1:{server_port}/app\"\ntoken = \"{APP_TOKEN}\"\n"),
        )
        .unwrap();
        Self { dir, server_port }
    }

    /// Adds `text` at the end of the `node.toml` of node `id`.
    pub fn append_node(&self, id: &str, text: &str) {
        let name = if id == "mac-1" {
            "node.toml".to_owned()
        } else {
            format!("node-{id}.toml")
        };
        let path = self.dir.path().join("config").join(name);
        let mut config = std::fs::read_to_string(&path).unwrap();
        config.push_str(text);
        std::fs::write(path, config).unwrap();
    }

    /// Adds `text` at the end of `server.toml`.
    pub fn append_server(&self, text: &str) {
        let path = self.dir.path().join("config/server.toml");
        let mut config = std::fs::read_to_string(&path).unwrap();
        config.push_str(text);
        std::fs::write(path, config).unwrap();
    }

    /// Starts the node `id`.
    pub fn spawn_node(&self, id: &str) -> Child {
        if id == "mac-1" {
            return self.spawn("node");
        }
        let config = self.dir.path().join(format!("config/node-{id}.toml"));
        self.nh(&["node", "--config", config.to_str().unwrap()])
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap()
    }

    pub fn nh(&self, args: &[&str]) -> Command {
        let mut command = Command::new(NH);
        command
            .args(args)
            .env("NEOHAR_CONFIG_DIR", self.dir.path().join("config"))
            .env("NEOHAR_DATA_DIR", self.dir.path().join("data"))
            // `NH_TEST_LOG` sets the log level of the processes, for example `nh_server=debug`.
            .env(
                "RUST_LOG",
                std::env::var("NH_TEST_LOG").unwrap_or_else(|_| "info".into()),
            )
            .stdin(Stdio::null())
            .kill_on_drop(true);
        command
    }

    pub fn spawn(&self, role: &str) -> Child {
        self.nh(&[role])
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap()
    }

    pub async fn wait_for_server(&self) {
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(("127.0.0.1", self.server_port))
                .await
                .is_ok()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the server did not start");
    }
}

/// Reads lines until one contains `needle`. Returns every line read.
pub async fn read_until(
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    needle: &str,
    all: &mut Vec<String>,
) {
    let found = tokio::time::timeout(Duration::from_secs(60), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            eprintln!("cli | {line}");
            let hit = line.contains(needle);
            all.push(line);
            if hit {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(found, Ok(true), "no line with {needle:?} in {all:#?}");
}

impl Setup {
    /// Waits until `nh nodes` shows mac-1 online.
    pub async fn wait_online(&self) {
        self.wait_node("mac-1", true).await;
    }

    /// Waits until `nh nodes` shows the node `id` online (or offline).
    pub async fn wait_node(&self, id: &str, online: bool) {
        let want = if online { "online" } else { "offline" };
        for _ in 0..150 {
            let output = self.nh(&["nodes"]).output().await.unwrap();
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            if text
                .lines()
                .any(|line| line.split_whitespace().next() == Some(id) && line.contains(want))
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        panic!("{id} never became {want}");
    }

    /// The output of an `nh` command, as text.
    pub async fn run(&self, args: &[&str]) -> String {
        let output = self.nh(args).output().await.unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub fn project(&self) -> PathBuf {
        self.dir.path().join("neohar")
    }
}

/// The reference `<node>/<taskId>` in the output of `nh task new --detach`.
pub fn reference(output: &str) -> String {
    output.split_whitespace().next().unwrap().to_owned()
}

/// Waits until `nh task show` gives a line with `state`.
pub async fn wait_state(setup: &Setup, task: &str, state: &str) -> String {
    let mut text = String::new();
    for _ in 0..150 {
        text = setup.run(&["task", "show", task]).await;
        if text.contains(state) {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("{task} never reached {state}:\n{text}");
}
