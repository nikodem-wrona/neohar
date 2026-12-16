//! The `neohar` extensions of A2A (protocol sections 3, 4, 8 and 12).

use serde::{Deserialize, Serialize};

use crate::types::{Metadata, StreamResponse};

/// The URNs of the extensions in the node card.
pub mod uri {
    pub const EVENTS: &str = "urn:neohar:ext:events:v1";
    pub const QUESTION: &str = "urn:neohar:ext:question:v1";
    pub const TASK: &str = "urn:neohar:ext:task:v1";
    pub const HARNESSES: &str = "urn:neohar:ext:harnesses:v1";
    pub const PROJECTS: &str = "urn:neohar:ext:projects:v1";
    pub const PROFILES: &str = "urn:neohar:ext:profiles:v1";
    /// Extended card: the tools of the device.
    pub const TOOLS: &str = "urn:neohar:ext:tools:v1";
    /// Extended card: the hardware of the device.
    pub const DEVICE: &str = "urn:neohar:ext:device:v1";
}

/// The `neohar.` keys in `metadata`.
pub mod key {
    /// `message.metadata` of a new task: `"claude" | "codex" | "gemini" | "any"`.
    pub const HARNESS: &str = "neohar.harness";
    /// `message.metadata` of a new task: a project id of the node card.
    pub const PROJECT: &str = "neohar.project";
    /// `message.metadata` of a new task: a permission profile.
    pub const PROFILE: &str = "neohar.profile";
    /// `message.metadata` of a new task: `{kind, id}` of who asked.
    pub const ORIGIN: &str = "neohar.origin";
    /// `message.metadata` of a new task: the depth of a delegation.
    pub const DEPTH: &str = "neohar.depth";
    /// `message.metadata` of a new task: a short title.
    pub const TITLE: &str = "neohar.title";
    /// `message.metadata` of a new task: the task id that the caller chose. The server sets it,
    /// so `tasks.create` can give the id while the message waits in the outbox.
    pub const TASK_ID: &str = "neohar.taskId";
    /// `status.message.metadata`: why the task is in its state.
    pub const REASON: &str = "neohar.reason";
    /// Event `metadata`: the per-node sequence number of the event.
    pub const SEQ: &str = "neohar.seq";
    /// Event `metadata`: the node that owns the task.
    pub const NODE_ID: &str = "neohar.nodeId";
    /// Event `metadata` of the `SUBMITTED` event: the [`TaskInfo`] of the task.
    pub const TASK: &str = "neohar.task";
    /// `message.metadata` of an answer: the question it answers.
    pub const QUESTION_ID: &str = "neohar.questionId";
    /// `message.metadata` of an answer: the app that answered.
    pub const ANSWERED_BY: &str = "neohar.answeredBy";
    /// `message.metadata` of a retry of a `FAILED` task.
    pub const RETRY: &str = "neohar.retry";
    /// `status.message.metadata` of a `usage_limit`: when the node resumes the task.
    pub const UNTIL: &str = "neohar.until";
    /// `message.metadata` of a delegation: `<node>/<taskId>` of the parent task.
    pub const PARENT_TASK_ID: &str = "neohar.parentTaskId";
    /// `message.metadata` of a message to a task that exists: `agent_message` or
    /// `child_result` (see [`super::kind`]).
    pub const KIND: &str = "neohar.kind";
    /// `message.metadata` of an agent message: `<node>/<taskId>` of the sender.
    pub const FROM: &str = "neohar.from";
    /// `status.message.metadata` of `waiting_for_child`, and `message.metadata` of a child
    /// result: `<node>/<taskId>` of the child.
    pub const CHILD_TASK_ID: &str = "neohar.childTaskId";
    /// `message.metadata` of a child result: the final state of the child, for example
    /// `COMPLETED`.
    pub const CHILD_STATE: &str = "neohar.childState";
}

/// The `neohar.kind` values of a message to a task that exists (protocol sections 7 and 9).
pub mod kind {
    /// A message from another agent: it goes to the inbox of the task.
    pub const AGENT_MESSAGE: &str = "agent_message";
    /// The result of a delegated task, from the server (the sure path).
    pub const CHILD_RESULT: &str = "child_result";
}

/// The header of a push to the node of a parent task (A2A push notifications).
pub const NOTIFICATION_TOKEN_HEADER: &str = "X-A2A-Notification-Token";

/// The A2A JSON-RPC method names that neohar uses.
pub mod method {
    pub const SEND_MESSAGE: &str = "SendMessage";
    pub const GET_TASK: &str = "GetTask";
    pub const CANCEL_TASK: &str = "CancelTask";
    pub const GET_EVENTS: &str = "neohar/GetEvents";
    pub const LIST_TASKS: &str = "ListTasks";
    /// A2A: the card with the extensions that need a token.
    pub const GET_EXTENDED_AGENT_CARD: &str = "GetExtendedAgentCard";
}

/// The JSON-RPC methods of the registry of the server (`/registry`, protocol section 9).
pub mod registry {
    /// `{tags?}` to a list of [`super::NodeSummary`].
    pub const FIND: &str = "registry.find";
    /// `{node}` to the extended card of that node.
    pub const CARD: &str = "registry.card";
}

/// JSON-RPC error codes: A2A's and ours.
pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL: i64 = -32603;
    /// A2A `TaskNotFoundError`.
    pub const TASK_NOT_FOUND: i64 = -32001;
    /// A2A `TaskNotCancelableError`.
    pub const TASK_NOT_CANCELABLE: i64 = -32002;
    /// A2A `UnsupportedOperationError`.
    pub const UNSUPPORTED_OPERATION: i64 = -32004;
    /// `neohar.already_answered`.
    pub const ALREADY_ANSWERED: i64 = -32050;
    /// `neohar.cursor_too_old`.
    pub const CURSOR_TOO_OLD: i64 = -32051;
    /// `neohar.node_offline`.
    pub const NODE_OFFLINE: i64 = -32052;
    /// `neohar.not_allowed`.
    pub const NOT_ALLOWED: i64 = -32053;
    /// `neohar.busy`: a turn of the task runs now; the server tries again later.
    pub const BUSY: i64 = -32054;
    /// The app API: no `hello` with a good token.
    pub const UNAUTHORIZED: i64 = -32060;
    /// The app API: no such node.
    pub const UNKNOWN_NODE: i64 = -32061;
}

/// The permission profiles.
pub mod profile {
    pub const READ_ONLY: &str = "read-only";
    pub const EDIT_IN_FOLDER: &str = "edit-in-folder";
    pub const FULL: &str = "full";
}

/// The `neohar.reason` values.
pub mod reason {
    pub const HARNESS_ERROR: &str = "harness_error";
    pub const NODE_RESTART: &str = "node_restart";
    pub const NO_SESSION: &str = "no_session";
    pub const BAD_PROJECT: &str = "bad_project";
    pub const BAD_HARNESS: &str = "bad_harness";
    pub const BAD_PROFILE: &str = "bad_profile";
    pub const TOO_DEEP: &str = "too_deep";
    /// Ours: the task carried no prompt.
    pub const NO_PROMPT: &str = "no_prompt";
    /// Ours: a status message that is a progress line.
    pub const PROGRESS: &str = "progress";
    /// `INPUT_REQUIRED`: an agent question waits for a person.
    pub const QUESTION: &str = "question";
    /// `WORKING`: the subscription of the harness is at its limit; see `neohar.until`.
    pub const USAGE_LIMIT: &str = "usage_limit";
    /// `INPUT_REQUIRED`: a delegated task runs; see `neohar.childTaskId`.
    pub const WAITING_FOR_CHILD: &str = "waiting_for_child";
    /// `INPUT_REQUIRED`: the agent needs a permission from a person (slice 9).
    pub const PERMISSION: &str = "permission";
}

/// The answers to a permission request (slice 9). An answer that is none of them denies, and
/// the agent reads it.
pub mod permission {
    pub const ALLOW: &str = "Allow";
    pub const ALWAYS_ALLOW: &str = "Always allow";
    pub const DENY: &str = "Deny";
    /// The options of a permission request, in this order.
    pub const OPTIONS: [&str; 3] = [ALLOW, ALWAYS_ALLOW, DENY];
}

/// A tool of the device, in `urn:neohar:ext:tools:v1`. `version` is `None` for an extra name of
/// `node.toml` that the node could not run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// The hardware of the device, in `urn:neohar:ext:device:v1`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// `macos`, `windows`, `linux`.
    pub os: String,
    /// `aarch64`, `x86_64`.
    pub arch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<String>,
    /// Logical CPUs.
    #[serde(default)]
    pub cpus: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_gb: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<String>,
}

/// A skill in a [`NodeSummary`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// One node in the answer of `find_nodes` and `registry.find`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeSummary {
    pub node: String,
    pub description: String,
    pub skills: Vec<SkillSummary>,
    /// The ids of the harnesses that the node found.
    pub harnesses: Vec<String>,
    pub online: bool,
    pub busy: bool,
}

/// The params of `registry.find`: with tags, only the nodes with a skill that has one of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindNodes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// The params of `registry.card` and of the app method `nodes.card`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeCardRequest {
    pub node: String,
}

/// The body of `POST /push/<node>` that carries a card instead of an event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardPush {
    /// Always `"card"`.
    pub kind: String,
    pub card: crate::types::AgentCard,
}

/// `neohar.origin`: who asked for a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// `"app"` or `"node"`.
    pub kind: String,
    /// An app id, or `<node>/<taskId>`.
    pub id: String,
}

/// The facts of a task that are not in A2A events. The node puts them in the `metadata` of the
/// first event of a task under [`key::TASK`], so the server can build its replica from the
/// events alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfo {
    pub title: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub harness: String,
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    pub created_at: String,
    /// For a delegation: `<node>/<taskId>` of the parent task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_task_id: Option<String>,
    /// 0 for a task from an app; the depth of the parent + 1 for a delegation.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub depth: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// The params of `neohar/GetEvents`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetEventsRequest {
    pub after_seq: u64,
    #[serde(default = "default_page")]
    pub page_size: u32,
}

fn default_page() -> u32 {
    500
}

/// One event of the node log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoggedEvent {
    pub seq: u64,
    pub task_id: String,
    pub event: StreamResponse,
}

/// The result of `neohar/GetEvents`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetEventsResponse {
    pub events: Vec<LoggedEvent>,
    /// The last `seq` in the node log.
    pub last_seq: u64,
}

/// The `neohar.seq` of an event, if it has one.
pub fn seq_of(metadata: &Metadata) -> Option<u64> {
    metadata.get(key::SEQ).and_then(serde_json::Value::as_u64)
}

/// The `neohar.reason` of a status message, if it has one.
pub fn reason_of(status: &crate::types::TaskStatus) -> Option<&str> {
    status
        .message
        .as_ref()
        .and_then(|message| message.meta_str(key::REASON))
}

/// The data part of a question (protocol section 6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionData {
    pub question_id: String,
    pub options: Option<Vec<String>>,
    pub asked_at: String,
    /// Only in a permission request: what the agent wants to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<Permission>,
}

/// What an agent asks to do (slice 9): a tool of the harness and what it acts on, for
/// example `Bash` and `open -a Steam`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permission {
    pub tool: String,
    /// The command, the path or the URL; empty when the tool acts on nothing of that kind.
    #[serde(default)]
    pub detail: String,
}

/// An open question, read from a status in `INPUT_REQUIRED` with the reason `question`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub question_id: String,
    pub text: String,
    pub options: Option<Vec<String>>,
    pub asked_at: String,
    /// A permission request has this; a question of the agent does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<Permission>,
}

impl Question {
    /// The open question of a status, if it has one.
    pub fn from_status(status: &crate::types::TaskStatus) -> Option<Self> {
        if status.state != crate::types::TaskState::InputRequired
            || !matches!(
                reason_of(status),
                Some(reason::QUESTION | reason::PERMISSION)
            )
        {
            return None;
        }
        let message = status.message.as_ref()?;
        let data: QuestionData = message
            .parts
            .iter()
            .find_map(|part| part.data.clone())
            .and_then(|data| serde_json::from_value(data).ok())?;
        Some(Self {
            question_id: data.question_id,
            text: message.text_content(),
            options: data.options,
            asked_at: data.asked_at,
            permission: data.permission,
        })
    }

    /// The status message of a question.
    pub fn to_message(&self) -> crate::types::Message {
        let mut message = crate::types::Message::text(crate::types::Role::Agent, self.text.clone());
        message.parts.push(crate::types::Part::data(
            serde_json::to_value(QuestionData {
                question_id: self.question_id.clone(),
                options: self.options.clone(),
                asked_at: self.asked_at.clone(),
                permission: self.permission.clone(),
            })
            .unwrap_or_default(),
        ));
        let why = if self.permission.is_some() {
            reason::PERMISSION
        } else {
            reason::QUESTION
        };
        message.metadata.insert(key::REASON.into(), why.into());
        message
    }
}
