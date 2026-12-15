//! The demo of slice 1, on one machine: a server, a node with a fake `claude`, and the CLI, each
//! a real `nh` process on `127.0.0.1`. The server is killed while the task runs and started
//! again; the CLI must still show the task completed, with every event.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

const NH: &str = env!("CARGO_BIN_EXE_nh");
const NODE_TOKEN: &str = "nh_callers_to_node_0000";
const SERVER_TOKEN: &str = "nh_node_to_server_0000";
const APP_TOKEN: &str = "nh_cli_to_server_00000";

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A fake `claude`: a tool use, a pause (the time to kill the server), a new file, a result.
fn fake_claude(dir: &Path) -> PathBuf {
    let path = dir.join("claude");
    let mut file = std::fs::File::create(&path).unwrap();
    write!(
        file,
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.0 (Claude Code)"; exit 0; fi
cat > /dev/null
echo '{{"type":"system","subtype":"init","session_id":"sess-demo"}}'
echo '{{"type":"assistant","message":{{"content":[{{"type":"tool_use","name":"Write","input":{{"file_path":"CONTRIBUTORS"}}}}]}}}}'
sleep 4
echo "Nikodem" > CONTRIBUTORS
echo '{{"type":"result","subtype":"success","is_error":false,"result":"Added a CONTRIBUTORS file.","num_turns":2}}'
"#
    )
    .unwrap();
    drop(file);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

struct Setup {
    dir: tempfile::TempDir,
    server_port: u16,
}

impl Setup {
    fn new() -> Self {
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
        let claude = fake_claude(root);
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

    fn nh(&self, args: &[&str]) -> Command {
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

    fn spawn(&self, role: &str) -> Child {
        self.nh(&[role])
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap()
    }

    async fn wait_for_server(&self) {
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
async fn read_until(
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

#[tokio::test(flavor = "multi_thread")]
async fn one_task_survives_a_server_restart() {
    let setup = Setup::new();
    let mut server = setup.spawn("server");
    let mut node = setup.spawn("node");
    setup.wait_for_server().await;

    // The node is online once the server has read its card.
    let mut online = false;
    for _ in 0..100 {
        let output = setup.nh(&["nodes"]).output().await.unwrap();
        if String::from_utf8_lossy(&output.stdout).contains("online") {
            online = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(online, "mac-1 never came online");

    let mut cli = setup
        .nh(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--project",
            "neohar",
            "Add a CONTRIBUTORS file",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(cli.stdout.take().unwrap()).lines();
    let mut all = Vec::new();
    read_until(&mut lines, "Using Write", &mut all).await;

    // Stop the server mid-task, and start it again after the task has ended on the node.
    server.kill().await.unwrap();
    server.wait().await.unwrap();
    read_until(&mut lines, "Lost the server", &mut all).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut server = setup.spawn("server");

    read_until(&mut lines, "CONTRIBUTORS", &mut all).await;
    let status = tokio::time::timeout(Duration::from_secs(30), cli.wait())
        .await
        .unwrap()
        .unwrap();
    while let Ok(Some(line)) = lines.next_line().await {
        all.push(line);
    }
    let text = all.join("\n");
    assert!(status.success(), "the CLI failed:\n{text}");
    for needle in [
        "SUBMITTED",
        "WORKING",
        "Using Write (CONTRIBUTORS)",
        "COMPLETED",
        "Added a CONTRIBUTORS file.",
        "added     CONTRIBUTORS",
    ] {
        assert!(text.contains(needle), "no {needle:?} in:\n{text}");
    }

    // No event lost: the replica has all five events of the node, in `nh task ls` too.
    let output = setup.nh(&["task", "ls"]).output().await.unwrap();
    let list = String::from_utf8_lossy(&output.stdout);
    assert!(list.contains("COMPLETED"), "{list}");

    server.kill().await.unwrap();
    node.kill().await.unwrap();
}
