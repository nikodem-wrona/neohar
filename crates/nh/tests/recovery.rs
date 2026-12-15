//! The recovery tests of slice 4 ([D09]): two nodes on one machine, each a real `nh` process.
//!
//! 1. A node that sleeps: a task for it waits in the outbox and runs once when it is back.
//! 2. A node that restarts while a task runs: the task resumes its session and completes.
//! 3. A server that loses its data: the replica comes back from the nodes. The nodes keep one
//!    event in their logs, so the server must do a full resync with `ListTasks`.
//!
//! [D09]: ../../../rebuild/decisions/D09-sync-and-recovery.md

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::Setup;

/// A fake `claude`: each run adds a line to `.runs` in its folder. A "slow" task sleeps on its
/// first run, the time to kill the node; a resumed run ends at once.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.0 (Claude Code)"; exit 0; fi
prompt=$(cat)
echo "$* :: $prompt" | tr '\n' ' ' >> .runs
echo >> .runs
echo '{"type":"system","subtype":"init","session_id":"sess-r"}'
case "$*" in
  *--resume*) ;;
  *) case "$prompt" in *slow*) sleep 4;; esac;;
esac
echo '{"type":"result","subtype":"success","is_error":false,"result":"Done.","num_turns":1}'
"#;

/// The reference `<node>/<taskId>` in the output of `nh task new --detach`.
fn reference(output: &str) -> String {
    output.split_whitespace().next().unwrap().to_owned()
}

/// Waits until `nh task show` gives a line with `state`.
async fn wait_state(setup: &Setup, task: &str, state: &str) -> String {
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

fn runs(setup: &Setup, project: &str) -> Vec<String> {
    std::fs::read_to_string(setup.dir.path().join(project).join(".runs"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn tasks_survive_sleep_restarts_and_a_lost_server() {
    let setup = Setup::with(FAKE_CLAUDE, &["mac-1", "mac-2"], "log_keep = 1");
    let mut server = setup.spawn("server");
    let mut mac1 = setup.spawn_node("mac-1");
    setup.wait_for_server().await;
    setup.wait_node("mac-1", true).await;
    setup.wait_node("mac-2", false).await;

    // 1. mac-2 sleeps: the task waits in the outbox and runs once when mac-2 is back.
    let output = setup
        .run(&[
            "task",
            "new",
            "--node",
            "mac-2",
            "--project",
            "neohar",
            "--detach",
            "Write ONCE",
        ])
        .await;
    assert!(output.contains("queued"), "{output}");
    let queued = reference(&output);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let mut mac2 = setup.spawn_node("mac-2");
    wait_state(&setup, &queued, "COMPLETED").await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(
        runs(&setup, "neohar-mac-2").len(),
        1,
        "the task ran more than once"
    );

    // 2. mac-1 restarts while a task runs: the task resumes its session.
    let output = setup
        .run(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--project",
            "neohar",
            "--detach",
            "A slow task",
        ])
        .await;
    let slow = reference(&output);
    wait_state(&setup, &slow, "WORKING").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    mac1.kill().await.unwrap();
    mac1.wait().await.unwrap();
    let mut mac1 = setup.spawn_node("mac-1");
    wait_state(&setup, &slow, "COMPLETED").await;
    let lines = runs(&setup, "neohar");
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert!(lines[1].contains("--resume sess-r"), "{}", lines[1]);
    assert!(lines[1].contains("restarted"), "{}", lines[1]);

    // 3. The server loses its data. The nodes keep one event each, so the replica comes back
    //    with a full resync.
    server.kill().await.unwrap();
    server.wait().await.unwrap();
    let data = setup.dir.path().join("server-data");
    std::fs::remove_dir_all(&data).unwrap();
    std::fs::create_dir(&data).unwrap();
    let mut server = setup.spawn("server");
    setup.wait_for_server().await;
    setup.wait_node("mac-1", true).await;
    setup.wait_node("mac-2", true).await;
    let mut list = String::new();
    for _ in 0..100 {
        list = setup.run(&["task", "ls"]).await;
        if list.matches("COMPLETED").count() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(list.matches("COMPLETED").count(), 2, "{list}");
    let shown = setup.run(&["task", "show", &slow]).await;
    assert!(shown.contains("A slow task"), "{shown}");
    assert!(shown.contains("Done."), "{shown}");

    server.kill().await.unwrap();
    mac1.kill().await.unwrap();
    mac2.kill().await.unwrap();
}
