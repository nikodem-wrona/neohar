//! The node: an A2A server on one device (protocol sections 2 to 8).
//!
//! It owns its tasks. It keeps them in a local SQLite log ([`nh_store::NodeStore`]), runs them
//! through the runner, and pushes every event to the server with its `seq`. Text from the
//! harness goes through `nh-redact` before it is stored, so nothing secret leaves the device.

mod card;
pub mod config;
mod push;
mod rpc;
mod run;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use nh_a2a::ext::reason;
use nh_a2a::types::{Message, Role, TaskState, TaskStatus};
use nh_runner::Runner;
use nh_store::NodeStore;
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};

pub use config::NodeConfig;

/// The errors of a node.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] nh_store::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A harness that the node found at start.
#[derive(Clone)]
pub struct Harness {
    pub runner: Arc<dyn Runner>,
    pub version: String,
}

pub(crate) struct Inner {
    pub(crate) config: NodeConfig,
    store: Mutex<NodeStore>,
    pub(crate) harnesses: HashMap<&'static str, Harness>,
    /// The cancel switch of each task that runs now.
    pub(crate) running: Mutex<HashMap<String, watch::Sender<bool>>>,
    /// Wakes the pusher when the log has a new event.
    pub(crate) push_wake: Notify,
    pub(crate) http: reqwest::Client,
}

impl Inner {
    /// The store. A poisoned lock only means a panic in another call: the data is still good.
    pub(crate) fn store(&self) -> MutexGuard<'_, NodeStore> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn running(&self) -> MutexGuard<'_, HashMap<String, watch::Sender<bool>>> {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// A running node.
#[derive(Clone)]
pub struct Node {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness")
            .field("id", &self.runner.id())
            .field("version", &self.version)
            .finish()
    }
}

impl Node {
    /// Opens the store at `db`, finds the harnesses, and recovers the tasks of the last run.
    pub async fn open(config: NodeConfig, db: &Path) -> Result<Self, Error> {
        let store = NodeStore::open(db, &config.id)?;
        let mut harnesses = HashMap::new();
        let claude: Arc<dyn Runner> = Arc::new(nh_runner::Claude::new(&config.harnesses.claude));
        match claude.detect().await {
            Some(version) => {
                tracing::info!(%version, "found claude");
                harnesses.insert(
                    "claude",
                    Harness {
                        runner: claude,
                        version,
                    },
                );
            }
            None => tracing::warn!(
                program = %config.harnesses.claude.display(),
                "claude is not installed: the node rejects claude tasks"
            ),
        }
        let node = Self {
            inner: Arc::new(Inner {
                config,
                store: Mutex::new(store),
                harnesses,
                running: Mutex::new(HashMap::new()),
                push_wake: Notify::new(),
                http: reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(15))
                    .build()
                    .unwrap_or_default(),
            }),
        };
        node.recover()?;
        Ok(node)
    }

    /// D09 rule 6, as far as slice 1 goes: a task that was `SUBMITTED` or `WORKING` when the
    /// node stopped has no harness process now. It goes to `FAILED` with `node_restart`. The
    /// resume with "continue" comes with slice 4.
    fn recover(&self) -> Result<(), Error> {
        let mut store = self.inner.store();
        for task_id in store.tasks_in(&[TaskState::Submitted, TaskState::Working])? {
            tracing::warn!(%task_id, "the task was running when the node stopped");
            store.set_status(
                &task_id,
                failed_status(reason::NODE_RESTART, "The node stopped while the task ran."),
            )?;
        }
        Ok(())
    }

    /// The A2A routes: `POST /a2a` and `GET /.well-known/agent-card.json`.
    pub fn router(&self) -> Router {
        Router::new()
            .route("/a2a", post(rpc::handle))
            .route("/.well-known/agent-card.json", get(card_handler))
            .with_state(self.inner.clone())
    }

    /// Serves on `listener` and pushes events to the server until the task is dropped.
    pub async fn serve(self, listener: TcpListener) -> Result<(), Error> {
        let addr: SocketAddr = listener.local_addr()?;
        tracing::info!(%addr, node = %self.inner.config.id, "node listens");
        tokio::spawn(push::run(self.inner.clone()));
        axum::serve(listener, self.router()).await?;
        Ok(())
    }

    /// The last `seq` of the log.
    pub fn last_seq(&self) -> Result<u64, Error> {
        Ok(self.inner.store().last_seq()?)
    }
}

/// A status in `FAILED` or `REJECTED` with a reason and a text.
pub(crate) fn failed_status(why: &str, text: &str) -> TaskStatus {
    let state = if matches!(
        why,
        reason::BAD_PROJECT
            | reason::BAD_HARNESS
            | reason::BAD_PROFILE
            | reason::TOO_DEEP
            | reason::NO_PROMPT
    ) {
        TaskState::Rejected
    } else {
        TaskState::Failed
    };
    let mut message = Message::text(Role::Agent, text);
    message
        .metadata
        .insert(nh_a2a::ext::key::REASON.into(), why.into());
    TaskStatus {
        state,
        message: Some(message),
        timestamp: Some(nh_a2a::now()),
    }
}

/// Checks the bearer token of a request.
pub(crate) fn authorized(inner: &Inner, headers: &HeaderMap) -> bool {
    nh_a2a::bearer_matches(
        headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok()),
        &inner.config.token,
    )
}

async fn card_handler(State(inner): State<Arc<Inner>>, headers: HeaderMap) -> Response {
    if !authorized(&inner, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    axum::Json(card::public(&inner)).into_response()
}

#[cfg(test)]
mod tests;
