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

[[nodes]]
id = "pi"
url = "http://127.0.0.1:9"
token = "nh_pi_to_server_00000"
call_token = "nh_server_to_pi_00000"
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

async fn registry(
    url: &str,
    token: &str,
    method: &str,
    params: serde_json::Value,
) -> nh_a2a::rpc::Response {
    reqwest::Client::new()
        .post(format!("{url}/registry"))
        .bearer_auth(token)
        .json(&nh_a2a::rpc::Request::new(1, method, params))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test]
async fn keeps_pushed_cards_and_finds_nodes_by_tag() {
    let (_dir, url) = start().await;
    let card: nh_a2a::types::AgentCard = serde_json::from_value(json!({
        "name": "mac-1",
        "description": "Mac with Unity",
        "version": "v1",
        "capabilities": {"extendedAgentCard": true, "extensions": [
            {"uri": "urn:neohar:ext:harnesses:v1", "params": {"harnesses": [{"id": "claude", "version": "1"}]}},
            {"uri": "urn:neohar:ext:device:v1", "params": {"os": "macos", "arch": "aarch64", "cpus": 12}}
        ]},
        "skills": [{"id": "unity-build", "name": "Unity builds", "description": "", "tags": ["unity", "gpu"]}]
    }))
    .unwrap();
    let push_card = |name: &str| {
        let mut card = card.clone();
        card.name = name.into();
        let url = url.clone();
        async move {
            reqwest::Client::new()
                .post(format!("{url}/push/mac-1"))
                .bearer_auth(NODE_TOKEN)
                .json(&json!({"kind": "card", "card": card}))
                .send()
                .await
                .unwrap()
                .status()
                .as_u16()
        }
    };
    assert_eq!(
        push_card("pi").await,
        403,
        "a node pushes only its own card"
    );
    assert_eq!(push_card("mac-1").await, 204);

    let unauthorized = reqwest::Client::new()
        .post(format!("{url}/registry"))
        .bearer_auth("nh_wrong_token_000000")
        .json(&nh_a2a::rpc::Request::new(1, "registry.find", json!({})))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(unauthorized, 401);

    // Any node token may read the registry.
    let all = registry(&url, "nh_pi_to_server_00000", "registry.find", json!({}))
        .await
        .into_result()
        .unwrap();
    let all: Vec<nh_a2a::ext::NodeSummary> = serde_json::from_value(all).unwrap();
    assert_eq!(all.len(), 2);
    let mac = all.iter().find(|n| n.node == "mac-1").unwrap();
    assert!(mac.online);
    assert_eq!(mac.harnesses, ["claude"]);
    assert_eq!(mac.skills[0].tags, ["unity", "gpu"]);

    let unity = registry(
        &url,
        NODE_TOKEN,
        "registry.find",
        json!({"tags": ["UNITY"]}),
    )
    .await
    .into_result()
    .unwrap();
    assert_eq!(unity.as_array().unwrap().len(), 1);
    assert_eq!(unity[0]["node"], "mac-1");
    let none = registry(&url, NODE_TOKEN, "registry.find", json!({"tags": ["ios"]}))
        .await
        .into_result()
        .unwrap();
    assert_eq!(none, json!([]));

    let got = registry(&url, NODE_TOKEN, "registry.card", json!({"node": "mac-1"}))
        .await
        .into_result()
        .unwrap();
    assert_eq!(got["capabilities"]["extensions"][1]["params"]["cpus"], 12);
    let error = registry(&url, NODE_TOKEN, "registry.card", json!({"node": "pi"}))
        .await
        .into_result()
        .unwrap_err();
    assert_eq!(error.code, nh_a2a::ext::code::NODE_OFFLINE);
    let error = registry(&url, NODE_TOKEN, "registry.card", json!({"node": "nope"}))
        .await
        .into_result()
        .unwrap_err();
    assert_eq!(error.code, nh_a2a::ext::code::UNKNOWN_NODE);
}
