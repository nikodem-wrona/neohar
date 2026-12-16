//! The node: an A2A server on one device (protocol sections 2 to 8).
//!
//! It owns its tasks. It keeps them in a local SQLite log ([`nh_store::NodeStore`]), runs them
//! through the runner, and pushes every event to the server with its `seq`. Text from the
//! harness goes through `nh-redact` before it is stored, so nothing secret leaves the device.

mod awake;
mod backup;
mod card;
pub mod config;
mod delegate;
mod detect;
mod local;
pub mod mcp;
mod permission;
mod push;
mod rpc;
mod run;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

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
    /// The program of `nh mcp`; without it, agents get no node tools.
    pub(crate) mcp_command: OnceLock<PathBuf>,
    /// `http://127.0.0.1:<port>`: the local listener of the node tools.
    pub(crate) local_url: OnceLock<String>,
    /// The token of the node tools of each task that runs now.
    pub(crate) task_tokens: Mutex<HashMap<String, String>>,
    /// The time of the last progress event of each task.
    pub(crate) last_progress: Mutex<HashMap<String, std::time::Instant>>,
    /// The harnesses at their usage limit, and until when.
    pub(crate) limits: Mutex<HashMap<String, jiff::Timestamp>>,
    /// The sleep assertion while a task runs.
    pub(crate) awake: Mutex<Option<awake::Awake>>,
    /// The folder of the server backups that this node keeps.
    pub(crate) backups: PathBuf,
    /// The tools and the hardware that detection found.
    pub(crate) detected: Mutex<detect::Detected>,
    /// The version of the card that the server has; empty until a push succeeds.
    pub(crate) pushed_card: Mutex<String>,
    /// The last answers of the registry of the server, by request, for when it is down.
    pub(crate) registry_cache: Mutex<HashMap<String, serde_json::Value>>,
    /// The pushed events, for the fast path to the node of a parent task.
    pub(crate) forward: tokio::sync::mpsc::UnboundedSender<nh_a2a::ext::LoggedEvent>,
    /// The agents that wait for the answer to a permission request now, by question id.
    pub(crate) permission_waiters: Mutex<HashMap<String, tokio::sync::oneshot::Sender<String>>>,
    forward_rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<nh_a2a::ext::LoggedEvent>>>,
}

impl Inner {
    /// The store. A poisoned lock only means a panic in another call: the data is still good.
    pub(crate) fn store(&self) -> MutexGuard<'_, NodeStore> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn tokens(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.task_tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether a progress event of the task may go out now (at most one every 5 s), and
    /// records it when it may.
    pub(crate) fn progress_due(&self, task_id: &str) -> bool {
        let mut last = self
            .last_progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        let due = last
            .get(task_id)
            .is_none_or(|at| now.duration_since(*at) >= run::PROGRESS_EVERY);
        if due {
            last.insert(task_id.to_owned(), now);
        }
        due
    }

    pub(crate) fn waiters(
        &self,
    ) -> MutexGuard<'_, HashMap<String, tokio::sync::oneshot::Sender<String>>> {
        self.permission_waiters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn running(&self) -> MutexGuard<'_, HashMap<String, watch::Sender<bool>>> {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn detected(&self) -> MutexGuard<'_, detect::Detected> {
        self.detected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn limits(&self) -> MutexGuard<'_, HashMap<String, jiff::Timestamp>> {
        self.limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The harness for `harness: any`: the first installed one in [`HARNESS_ORDER`] that is
    /// not at its usage limit; else the first installed one.
    pub(crate) fn any_harness(&self) -> Option<&'static str> {
        let now = jiff::Timestamp::now();
        let limits = self.limits();
        let installed = || {
            HARNESS_ORDER
                .iter()
                .copied()
                .filter(|id| self.harnesses.contains_key(id))
        };
        installed()
            .find(|id| limits.get(*id).is_none_or(|until| *until <= now))
            .or_else(|| installed().next())
    }

    /// Keeps the device awake while a task runs (see [`awake`]).
    pub(crate) fn update_awake(&self) {
        let busy = !self.running().is_empty();
        let mut awake = self
            .awake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match (busy, awake.is_some()) {
            (true, false) => *awake = awake::Awake::start(),
            (false, true) => *awake = None,
            _ => {}
        }
    }
}

/// The harnesses that the node knows, in the order of choice for `harness: any`.
pub(crate) const HARNESS_ORDER: &[&str] = &["claude", "codex", "gemini"];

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
        let runners: [(Arc<dyn Runner>, &Path); 3] = [
            (
                Arc::new(nh_runner::Claude::new(&config.harnesses.claude)),
                &config.harnesses.claude,
            ),
            (
                Arc::new(nh_runner::Codex::new(&config.harnesses.codex)),
                &config.harnesses.codex,
            ),
            (
                Arc::new(nh_runner::Gemini::new(
                    &config.harnesses.gemini,
                    config.harnesses.gemini_mcp,
                )),
                &config.harnesses.gemini,
            ),
        ];
        for (runner, program) in runners {
            let id = runner.id();
            match runner.detect().await {
                Some(version) => {
                    tracing::info!(harness = id, %version, "found a harness");
                    harnesses.insert(id, Harness { runner, version });
                }
                None => tracing::info!(
                    harness = id,
                    program = %program.display(),
                    "the harness is not installed: the node rejects its tasks"
                ),
            }
        }
        let (forward, forward_rx) = tokio::sync::mpsc::unbounded_channel();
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
                mcp_command: OnceLock::new(),
                local_url: OnceLock::new(),
                task_tokens: Mutex::new(HashMap::new()),
                last_progress: Mutex::new(HashMap::new()),
                limits: Mutex::new(HashMap::new()),
                awake: Mutex::new(None),
                backups: db.with_file_name("backups"),
                detected: Mutex::new(detect::Detected {
                    tools: Vec::new(),
                    device: detect::basic_device(),
                }),
                pushed_card: Mutex::new(String::new()),
                registry_cache: Mutex::new(HashMap::new()),
                forward,
                permission_waiters: Mutex::new(HashMap::new()),
                forward_rx: Mutex::new(Some(forward_rx)),
            }),
        };
        Ok(node)
    }

    /// The A2A routes: `POST /a2a` and `GET /.well-known/agent-card.json`.
    pub fn router(&self) -> Router {
        Router::new()
            .route("/a2a", post(rpc::handle))
            .route("/push", post(delegate::push))
            .route("/.well-known/agent-card.json", get(card_handler))
            .route(
                "/backup/server",
                post(backup::receive).layer(axum::extract::DefaultBodyLimit::max(backup::MAX_SIZE)),
            )
            .with_state(self.inner.clone())
    }

    /// Serves on `listener` and pushes events to the server until the task is dropped.
    /// Gives agents the node tools through `<program> mcp --task <taskId>`. The `nh` binary
    /// gives its own path.
    pub fn set_mcp_command(&self, program: PathBuf) {
        let _ = self.inner.mcp_command.set(program);
    }

    pub async fn serve(self, listener: TcpListener) -> Result<(), Error> {
        let addr: SocketAddr = listener.local_addr()?;
        tracing::info!(%addr, node = %self.inner.config.id, "node listens");
        // The node tools listen on 127.0.0.1 only, with a token for each task.
        let local = TcpListener::bind("127.0.0.1:0").await?;
        let _ = self
            .inner
            .local_url
            .set(format!("http://{}", local.local_addr()?));
        let local_router = local::router(self.inner.clone());
        tokio::spawn(async move {
            if let Err(error) = axum::serve(local, local_router).await {
                tracing::error!(%error, "the listener of the node tools stopped");
            }
        });
        tokio::spawn(push::run(self.inner.clone()));
        tokio::spawn(push::cards(self.inner.clone()));
        let forward_rx = self
            .inner
            .forward_rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(events) = forward_rx {
            tokio::spawn(delegate::forward(self.inner.clone(), events));
        }
        run::recover(&self.inner)?;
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
