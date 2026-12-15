//! `POST /backup/server`: the node of `[backup]` in `server.toml` keeps the backups of the
//! server, the newest seven, as `backups/server-<time>.db` next to its own database.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};

use crate::{Inner, authorized};

/// The largest backup that the node takes.
pub(crate) const MAX_SIZE: usize = 512 * 1024 * 1024;

/// How many backups the node keeps.
const KEEP: usize = 7;

pub(crate) async fn receive(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    if !authorized(&inner, &headers) {
        return StatusCode::UNAUTHORIZED;
    }
    // An SQLite file starts with this text.
    if !body.starts_with(b"SQLite format 3\0") {
        return StatusCode::BAD_REQUEST;
    }
    match store(&inner.backups, &body) {
        Ok(path) => {
            tracing::info!(path = %path.display(), bytes = body.len(), "stored a backup of the server");
            StatusCode::NO_CONTENT
        }
        Err(error) => {
            tracing::error!(%error, "could not store a backup of the server");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

fn store(dir: &std::path::Path, body: &[u8]) -> std::io::Result<std::path::PathBuf> {
    std::fs::create_dir_all(dir)?;
    let name = format!(
        "server-{}.db",
        jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ")
    );
    let path = dir.join(name);
    let partial = path.with_extension("part");
    std::fs::write(&partial, body)?;
    std::fs::rename(&partial, &path)?;
    let mut backups: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("server-") && name.ends_with(".db"))
        })
        .collect();
    backups.sort();
    let extra = backups.len().saturating_sub(KEEP);
    for old in backups.into_iter().take(extra) {
        std::fs::remove_file(old)?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_the_newest_seven() {
        let dir = tempfile::tempdir().unwrap();
        for day in 1..=9 {
            std::fs::write(
                dir.path().join(format!("server-202612{day:02}T030000Z.db")),
                b"x",
            )
            .unwrap();
        }
        super::store(dir.path(), b"SQLite format 3\0").unwrap();
        let mut names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), 7);
        assert_eq!(names[0], "server-20261204T030000Z.db");
    }
}
