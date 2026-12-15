//! The app API: JSON-RPC 2.0 over one WebSocket (protocol section 11).
//!
//! The first frame must be `hello` with an app token of `server.toml`. After it, the server
//! answers the methods of [`nh_a2a::app::method`] and sends `changed` notifications for the
//! topics that the connection subscribed to. The server sends no partial state: the app reads
//! what changed.

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::State;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use nh_a2a::app::{
    AnswerTask, CreateTask, Created, Delivered, Delivery, Hello, ListTasks, RetryTask, Subscribe,
    TaskDetail, TaskRef, Welcome, method, topic,
};
use nh_a2a::ext::{Origin, Question, TaskInfo, code, key, method as a2a};
use nh_a2a::rpc::{self, Error as RpcError};
use nh_a2a::types::{Message, Role};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use crate::{Inner, sync};

pub(crate) async fn upgrade(State(inner): State<Arc<Inner>>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| connection(inner, socket))
}

async fn connection(inner: Arc<Inner>, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(text) = out_rx.recv().await {
            if sink.send(WsMessage::Text(text.into())).await.is_err() {
                break;
            }
        }
    });
    let mut app_id: Option<String> = None;
    let mut topics: HashSet<String> = HashSet::new();
    let mut changes = inner.changes.subscribe();
    loop {
        tokio::select! {
            frame = stream.next() => {
                let Some(Ok(frame)) = frame else { break };
                let text = match frame {
                    WsMessage::Text(text) => text.to_string(),
                    WsMessage::Close(_) => break,
                    _ => continue,
                };
                let reply = handle_frame(&inner, &text, &mut app_id, &mut topics).await;
                let close = app_id.is_none();
                if let Some(reply) = reply
                    && out_tx.send(reply).is_err()
                {
                    break;
                }
                if close {
                    break;
                }
            }
            change = changes.recv() => match change {
                Ok(change) => {
                    if topics.contains(&change.topic) {
                        let note = rpc::Request::notification(method::CHANGED, json!(change));
                        if let Ok(text) = serde_json::to_string(&note)
                            && out_tx.send(text).is_err()
                        {
                            break;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // Too many changes at once: tell every topic, the app reads again.
                    for topic in &topics {
                        let note = rpc::Request::notification(
                            method::CHANGED,
                            json!({"topic": topic, "id": "", "version": 0}),
                        );
                        if let Ok(text) = serde_json::to_string(&note) {
                            let _ = out_tx.send(text);
                        }
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
    drop(out_tx);
    let _ = writer.await;
}

/// Answers one frame. Returns the text to send, if any.
async fn handle_frame(
    inner: &Arc<Inner>,
    text: &str,
    app_id: &mut Option<String>,
    topics: &mut HashSet<String>,
) -> Option<String> {
    let request: rpc::Request = match serde_json::from_str(text) {
        Ok(request) => request,
        Err(error) => {
            let response = rpc::Response::err(
                Value::Null,
                RpcError::new(code::PARSE_ERROR, error.to_string()),
            );
            return serde_json::to_string(&response).ok();
        }
    };
    let id = request.id.clone();
    let result = if app_id.is_none() {
        hello(inner, request.method.as_str(), request.params).map(|(app, welcome)| {
            *app_id = Some(app);
            welcome
        })
    } else {
        let app = app_id.clone().unwrap_or_default();
        call(inner, &app, &request.method, request.params, topics).await
    };
    let id = id?;
    let response = match result {
        Ok(value) => rpc::Response::ok(id, value),
        Err(error) => rpc::Response::err(id, error),
    };
    serde_json::to_string(&response).ok()
}

fn hello(inner: &Inner, name: &str, params: Value) -> Result<(String, Value), RpcError> {
    if name != method::HELLO {
        return Err(RpcError::new(code::UNAUTHORIZED, "send hello first"));
    }
    let hello: Hello = parse(params)?;
    let known =
        inner.config.apps.iter().find(|app| {
            nh_a2a::bearer_matches(Some(&format!("Bearer {}", hello.token)), &app.token)
        });
    let Some(app) = known else {
        return Err(RpcError::new(code::UNAUTHORIZED, "unknown token"));
    };
    tracing::info!(app = %app.id, version = %hello.version, "app connected");
    let welcome = Welcome {
        server_version: env!("CARGO_PKG_VERSION").into(),
    };
    Ok((app.id.clone(), to_value(&welcome)?))
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(params)
        .map_err(|error| RpcError::new(code::INVALID_PARAMS, error.to_string()))
}

fn to_value(value: &impl serde::Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(internal)
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    tracing::error!(%error, "internal error");
    RpcError::new(code::INTERNAL, error.to_string())
}

fn known_node(inner: &Inner, node: &str) -> Result<(), RpcError> {
    if inner.config.node(node).is_none() {
        return Err(RpcError::new(
            code::UNKNOWN_NODE,
            format!("no node {node:?} in server.toml"),
        ));
    }
    Ok(())
}

async fn call(
    inner: &Arc<Inner>,
    app: &str,
    name: &str,
    params: Value,
    topics: &mut HashSet<String>,
) -> Result<Value, RpcError> {
    match name {
        method::NODES_LIST => to_value(&inner.store().node_rows().map_err(internal)?),
        method::NODES_CARD => {
            let request: nh_a2a::ext::NodeCardRequest = parse(params)?;
            to_value(&crate::registry::card(inner, &request.node)?)
        }
        method::TASKS_LIST => {
            let list: ListTasks = parse(params)?;
            let page = inner
                .store()
                .task_rows(
                    list.node.as_deref(),
                    list.state,
                    list.cursor.as_deref(),
                    list.limit.unwrap_or(50),
                )
                .map_err(internal)?;
            to_value(&page)
        }
        method::TASKS_GET => {
            let task: TaskRef = parse(params)?;
            let found = inner
                .store()
                .task(&task.node, &task.task_id)
                .map_err(internal)?;
            let Some((row, prompt, task, version)) = found else {
                return Err(RpcError::new(code::TASK_NOT_FOUND, "no such task"));
            };
            let question = Question::from_status(&task.status);
            let (parent, children) = {
                let store = inner.store();
                (
                    store.parent_of(&row.node, &row.task_id).map_err(internal)?,
                    store
                        .children_of(&row.node, &row.task_id)
                        .map_err(internal)?,
                )
            };
            to_value(&TaskDetail {
                row,
                prompt,
                task,
                version,
                question,
                parent,
                children,
            })
        }
        method::TASKS_CREATE => create(inner, app, parse(params)?).await,
        method::TASKS_CANCEL => cancel(inner, parse(params)?).await,
        method::TASKS_ANSWER => answer(inner, app, parse(params)?).await,
        method::TASKS_RETRY => retry(inner, parse(params)?).await,
        method::SUBSCRIBE => {
            let subscribe: Subscribe = parse(params)?;
            topics.extend(subscribe.topics);
            Ok(json!("ok"))
        }
        method::HELLO => Err(RpcError::new(
            code::INVALID_REQUEST,
            "hello was sent already",
        )),
        _ => Err(RpcError::new(
            code::METHOD_NOT_FOUND,
            format!("no method {name}"),
        )),
    }
}

/// The first answer of a repeated `requestId`, if there is one.
fn repeated(inner: &Inner, request_id: Option<&str>) -> Result<Option<Value>, RpcError> {
    match request_id {
        Some(id) => inner.store().request_result(id).map_err(internal),
        None => Ok(None),
    }
}

/// `tasks.create`: the server chooses the task id, writes the replica row and the outbox row,
/// and tries to send `SendMessage` at once. A node that sleeps gets it later.
async fn create(inner: &Arc<Inner>, app: &str, create: CreateTask) -> Result<Value, RpcError> {
    known_node(inner, &create.node)?;
    if let Some(first) = repeated(inner, create.request_id.as_deref())? {
        return Ok(first);
    }
    if create.prompt.trim().is_empty() {
        return Err(RpcError::new(code::INVALID_PARAMS, "the prompt is empty"));
    }
    let task_id = nh_a2a::new_id();
    let mut message = Message::text(Role::User, create.prompt.clone());
    let meta = &mut message.metadata;
    meta.insert(key::HARNESS.into(), json!(create.harness));
    if let Some(project) = &create.project {
        meta.insert(key::PROJECT.into(), json!(project));
    }
    if let Some(profile) = &create.profile {
        meta.insert(key::PROFILE.into(), json!(profile));
    }
    if let Some(title) = &create.title {
        meta.insert(key::TITLE.into(), json!(title));
    }
    meta.insert(
        key::ORIGIN.into(),
        json!(Origin {
            kind: "app".into(),
            id: app.into()
        }),
    );
    meta.insert(key::DEPTH.into(), json!(0));
    meta.insert(key::TASK_ID.into(), json!(task_id));
    let info = TaskInfo {
        title: create.title.clone().unwrap_or_else(|| {
            let first = create.prompt.lines().next().unwrap_or("").trim();
            first.chars().take(60).collect()
        }),
        prompt: create.prompt.clone(),
        project: create.project.clone(),
        harness: create.harness.clone(),
        profile: create.profile.clone().unwrap_or_default(),
        origin: None,
        created_at: nh_a2a::now(),
        parent_task_id: None,
        depth: 0,
    };
    {
        let store = inner.store();
        store
            .add_pending_task(&create.node, &task_id, &info)
            .map_err(internal)?;
        store
            .outbox_add(
                &message.message_id,
                &create.node,
                Some(&task_id),
                a2a::SEND_MESSAGE,
                &sync::send_message_params(&message),
            )
            .map_err(internal)?;
    }
    inner.changed(topic::TASKS, &format!("{}/{task_id}", create.node), 0);
    let delivery = send_now(inner, &message.message_id, &create.node).await;
    let result = to_value(&Created {
        node: create.node.clone(),
        task_id,
        delivery,
    })?;
    if let Some(request_id) = &create.request_id {
        inner
            .store()
            .put_request_result(request_id, &result)
            .map_err(internal)?;
    }
    Ok(result)
}

/// `tasks.cancel`: `CancelTask` through the outbox.
async fn cancel(inner: &Arc<Inner>, task: TaskRef) -> Result<Value, RpcError> {
    known_node(inner, &task.node)?;
    if let Some(first) = repeated(inner, task.request_id.as_deref())? {
        return Ok(first);
    }
    let exists = inner
        .store()
        .task(&task.node, &task.task_id)
        .map_err(internal)?
        .is_some();
    if !exists {
        return Err(RpcError::new(code::TASK_NOT_FOUND, "no such task"));
    }
    let message_id = nh_a2a::new_id();
    inner
        .store()
        .outbox_add(
            &message_id,
            &task.node,
            Some(&task.task_id),
            a2a::CANCEL_TASK,
            &json!({"id": task.task_id}),
        )
        .map_err(internal)?;
    let delivery = send_now(inner, &message_id, &task.node).await;
    let result = to_value(&Delivered { delivery })?;
    if let Some(request_id) = &task.request_id {
        inner
            .store()
            .put_request_result(request_id, &result)
            .map_err(internal)?;
    }
    Ok(result)
}

/// `tasks.answer`: a delivery record, then `SendMessage` with the answer through the outbox
/// (protocol section 6). The first answer wins; a second one gets `already_answered`.
async fn answer(inner: &Arc<Inner>, app: &str, answer: AnswerTask) -> Result<Value, RpcError> {
    known_node(inner, &answer.node)?;
    if let Some(first) = repeated(inner, answer.request_id.as_deref())? {
        return Ok(first);
    }
    let found = inner
        .store()
        .task(&answer.node, &answer.task_id)
        .map_err(internal)?;
    let Some((_, _, task, _)) = found else {
        return Err(RpcError::new(code::TASK_NOT_FOUND, "no such task"));
    };
    let open = inner
        .store()
        .answer_open(&answer.node, &answer.task_id, &answer.question_id)
        .map_err(internal)?;
    let asked = Question::from_status(&task.status)
        .is_some_and(|question| question.question_id == answer.question_id);
    let result = if open || !asked {
        to_value(&Delivered {
            delivery: Delivery::AlreadyAnswered,
        })?
    } else {
        let mut message = Message::text(Role::User, answer.text.clone());
        message.task_id = Some(answer.task_id.clone());
        message.context_id = Some(task.context_id.clone());
        message
            .metadata
            .insert(key::QUESTION_ID.into(), json!(answer.question_id));
        message.metadata.insert(key::ANSWERED_BY.into(), json!(app));
        {
            let store = inner.store();
            store
                .answer_add(
                    &message.message_id,
                    &answer.node,
                    &answer.task_id,
                    &answer.question_id,
                    &answer.text,
                    app,
                )
                .map_err(internal)?;
            store
                .outbox_add(
                    &message.message_id,
                    &answer.node,
                    Some(&answer.task_id),
                    a2a::SEND_MESSAGE,
                    &sync::send_message_params(&message),
                )
                .map_err(internal)?;
        }
        let delivery = send_now(inner, &message.message_id, &answer.node).await;
        to_value(&Delivered { delivery })?
    };
    if let Some(request_id) = &answer.request_id {
        inner
            .store()
            .put_request_result(request_id, &result)
            .map_err(internal)?;
    }
    Ok(result)
}

/// `tasks.retry`: `SendMessage` with `neohar.retry` to a `FAILED` task.
async fn retry(inner: &Arc<Inner>, retry: RetryTask) -> Result<Value, RpcError> {
    known_node(inner, &retry.node)?;
    if let Some(first) = repeated(inner, retry.request_id.as_deref())? {
        return Ok(first);
    }
    let found = inner
        .store()
        .task(&retry.node, &retry.task_id)
        .map_err(internal)?;
    let Some((row, _, task, _)) = found else {
        return Err(RpcError::new(code::TASK_NOT_FOUND, "no such task"));
    };
    if row.state != nh_a2a::types::TaskState::Failed {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            format!(
                "only a FAILED task can be retried; this one is {}",
                row.state.short()
            ),
        ));
    }
    let mut message = Message::text(Role::User, retry.text.clone().unwrap_or_default());
    message.task_id = Some(retry.task_id.clone());
    message.context_id = Some(task.context_id.clone());
    message.metadata.insert(key::RETRY.into(), json!(true));
    inner
        .store()
        .outbox_add(
            &message.message_id,
            &retry.node,
            Some(&retry.task_id),
            a2a::SEND_MESSAGE,
            &sync::send_message_params(&message),
        )
        .map_err(internal)?;
    let delivery = send_now(inner, &message.message_id, &retry.node).await;
    let result = to_value(&Delivered { delivery })?;
    if let Some(request_id) = &retry.request_id {
        inner
            .store()
            .put_request_result(request_id, &result)
            .map_err(internal)?;
    }
    Ok(result)
}

/// Tries one outbox row now.
async fn send_now(inner: &Arc<Inner>, message_id: &str, node: &str) -> Delivery {
    let rows = inner
        .store()
        .outbox_due(i64::MAX, Some(node))
        .unwrap_or_default();
    match rows.into_iter().find(|row| row.message_id == message_id) {
        Some(row) => sync::deliver(inner, row).await,
        None => Delivery::Queued,
    }
}
