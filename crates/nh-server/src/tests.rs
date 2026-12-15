//! The push endpoint, with no node behind it. The whole path is in `crates/nh/tests/`.

use nh_a2a::ext::key;
use nh_a2a::types::{Metadata, StreamResponse, TaskState, TaskStatus, TaskStatusUpdateEvent};
use serde_json::json;

use crate::{Server, ServerConfig};

const NODE_TOKEN: &str = "nh_node_to_server_000";

async fn start() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let config = ServerConfig::parse(&format!(
        r#"
[[nodes]]
id = "mac-1"
url = "http://127.0.0.1:9"
token = "{NODE_TOKEN}"
call_token = "nh_server_to_node_000"
"#
    ))
    .unwrap();
    let server = Server::open(config, &dir.path().join("server.db")).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = server.router();
    tokio::spawn(async move { axum::serve(listener, router).await });
    (dir, url)
}

fn event(seq: u64) -> StreamResponse {
    let mut metadata = Metadata::new();
    metadata.insert(key::SEQ.into(), json!(seq));
    metadata.insert(key::NODE_ID.into(), json!("mac-1"));
    StreamResponse::StatusUpdate(TaskStatusUpdateEvent {
        task_id: "t1".into(),
        context_id: "c1".into(),
        status: TaskStatus {
            state: TaskState::Working,
            message: None,
            timestamp: None,
        },
        metadata,
    })
}

async fn push(url: &str, token: &str, event: &StreamResponse) -> u16 {
    reqwest::Client::new()
        .post(format!("{url}/push/mac-1"))
        .bearer_auth(token)
        .json(event)
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

#[tokio::test]
async fn push_checks_the_token_and_the_order() {
    let (_dir, url) = start().await;
    assert_eq!(push(&url, "nh_wrong_token_000000", &event(1)).await, 401);
    // seq 2 before seq 1: a gap.
    assert_eq!(push(&url, NODE_TOKEN, &event(2)).await, 409);
    assert_eq!(push(&url, NODE_TOKEN, &event(1)).await, 204);
    assert_eq!(push(&url, NODE_TOKEN, &event(2)).await, 204);
    // A repeat is fine.
    assert_eq!(push(&url, NODE_TOKEN, &event(2)).await, 204);
    // No seq: refused.
    let mut bad = event(3);
    bad.metadata_mut().remove(key::SEQ);
    assert_eq!(push(&url, NODE_TOKEN, &bad).await, 400);
}
