//! The backup of the tables that only the server has ([D09] rule 7): the registry, the outbox,
//! the delivery records of answers and the repeated requests. The server writes them to one
//! SQLite file and sends it to the node of `[backup]`, which keeps the newest seven. The replica
//! is not in it: after a restore, the server reads it again from the nodes.
//!
//! [D09]: ../../../rebuild/decisions/D09-sync-and-recovery.md

use std::sync::Arc;
use std::time::Duration;

use crate::Inner;

/// The wait before the next try after a backup that failed.
const RETRY: Duration = Duration::from_secs(3600);

pub(crate) async fn run(inner: Arc<Inner>) {
    let Some(config) = inner.config.backup.clone() else {
        return;
    };
    tokio::time::sleep(Duration::from_secs(config.delay_secs)).await;
    let every = Duration::from_secs(config.every_hours.max(1) * 3600);
    loop {
        match send(&inner, &config.node).await {
            Ok(bytes) => {
                tracing::info!(node = %config.node, bytes, "backup sent");
                tokio::time::sleep(every).await;
            }
            Err(error) => {
                tracing::warn!(node = %config.node, %error, "backup failed; trying again in 1 h");
                tokio::time::sleep(RETRY.min(every)).await;
            }
        }
    }
}

/// Writes the backup and sends it. Returns its size.
async fn send(inner: &Inner, node: &str) -> Result<usize, String> {
    let entry = inner
        .config
        .nodes
        .iter()
        .find(|entry| entry.id == node)
        .ok_or_else(|| format!("no node {node}"))?;
    inner
        .store()
        .backup_to(&inner.backup_file)
        .map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&inner.backup_file).map_err(|e| e.to_string())?;
    let size = bytes.len();
    let response = inner
        .http
        .post(format!("{}/backup/server", entry.url.trim_end_matches('/')))
        .bearer_auth(&entry.call_token)
        .header("content-type", "application/vnd.sqlite3")
        .body(bytes)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("{node} answered {}", response.status()));
    }
    let _ = std::fs::remove_file(&inner.backup_file);
    Ok(size)
}
