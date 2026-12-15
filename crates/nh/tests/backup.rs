//! The backup of slice 5: the server sends its own tables to `mac-1`; after the server loses
//! its data, `nh server restore` puts the backup back and the tasks come back from the node.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::Setup;

const FAKE_CLAUDE: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.0 (Claude Code)"; exit 0; fi
cat > /dev/null
echo '{"type":"system","subtype":"init","session_id":"sess-b"}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"Backed up.","num_turns":1}'
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_brings_the_server_back() {
    let setup = Setup::new(FAKE_CLAUDE);
    setup.append_server("[backup]\nnode = \"mac-1\"\ndelay_secs = 1\n");
    let mut server = setup.spawn("server");
    let mut node = setup.spawn("node");
    setup.wait_for_server().await;
    setup.wait_online().await;
    let status = setup
        .nh(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--project",
            "neohar",
            "Back up",
        ])
        .output()
        .await
        .unwrap();
    assert!(status.status.success());

    // The first backup comes 1 s after the start of the server.
    let backups = setup.dir.path().join("node-data/backups");
    let mut file = None;
    for _ in 0..100 {
        file = std::fs::read_dir(&backups)
            .ok()
            .and_then(|mut dir| dir.next())
            .map(|entry| entry.unwrap().path());
        if file.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let file = file.expect("no backup on mac-1");
    let name = file.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("server-") && name.ends_with(".db"),
        "{name}"
    );

    // The server dies; its database is broken. A restore needs --force.
    server.kill().await.unwrap();
    server.wait().await.unwrap();
    let db = setup.dir.path().join("server-data/server.db");
    std::fs::write(&db, b"broken").unwrap();
    let file = file.to_str().unwrap();
    let refused = setup
        .nh(&["server", "restore", file])
        .output()
        .await
        .unwrap();
    assert!(!refused.status.success());
    let restored = setup
        .nh(&["server", "restore", "--force", file])
        .output()
        .await
        .unwrap();
    assert!(
        restored.status.success(),
        "{}",
        String::from_utf8_lossy(&restored.stderr)
    );

    let mut server = setup.spawn("server");
    setup.wait_for_server().await;
    setup.wait_online().await;
    let mut list = String::new();
    for _ in 0..100 {
        list = setup.run(&["task", "ls"]).await;
        if list.contains("COMPLETED") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(
        list.contains("COMPLETED") && list.contains("Back up"),
        "{list}"
    );

    server.kill().await.unwrap();
    node.kill().await.unwrap();
}
