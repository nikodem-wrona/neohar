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
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let project = root.join("neohar");
        std::fs::create_dir(&project).unwrap();
        let init = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&project)
            .status()
            .unwrap();
        assert!(init.success());
        let claude = script(root, "claude", claude);
        let server_port = free_port();
        let node_port = free_port();
        for name in ["config", "data", "server-data", "node-data"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        std::fs::write(
            root.join("config/server.toml"),
            format!(
                r#"listen = "127.0.0.1:{server_port}"
data_dir = "{data}"
[[nodes]]
id = "mac-1"
url = "http://127.0.0.1:{node_port}"
token = "{SERVER_TOKEN}"
call_token = "{NODE_TOKEN}"
[[apps]]
id = "cli"
token = "{APP_TOKEN}"
"#,
                data = root.join("server-data").display()
            ),
        )
        .unwrap();
        std::fs::write(
            root.join("config/node.toml"),
            format!(
                r#"id = "mac-1"
description = "test node"
listen = "127.0.0.1:{node_port}"
token = "{NODE_TOKEN}"
data_dir = "{data}"
[server]
url = "http://127.0.0.1:{server_port}"
token = "{SERVER_TOKEN}"
[[projects]]
id = "neohar"
path = "{project}"
[harnesses]
claude = "{claude}"
"#,
                data = root.join("node-data").display(),
                project = project.display(),
                claude = claude.display()
            ),
        )
        .unwrap();
        std::fs::write(
            root.join("config/cli.toml"),
            format!("server = \"ws://127.0.0.1:{server_port}/app\"\ntoken = \"{APP_TOKEN}\"\n"),
        )
        .unwrap();
        Self { dir, server_port }
    }

    pub fn nh(&self, args: &[&str]) -> Command {
        let mut command = Command::new(NH);
        command
            .args(args)
            .env("NEOHAR_CONFIG_DIR", self.dir.path().join("config"))
            .env("NEOHAR_DATA_DIR", self.dir.path().join("data"))
            .env("RUST_LOG", "info")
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
        for _ in 0..100 {
            let output = self.nh(&["nodes"]).output().await.unwrap();
            if String::from_utf8_lossy(&output.stdout).contains("online") {
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        panic!("mac-1 never came online");
    }

    pub fn project(&self) -> PathBuf {
        self.dir.path().join("neohar")
    }
}
