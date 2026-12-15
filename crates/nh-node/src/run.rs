//! The run of one turn of a task: `SUBMITTED` or `INPUT_REQUIRED` or `FAILED` -> `WORKING`
//! (with progress) -> `COMPLETED`, `INPUT_REQUIRED` (a question), `FAILED` or `CANCELED`
//! (protocol sections 4 and 6).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nh_a2a::ext::{profile, reason};
use nh_a2a::types::{Artifact, Message, Metadata, Part, Role, TaskState, TaskStatus};
use nh_runner::{McpServer, Outcome, RunEvent, RunRequest, Snapshot};
use serde_json::json;
use tokio::sync::{mpsc, watch};

use crate::{Inner, failed_status};

/// The shortest time between two progress events of one task (protocol section 4).
pub(crate) const PROGRESS_EVERY: Duration = Duration::from_secs(5);

/// The node tools that every agent gets.
pub(crate) const TOOLS: &[&str] = &["report_progress", "ask_question"];

/// What one turn runs.
pub(crate) struct Turn {
    pub(crate) prompt: String,
    /// Resume the harness session of the task.
    pub(crate) resume: bool,
}

/// Starts a turn of a task in the background. Returns `false` when a turn of the task runs
/// already.
pub(crate) fn start(inner: Arc<Inner>, task_id: String, turn: Turn) -> bool {
    let (cancel_tx, cancel) = watch::channel(false);
    {
        let mut running = inner.running();
        if running.contains_key(&task_id) {
            return false;
        }
        running.insert(task_id.clone(), cancel_tx);
    }
    tokio::spawn(async move {
        if let Err(error) = run(&inner, &task_id, turn, cancel).await {
            tracing::error!(%task_id, %error, "the run of the task failed");
            let status = failed_status(reason::HARNESS_ERROR, &redact(&error.to_string()));
            if inner.store().set_status(&task_id, status).is_ok() {
                inner.push_wake.notify_one();
            }
        }
        inner.tokens().remove(&task_id);
        inner.running().remove(&task_id);
    });
    true
}

pub(crate) fn redact(text: &str) -> String {
    nh_redact::redact(text).into_owned()
}

pub(crate) fn status(state: TaskState, text: Option<&str>) -> TaskStatus {
    TaskStatus {
        state,
        message: text.map(|text| Message::text(Role::Agent, redact(text))),
        timestamp: Some(nh_a2a::now()),
    }
}

/// Sets the status only while the task is `WORKING`: after a question or a cancel, a late
/// event of the run must not change the task.
pub(crate) fn while_working(
    inner: &Inner,
    task_id: &str,
    status: TaskStatus,
) -> Result<bool, nh_store::Error> {
    let done = inner
        .store()
        .set_status_if(task_id, &[TaskState::Working], status)?
        .is_some();
    if done {
        inner.push_wake.notify_one();
    }
    Ok(done)
}

/// The tools of the node for one task, when the node can give them.
fn mcp_for(inner: &Inner, task_id: &str) -> Option<McpServer> {
    let command = inner.mcp_command.get()?.clone();
    let url = inner.local_url.get()?.clone();
    let token = format!("{}{}", nh_a2a::new_id(), nh_a2a::new_id()).replace('-', "");
    inner.tokens().insert(task_id.to_owned(), token.clone());
    Some(McpServer {
        command,
        args: vec!["mcp".into(), "--task".into(), task_id.to_owned()],
        env: vec![
            ("NEOHAR_LOCAL_URL".into(), url),
            ("NEOHAR_TASK_TOKEN".into(), token),
        ],
        tools: TOOLS.iter().map(|tool| (*tool).to_owned()).collect(),
    })
}

async fn run(
    inner: &Arc<Inner>,
    task_id: &str,
    turn: Turn,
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
    let resume = if turn.resume {
        match &stored.session_id {
            Some(session) => Some(session.clone()),
            None => {
                inner.store().set_status(
                    task_id,
                    failed_status(
                        reason::NO_SESSION,
                        "The harness session of the task is gone.",
                    ),
                )?;
                inner.push_wake.notify_one();
                return Ok(());
            }
        }
    } else {
        None
    };
    let folder = PathBuf::from(stored.folder.clone().unwrap_or_default());
    // A read-only task with no project may read every project.
    let extra_dirs = if stored.info.profile == profile::READ_ONLY && stored.info.project.is_none() {
        inner
            .config
            .projects
            .iter()
            .map(|project| project.path.clone())
            .collect()
    } else {
        Vec::new()
    };

    inner
        .store()
        .set_status(task_id, status(TaskState::Working, None))?;
    inner.push_wake.notify_one();

    let before = Snapshot::take(&folder).await;
    let (events_tx, mut events) = mpsc::unbounded_channel();
    let request = RunRequest {
        task_id: task_id.to_owned(),
        prompt: turn.prompt,
        folder: folder.clone(),
        profile: stored.info.profile.clone(),
        resume,
        extra_dirs,
        mcp: mcp_for(inner, task_id),
    };
    let runner = harness.runner.clone();
    let mut handle = tokio::spawn(async move { runner.run(request, events_tx, cancel).await });

    let outcome = loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(RunEvent::Session(session)) => inner.store().set_session(task_id, &session)?,
                Some(RunEvent::Progress(text)) if inner.progress_due(task_id) => {
                    while_working(inner, task_id, status(TaskState::Working, Some(&text)))?;
                }
                Some(RunEvent::Progress(_)) | None => {}
            },
            outcome = &mut handle => break outcome.unwrap_or_else(|error| Outcome::Failed {
                message: format!("the runner stopped: {error}"),
                session_id: None,
            }),
        }
    };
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
            let state = inner.store().task(task_id)?.map(|t| t.task.status.state);
            if state != Some(TaskState::Working) {
                // The agent asked a question and ended its turn: the task waits for a person.
                tracing::info!(%task_id, ?state, "turn ended");
                return Ok(());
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
        Outcome::Failed {
            message,
            session_id,
        } => {
            if let Some(session) = &session_id {
                inner.store().set_session(task_id, session)?;
            }
            tracing::warn!(%task_id, %message, "task failed");
            while_working(
                inner,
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
