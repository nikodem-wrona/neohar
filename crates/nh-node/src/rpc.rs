//! `POST /a2a`: the A2A JSON-RPC methods of a node (protocol sections 4, 5 and 8).

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use nh_a2a::ext::{
    GetEventsRequest, GetEventsResponse, Origin, TaskInfo, code, key, method, profile, reason,
};
use nh_a2a::rpc::{self, Error as RpcError};
use nh_a2a::types::Message;
use nh_a2a::types::{
    CancelTaskRequest, GetTaskRequest, ListTasksRequest, ListTasksResponse, SendMessageRequest,
    SendMessageResponse, Task,
};
use nh_store::{AnswerResult, NewTask};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{Inner, authorized, failed_status, run};

pub(crate) async fn handle(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if !authorized(&inner, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let request: rpc::Request = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => {
            return Json(rpc::Response::err(
                Value::Null,
                RpcError::new(code::PARSE_ERROR, error.to_string()),
            ))
            .into_response();
        }
    };
    let id = request.id.clone().unwrap_or(Value::Null);
    let result = dispatch(&inner, &request.method, request.params).await;
    let response = match result {
        Ok(value) => rpc::Response::ok(id, value),
        Err(error) => rpc::Response::err(id, error),
    };
    Json(response).into_response()
}

async fn dispatch(inner: &Arc<Inner>, name: &str, params: Value) -> Result<Value, RpcError> {
    match name {
        method::SEND_MESSAGE => send_message(inner, parse(params)?).await,
        method::GET_TASK => get_task(inner, parse(params)?),
        method::CANCEL_TASK => cancel_task(inner, parse(params)?).await,
        method::GET_EVENTS => get_events(inner, parse(params)?),
        method::LIST_TASKS => list_tasks(inner, parse(params)?),
        method::GET_EXTENDED_AGENT_CARD => serde_json::to_value(crate::card::extended(inner))
            .map_err(|error| RpcError::new(code::INTERNAL, error.to_string())),
        _ => Err(RpcError::new(
            code::METHOD_NOT_FOUND,
            format!("no method {name}"),
        )),
    }
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params)
        .map_err(|error| RpcError::new(code::INVALID_PARAMS, error.to_string()))
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    tracing::error!(%error, "internal error");
    RpcError::new(code::INTERNAL, error.to_string())
}

fn task_value(task: &Task) -> Result<Value, RpcError> {
    serde_json::to_value(SendMessageResponse::Task(task.clone())).map_err(internal)
}

/// Starts a task (protocol section 4), or answers a question (section 6), or retries a failed
/// task.
async fn send_message(inner: &Arc<Inner>, request: SendMessageRequest) -> Result<Value, RpcError> {
    let message = request.message;
    let configuration = request.configuration;
    if let Some(task_id) = message.task_id.clone() {
        // Agent messages and child results never wait for a turn (protocol sections 7, 9).
        match message.meta_str(key::KIND) {
            Some(nh_a2a::ext::kind::AGENT_MESSAGE) => {
                crate::delegate::receive_agent_message(inner, &task_id, &message)
                    .map_err(|error| RpcError::new(code::TASK_NOT_FOUND, error))?;
                return current_task(inner, &task_id);
            }
            Some(nh_a2a::ext::kind::CHILD_RESULT) => {
                if inner
                    .store()
                    .seen_message(&message.message_id)
                    .map_err(internal)?
                    .is_none()
                {
                    inner
                        .store()
                        .mark_seen(&message.message_id, &task_id)
                        .map_err(internal)?;
                    crate::delegate::receive_child_result(inner, &message);
                }
                return current_task(inner, &task_id);
            }
            _ => {}
        }
        // The turn that asked the question can still be ending: wait for it a little. An agent
        // that waits for the answer to a permission request gets it at once (slice 9).
        let waits_for_answer = || {
            message
                .meta_str(key::QUESTION_ID)
                .is_some_and(|question_id| inner.waiters().contains_key(question_id))
        };
        for _ in 0..300 {
            if !inner.running().contains_key(&task_id) || waits_for_answer() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        return to_task(inner, &task_id, message);
    }
    // A message that the node has seen: the task as it is now (D09 rule 5).
    let seen = inner
        .store()
        .seen_message(&message.message_id)
        .map_err(internal)?;
    if let Some(task_id) = seen {
        let task = inner.store().task(&task_id).map_err(internal)?;
        if let Some(stored) = task {
            return task_value(&stored.task);
        }
    }

    let config = &inner.config;
    let prompt = message.text_content();
    let harness = message.meta_str(key::HARNESS).unwrap_or("").to_owned();
    let profile = message
        .meta_str(key::PROFILE)
        .unwrap_or(&config.profiles.default)
        .to_owned();
    // A task that names no project gets the default project of the node. A read-only task
    // with no project stays without one: it may read every project.
    let project_id = message
        .meta_str(key::PROJECT)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            (profile != profile::READ_ONLY)
                .then(|| config.default_project().map(|project| project.id.clone()))
                .flatten()
        });
    let depth = message
        .metadata
        .get(key::DEPTH)
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let origin: Option<Origin> = message
        .metadata
        .get(key::ORIGIN)
        .and_then(|value| serde_json::from_value(value.clone()).ok());
    let title = message
        .meta_str(key::TITLE)
        .map(str::to_owned)
        .unwrap_or_else(|| title_from(&prompt));
    let harness_id = match harness.as_str() {
        "any" => inner.any_harness().unwrap_or("claude"),
        other => inner
            .harnesses
            .keys()
            .find(|id| **id == other)
            .copied()
            .unwrap_or("claude"),
    };
    let project = project_id.as_deref().and_then(|id| config.project(id));

    // Why the node refuses the task, if it does.
    let refusal = if prompt.trim().is_empty() {
        Some((reason::NO_PROMPT, "The task has no prompt.".to_owned()))
    } else if harness != "any" && !inner.harnesses.contains_key(harness.as_str()) {
        Some((
            reason::BAD_HARNESS,
            format!("The harness {harness:?} is not installed on {}.", config.id),
        ))
    } else if harness == "any" && inner.harnesses.is_empty() {
        Some((reason::BAD_HARNESS, "No harness is installed.".to_owned()))
    } else if !config.profiles.allowed.contains(&profile) || config.base_profile(&profile).is_none()
    {
        Some((
            reason::BAD_PROFILE,
            format!("The profile {profile:?} is not allowed on {}.", config.id),
        ))
    } else if harness_id == "gemini"
        && !nh_runner::Gemini::supports(config.base_profile(&profile).unwrap_or(""))
    {
        Some((
            reason::BAD_PROFILE,
            format!("The harness gemini (agy) has no {profile:?} mode."),
        ))
    } else if project.is_none() && !(profile == profile::READ_ONLY && project_id.is_none()) {
        Some((
            reason::BAD_PROJECT,
            format!(
                "The project {:?} is not in the card of {}.",
                project_id.as_deref().unwrap_or(""),
                config.id
            ),
        ))
    } else if depth > u64::from(config.delegation.max_depth) {
        Some((reason::TOO_DEEP, "The delegation is too deep.".to_owned()))
    } else {
        None
    };

    // The caller can choose the task id (`neohar.taskId`), so it knows the id before the node
    // answers. A bad or used id gets a new one.
    let task_id = message
        .meta_str(key::TASK_ID)
        .filter(|id| is_id(id))
        .filter(|id| inner.store().task(id).ok().flatten().is_none())
        .map(str::to_owned)
        .unwrap_or_else(nh_a2a::new_id);
    let context_id = message.context_id.clone().unwrap_or_else(nh_a2a::new_id);
    let info = TaskInfo {
        title,
        prompt: prompt.clone(),
        project: project_id.clone(),
        harness: harness_id.to_owned(),
        profile: profile.clone(),
        origin,
        created_at: nh_a2a::now(),
        parent_task_id: message.meta_str(key::PARENT_TASK_ID).map(str::to_owned),
        depth: u32::try_from(depth).unwrap_or(u32::MAX),
    };
    // A read-only task with no project runs in the home folder and may read every project.
    let folder = project
        .map(|project| project.path.to_string_lossy().into_owned())
        .or_else(|| std::env::home_dir().map(|home| home.to_string_lossy().into_owned()));
    let push_config = configuration
        .and_then(|configuration| configuration.task_push_notification_config)
        .and_then(|config| Some((config.url, config.token?)));
    let (mut task, _) = inner
        .store()
        .create_task(NewTask {
            task_id: task_id.clone(),
            context_id,
            message,
            info,
            folder,
        })
        .map_err(internal)?;
    if let Some((url, token)) = push_config {
        inner
            .store()
            .set_push_config(&task_id, &url, &token)
            .map_err(internal)?;
    }
    inner.push_wake.notify_one();

    if let Some((why, text)) = refusal {
        tracing::info!(%task_id, why, "task rejected");
        let status = failed_status(why, &text);
        inner
            .store()
            .set_status(&task_id, status.clone())
            .map_err(internal)?;
        inner.push_wake.notify_one();
        task.status = status;
        return task_value(&task);
    }

    tracing::info!(%task_id, project = project_id.as_deref().unwrap_or(""), "task submitted");
    run::start(
        inner.clone(),
        task_id,
        run::Turn {
            prompt,
            resume: false,
        },
    );
    task_value(&task)
}

/// A message to a task that exists: an answer to its question, or a retry.
fn to_task(inner: &Arc<Inner>, task_id: &str, message: Message) -> Result<Value, RpcError> {
    let stored = inner
        .store()
        .task(task_id)
        .map_err(internal)?
        .ok_or_else(|| RpcError::new(code::TASK_NOT_FOUND, "no such task"))?;
    // A message that the node has seen: the task as it is now.
    if inner
        .store()
        .seen_message(&message.message_id)
        .map_err(internal)?
        .is_some()
    {
        return task_value(&stored.task);
    }
    let text = message.text_content();
    if let Some(question_id) = message.meta_str(key::QUESTION_ID) {
        let answered_by = message.meta_str(key::ANSWERED_BY).unwrap_or("unknown");
        // Slice 9: a permission request. Its agent may wait for the answer in a turn that runs.
        let open = inner
            .store()
            .open_question(task_id)
            .map_err(internal)?
            .filter(|question| question.question_id == question_id);
        let waits = open
            .as_ref()
            .is_some_and(|question| inner.waiters().contains_key(&question.question_id));
        if inner.running().contains_key(task_id) && !waits {
            return Err(RpcError::new(
                code::BUSY,
                "the task runs a turn now; try again when it waits",
            ));
        }
        let result = inner
            .store()
            .answer(
                task_id,
                question_id,
                &redact(&text),
                answered_by,
                &message.message_id,
            )
            .map_err(internal)?;
        match result {
            AnswerResult::AlreadyAnswered => {
                return Err(RpcError::new(
                    code::ALREADY_ANSWERED,
                    "the question has an answer already",
                ));
            }
            AnswerResult::NoQuestion => {
                return Err(RpcError::new(code::INVALID_PARAMS, "no such question"));
            }
            AnswerResult::Stored => {}
        }
        if let Some(question) = &open
            && let Some(permission) = &question.permission
        {
            let text = redact(&text);
            match crate::permission::answered(
                inner,
                task_id,
                question,
                permission,
                &text,
                answered_by,
            ) {
                None => tracing::info!(%task_id, "the waiting agent got the answer"),
                Some(prompt) => {
                    tracing::info!(%task_id, "permission answered; the harness resumes");
                    run::start(
                        inner.clone(),
                        task_id.to_owned(),
                        run::Turn {
                            prompt,
                            resume: true,
                        },
                    );
                }
            }
            return current_task(inner, task_id);
        }
        let question = stored
            .task
            .history
            .iter()
            .rev()
            .find_map(|m| {
                let status = nh_a2a::types::TaskStatus {
                    state: nh_a2a::types::TaskState::InputRequired,
                    message: Some(m.clone()),
                    timestamp: None,
                };
                nh_a2a::ext::Question::from_status(&status).filter(|q| q.question_id == question_id)
            })
            .map(|q| q.text)
            .unwrap_or_default();
        tracing::info!(%task_id, "answer stored; the harness resumes");
        run::start(
            inner.clone(),
            task_id.to_owned(),
            run::Turn {
                prompt: format!(
                    "The person answered your question.\nQuestion: {question}\nAnswer: {text}"
                ),
                resume: true,
            },
        );
    } else if message.metadata.get(key::RETRY).and_then(Value::as_bool) == Some(true) {
        if stored.task.status.state != nh_a2a::types::TaskState::Failed {
            return Err(RpcError::new(
                code::INVALID_REQUEST,
                format!(
                    "only a FAILED task can be retried; this one is {}",
                    stored.task.status.state.short()
                ),
            ));
        }
        inner
            .store()
            .mark_seen(&message.message_id, task_id)
            .map_err(internal)?;
        // With a session: resume it. Without one: run the first prompt again.
        let (prompt, resume) = if stored.session_id.is_some() {
            let text = text.trim();
            (
                if text.is_empty() {
                    "continue".to_owned()
                } else {
                    text.to_owned()
                },
                true,
            )
        } else {
            (stored.info.prompt.clone(), false)
        };
        tracing::info!(%task_id, resume, "task retried");
        run::start(
            inner.clone(),
            task_id.to_owned(),
            run::Turn { prompt, resume },
        );
    } else {
        return Err(RpcError::new(
            code::INVALID_PARAMS,
            "a message to a task needs neohar.questionId, neohar.retry or neohar.kind",
        ));
    }
    let task = inner
        .store()
        .task(task_id)
        .map_err(internal)?
        .map(|stored| stored.task)
        .ok_or_else(|| RpcError::new(code::TASK_NOT_FOUND, "no such task"))?;
    task_value(&task)
}

/// The task as the node has it now, as the answer of `SendMessage`.
fn current_task(inner: &Arc<Inner>, task_id: &str) -> Result<Value, RpcError> {
    let task = inner
        .store()
        .task(task_id)
        .map_err(internal)?
        .map(|stored| stored.task)
        .ok_or_else(|| RpcError::new(code::TASK_NOT_FOUND, "no such task"))?;
    task_value(&task)
}

fn redact(text: &str) -> String {
    nh_redact::redact(text).into_owned()
}

fn get_task(inner: &Arc<Inner>, request: GetTaskRequest) -> Result<Value, RpcError> {
    let stored = inner.store().task(&request.id).map_err(internal)?;
    let Some(stored) = stored else {
        return Err(RpcError::new(code::TASK_NOT_FOUND, "no such task"));
    };
    let mut task = stored.task;
    if let Some(length) = request.history_length {
        let keep = task.history.len().saturating_sub(length as usize);
        task.history.drain(..keep);
    }
    serde_json::to_value(task).map_err(internal)
}

/// Cancels a task: the run kills the harness process tree and writes `CANCELED`. The answer
/// waits a few seconds for that.
async fn cancel_task(inner: &Arc<Inner>, request: CancelTaskRequest) -> Result<Value, RpcError> {
    let stored = inner.store().task(&request.id).map_err(internal)?;
    let Some(stored) = stored else {
        return Err(RpcError::new(code::TASK_NOT_FOUND, "no such task"));
    };
    if stored.task.status.state.is_final() {
        return Err(RpcError::new(
            code::TASK_NOT_CANCELABLE,
            format!("the task is {}", stored.task.status.state.short()),
        ));
    }
    let switch = inner.running().get(&request.id).cloned();
    if switch.is_none() {
        // No turn runs (for example a task that waits for an answer): cancel it here.
        inner
            .store()
            .set_status(
                &request.id,
                run::status(
                    nh_a2a::types::TaskState::Canceled,
                    Some("Canceled by a person."),
                ),
            )
            .map_err(internal)?;
        inner.push_wake.notify_one();
    }
    if let Some(switch) = switch {
        let _ = switch.send(true);
        for _ in 0..50 {
            if !inner.running().contains_key(&request.id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    let stored = inner.store().task(&request.id).map_err(internal)?;
    let task = stored
        .map(|stored| stored.task)
        .ok_or_else(|| RpcError::new(code::TASK_NOT_FOUND, "no such task"))?;
    serde_json::to_value(task).map_err(internal)
}

/// `neohar/GetEvents` (protocol section 8).
fn get_events(inner: &Arc<Inner>, request: GetEventsRequest) -> Result<Value, RpcError> {
    let store = inner.store();
    let first = store.first_seq().map_err(internal)?;
    if let Some(first) = first
        && first > request.after_seq + 1
    {
        let last = store.last_seq().map_err(internal)?;
        let mut error = RpcError::new(code::CURSOR_TOO_OLD, format!("the log starts at {first}"));
        error.data = Some(serde_json::json!({"firstSeq": first, "lastSeq": last}));
        return Err(error);
    }
    let events = store
        .events_after(request.after_seq, request.page_size.clamp(1, 1000))
        .map_err(internal)?;
    let last_seq = store.last_seq().map_err(internal)?;
    serde_json::to_value(GetEventsResponse { events, last_seq }).map_err(internal)
}

/// `ListTasks`: every task in pages, in the order of their ids, each with its
/// `neohar.task` metadata (protocol section 8, the full resync).
fn list_tasks(inner: &Arc<Inner>, request: ListTasksRequest) -> Result<Value, RpcError> {
    let size = request.page_size.unwrap_or(100).clamp(1, 500);
    let store = inner.store();
    let after = request.page_token.filter(|token| !token.is_empty());
    let page = store
        .list_tasks(after.as_deref(), size + 1)
        .map_err(internal)?;
    let more = page.len() > size as usize;
    let tasks: Vec<Task> = page
        .into_iter()
        .take(size as usize)
        .map(|stored| {
            let mut task = stored.task;
            if let Ok(info) = serde_json::to_value(&stored.info) {
                task.metadata.insert(key::TASK.into(), info);
            }
            task
        })
        .collect();
    let next_page_token = if more {
        tasks.last().map(|task| task.id.clone()).unwrap_or_default()
    } else {
        String::new()
    };
    serde_json::to_value(ListTasksResponse {
        page_size: size,
        total_size: store.task_count().map_err(internal)?,
        tasks,
        next_page_token,
    })
    .map_err(internal)
}

/// The first line of the prompt, at most 60 characters.
fn title_from(prompt: &str) -> String {
    nh_runner::clip(prompt.lines().next().unwrap_or(""), 60)
}

/// An id of the protocol: 1 to 64 letters, digits or `-`.
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}
