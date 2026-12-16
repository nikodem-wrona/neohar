//! The client of the app API (protocol section 11): one WebSocket to the server, JSON-RPC
//! calls, and the `changed` notifications of the subscribed topics.

mod card;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use nh_a2a::app::{
    Changed, CreateTask, Created, Delivered, Hello, ListTasks, NodeRow, Subscribe, TaskDetail,
    TaskPage, TaskRef, Welcome, method,
};
use nh_a2a::rpc;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as WsMessage;

pub use card::card_lines;

/// The errors of the client.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not connect to {url}: {source}")]
    Connect {
        url: String,
        source: Box<tokio_tungstenite::tungstenite::Error>,
    },
    #[error("the connection to the server closed")]
    Closed,
    #[error("the server said: {0}")]
    Rpc(#[from] rpc::Error),
    #[error("an answer of the server has a bad shape: {0}")]
    Json(#[from] serde_json::Error),
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<rpc::Response>>>>;

/// A connection to the server.
pub struct Client {
    out: mpsc::UnboundedSender<String>,
    pending: Pending,
    changes: Option<mpsc::UnboundedReceiver<Changed>>,
    next_id: AtomicU64,
    welcome: Welcome,
    closed: Arc<AtomicBool>,
}

impl Client {
    /// Connects to `ws://<server>:7700/app` and sends `hello`.
    pub async fn connect(url: &str, token: &str, app_id: &str) -> Result<Self, Error> {
        let (socket, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|source| Error::Connect {
                url: url.to_owned(),
                source: Box::new(source),
            })?;
        let (mut sink, mut stream) = socket.split();
        let (out, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (changes_tx, changes) = mpsc::unbounded_channel();
        let pending: Pending = Arc::default();

        tokio::spawn(async move {
            while let Some(text) = out_rx.recv().await {
                if sink.send(WsMessage::Text(text.into())).await.is_err() {
                    break;
                }
            }
            let _ = sink.close().await;
        });
        let closed = Arc::new(AtomicBool::new(false));
        let reader_closed = closed.clone();
        let reader_pending = pending.clone();
        tokio::spawn(async move {
            while let Some(Ok(frame)) = stream.next().await {
                let WsMessage::Text(text) = frame else {
                    if matches!(frame, WsMessage::Close(_)) {
                        break;
                    }
                    continue;
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                if value.get("method").and_then(Value::as_str) == Some(method::CHANGED) {
                    if let Some(params) = value.get("params")
                        && let Ok(change) = serde_json::from_value::<Changed>(params.clone())
                    {
                        let _ = changes_tx.send(change);
                    }
                    continue;
                }
                let Ok(response) = serde_json::from_value::<rpc::Response>(value) else {
                    continue;
                };
                let Some(id) = response.id.as_u64() else {
                    continue;
                };
                let waiter = reader_pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&id);
                if let Some(waiter) = waiter {
                    let _ = waiter.send(response);
                }
            }
            // The connection is gone: every waiting call ends with `Closed`.
            reader_closed.store(true, Ordering::SeqCst);
            reader_pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
        });

        let mut client = Self {
            out,
            pending,
            changes: Some(changes),
            next_id: AtomicU64::new(1),
            welcome: Welcome {
                server_version: String::new(),
            },
            closed,
        };
        client.welcome = client
            .call(
                method::HELLO,
                &Hello {
                    token: token.to_owned(),
                    app_id: app_id.to_owned(),
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                },
            )
            .await?;
        Ok(client)
    }

    /// The answer of the server to `hello`.
    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    /// Calls one method.
    pub async fn call<T: DeserializeOwned>(
        &self,
        name: &str,
        params: &impl Serialize,
    ) -> Result<T, Error> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, tx);
        if self.closed.load(Ordering::SeqCst) {
            return Err(Error::Closed);
        }
        let request = rpc::Request::new(id, name, serde_json::to_value(params)?);
        self.out
            .send(serde_json::to_string(&request)?)
            .map_err(|_| Error::Closed)?;
        let response = rx.await.map_err(|_| Error::Closed)?;
        Ok(serde_json::from_value(response.into_result()?)?)
    }

    pub async fn nodes(&self) -> Result<Vec<NodeRow>, Error> {
        self.call(method::NODES_LIST, &Value::Null).await
    }

    /// The extended card of a node, as the server has it.
    pub async fn node_card(&self, node: &str) -> Result<nh_a2a::types::AgentCard, Error> {
        self.call(
            method::NODES_CARD,
            &nh_a2a::ext::NodeCardRequest {
                node: node.to_owned(),
            },
        )
        .await
    }

    pub async fn tasks(&self, list: &ListTasks) -> Result<TaskPage, Error> {
        self.call(method::TASKS_LIST, list).await
    }

    pub async fn task(&self, node: &str, task_id: &str) -> Result<TaskDetail, Error> {
        self.call(
            method::TASKS_GET,
            &TaskRef {
                node: node.to_owned(),
                task_id: task_id.to_owned(),
                request_id: None,
            },
        )
        .await
    }

    pub async fn create(&self, create: &CreateTask) -> Result<Created, Error> {
        self.call(method::TASKS_CREATE, create).await
    }

    pub async fn cancel(&self, node: &str, task_id: &str) -> Result<Delivered, Error> {
        self.call(
            method::TASKS_CANCEL,
            &TaskRef {
                node: node.to_owned(),
                task_id: task_id.to_owned(),
                request_id: Some(nh_a2a::new_id()),
            },
        )
        .await
    }

    pub async fn answer(&self, answer: &nh_a2a::app::AnswerTask) -> Result<Delivered, Error> {
        self.call(method::TASKS_ANSWER, answer).await
    }

    pub async fn retry(&self, retry: &nh_a2a::app::RetryTask) -> Result<Delivered, Error> {
        self.call(method::TASKS_RETRY, retry).await
    }

    pub async fn subscribe(&self, topics: Vec<String>) -> Result<(), Error> {
        let _: Value = self.call(method::SUBSCRIBE, &Subscribe { topics }).await?;
        Ok(())
    }

    /// The next `changed` notification, or `None` when the connection closed (or when
    /// [`Client::take_changes`] took the notifications).
    pub async fn next_change(&mut self) -> Option<Changed> {
        match &mut self.changes {
            Some(changes) => changes.recv().await,
            None => None,
        }
    }

    /// Takes the `changed` notifications out of the client, so that one task can read them
    /// while others share the client for calls. The receiver ends when the connection closes.
    pub fn take_changes(&mut self) -> Option<mpsc::UnboundedReceiver<Changed>> {
        self.changes.take()
    }
}
