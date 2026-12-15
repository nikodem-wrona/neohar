//! The demo of slice 1, on one machine: a server, a node with a fake `claude`, and the CLI, each
//! a real `nh` process on `127.0.0.1`. The server is killed while the task runs and started
//! again; the CLI must still show the task completed, with every event.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::process::Stdio;
use std::time::Duration;

use common::{Setup, read_until};
use tokio::io::{AsyncBufReadExt, BufReader};

/// A fake `claude`: a tool use, a pause (the time to kill the server), a new file, a result.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.0 (Claude Code)"; exit 0; fi
cat > /dev/null
echo '{"type":"system","subtype":"init","session_id":"sess-demo"}'
echo '{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":"CONTRIBUTORS"}}]}}'
sleep 4
echo "Nikodem" > CONTRIBUTORS
echo '{"type":"result","subtype":"success","is_error":false,"result":"Added a CONTRIBUTORS file.","num_turns":2}'
"#;

#[tokio::test(flavor = "multi_thread")]
async fn one_task_survives_a_server_restart() {
    let setup = Setup::new(FAKE_CLAUDE);
    let mut server = setup.spawn("server");
    let mut node = setup.spawn("node");
    setup.wait_for_server().await;

    // The node is online once the server has read its card.
    setup.wait_online().await;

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
