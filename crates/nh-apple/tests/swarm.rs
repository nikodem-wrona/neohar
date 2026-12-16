//! A `Swarm` against a fake app API on 127.0.0.1: it says hello, subscribes, reads the
//! nodes, hears a change, and connects again after the server closes the connection.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt as _, StreamExt as _};
use nh_apple::{Listener, Swarm, SwarmConfig, SwarmError};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

#[derive(Default)]
struct Events(Mutex<Vec<String>>);

impl Events {
    fn all(&self) -> Vec<String> {
        self.0.lock().expect("events").clone()
    }

    fn wait_for(&self, what: &str, count: usize) -> Vec<String> {
        let start = Instant::now();
        loop {
            let all = self.all();
            if all.iter().filter(|event| event.starts_with(what)).count() >= count {
                return all;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "no {what} in {all:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Listener for Events {
    fn connected(&self, server_version: String) {
        self.0
            .lock()
            .expect("events")
            .push(format!("connected {server_version}"));
    }

    fn disconnected(&self, reason: String) {
        self.0
            .lock()
            .expect("events")
            .push(format!("disconnected {reason}"));
    }

    fn changed(&self, topic: String) {
        self.0
            .lock()
            .expect("events")
            .push(format!("changed {topic}"));
    }
}

/// Serves connections: answers each call, sends one `changed` after `subscribe`, and closes
/// the first connection when it gets `nodes.list`.
async fn serve(listener: TcpListener, calls: Arc<Mutex<Vec<String>>>) {
    let mut number = 0;
    while let Ok((stream, _)) = listener.accept().await {
        number += 1;
        let mut socket = tokio_tungstenite::accept_async(stream).await.expect("ws");
        let calls = calls.clone();
        tokio::spawn(async move {
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).expect("json");
                let method = request["method"].as_str().unwrap_or("").to_owned();
                calls.lock().expect("calls").push(method.clone());
                let result = match method.as_str() {
                    "hello" => {
                        assert_eq!(request["params"]["token"], "app-token-0123456789");
                        json!({"serverVersion": "9.9.9"})
                    }
                    "subscribe" => json!("ok"),
                    "nodes.list" => json!([{
                        "node": "mac-1", "description": "MacBook", "online": true,
                        "busy": 1, "harnesses": ["claude"], "queued": 0
                    }]),
                    _ => Value::Null,
                };
                let reply = json!({"jsonrpc": "2.0", "id": request["id"], "result": result});
                socket
                    .send(Message::Text(reply.to_string().into()))
                    .await
                    .expect("send");
                if method == "subscribe" {
                    let changed = json!({"jsonrpc": "2.0", "method": "changed",
                        "params": {"topic": "tasks", "id": "", "version": 3}});
                    socket
                        .send(Message::Text(changed.to_string().into()))
                        .await
                        .expect("send");
                }
                if method == "nodes.list" && number == 1 {
                    let _ = socket.close(None).await;
                    return;
                }
            }
        });
    }
}

#[test]
fn connects_reads_hears_and_connects_again() {
    let server = tokio::runtime::Runtime::new().expect("runtime");
    let listener = server
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let calls = Arc::new(Mutex::new(Vec::new()));
    server.spawn(serve(listener, calls.clone()));

    let events = Arc::new(Events::default());
    let swarm = Swarm::new(
        SwarmConfig {
            server: format!("ws://127.0.0.1:{port}/app"),
            token: "app-token-0123456789".into(),
            app_id: "mac".into(),
        },
        events.clone(),
    )
    .expect("swarm");
    events.wait_for("changed tasks", 1);
    assert_eq!(events.all()[0], "connected 9.9.9");
    assert!(swarm.is_connected());

    let nodes = server.block_on(swarm.nodes()).expect("nodes");
    assert_eq!(nodes[0].node, "mac-1");
    assert_eq!(nodes[0].busy, 1);

    // The server closed the first connection: the swarm says so and connects again.
    let all = events.wait_for("connected", 2);
    assert!(
        all.iter().any(|event| event.starts_with("disconnected")),
        "{all:?}"
    );
    assert_eq!(
        calls
            .lock()
            .expect("calls")
            .iter()
            .filter(|c| *c == "hello")
            .count(),
        2
    );

    swarm.stop();
    assert!(matches!(
        server.block_on(swarm.nodes()),
        Err(SwarmError::NotConnected)
    ));
}

#[test]
fn no_token_says_so_and_does_not_connect() {
    let events = Arc::new(Events::default());
    let swarm = Swarm::new(
        SwarmConfig {
            server: "ws://127.0.0.1:9/app".into(),
            token: String::new(),
            app_id: "mac".into(),
        },
        events.clone(),
    )
    .expect("swarm");
    let all = events.wait_for("disconnected", 1);
    assert!(all[0].contains("No app token"), "{all:?}");
    swarm.stop();
}
