//! SQLite stores for the node and the server.
//!
//! Every change of a state table and the event that records it go in one transaction (the
//! transactional outbox, [D09](../../rebuild/decisions/D09-sync-and-recovery.md) rule 2). The
//! stores are blocking: callers hold them behind a mutex and keep each call short.

pub mod node;
pub mod server;

use std::path::Path;

use rusqlite::Connection;

pub use node::{AnswerResult, Child, ChildState, InboxMessage, NewTask, NodeStore, StoredTask};
pub use server::{Applied, ChildResult, NodeRecord, OutboxRow, ServerStore};

/// The errors of a store.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("no task {0}")]
    NoTask(String),
    #[error("could not make the folder of the database: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Opens a database file with WAL and a busy timeout, and makes its folder.
fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(conn)
}
