//! The run of one task: `SUBMITTED` -> `WORKING` (with progress) -> `COMPLETED`, `FAILED` or
//! `CANCELED` (protocol section 4).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nh_a2a::ext::reason;
use nh_a2a::types::{Artifact, Message, Metadata, Part, Role, TaskState, TaskStatus};
use nh_runner::{Outcome, RunEvent, RunRequest, Snapshot};
use serde_json::json;
use tokio::sync::{mpsc, watch};

use crate::{Inner, failed_status};

/// The shortest time between two progress events of one task (protocol section 4).
const PROGRESS_EVERY: Duration = Duration::from_secs(5);

/// Starts the run of a task in the background.
pub(crate) fn start(inner: Arc<Inner>, task_id: String) {
    let (cancel_tx, cancel) = watch::channel(false);
    inner.running().insert(task_id.clone(), cancel_tx);
    tokio::spawn(async move {
        if let Err(error) = run(&inner, &task_id, cancel).await {
            tracing::error!(%task_id, %error, "the run of the task failed");
            let status = failed_status(reason::HARNESS_ERROR, &redact(&error.to_string()));
            if inner.store().set_status(&task_id, status).is_ok() {
                inner.push_wake.notify_one();
            }
        }
        inner.running().remove(&task_id);
    });
}

fn redact(text: &str) -> String {
    nh_redact::redact(text).into_owned()
}

fn status(state: TaskState, text: Option<&str>) -> TaskStatus {
    TaskStatus {
        state,
        message: text.map(|text| Message::text(Role::Agent, redact(text))),
        timestamp: Some(nh_a2a::now()),
    }
}

async fn run(
    inner: &Arc<Inner>,
    task_id: &str,
    cancel: watch::Receiver<bool>,
) -> Result<(), nh_store::Error> {
    let stored = inner
        .store()
        .task(task_id)?
        .ok_or_else(|| nh_store::Error::NoTask(task_id.to_owned()))?;
    let Some(harness) = inner.harnesses.get(stored.info.harness.as_str()).cloned() else {
        inner.store().set_status(
            task_id,
            failed_status(reason::HARNESS_ERROR, "The harness is gone."),
        )?;
        inner.push_wake.notify_one();
        return Ok(());
    };
    let folder = PathBuf::from(stored.folder.clone().unwrap_or_default());

    inner
        .store()
        .set_status(task_id, status(TaskState::Working, None))?;
    inner.push_wake.notify_one();

    let before = Snapshot::take(&folder).await;
    let (events_tx, mut events) = mpsc::unbounded_channel();
    let request = RunRequest {
        task_id: task_id.to_owned(),
        prompt: stored.info.prompt.clone(),
        folder: folder.clone(),
        profile: stored.info.profile.clone(),
        resume: stored.session_id.clone(),
    };
    let runner = harness.runner.clone();
    let mut handle = tokio::spawn(async move { runner.run(request, events_tx, cancel).await });

    let mut last_progress: Option<Instant> = None;
    let outcome = loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(RunEvent::Session(session)) => inner.store().set_session(task_id, &session)?,
                Some(RunEvent::Progress(text)) => {
                    let now = Instant::now();
                    if last_progress.is_none_or(|last| now.duration_since(last) >= PROGRESS_EVERY) {
                        last_progress = Some(now);
                        inner.store().set_status(task_id, status(TaskState::Working, Some(&text)))?;
                        inner.push_wake.notify_one();
                    }
                }
                None => {}
            },
            outcome = &mut handle => break outcome.unwrap_or_else(|error| Outcome::Failed {
                message: format!("the runner stopped: {error}"),
                session_id: None,
            }),
        }
    };
    // Events that came after the last select: only the session id matters now.
    while let Ok(event) = events.try_recv() {
        if let RunEvent::Session(session) = event {
            inner.store().set_session(task_id, &session)?;
        }
    }

    match outcome {
        Outcome::Done(done) => {
            if let Some(session) = &done.session_id {
                inner.store().set_session(task_id, session)?;
            }
            let changed = Snapshot::take(&folder).await.changes_since(&before);
            let artifact = Artifact {
                artifact_id: nh_a2a::new_id(),
                name: Some("result".into()),
                description: None,
                parts: vec![
                    Part::text(redact(&done.summary)),
                    Part::data(json!({
                        "changedFiles": changed,
                        "harness": harness.runner.id(),
                        "usage": done.usage,
                        "turns": done.turns,
                    })),
                ],
                metadata: Metadata::new(),
            };
            let mut store = inner.store();
            store.add_artifact(task_id, artifact)?;
            store.set_status(task_id, status(TaskState::Completed, None))?;
            tracing::info!(%task_id, files = changed.len(), "task completed");
        }
        Outcome::Failed { message, .. } => {
            tracing::warn!(%task_id, %message, "task failed");
            inner.store().set_status(
                task_id,
                failed_status(reason::HARNESS_ERROR, &redact(&message)),
            )?;
        }
        Outcome::Canceled => {
            tracing::info!(%task_id, "task canceled");
            inner.store().set_status(
                task_id,
                status(TaskState::Canceled, Some("Canceled by a person.")),
            )?;
        }
    }
    inner.push_wake.notify_one();
    Ok(())
}
