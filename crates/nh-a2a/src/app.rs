//! The app API: JSON-RPC 2.0 over one WebSocket at `ws://<server>:7700/app` (protocol
//! section 11). The server is the only side that answers; the CLI and later `nh tui` call it.

use serde::{Deserialize, Serialize};

use crate::types::{Task, TaskState};

/// The method names.
pub mod method {
    pub const HELLO: &str = "hello";
    pub const NODES_LIST: &str = "nodes.list";
    /// `{node}` to the extended card of the node.
    pub const NODES_CARD: &str = "nodes.card";
    pub const TASKS_LIST: &str = "tasks.list";
    pub const TASKS_GET: &str = "tasks.get";
    pub const TASKS_CREATE: &str = "tasks.create";
    pub const TASKS_CANCEL: &str = "tasks.cancel";
    pub const TASKS_ANSWER: &str = "tasks.answer";
    pub const TASKS_RETRY: &str = "tasks.retry";
    pub const SUBSCRIBE: &str = "subscribe";
    /// The notification of the server.
    pub const CHANGED: &str = "changed";
}

/// The topics of `subscribe`.
pub mod topic {
    pub const NODES: &str = "nodes";
    pub const TASKS: &str = "tasks";

    /// The topic of one task: `task:<node>/<taskId>`.
    pub fn task(node: &str, task_id: &str) -> String {
        format!("task:{node}/{task_id}")
    }
}

/// The params of `hello`, the first frame of a connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub token: String,
    pub app_id: String,
    pub version: String,
}

/// The result of `hello`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Welcome {
    pub server_version: String,
}

/// One row of `nodes.list`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeRow {
    pub node: String,
    pub description: String,
    pub online: bool,
    /// The number of tasks that run now (`SUBMITTED`, `WORKING`).
    pub busy: u32,
    pub harnesses: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
    /// Messages for this node that wait in the outbox.
    pub queued: u32,
}

/// The params of `tasks.list`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListTasks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<TaskState>,
    /// The `cursor` of the last page, to read the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// One row of a task list, newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRow {
    pub node: String,
    pub task_id: String,
    pub title: String,
    pub state: TaskState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub harness: String,
    pub created_at: String,
    pub updated_at: String,
    /// The last progress line, or the status text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_text: Option<String>,
    /// `true` while the message that creates the task waits in the outbox.
    #[serde(default)]
    pub queued: bool,
}

/// The result of `tasks.list`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPage {
    pub tasks: Vec<TaskRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// The params of `tasks.get` and `tasks.cancel`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRef {
    pub node: String,
    pub task_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// The result of `tasks.get`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDetail {
    pub row: TaskRow,
    pub prompt: String,
    /// The task as the replica has it: status, history of status messages, artifacts.
    pub task: Task,
    /// The `neohar.seq` of the last event that the replica applied to this task.
    pub version: u64,
    /// The open question, when the task waits for a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<crate::ext::Question>,
    /// `<node>/<taskId>` of the task that delegated this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The tasks that this task delegated, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TaskRow>,
}

/// The params of `tasks.answer`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerTask {
    pub node: String,
    pub task_id: String,
    pub question_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// The params of `tasks.retry`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryTask {
    pub node: String,
    pub task_id: String,
    /// What to tell the agent; default "continue".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// The params of `tasks.create`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTask {
    pub node: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A repeat with the same id returns the first answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// How far a message to a node got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// In the outbox; the server retries until the node takes it.
    Queued,
    /// The node took it.
    Delivered,
    /// The node refused it; it is not retried.
    Failed,
    /// `tasks.answer` only: the question has an answer already.
    AlreadyAnswered,
}

/// The result of `tasks.create`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    pub node: String,
    pub task_id: String,
    pub delivery: Delivery,
}

/// The result of `tasks.cancel`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivered {
    pub delivery: Delivery,
}

/// The params of `subscribe`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscribe {
    pub topics: Vec<String>,
}

/// The params of the `changed` notification. The app reads what changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    pub topic: String,
    pub id: String,
    pub version: u64,
}
