//! Sync with the nodes (protocol section 8, D09): the push endpoint, the catch-up, liveness and
//! the outbox.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use nh_a2a::app::{Delivery, topic};
use nh_a2a::ext::{
    CardPush, GetEventsRequest, GetEventsResponse, LoggedEvent, TaskInfo, code, key, method, seq_of,
};
use nh_a2a::rpc;
use nh_a2a::types::{AgentCard, ListTasksRequest, ListTasksResponse, StreamResponse, TaskState};
use nh_store::{Applied, OutboxRow};
use serde_json::{Value, json};

use crate::Inner;

/// How often the server reads the card of each online node.
const LIVENESS_EVERY: Duration = Duration::from_secs(30);
/// How often it tries a node that is offline, so a node that starts or wakes is seen soon.
const OFFLINE_PROBE_EVERY: Duration = Duration::from_secs(5);
/// Failures in a row before a node is offline.
const OFFLINE_AFTER: u32 = 3;
/// The first wait of the outbox; it doubles up to [`OUTBOX_MAX`].
const OUTBOX_MIN: Duration = Duration::from_secs(5);
const OUTBOX_MAX: Duration = Duration::from_secs(300);
/// The outbox looks for due rows at least this often.
const OUTBOX_TICK: Duration = Duration::from_secs(1);
const PAGE: u32 = 500;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Stores a card and tells the app connections when it changed.
fn store_card(inner: &Inner, node: &str, card: &AgentCard) {
    match inner.store().set_card(node, card) {
        Ok(true) => {
            tracing::info!(%node, version = %card.version, "the card of the node changed");
            inner.nodes_changed(node);
        }
        Ok(false) => {}
        Err(error) => tracing::error!(%node, %error, "could not store the card"),
    }
}

/// `POST /push/<node-id>`: one event of a node, or its card (`{"kind": "card", "card"}`).
pub(crate) async fn push(
    State(inner): State<Arc<Inner>>,
    Path(node): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> StatusCode {
    let Some(entry) = inner.config.node(&node) else {
        return StatusCode::UNAUTHORIZED;
    };
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    if !nh_a2a::bearer_matches(auth, &entry.token) {
        return StatusCode::UNAUTHORIZED;
    }
    if let Ok(push) = serde_json::from_slice::<CardPush>(&body)
        && push.kind == "card"
    {
        if push.card.name != node {
            return StatusCode::FORBIDDEN;
        }
        mark_online(&inner, &node);
        store_card(&inner, &node, &push.card);
        return StatusCode::NO_CONTENT;
    }
    let Ok(event) = serde_json::from_slice::<StreamResponse>(&body) else {
        return StatusCode::BAD_REQUEST;
    };
    let Some(seq) = seq_of(event.metadata()) else {
        return StatusCode::BAD_REQUEST;
    };
    if event
        .metadata()
        .get(key::NODE_ID)
        .and_then(Value::as_str)
        .is_some_and(|id| id != node)
    {
        return StatusCode::FORBIDDEN;
    }
    mark_online(&inner, &node);
    let logged = LoggedEvent {
        seq,
        task_id: event.task_id().to_owned(),
        event,
    };
    match apply(&inner, &node, &logged) {
        Ok(Applied::Applied { .. } | Applied::Old) => StatusCode::NO_CONTENT,
        Ok(Applied::Gap { last_seq }) => {
            tracing::info!(%node, last_seq, seq, "gap in the pushed events: pull");
            tokio::spawn(catch_up(inner.clone(), node));
            StatusCode::CONFLICT
        }
        Err(error) => {
            tracing::error!(%node, %error, "could not store a pushed event");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// Applies an event and tells the app connections.
fn apply(inner: &Inner, node: &str, logged: &LoggedEvent) -> Result<Applied, nh_store::Error> {
    let applied = inner.store().apply_event(node, logged)?;
    if let Applied::Applied { task_id, seq } = &applied {
        let id = format!("{node}/{task_id}");
        inner.changed(topic::TASKS, &id, *seq);
        inner.changed(&topic::task(node, task_id), &id, *seq);
        let state_changed = match &logged.event {
            StreamResponse::StatusUpdate(event) => {
                event.status.state != TaskState::Working || event.status.message.is_none()
            }
            _ => false,
        };
        if state_changed {
            inner.nodes_changed(node);
            queue_child_results(inner, node, task_id);
        }
    }
    Ok(applied)
}

/// The sure path of a child result (protocol section 9): when the replica shows a child that
/// ended and a parent that waits for it, the result goes to the node of the parent through the
/// outbox. The `messageId` comes from the child, so the outbox and the node keep one copy.
pub(crate) fn queue_child_results(inner: &Inner, node: &str, task_id: &str) {
    let due = match inner.store().child_results_due(node, task_id) {
        Ok(due) => due,
        Err(error) => {
            tracing::error!(%node, %task_id, %error, "could not read the child results");
            return;
        }
    };
    for result in due {
        let mut message = nh_a2a::types::Message::text(nh_a2a::types::Role::Agent, &result.text);
        message.message_id = format!("child-result-{}", result.child.replace('/', "-"));
        message.task_id = Some(result.parent_task.clone());
        message
            .metadata
            .insert(key::KIND.into(), json!(nh_a2a::ext::kind::CHILD_RESULT));
        message
            .metadata
            .insert(key::CHILD_TASK_ID.into(), json!(result.child));
        message
            .metadata
            .insert(key::CHILD_STATE.into(), json!(result.state.short()));
        let added = inner.store().outbox_add(
            &message.message_id,
            &result.parent_node,
            Some(&result.parent_task),
            method::SEND_MESSAGE,
            &send_message_params(&message),
        );
        match added {
            Ok(()) => {
                tracing::info!(parent = %format!("{}/{}", result.parent_node, result.parent_task),
                    child = %result.child, "queued a child result");
                inner.outbox_wake.notify_one();
            }
            Err(error) => tracing::error!(%error, "could not queue a child result"),
        }
    }
}

/// A sign of life from a node: when it was offline, pull its events and send its outbox.
fn mark_online(inner: &Arc<Inner>, node: &str) {
    match inner.store().set_online(node, true) {
        Ok(true) => {
            tracing::info!(%node, "node is online");
            inner.nodes_changed(node);
            tokio::spawn(catch_up(inner.clone(), node.to_owned()));
        }
        Ok(false) => {}
        Err(error) => tracing::error!(%node, %error, "could not store the node state"),
    }
    tokio::spawn(flush_node(inner.clone(), node.to_owned()));
}

/// Calls one JSON-RPC method on a node.
pub(crate) async fn call_node(
    inner: &Inner,
    node: &str,
    method: &str,
    params: Value,
) -> Result<Result<Value, rpc::Error>, String> {
    let entry = inner
        .config
        .node(node)
        .ok_or_else(|| format!("no node {node} in server.toml"))?;
    let response = inner
        .http
        .post(format!("{}/a2a", entry.url.trim_end_matches('/')))
        .bearer_auth(&entry.call_token)
        .json(&rpc::Request::new(nh_a2a::new_id(), method, params))
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("the node answered {}", response.status()));
    }
    let response: rpc::Response = response.json().await.map_err(|error| error.to_string())?;
    Ok(response.into_result())
}

/// Pulls the events of a node after the replica's `last_seq`, page by page (D09 rule 4).
pub(crate) async fn catch_up(inner: Arc<Inner>, node: String) {
    {
        let mut pulling = inner
            .pulling
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !pulling.insert(node.clone()) {
            return;
        }
    }
    if let Err(error) = pull(&inner, &node).await {
        tracing::info!(%node, %error, "catch-up stopped");
    }
    inner
        .pulling
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&node);
}

async fn pull(inner: &Inner, node: &str) -> Result<(), String> {
    loop {
        let after = inner.store().last_seq(node).map_err(|e| e.to_string())?;
        let params = serde_json::to_value(GetEventsRequest {
            after_seq: after,
            page_size: PAGE,
        })
        .map_err(|e| e.to_string())?;
        let result = call_node(inner, node, method::GET_EVENTS, params).await?;
        let page: GetEventsResponse = match result {
            Ok(value) => serde_json::from_value(value).map_err(|e| e.to_string())?,
            Err(error) if error.code == code::CURSOR_TOO_OLD => {
                let last_seq = error
                    .data
                    .as_ref()
                    .and_then(|data| data.get("lastSeq"))
                    .and_then(Value::as_u64)
                    .ok_or("the node gave no lastSeq with cursor_too_old")?;
                tracing::warn!(%node, after, last_seq, "the node log no longer has the next event: full resync");
                resync(inner, node).await?;
                inner
                    .store()
                    .set_last_seq(node, last_seq)
                    .map_err(|e| e.to_string())?;
                continue;
            }
            Err(error) => return Err(error.to_string()),
        };
        let mut applied = 0;
        for logged in &page.events {
            match apply(inner, node, logged).map_err(|e| e.to_string())? {
                Applied::Applied { .. } => applied += 1,
                Applied::Old => {}
                Applied::Gap { last_seq } => {
                    return Err(format!("the page skips from {last_seq} to {}", logged.seq));
                }
            }
        }
        if applied > 0 {
            tracing::info!(%node, applied, "pulled events");
        }
        let now = inner.store().last_seq(node).map_err(|e| e.to_string())?;
        if page.events.is_empty() || now >= page.last_seq {
            return Ok(());
        }
    }
}

/// The full resync of a node with `ListTasks` (protocol section 8): the replica of each task
/// becomes the task as the node has it.
async fn resync(inner: &Inner, node: &str) -> Result<(), String> {
    let mut token = String::new();
    let mut count = 0;
    loop {
        let params = serde_json::to_value(ListTasksRequest {
            page_size: Some(PAGE.min(500)),
            page_token: (!token.is_empty()).then(|| token.clone()),
        })
        .map_err(|e| e.to_string())?;
        let page: ListTasksResponse =
            match call_node(inner, node, method::LIST_TASKS, params).await? {
                Ok(value) => serde_json::from_value(value).map_err(|e| e.to_string())?,
                Err(error) => return Err(error.to_string()),
            };
        for task in &page.tasks {
            let Some(info) = task
                .metadata
                .get(key::TASK)
                .and_then(|info| serde_json::from_value::<TaskInfo>(info.clone()).ok())
            else {
                continue;
            };
            inner
                .store()
                .resync_task(node, task, &info)
                .map_err(|e| e.to_string())?;
            queue_child_results(inner, node, &task.id);
            inner.changed(
                &topic::task(node, &task.id),
                &format!("{node}/{}", task.id),
                0,
            );
            count += 1;
        }
        if page.next_page_token.is_empty() {
            break;
        }
        token = page.next_page_token;
    }
    inner.changed(topic::TASKS, node, 0);
    tracing::info!(%node, tasks = count, "full resync done");
    Ok(())
}

/// Reads the card of every online node every 30 s (protocol section 8, "Liveness"), and of
/// every offline node every 5 s. At start, it also pulls from every node that answers.
pub(crate) async fn liveness(inner: Arc<Inner>) {
    let mut failures: HashMap<String, u32> = HashMap::new();
    let mut next: HashMap<String, tokio::time::Instant> = HashMap::new();
    let mut pulled_at_start: HashSet<String> = HashSet::new();
    loop {
        let now = tokio::time::Instant::now();
        for entry in inner.config.nodes.clone() {
            let node = entry.id.clone();
            if next.get(&node).is_some_and(|at| *at > now) {
                continue;
            }
            let online = match read_card(&inner, &entry).await {
                Ok(card) => {
                    failures.remove(&node);
                    mark_online(&inner, &node);
                    refresh_card(&inner, &node, card).await;
                    if pulled_at_start.insert(node.clone()) {
                        tokio::spawn(catch_up(inner.clone(), node.clone()));
                    }
                    true
                }
                Err(error) => {
                    let count = failures.entry(node.clone()).or_default();
                    *count += 1;
                    tracing::debug!(%node, %error, failures = *count, "node did not answer");
                    if *count >= OFFLINE_AFTER
                        && matches!(inner.store().set_online(&node, false), Ok(true))
                    {
                        tracing::info!(%node, "node is offline");
                        inner.nodes_changed(&node);
                    }
                    *count < OFFLINE_AFTER
                        && inner
                            .store()
                            .node(&node)
                            .ok()
                            .flatten()
                            .is_some_and(|n| n.online)
                }
            };
            let wait = if online {
                LIVENESS_EVERY
            } else {
                OFFLINE_PROBE_EVERY
            };
            next.insert(node, tokio::time::Instant::now() + wait);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Reads the extended card when the version of the public card is not the stored one. A node
/// with no extended card gives its public card.
async fn refresh_card(inner: &Inner, node: &str, public: AgentCard) {
    let stored = inner
        .store()
        .node(node)
        .ok()
        .flatten()
        .and_then(|record| record.card);
    if stored.is_some_and(|card| card.version == public.version) {
        return;
    }
    let card = if public.capabilities.extended_agent_card {
        match call_node(
            inner,
            node,
            method::GET_EXTENDED_AGENT_CARD,
            serde_json::json!({}),
        )
        .await
        {
            Ok(Ok(value)) => serde_json::from_value(value).unwrap_or(public),
            Ok(Err(error)) => {
                tracing::debug!(%node, error = %error.message, "no extended card");
                public
            }
            Err(error) => {
                tracing::debug!(%node, %error, "could not read the extended card");
                return;
            }
        }
    } else {
        public
    };
    store_card(inner, node, &card);
}

async fn read_card(inner: &Inner, entry: &crate::config::NodeEntry) -> Result<AgentCard, String> {
    let response = inner
        .http
        .get(format!(
            "{}/.well-known/agent-card.json",
            entry.url.trim_end_matches('/')
        ))
        .bearer_auth(&entry.call_token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("the node answered {}", response.status()));
    }
    response.json().await.map_err(|e| e.to_string())
}

/// Sends the due rows of the outbox, without end.
pub(crate) async fn outbox(inner: Arc<Inner>) {
    loop {
        let due = inner.store().outbox_due(now_ms(), None);
        match due {
            Ok(rows) => {
                for row in rows {
                    deliver(&inner, row).await;
                }
            }
            Err(error) => tracing::error!(%error, "could not read the outbox"),
        }
        let _ = tokio::time::timeout(OUTBOX_TICK, inner.outbox_wake.notified()).await;
    }
}

/// Sends every pending row of one node now, whatever its time.
pub(crate) async fn flush_node(inner: Arc<Inner>, node: String) {
    let rows = match inner.store().outbox_due(now_ms(), Some(&node)) {
        Ok(rows) => rows,
        Err(error) => {
            tracing::error!(%error, "could not read the outbox");
            return;
        }
    };
    for row in rows {
        deliver(&inner, row).await;
    }
}

/// Sends one row. The same `messageId` goes with every try, so the node applies it once.
pub(crate) async fn deliver(inner: &Inner, row: OutboxRow) -> Delivery {
    {
        let mut sending = inner
            .sending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !sending.insert(row.id) {
            return Delivery::Queued;
        }
    }
    let delivery = deliver_inner(inner, &row).await;
    inner
        .sending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&row.id);
    delivery
}

async fn deliver_inner(inner: &Inner, row: &OutboxRow) -> Delivery {
    let store_result = match call_node(inner, &row.node_id, &row.method, row.params.clone()).await {
        Ok(Ok(_)) => {
            tracing::info!(node = %row.node_id, method = %row.method, "outbox message delivered");
            let store = inner.store();
            let _ = store.answer_state(&row.message_id, "delivered");
            store
                .outbox_done(row.id, true, None)
                .map(|()| Delivery::Delivered)
        }
        Ok(Err(error)) if error.code == code::BUSY => retry(inner, row, &error.message),
        Ok(Err(error)) if error.code == code::ALREADY_ANSWERED => {
            let store = inner.store();
            let _ = store.answer_state(&row.message_id, "already_answered");
            store
                .outbox_done(row.id, false, Some(&error.to_string()))
                .map(|()| Delivery::AlreadyAnswered)
        }
        Ok(Err(error)) => {
            tracing::warn!(node = %row.node_id, method = %row.method, %error, "the node refused an outbox message");
            let store = inner.store();
            let result = store.outbox_done(row.id, false, Some(&error.to_string()));
            let _ = store.answer_state(&row.message_id, "failed");
            if row.method == method::SEND_MESSAGE
                && let Some(task_id) = &row.task_id
            {
                let _ = store.fail_pending_task(&row.node_id, task_id, &error.message);
            }
            result.map(|()| Delivery::Failed)
        }
        Err(error) => retry(inner, row, &error),
    };
    if let Some(task_id) = &row.task_id {
        let id = format!("{}/{task_id}", row.node_id);
        inner.changed(&topic::task(&row.node_id, task_id), &id, 0);
        inner.changed(topic::TASKS, &id, 0);
    }
    inner.nodes_changed(&row.node_id);
    store_result.unwrap_or_else(|error| {
        tracing::error!(%error, "could not store the outbox state");
        Delivery::Queued
    })
}

/// Plans the next try of a row, with a back-off from 5 s to 5 min.
fn retry(inner: &Inner, row: &OutboxRow, error: &str) -> Result<Delivery, nh_store::Error> {
    let wait = OUTBOX_MIN
        .saturating_mul(2u32.saturating_pow(row.attempts.min(10)))
        .min(OUTBOX_MAX);
    tracing::debug!(node = %row.node_id, %error, ?wait, "outbox message waits");
    let next = now_ms() + i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
    inner
        .store()
        .outbox_retry(row.id, next, error)
        .map(|()| Delivery::Queued)
}

/// A JSON-RPC params value for `SendMessage`.
pub(crate) fn send_message_params(message: &nh_a2a::types::Message) -> Value {
    json!({"message": message, "configuration": {"returnImmediately": true}})
}
