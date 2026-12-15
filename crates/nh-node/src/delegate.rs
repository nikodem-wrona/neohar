//! Delegation and agent messages (protocol sections 7 and 9): `delegate_task`, `ask_node` and
//! `send_message`, the fast path of a child result (the push of the child's node to `/push`),
//! the sure path (a `child_result` message from the server), the inbox, and the resume of a
//! parent when a result is here.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use nh_a2a::ext::{Origin, key, kind, profile, reason};
use nh_a2a::rpc;
use nh_a2a::types::{
    Message, PushConfig, Role, SendMessageConfiguration, SendMessageRequest, SendMessageResponse,
    StreamResponse, TaskState,
};
use nh_store::ChildState;
use serde_json::{Value, json};

use crate::Inner;
use crate::local::{Failure, call_registry};
use crate::run::{self, Turn, redact};

/// What `delegate_task` and `ask_node` send.
pub(crate) struct Delegation {
    pub node: String,
    pub prompt: String,
    pub project: Option<String>,
    pub harness: String,
    pub profile: Option<String>,
}

/// `<node>/<taskId>` of a task of this node.
pub(crate) fn task_ref(inner: &Inner, task_id: &str) -> String {
    format!("{}/{task_id}", inner.config.id)
}

/// The A2A URL of a node and the token to call it with: from `[peers]` of `node.toml` and the
/// card in the registry of the server.
async fn peer(inner: &Inner, node: &str) -> Result<(String, String), String> {
    if node == inner.config.id {
        return Ok((
            format!("{}/a2a", inner.config.url()),
            inner.config.token.clone(),
        ));
    }
    let token = inner.config.peers.get(node).cloned().ok_or_else(|| {
        format!(
            "This node has no token for {node}. Add `{node} = \"<the token of {node}>\"` to [peers] in node.toml."
        )
    })?;
    let card = match call_registry(inner, nh_a2a::ext::registry::CARD, json!({"node": node})).await
    {
        Ok(card) => card,
        Err(Failure::Refused(message) | Failure::Down(message)) => {
            return Err(format!("Could not read the card of {node}: {message}"));
        }
    };
    let url = card["supportedInterfaces"][0]["url"]
        .as_str()
        .ok_or_else(|| format!("The card of {node} has no URL."))?
        .to_owned();
    Ok((url, token))
}

/// Calls `SendMessage` on another node.
async fn send(
    inner: &Inner,
    url: &str,
    token: &str,
    request: &SendMessageRequest,
) -> Result<nh_a2a::types::Task, String> {
    let response = inner
        .http
        .post(url)
        .bearer_auth(token)
        .json(&rpc::Request::new(
            nh_a2a::new_id(),
            nh_a2a::ext::method::SEND_MESSAGE,
            serde_json::to_value(request).map_err(|e| e.to_string())?,
        ))
        .send()
        .await
        .map_err(|error| format!("the node did not answer: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("the node answered {}", response.status()));
    }
    let response: rpc::Response = response.json().await.map_err(|e| e.to_string())?;
    let value = response.into_result().map_err(|error| error.message)?;
    match serde_json::from_value::<SendMessageResponse>(value).map_err(|e| e.to_string())? {
        SendMessageResponse::Task(task) => Ok(task),
        SendMessageResponse::Message(_) => Err("the node answered with a message".into()),
    }
}

/// `delegate_task` and `ask_node`: starts a task on another node for a task of this node.
/// Returns the text for the agent, and whether it is an error.
pub(crate) async fn delegate(inner: &Arc<Inner>, parent_id: &str, d: Delegation) -> (String, bool) {
    let parent = match inner.store().task(parent_id) {
        Ok(Some(parent)) => parent,
        Ok(None) => return ("No such task.".into(), true),
        Err(error) => return (format!("The node could not read the task: {error}"), true),
    };
    if parent.task.status.state != TaskState::Working {
        return ("The task is not working now: end your turn.".into(), true);
    }
    let depth = parent.info.depth + 1;
    if depth > inner.config.delegation.max_depth {
        return (
            format!(
                "The delegation is too deep (max_depth {} in node.toml). Do the work yourself.",
                inner.config.delegation.max_depth
            ),
            true,
        );
    }
    let (url, token) = match peer(inner, &d.node).await {
        Ok(peer) => peer,
        Err(error) => return (error, true),
    };
    let child_id = nh_a2a::new_id();
    let child_ref = format!("{}/{child_id}", d.node);
    let push_token = format!("{}{}", nh_a2a::new_id(), nh_a2a::new_id()).replace('-', "");
    if let Err(error) = inner.store().add_child(parent_id, &child_ref, &push_token) {
        return (format!("The node could not store it: {error}"), true);
    }
    let mut message = Message::text(Role::User, d.prompt);
    let parent_ref = task_ref(inner, parent_id);
    let metadata = &mut message.metadata;
    metadata.insert(key::HARNESS.into(), json!(d.harness));
    if let Some(project) = &d.project {
        metadata.insert(key::PROJECT.into(), json!(project));
    }
    if let Some(profile) = &d.profile {
        metadata.insert(key::PROFILE.into(), json!(profile));
    }
    metadata.insert(
        key::ORIGIN.into(),
        json!(Origin {
            kind: "node".into(),
            id: parent_ref.clone(),
        }),
    );
    metadata.insert(key::PARENT_TASK_ID.into(), json!(parent_ref));
    metadata.insert(key::DEPTH.into(), json!(depth));
    metadata.insert(key::TASK_ID.into(), json!(child_id));
    let request = SendMessageRequest {
        message,
        configuration: Some(SendMessageConfiguration {
            task_push_notification_config: Some(PushConfig {
                url: format!("{}/push", inner.config.url()),
                token: Some(push_token),
            }),
            return_immediately: true,
        }),
        metadata: nh_a2a::types::Metadata::new(),
    };
    let task = match send(inner, &url, &token, &request).await {
        Ok(task) => task,
        Err(error) => {
            let _ = inner.store().remove_child(&child_ref);
            return (format!("{} did not take the task: {error}", d.node), true);
        }
    };
    let child_ref = if task.id == child_id {
        child_ref
    } else {
        let real = format!("{}/{}", d.node, task.id);
        let _ = inner.store().rename_child(&child_ref, &real);
        real
    };
    if task.status.state == TaskState::Rejected {
        let _ = inner.store().remove_child(&child_ref);
        let why = task
            .status
            .message
            .as_ref()
            .map(Message::text_content)
            .unwrap_or_default();
        return (format!("{} refused the task: {why}", d.node), true);
    }
    tracing::info!(parent = %parent_id, child = %child_ref, "delegated a task");
    (
        format!(
            "Delegated as {child_ref}. End your turn now. The result comes as your next prompt."
        ),
        false,
    )
}

/// `send_message`: puts a message in the inbox of a task on any node.
pub(crate) async fn send_agent_message(
    inner: &Arc<Inner>,
    from_task: &str,
    to: &str,
    text: &str,
) -> (String, bool) {
    let Some((node, task_id)) = to.split_once('/') else {
        return ("Give the task as <node>/<taskId>.".into(), true);
    };
    let from = task_ref(inner, from_task);
    let mut message = Message::text(Role::Agent, redact(text));
    message.task_id = Some(task_id.to_owned());
    message
        .metadata
        .insert(key::KIND.into(), json!(kind::AGENT_MESSAGE));
    message.metadata.insert(key::FROM.into(), json!(from));
    if node == inner.config.id {
        return match receive_agent_message(inner, task_id, &message) {
            Ok(()) => ("ok".into(), false),
            Err(error) => (error, true),
        };
    }
    let (url, token) = match peer(inner, node).await {
        Ok(peer) => peer,
        Err(error) => return (error, true),
    };
    let request = SendMessageRequest {
        message,
        configuration: None,
        metadata: nh_a2a::types::Metadata::new(),
    };
    match send(inner, &url, &token, &request).await {
        Ok(_) => ("ok".into(), false),
        Err(error) => (format!("{node} did not take the message: {error}"), true),
    }
}

/// Stores an agent message in the inbox of a task (protocol section 7). It never changes the
/// state and never starts a turn.
pub(crate) fn receive_agent_message(
    inner: &Inner,
    task_id: &str,
    message: &Message,
) -> Result<(), String> {
    let store = inner.store();
    if store.task(task_id).map_err(|e| e.to_string())?.is_none() {
        return Err(format!("{} has no task {task_id}", inner.config.id));
    }
    let from = message.meta_str(key::FROM).unwrap_or("unknown");
    let added = store
        .add_to_inbox(
            task_id,
            from,
            &redact(&message.text_content()),
            &message.message_id,
        )
        .map_err(|e| e.to_string())?;
    if added {
        tracing::info!(%task_id, %from, "an agent message is in the inbox");
    }
    Ok(())
}

/// A child result from the server (the sure path): the same as a push of its final state.
pub(crate) fn receive_child_result(inner: &Arc<Inner>, message: &Message) {
    let Some(child_ref) = message.meta_str(key::CHILD_TASK_ID) else {
        return;
    };
    let state = message.meta_str(key::CHILD_STATE).unwrap_or("COMPLETED");
    arrived(inner, child_ref, state, Some(&message.text_content()));
}

/// Records the end of a child and resumes its parent when it waits.
fn arrived(inner: &Arc<Inner>, child_ref: &str, state: &str, text: Option<&str>) {
    let parent = {
        let store = inner.store();
        match store.child_arrived(child_ref, state, text.map(redact).as_deref()) {
            Ok(true) => store.child(child_ref).ok().flatten().map(|c| c.parent_id),
            Ok(false) => None,
            Err(error) => {
                tracing::error!(%child_ref, %error, "could not store a child result");
                None
            }
        }
    };
    if let Some(parent) = parent {
        tracing::info!(%parent, child = %child_ref, state, "a child result is here");
        resume_if_ready(inner, &parent);
    }
}

/// `POST /push` of the node: the events of a child task from its node (the fast path). Each
/// child has its own token in `X-A2A-Notification-Token`.
pub(crate) async fn push(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    axum::Json(event): axum::Json<StreamResponse>,
) -> StatusCode {
    let Some(node) = event.metadata().get(key::NODE_ID).and_then(Value::as_str) else {
        return StatusCode::BAD_REQUEST;
    };
    let child_ref = format!("{node}/{}", event.task_id());
    let child = inner.store().child(&child_ref).ok().flatten();
    let token = headers
        .get(nh_a2a::ext::NOTIFICATION_TOKEN_HEADER)
        .and_then(|value| value.to_str().ok());
    let Some(child) = child.filter(|child| token == Some(child.token.as_str())) else {
        return StatusCode::UNAUTHORIZED;
    };
    match &event {
        StreamResponse::ArtifactUpdate(update)
            if update.artifact.name.as_deref() == Some("result") =>
        {
            let text: String = update
                .artifact
                .parts
                .iter()
                .filter_map(|part| part.text.as_deref())
                .collect::<Vec<_>>()
                .join("\n");
            let _ = inner
                .store()
                .set_child_text(&child.child_ref, &redact(&text));
        }
        StreamResponse::StatusUpdate(update) if update.status.state.is_final() => {
            let text = (update.status.state != TaskState::Completed)
                .then(|| update.status.message.as_ref().map(Message::text_content))
                .flatten();
            arrived(
                &inner,
                &child.child_ref,
                update.status.state.short(),
                text.as_deref(),
            );
        }
        _ => {}
    }
    StatusCode::NO_CONTENT
}

/// The status of a task that waits for its delegations.
pub(crate) fn waiting_status(child_ref: &str) -> nh_a2a::types::TaskStatus {
    let mut status = run::status(
        TaskState::InputRequired,
        Some(&format!("Waiting for the delegated task {child_ref}.")),
    );
    if let Some(message) = &mut status.message {
        message
            .metadata
            .insert(key::REASON.into(), reason::WAITING_FOR_CHILD.into());
        message
            .metadata
            .insert(key::CHILD_TASK_ID.into(), child_ref.into());
    }
    status
}

/// The newest delegation of a task that has not given its result to the task yet.
pub(crate) fn open_child(inner: &Inner, task_id: &str) -> Option<String> {
    inner
        .store()
        .children(task_id, &[ChildState::Pending, ChildState::Arrived])
        .ok()?
        .pop()
        .map(|child| child.child_ref)
}

/// Resumes a task in `INPUT_REQUIRED` / `waiting_for_child` with the results that are here.
/// Does nothing while a turn of the task runs: the end of the turn calls it again.
pub(crate) fn resume_if_ready(inner: &Arc<Inner>, task_id: &str) {
    if inner.running().contains_key(task_id) {
        return;
    }
    let Ok(Some(stored)) = inner.store().task(task_id) else {
        return;
    };
    if stored.task.status.state != TaskState::InputRequired
        || nh_a2a::ext::reason_of(&stored.task.status) != Some(reason::WAITING_FOR_CHILD)
    {
        return;
    }
    let Ok(results) = inner.store().children(task_id, &[ChildState::Arrived]) else {
        return;
    };
    if results.is_empty() {
        return;
    }
    let prompt = results
        .iter()
        .map(|child| {
            format!(
                "Delegated task {} ended with {}: {}",
                child.child_ref,
                child.result_state.as_deref().unwrap_or("COMPLETED"),
                child.result_text.as_deref().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if run::start(
        inner.clone(),
        task_id.to_owned(),
        Turn {
            prompt,
            resume: true,
        },
    ) {
        for child in &results {
            let _ = inner.store().mark_delivered(&child.child_ref);
        }
        tracing::info!(%task_id, results = results.len(), "the task resumes with child results");
    }
}

/// The unread inbox of a task as text for the prompt of a resume; empty when there is none.
pub(crate) fn inbox_text(inner: &Inner, task_id: &str) -> String {
    let messages = inner.store().take_inbox(task_id).unwrap_or_default();
    if messages.is_empty() {
        return String::new();
    }
    let mut text = String::from("\n\nMessages from other agents while you waited:");
    for message in messages {
        text.push_str(&format!("\n- From {}: {}", message.sender, message.text));
    }
    text
}

/// The fast path, on the node of a child: each event of a delegated task also goes to the
/// node of its parent, once, in order, with no retry.
pub(crate) async fn forward(
    inner: Arc<Inner>,
    mut events: tokio::sync::mpsc::UnboundedReceiver<nh_a2a::ext::LoggedEvent>,
) {
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap_or_default();
    while let Some(event) = events.recv().await {
        let config = inner.store().push_config(&event.task_id).ok().flatten();
        let Some((url, token)) = config else {
            continue;
        };
        let sent = http
            .post(&url)
            .header(nh_a2a::ext::NOTIFICATION_TOKEN_HEADER, token)
            .json(&event.event)
            .send()
            .await;
        if let Err(error) = sent {
            tracing::debug!(%url, %error, "the node of the parent did not take an event");
        }
    }
}

/// The read-only profile of `ask_node`.
pub(crate) const ASK_PROFILE: &str = profile::READ_ONLY;
