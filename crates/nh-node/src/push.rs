//! The push of every event to the server, in order of `seq` (protocol section 8).
//!
//! An event stays `pushed = 0` until the server answers 2xx. Any other answer, or no answer,
//! leaves it for the next try, with a back-off from 1 s to 30 s. The server also pulls with
//! `neohar/GetEvents`, so a push that never arrives is not a lost event.

use std::sync::Arc;
use std::time::Duration;

use crate::Inner;

const BATCH: u32 = 100;
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
/// Even with no new event, look again after this time.
const IDLE: Duration = Duration::from_secs(30);

pub(crate) async fn run(inner: Arc<Inner>) {
    let url = format!(
        "{}/push/{}",
        inner.config.server.url.trim_end_matches('/'),
        inner.config.id
    );
    let mut backoff = BACKOFF_MIN;
    loop {
        match push_some(&inner, &url).await {
            Ok(true) => {
                backoff = BACKOFF_MIN;
                continue;
            }
            Ok(false) => {
                backoff = BACKOFF_MIN;
                let _ = tokio::time::timeout(IDLE, inner.push_wake.notified()).await;
            }
            Err(error) => {
                tracing::debug!(%error, retry_in = ?backoff, "push to the server failed");
                let _ = tokio::time::timeout(backoff, inner.push_wake.notified()).await;
                backoff = (backoff * 2).min(BACKOFF_MAX);
            }
        }
    }
}

/// Pushes one batch. `Ok(true)` when it pushed something.
async fn push_some(inner: &Inner, url: &str) -> Result<bool, String> {
    let events = inner.store().unpushed(BATCH).map_err(|e| e.to_string())?;
    if events.is_empty() {
        return Ok(false);
    }
    let mut pushed = false;
    for event in events {
        let response = inner
            .http
            .post(url)
            .bearer_auth(&inner.config.server.token)
            .json(&event.event)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(format!("the server answered {}", response.status()));
        }
        inner
            .store()
            .mark_pushed(event.seq)
            .map_err(|e| e.to_string())?;
        // The fast path to the node of a parent task, when the task is a delegation.
        let _ = inner.forward.send(event);
        pushed = true;
    }
    if pushed {
        let deleted = inner
            .store()
            .trim(inner.config.log_keep)
            .map_err(|e| e.to_string())?;
        if deleted > 0 {
            tracing::debug!(deleted, "trimmed the event log");
        }
    }
    Ok(true)
}

/// How often the node detects its tools and hardware again.
const REDETECT: Duration = Duration::from_secs(3600);
/// How often the node checks that the server has its card.
const CARD_CHECK: Duration = Duration::from_secs(30);

/// Detects the tools and the hardware, and pushes the extended card to the server when its
/// version changes (protocol section 8, "Card push"). The server also reads the card in its
/// liveness check, so a push that fails is tried again but is not needed.
pub(crate) async fn cards(inner: Arc<Inner>) {
    let url = format!(
        "{}/push/{}",
        inner.config.server.url.trim_end_matches('/'),
        inner.config.id
    );
    let mut detected_at: Option<tokio::time::Instant> = None;
    loop {
        if detected_at.is_none_or(|at| at.elapsed() >= REDETECT) {
            let found = crate::detect::detect(&inner.config.tools.extra).await;
            tracing::debug!(
                tools = found.tools.len(),
                "detected the tools of the device"
            );
            *inner.detected() = found;
            detected_at = Some(tokio::time::Instant::now());
        }
        let card = crate::card::extended(&inner);
        let pushed = inner
            .pushed_card
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if pushed != card.version {
            let version = card.version.clone();
            let body = nh_a2a::ext::CardPush {
                kind: "card".into(),
                card,
            };
            let sent = inner
                .http
                .post(&url)
                .bearer_auth(&inner.config.server.token)
                .json(&body)
                .send()
                .await;
            match sent {
                Ok(response) if response.status().is_success() => {
                    tracing::info!(%version, "pushed the card");
                    *inner
                        .pushed_card
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = version;
                }
                Ok(response) => {
                    tracing::debug!(status = %response.status(), "the server refused the card");
                }
                Err(error) => tracing::debug!(%error, "could not push the card"),
            }
        }
        tokio::time::sleep(CARD_CHECK).await;
    }
}
