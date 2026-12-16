//! The run of one turn of a task: `SUBMITTED` or `INPUT_REQUIRED` or `FAILED` -> `WORKING`
//! (with progress) -> `COMPLETED`, `INPUT_REQUIRED` (a question), `FAILED` or `CANCELED`
//! (protocol sections 4 and 6).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nh_a2a::ext::{key, profile, reason};
use nh_a2a::types::{Artifact, Message, Metadata, Part, Role, TaskState, TaskStatus};
use nh_runner::{McpServer, Outcome, RunEvent, RunRequest, Snapshot};
use serde_json::json;
use tokio::sync::{mpsc, watch};

use crate::{Inner, failed_status};

/// The shortest time between two progress events of one task (protocol section 4).
pub(crate) const PROGRESS_EVERY: Duration = Duration::from_secs(5);

/// The node tools that every agent gets.
pub(crate) const TOOLS: &[&str] = &[
    "report_progress",
    "ask_question",
    "find_nodes",
    "get_node_card",
    "delegate_task",
    "ask_node",
    "send_message",
];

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
    inner.update_awake();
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
        inner.update_awake();
        // A child result that came during the turn resumes the task now.
        crate::delegate::resume_if_ready(&inner, &task_id);
    });
    true
}

/// The prompt of a task that resumes after its node restarted (D09 rule 6).
pub(crate) const AFTER_RESTART: &str =
    "The node of this task restarted while you worked. Continue the task where you stopped.";

/// The prompt of a task that resumes after a usage limit.
pub(crate) const AFTER_LIMIT: &str = "continue";

/// The wait after a usage limit when the harness did not say until when.
const LIMIT_WAIT: jiff::SignedDuration = jiff::SignedDuration::from_mins(30);

/// The longest wait after a usage limit: then the node tries again.
const LIMIT_WAIT_MAX: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// D09 rule 6, on start: a `SUBMITTED` task starts; a `WORKING` task resumes its session with
/// a "continue" prompt, or goes to `FAILED` / `node_restart` when it has no session; a task at
/// a usage limit waits for its time. `INPUT_REQUIRED` stays.
pub(crate) fn recover(inner: &Arc<Inner>) -> Result<(), nh_store::Error> {
    // A result of a delegation that came before the stop resumes its parent now.
    let waiting = inner.store().tasks_in(&[TaskState::InputRequired])?;
    for task_id in waiting {
        crate::delegate::resume_if_ready(inner, &task_id);
    }
    let ids = inner
        .store()
        .tasks_in(&[TaskState::Submitted, TaskState::Working])?;
    for task_id in ids {
        let Some(stored) = inner.store().task(&task_id)? else {
            continue;
        };
        if let Some(until) = limit_until(&stored.task.status) {
            tracing::info!(%task_id, %until, "the task waits for the end of a usage limit");
            schedule(inner.clone(), task_id, until);
            continue;
        }
        if stored.task.status.state == TaskState::Submitted {
            tracing::info!(%task_id, "the task starts after the restart of the node");
            start(
                inner.clone(),
                task_id,
                Turn {
                    prompt: stored.info.prompt,
                    resume: false,
                },
            );
        } else if stored.session_id.is_some() {
            tracing::info!(%task_id, "the task resumes after the restart of the node");
            start(
                inner.clone(),
                task_id,
                Turn {
                    prompt: AFTER_RESTART.into(),
                    resume: true,
                },
            );
        } else {
            tracing::warn!(%task_id, "the task ran with no session when the node stopped");
            inner.store().set_status(
                &task_id,
                failed_status(reason::NODE_RESTART, "The node stopped while the task ran."),
            )?;
            inner.push_wake.notify_one();
        }
    }
    Ok(())
}

/// The end of the usage limit of a status in `WORKING` / `usage_limit`.
fn limit_until(status: &TaskStatus) -> Option<jiff::Timestamp> {
    let message = status.message.as_ref()?;
    if status.state != TaskState::Working
        || message.meta_str(key::REASON) != Some(reason::USAGE_LIMIT)
    {
        return None;
    }
    Some(
        message
            .meta_str(key::UNTIL)
            .and_then(|until| until.parse().ok())
            .unwrap_or_else(jiff::Timestamp::now),
    )
}

/// Resumes a task at `until`, if it still waits for the end of a usage limit then.
fn schedule(inner: Arc<Inner>, task_id: String, until: jiff::Timestamp) {
    tokio::spawn(async move {
        let wait = until.duration_since(jiff::Timestamp::now());
        if let Ok(wait) = Duration::try_from(wait) {
            tokio::time::sleep(wait).await;
        }
        // The turn that hit the limit can still be ending.
        for _ in 0..60 {
            let stored = match inner.store().task(&task_id) {
                Ok(Some(stored)) => stored,
                _ => return,
            };
            if limit_until(&stored.task.status).is_none() {
                return; // canceled, or resumed in another way
            }
            let turn = if stored.session_id.is_some() {
                Turn {
                    prompt: AFTER_LIMIT.into(),
                    resume: true,
                }
            } else {
                Turn {
                    prompt: stored.info.prompt,
                    resume: false,
                }
            };
            if start(inner.clone(), task_id.clone(), turn) {
                tracing::info!(%task_id, "the task resumes after the usage limit");
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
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
fn mcp_for(inner: &Inner, task_id: &str, harness: &str, profile: &str) -> Option<McpServer> {
    let command = inner.mcp_command.get()?.clone();
    let url = inner.local_url.get()?.clone();
    let token = format!("{}{}", nh_a2a::new_id(), nh_a2a::new_id()).replace('-', "");
    // Slice 9: `claude` sends its permission requests to `approve`; the other harnesses get
    // `request_command` for a command that their sandbox blocks. A read-only task asks for
    // nothing.
    let mut tools: Vec<String> = TOOLS.iter().map(|tool| (*tool).to_owned()).collect();
    if profile != profile::READ_ONLY {
        tools.push(
            if harness == "claude" {
                "approve"
            } else {
                "request_command"
            }
            .into(),
        );
    }
    inner.tokens().insert(task_id.to_owned(), token.clone());
    Some(McpServer {
        command,
        args: vec!["mcp".into(), "--task".into(), task_id.to_owned()],
        env: vec![
            ("NEOHAR_LOCAL_URL".into(), url),
            ("NEOHAR_TASK_TOKEN".into(), token),
            ("NEOHAR_TOOLS".into(), tools.join(",")),
        ],
        tools,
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
    // A custom profile runs the harness with its built-in base profile.
    let base = inner
        .config
        .base_profile(&stored.info.profile)
        .unwrap_or(profile::READ_ONLY)
        .to_owned();
    let extra_dirs = if base == profile::READ_ONLY && stored.info.project.is_none() {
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
    // A resumed agent reads the messages that other agents sent while it waited.
    let prompt = if turn.resume {
        turn.prompt + &crate::delegate::inbox_text(inner, task_id)
    } else {
        turn.prompt
    };
    let request = RunRequest {
        task_id: task_id.to_owned(),
        prompt,
        folder: folder.clone(),
        profile: base.clone(),
        resume,
        extra_dirs,
        mcp: mcp_for(inner, task_id, &stored.info.harness, &base),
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
            if let Some(child) = crate::delegate::open_child(inner, task_id) {
                // The agent delegated and ended its turn: the task waits for the result.
                tracing::info!(%task_id, %child, "the task waits for a delegated task");
                while_working(inner, task_id, crate::delegate::waiting_status(&child))?;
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
        Outcome::UsageLimit {
            until,
            message,
            session_id,
        } => {
            if let Some(session) = &session_id {
                inner.store().set_session(task_id, session)?;
            }
            let now = jiff::Timestamp::now();
            let until = until
                .and_then(|until| until.parse::<jiff::Timestamp>().ok())
                .filter(|until| *until > now)
                .unwrap_or_else(|| now.saturating_add(LIMIT_WAIT).unwrap_or(now))
                .min(now.saturating_add(LIMIT_WAIT_MAX).unwrap_or(now));
            let id = harness.runner.id();
            tracing::warn!(%task_id, harness = id, %until, %message, "usage limit");
            inner.limits().insert(id.to_owned(), until);
            let mut limit = status(
                TaskState::Working,
                Some(&format!(
                    "The {id} subscription is at its limit. The node resumes the task at {until}."
                )),
            );
            if let Some(message) = &mut limit.message {
                message
                    .metadata
                    .insert(key::REASON.into(), reason::USAGE_LIMIT.into());
                message
                    .metadata
                    .insert(key::UNTIL.into(), until.to_string().into());
            }
            if while_working(inner, task_id, limit)? {
                schedule(inner.clone(), task_id.to_owned(), until);
            }
        }
        Outcome::Question {
            text,
            options,
            session_id,
        } => {
            if let Some(session) = &session_id {
                inner.store().set_session(task_id, session)?;
            }
            let question = nh_a2a::ext::Question {
                question_id: nh_a2a::new_id(),
                text: redact(&text),
                options: options.map(|list| list.iter().map(|o| redact(o)).collect()),
                asked_at: nh_a2a::now(),
                permission: None,
            };
            let mut store = inner.store();
            let working = store
                .task(task_id)?
                .is_some_and(|t| t.task.status.state == TaskState::Working);
            if working {
                store.ask(task_id, &question)?;
                tracing::info!(%task_id, "the agent asked a question in its answer");
            }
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
