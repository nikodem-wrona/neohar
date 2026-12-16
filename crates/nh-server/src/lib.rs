//! The server: the registry of nodes, the replica of every task, the outbox for nodes that
//! sleep, and the app API (protocol sections 2, 8 and 11). It never runs an agent.
//!
//! - [`sync`]: the push endpoint, the catch-up with `neohar/GetEvents`, liveness, the outbox.
//! - [`app`]: the WebSocket of the app API.

mod app;
mod backup;
pub mod config;
mod registry;
mod sync;

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Router;
use axum::routing::{any, post};
use nh_a2a::app::Changed;
use nh_store::ServerStore;
use tokio::net::TcpListener;
use tokio::sync::{Notify, broadcast};

pub use config::ServerConfig;

/// The errors of the server.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] nh_store::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub(crate) struct Inner {
    pub(crate) config: ServerConfig,
    store: Mutex<ServerStore>,
    pub(crate) http: reqwest::Client,
    /// The `changed` notifications for the app connections.
    pub(crate) changes: broadcast::Sender<Changed>,
    /// Wakes the outbox worker.
    pub(crate) outbox_wake: Notify,
    /// The nodes with a catch-up that runs now.
    pub(crate) pulling: Mutex<HashSet<String>>,
    /// The outbox rows that are on their way now.
    pub(crate) sending: Mutex<HashSet<i64>>,
    /// A counter for the version of `nodes` changes.
    pub(crate) node_version: std::sync::atomic::AtomicU64,
    /// The file that a backup is written to before it goes to its node.
    pub(crate) backup_file: std::path::PathBuf,
}

impl Inner {
    pub(crate) fn store(&self) -> MutexGuard<'_, ServerStore> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Tells the app connections that something changed.
    pub(crate) fn changed(&self, topic: &str, id: &str, version: u64) {
        let _ = self.changes.send(Changed {
            topic: topic.to_owned(),
            id: id.to_owned(),
            version,
        });
    }

    pub(crate) fn nodes_changed(&self, node: &str) {
        let version = self
            .node_version
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        self.changed(nh_a2a::app::topic::NODES, node, version);
    }
}

/// A running server.
#[derive(Clone)]
pub struct Server {
    inner: Arc<Inner>,
}

impl Server {
    /// Opens the store at `db` and puts the nodes of the config in the registry.
    pub fn open(config: ServerConfig, db: &Path) -> Result<Self, Error> {
        let store = ServerStore::open(db)?;
        for node in &config.nodes {
            store.upsert_node(&node.id, node.url.trim_end_matches('/'))?;
        }
        let (changes, _) = broadcast::channel(1024);
        Ok(Self {
            inner: Arc::new(Inner {
                config,
                store: Mutex::new(store),
                http: reqwest::Client::builder()
                    .connect_timeout(Duration::from_secs(3))
                    .timeout(Duration::from_secs(45))
                    .build()
                    .unwrap_or_default(),
                changes,
                outbox_wake: Notify::new(),
                pulling: Mutex::new(HashSet::new()),
                sending: Mutex::new(HashSet::new()),
                node_version: std::sync::atomic::AtomicU64::new(0),
                backup_file: db.with_file_name("server-backup.db"),
            }),
        })
    }

    pub fn router(&self) -> Router {
        Router::new()
            .route("/push/{node}", post(sync::push))
            .route("/registry", post(registry::handle))
            .route("/app", any(app::upgrade))
            .with_state(self.inner.clone())
    }

    /// Serves on `listener`, and runs liveness, the catch-up at start and the outbox.
    pub async fn serve(self, listener: TcpListener) -> Result<(), Error> {
        tracing::info!(addr = %listener.local_addr()?, "server listens");
        tokio::spawn(sync::liveness(self.inner.clone()));
        tokio::spawn(sync::outbox(self.inner.clone()));
        if self.inner.config.backup.is_some() {
            tokio::spawn(backup::run(self.inner.clone()));
        }
        axum::serve(listener, self.router()).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
