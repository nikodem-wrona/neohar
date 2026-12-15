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
use nh_a2a::types::{
    CancelTaskRequest, GetTaskRequest, SendMessageRequest, SendMessageResponse, Task,
};
use nh_store::NewTask;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{Inner, authorized, failed_status, run};

/// The profiles that slice 1 can run. The other two come with slice 2.
const SUPPORTED_PROFILES: &[&str] = &[profile::EDIT_IN_FOLDER];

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

/// Starts a task (protocol section 4). A message with a `taskId` (an answer, a retry, an agent
/// message) comes with slice 2.
async fn send_message(inner: &Arc<Inner>, request: SendMessageRequest) -> Result<Value, RpcError> {
    let message = request.message;
    if message.task_id.is_some() {
        return Err(RpcError::new(
            code::UNSUPPORTED_OPERATION,
            "messages to a running task come with slice 2",
        ));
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
    let project_id = message.meta_str(key::PROJECT).map(str::to_owned);
    let profile = message
        .meta_str(key::PROFILE)
        .unwrap_or(&config.profiles.default)
        .to_owned();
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
        "any" => inner.harnesses.keys().next().copied().unwrap_or("claude"),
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
    } else if !config.profiles.allowed.contains(&profile)
        || !SUPPORTED_PROFILES.contains(&profile.as_str())
    {
        Some((
            reason::BAD_PROFILE,
            format!("The profile {profile:?} is not allowed on {}.", config.id),
        ))
    } else if project.is_none() {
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
    };
    let folder = project.map(|project| project.path.to_string_lossy().into_owned());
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
    run::start(inner.clone(), task_id);
    task_value(&task)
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
        return Err(RpcError::new(
            code::CURSOR_TOO_OLD,
            format!("the log starts at {first}"),
        ));
    }
    let events = store
        .events_after(request.after_seq, request.page_size.clamp(1, 1000))
        .map_err(internal)?;
    let last_seq = store.last_seq().map_err(internal)?;
    serde_json::to_value(GetEventsResponse { events, last_seq }).map_err(internal)
}

/// The first line of the prompt, at most 60 characters.
fn title_from(prompt: &str) -> String {
    nh_runner::clip(prompt.lines().next().unwrap_or(""), 60)
}

/// An id of the protocol: 1 to 64 letters, digits or `-`.
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}
