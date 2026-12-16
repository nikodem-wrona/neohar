//! The local listener of the node tools: `POST /local/<taskId>` on `127.0.0.1`, called by
//! `nh mcp --task <taskId>` with the token of that task (protocol section 9).

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use nh_a2a::ext::{FindNodes, NodeCardRequest, Question, registry};
use nh_a2a::types::TaskState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Inner;
use crate::permission::Decision;
use crate::run::{redact, status, while_working};

/// A call of a node tool.
#[derive(Debug, Deserialize, Serialize)]
pub struct ToolCall {
    pub tool: String,
    #[serde(default)]
    pub arguments: Value,
}

/// The answer to a tool call: the text for the agent.
#[derive(Debug, Deserialize, Serialize)]
pub struct ToolResult {
    pub text: String,
    #[serde(default)]
    pub is_error: bool,
}

pub(crate) fn router(inner: Arc<Inner>) -> Router {
    Router::new()
        .route("/local/{task}", post(call))
        .with_state(inner)
}

fn result(text: impl Into<String>, is_error: bool) -> Response {
    axum::Json(ToolResult {
        text: text.into(),
        is_error,
    })
    .into_response()
}

async fn call(
    State(inner): State<Arc<Inner>>,
    Path(task_id): Path<String>,
    headers: HeaderMap,
    axum::Json(call): axum::Json<ToolCall>,
) -> Response {
    let expected = inner.tokens().get(&task_id).cloned();
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    if !expected.is_some_and(|token| nh_a2a::bearer_matches(given, &token)) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let text = |key: &str| {
        call.arguments
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_owned()
    };
    match call.tool.as_str() {
        "report_progress" => {
            let line = nh_runner::clip(&text("text"), 200);
            if line.is_empty() {
                return result("Give the text of the progress line.", true);
            }
            if inner.progress_due(&task_id)
                && let Err(error) =
                    while_working(&inner, &task_id, status(TaskState::Working, Some(&line)))
            {
                return result(format!("The node could not store it: {error}"), true);
            }
            result("ok", false)
        }
        "ask_question" => {
            let question_text = redact(&text("text"));
            if question_text.is_empty() {
                return result("Give the text of the question.", true);
            }
            let options = call
                .arguments
                .get("options")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(redact)
                        .collect::<Vec<_>>()
                })
                .filter(|list| !list.is_empty());
            let question = Question {
                question_id: nh_a2a::new_id(),
                text: question_text,
                options,
                asked_at: nh_a2a::now(),
                permission: None,
            };
            let asked = {
                let mut store = inner.store();
                match store.task(&task_id) {
                    Ok(Some(task)) if task.task.status.state == TaskState::Working => {
                        store.ask(&task_id, &question).map(|_| true)
                    }
                    Ok(_) => Ok(false),
                    Err(error) => Err(error),
                }
            };
            match asked {
                Ok(true) => {
                    inner.push_wake.notify_one();
                    tracing::info!(%task_id, "the agent asked a question");
                    result(
                        "Question sent. End your turn now. The answer comes as your next prompt.",
                        false,
                    )
                }
                Ok(false) => result("The task is not working now: end your turn.", true),
                Err(error) => result(format!("The node could not store it: {error}"), true),
            }
        }
        "approve" => {
            // `claude --permission-prompt-tool`: `{tool_name, input, tool_use_id}` in, and
            // `{behavior: "allow", updatedInput}` or `{behavior: "deny", message}` out.
            let tool = text("tool_name");
            let input = call
                .arguments
                .get("input")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            let permission = nh_a2a::ext::Permission {
                detail: crate::permission::detail_of(&tool, &input),
                tool,
            };
            let why = input
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let reply = match crate::permission::request(&inner, &task_id, permission, &why).await {
                Decision::Allow => serde_json::json!({"behavior": "allow", "updatedInput": input}),
                Decision::Deny(message) => {
                    serde_json::json!({"behavior": "deny", "message": message})
                }
            };
            result(reply.to_string(), false)
        }
        "request_command" => {
            let command = text("command");
            if command.is_empty() {
                return result("Give the command.", true);
            }
            let permission = nh_a2a::ext::Permission {
                tool: crate::permission::SHELL.into(),
                detail: command.clone(),
            };
            match crate::permission::request(&inner, &task_id, permission, &text("reason")).await {
                Decision::Allow => {
                    let folder = inner
                        .store()
                        .task(&task_id)
                        .ok()
                        .flatten()
                        .and_then(|stored| stored.folder)
                        .unwrap_or_default();
                    tracing::info!(%task_id, "the node runs an allowed command");
                    let (ok, output) =
                        crate::permission::run_command(std::path::Path::new(&folder), &command)
                            .await;
                    result(output, !ok)
                }
                Decision::Deny(message) => result(message, true),
            }
        }
        "find_nodes" => {
            let tags = call
                .arguments
                .get("tags")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .filter(|list| !list.is_empty());
            let params = serde_json::to_value(FindNodes { tags }).unwrap_or_default();
            registry(&inner, registry::FIND, params).await
        }
        "get_node_card" => {
            let node = text("node");
            if node.is_empty() {
                return result("Give the id of the node.", true);
            }
            let params = serde_json::to_value(NodeCardRequest { node }).unwrap_or_default();
            registry(&inner, registry::CARD, params).await
        }
        "delegate_task" | "ask_node" => {
            let node = text("node");
            let ask = call.tool == "ask_node";
            let prompt = if ask {
                text("question")
            } else {
                text("prompt")
            };
            if node.is_empty() || prompt.is_empty() {
                let what = if ask {
                    "node and question"
                } else {
                    "node and prompt"
                };
                return result(format!("Give the {what}."), true);
            }
            let project = (!ask).then(|| text("project")).filter(|p| !p.is_empty());
            if !ask && project.is_none() {
                return result(
                    "Give the project: a project id from the card of the node.",
                    true,
                );
            }
            let harness = Some(text("harness"))
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| "any".into());
            let profile = if ask {
                Some(crate::delegate::ASK_PROFILE.to_owned())
            } else {
                Some(text("profile")).filter(|p| !p.is_empty())
            };
            let (text, is_error) = crate::delegate::delegate(
                &inner,
                &task_id,
                crate::delegate::Delegation {
                    node,
                    prompt,
                    project,
                    harness,
                    profile,
                },
            )
            .await;
            result(text, is_error)
        }
        "send_message" => {
            let to = text("task");
            let body = text("text");
            if to.is_empty() || body.is_empty() {
                return result("Give the task (<node>/<taskId>) and the text.", true);
            }
            let (text, is_error) =
                crate::delegate::send_agent_message(&inner, &task_id, &to, &body).await;
            result(text, is_error)
        }
        other => result(format!("No tool {other}."), true),
    }
}

/// Calls the registry of the server (`/registry`, protocol section 9) and gives the result as
/// JSON text. When the server does not answer, the last answer to the same call is used.
async fn registry(inner: &Inner, method: &str, params: Value) -> Response {
    let key = format!("{method} {params}");
    match call_registry(inner, method, params).await {
        Ok(value) => {
            inner
                .registry_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key, value.clone());
            result(pretty(&value), false)
        }
        Err(Failure::Refused(message)) => result(message, true),
        Err(Failure::Down(error)) => {
            let cached = inner
                .registry_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&key)
                .cloned();
            match cached {
                Some(value) => result(
                    format!(
                        "The server did not answer; this is its last answer, which can be old.\n{}",
                        pretty(&value)
                    ),
                    false,
                ),
                None => result(format!("The server did not answer: {error}"), true),
            }
        }
    }
}

pub(crate) enum Failure {
    /// The server answered with an error: the text for the agent.
    Refused(String),
    /// No answer.
    Down(String),
}

pub(crate) async fn call_registry(
    inner: &Inner,
    method: &str,
    params: Value,
) -> Result<Value, Failure> {
    let url = format!("{}/registry", inner.config.server.url.trim_end_matches('/'));
    let request = nh_a2a::rpc::Request::new(Value::from(1), method, params);
    let response = inner
        .http
        .post(url)
        .bearer_auth(&inner.config.server.token)
        .json(&request)
        .send()
        .await
        .map_err(|error| Failure::Down(error.to_string()))?;
    if !response.status().is_success() {
        return Err(Failure::Down(format!(
            "the server answered {}",
            response.status()
        )));
    }
    let response: nh_a2a::rpc::Response = response
        .json()
        .await
        .map_err(|error| Failure::Down(error.to_string()))?;
    match (response.result, response.error) {
        (_, Some(error)) => Err(Failure::Refused(error.message)),
        (Some(value), None) => Ok(value),
        (None, None) => Err(Failure::Down("an empty answer".into())),
    }
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}
