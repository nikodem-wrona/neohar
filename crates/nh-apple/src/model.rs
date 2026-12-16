//! The records that the apps show, made from the app API types of `nh-a2a`.

use std::collections::HashMap;

use nh_a2a::app;
use nh_a2a::ext::{self, uri};
use nh_a2a::types::{AgentCard, TaskState as WireState};
use serde_json::Value;

/// The state of a task, without the `TASK_STATE_` prefix of the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TaskState {
    Submitted,
    Working,
    InputRequired,
    Completed,
    Failed,
    Canceled,
    Rejected,
    /// `UNSPECIFIED` or `AUTH_REQUIRED`: neohar does not use them.
    Other,
}

impl From<WireState> for TaskState {
    fn from(state: WireState) -> Self {
        match state {
            WireState::Submitted => Self::Submitted,
            WireState::Working => Self::Working,
            WireState::InputRequired => Self::InputRequired,
            WireState::Completed => Self::Completed,
            WireState::Failed => Self::Failed,
            WireState::Canceled => Self::Canceled,
            WireState::Rejected => Self::Rejected,
            WireState::Unspecified | WireState::AuthRequired => Self::Other,
        }
    }
}

/// One row of `nodes.list`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SwarmNode {
    pub node: String,
    pub description: String,
    pub online: bool,
    /// The tasks that run now.
    pub busy: u32,
    /// The messages for the node that wait in the outbox of the server.
    pub queued: u32,
    pub harnesses: Vec<String>,
    pub last_seen: Option<String>,
}

impl From<app::NodeRow> for SwarmNode {
    fn from(row: app::NodeRow) -> Self {
        Self {
            node: row.node,
            description: row.description,
            online: row.online,
            busy: row.busy,
            queued: row.queued,
            harnesses: row.harnesses,
            last_seen: row.last_seen,
        }
    }
}

/// One row of a task list.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaskItem {
    pub node: String,
    pub task_id: String,
    pub title: String,
    pub state: TaskState,
    /// `neohar.reason`, for example `question`, `permission` or `usage_limit`.
    pub reason: Option<String>,
    pub project: Option<String>,
    pub harness: String,
    pub created_at: String,
    pub updated_at: String,
    /// The last progress line, or the status text.
    pub status_text: Option<String>,
    /// The message that starts the task waits in the outbox.
    pub queued: bool,
    /// The task cannot change any more: no cancel.
    pub ended: bool,
}

impl From<app::TaskRow> for TaskItem {
    fn from(row: app::TaskRow) -> Self {
        Self {
            ended: row.state.is_final(),
            node: row.node,
            task_id: row.task_id,
            title: row.title,
            state: row.state.into(),
            reason: row.reason,
            project: row.project,
            harness: row.harness,
            created_at: row.created_at,
            updated_at: row.updated_at,
            status_text: row.status_text,
            queued: row.queued,
        }
    }
}

/// A list of tasks, newest first, and the alerts since the last list.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaskList {
    pub tasks: Vec<TaskItem>,
    pub alerts: Vec<TaskAlert>,
}

/// A change that the person must see: a task that waits for them, or a task that ended.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaskAlert {
    pub node: String,
    pub task_id: String,
    /// For example `mac-1 waits for you`.
    pub title: String,
    /// The title of the task.
    pub body: String,
    pub state: TaskState,
    /// The open question, so that the notification can take the answer.
    pub question: Option<TaskQuestion>,
}

/// What an agent asks to do (slice 9).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaskPermission {
    pub tool: String,
    /// The command, the path or the URL. Can be empty.
    pub detail: String,
}

/// The open question of a task.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaskQuestion {
    pub question_id: String,
    pub text: String,
    /// Empty when the agent gave no options.
    pub options: Vec<String>,
    pub asked_at: String,
    /// Only in a permission request. Its options are Allow, Always allow and Deny.
    pub permission: Option<TaskPermission>,
}

impl From<ext::Question> for TaskQuestion {
    fn from(question: ext::Question) -> Self {
        Self {
            question_id: question.question_id,
            text: question.text,
            options: question.options.unwrap_or_default(),
            asked_at: question.asked_at,
            permission: question.permission.map(|permission| TaskPermission {
                tool: permission.tool,
                detail: permission.detail,
            }),
        }
    }
}

/// One status message of the history of a task.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HistoryLine {
    pub text: String,
    pub reason: Option<String>,
}

/// A file that the task changed.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ChangedFile {
    pub path: String,
    /// `added`, `modified` or `deleted`.
    pub change: String,
}

/// One task with all that the detail page shows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TaskInfo {
    pub item: TaskItem,
    pub prompt: String,
    pub history: Vec<HistoryLine>,
    pub question: Option<TaskQuestion>,
    /// The final message of the harness, when the task completed.
    pub summary: Option<String>,
    /// `None` when the result has no list; an empty list when nothing changed.
    pub changed_files: Option<Vec<ChangedFile>>,
    /// `<node>/<taskId>` of the task that delegated this one.
    pub parent: Option<String>,
    /// The tasks that this one delegated, oldest first.
    pub children: Vec<TaskItem>,
    /// The `seq` of the last event that the server applied to the task.
    pub version: u64,
}

impl From<app::TaskDetail> for TaskInfo {
    fn from(detail: app::TaskDetail) -> Self {
        let history = detail
            .task
            .history
            .iter()
            .map(|message| HistoryLine {
                text: message.text_content().trim().to_owned(),
                reason: message.meta_str(ext::key::REASON).map(str::to_owned),
            })
            .filter(|line| !line.text.is_empty())
            .collect();
        let mut summary = None;
        let mut changed_files = None;
        let result = detail
            .task
            .artifacts
            .iter()
            .find(|artifact| artifact.name.as_deref() == Some("result"));
        for part in result.map(|a| a.parts.as_slice()).unwrap_or_default() {
            if let Some(text) = &part.text {
                summary = Some(text.trim().to_owned());
            }
            if let Some(files) = part
                .data
                .as_ref()
                .and_then(|data| data.get("changedFiles"))
                .and_then(Value::as_array)
            {
                let text = |file: &Value, key: &str| {
                    file.get(key)
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_owned()
                };
                changed_files = Some(
                    files
                        .iter()
                        .map(|file| ChangedFile {
                            path: text(file, "path"),
                            change: text(file, "change"),
                        })
                        .collect(),
                );
            }
        }
        Self {
            item: detail.row.into(),
            prompt: detail.prompt,
            history,
            question: detail.question.map(Into::into),
            summary,
            changed_files,
            parent: detail.parent,
            children: detail.children.into_iter().map(Into::into).collect(),
            version: detail.version,
        }
    }
}

/// A project of a node.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NodeProject {
    pub id: String,
    pub path: String,
    pub description: String,
}

/// The extended card of a node: the text of its page, and the choices of a new task.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NodeCard {
    pub node: String,
    pub description: String,
    /// The page of the node, as `nh nodes <node>` shows it.
    pub lines: Vec<String>,
    pub projects: Vec<NodeProject>,
    /// The permission profiles that the node allows, the custom ones too.
    pub profiles: Vec<String>,
    /// The harnesses that are signed in.
    pub harnesses: Vec<String>,
}

impl From<AgentCard> for NodeCard {
    fn from(card: AgentCard) -> Self {
        let list = |uri: &str, key: &str| -> Vec<Value> {
            card.extension(uri)
                .and_then(|params| params.get(key))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let text = |value: &Value, key: &str| -> String {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let projects = list(uri::PROJECTS, "projects")
            .iter()
            .map(|project| NodeProject {
                id: text(project, "id"),
                path: text(project, "path"),
                description: text(project, "description"),
            })
            .filter(|project| !project.id.is_empty())
            .collect();
        let mut profiles: Vec<String> = list(uri::PROFILES, "profiles")
            .iter()
            .filter_map(|p| p.as_str().map(str::to_owned))
            .collect();
        // `custom` lists the profiles of the node on top of a built-in one: `{id, base, ...}`.
        for custom in list(uri::PROFILES, "custom") {
            let id = text(&custom, "id");
            if !id.is_empty() && !profiles.contains(&id) {
                profiles.push(id);
            }
        }
        let harnesses = list(uri::HARNESSES, "harnesses")
            .iter()
            .map(|h| text(h, "id"))
            .filter(|id| !id.is_empty())
            .collect();
        Self {
            lines: nh_client::card_lines(&card),
            node: card.name,
            description: card.description,
            projects,
            profiles,
            harnesses,
        }
    }
}

/// How far a message to a node got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Delivery {
    /// In the outbox: the server sends it when the node answers.
    Queued,
    Delivered,
    /// The node refused it.
    Failed,
    /// The question has an answer already.
    AlreadyAnswered,
}

impl From<app::Delivery> for Delivery {
    fn from(delivery: app::Delivery) -> Self {
        match delivery {
            app::Delivery::Queued => Self::Queued,
            app::Delivery::Delivered => Self::Delivered,
            app::Delivery::Failed => Self::Failed,
            app::Delivery::AlreadyAnswered => Self::AlreadyAnswered,
        }
    }
}

/// The form of a new task.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NewTask {
    pub node: String,
    pub prompt: String,
    /// `None` or empty: the default project of the node.
    pub project: Option<String>,
    /// `claude`, `codex`, `gemini` or `any`.
    pub harness: String,
    /// `None`: the default profile of the node.
    pub profile: Option<String>,
    pub title: Option<String>,
}

/// The result of `tasks.create`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Created {
    pub node: String,
    pub task_id: String,
    pub delivery: Delivery,
}

/// The text to send for an answer: a number picks that option ("2" is the second), and the
/// rest goes as it is, as in `nh tui`.
#[uniffi::export]
pub fn answer_text(options: Vec<String>, text: String) -> String {
    text.trim()
        .parse::<usize>()
        .ok()
        .and_then(|number| number.checked_sub(1))
        .and_then(|index| options.get(index).cloned())
        .unwrap_or(text)
}

/// The states of the tasks that the last list had, to find what changed.
#[derive(Debug, Default)]
pub(crate) struct Known(Option<HashMap<(String, String), WireState>>);

impl Known {
    /// Stores the new states and returns an alert for each task that waits for a person now
    /// or that ended since the last list. The first list gives no alerts, and a task that
    /// waits for a child gives none.
    pub(crate) fn update(&mut self, rows: &[app::TaskRow]) -> Vec<TaskAlert> {
        let mut alerts = Vec::new();
        if let Some(known) = &self.0 {
            for row in rows {
                let key = (row.node.clone(), row.task_id.clone());
                if known.get(&key) == Some(&row.state) {
                    continue;
                }
                let what = match row.state {
                    WireState::InputRequired
                        if row.reason.as_deref() != Some(ext::reason::WAITING_FOR_CHILD) =>
                    {
                        "waits for you"
                    }
                    WireState::Completed => "completed",
                    WireState::Failed => "failed",
                    WireState::Rejected => "was rejected",
                    _ => continue,
                };
                alerts.push(TaskAlert {
                    node: row.node.clone(),
                    task_id: row.task_id.clone(),
                    title: format!("{} {what}", row.node),
                    body: row.title.clone(),
                    state: row.state.into(),
                    question: None,
                });
            }
        }
        self.0 = Some(
            rows.iter()
                .map(|row| ((row.node.clone(), row.task_id.clone()), row.state))
                .collect(),
        );
        alerts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nh_a2a::types::{Artifact, Part, Task, TaskStatus};
    use serde_json::json;

    fn row(id: &str, state: WireState) -> app::TaskRow {
        app::TaskRow {
            node: "mac-1".into(),
            task_id: id.into(),
            title: format!("task {id}"),
            state,
            reason: None,
            project: None,
            harness: "claude".into(),
            created_at: "2026-12-16T10:00:00Z".into(),
            updated_at: "2026-12-16T10:00:00Z".into(),
            status_text: None,
            queued: false,
        }
    }

    #[test]
    fn alerts_come_for_questions_and_ends_only() {
        let mut known = Known::default();
        assert!(known.update(&[row("a", WireState::Working)]).is_empty());
        let mut waits = row("b", WireState::InputRequired);
        waits.reason = Some(ext::reason::WAITING_FOR_CHILD.into());
        let alerts = known.update(&[row("a", WireState::InputRequired), waits]);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "mac-1 waits for you");
        assert_eq!(alerts[0].task_id, "a");
        assert!(
            known
                .update(&[row("a", WireState::InputRequired)])
                .is_empty()
        );
        let alerts = known.update(&[row("a", WireState::Completed)]);
        assert_eq!(alerts[0].state, TaskState::Completed);
    }

    #[test]
    fn a_number_picks_its_option() {
        let options = vec!["red".to_owned(), "blue".to_owned()];
        assert_eq!(answer_text(options.clone(), " 2 ".into()), "blue");
        assert_eq!(answer_text(options.clone(), "3".into()), "3");
        assert_eq!(answer_text(options, "green".into()), "green");
        assert_eq!(answer_text(Vec::new(), "1".into()), "1");
    }

    #[test]
    fn the_detail_has_the_result_and_the_changed_files() {
        let detail = app::TaskDetail {
            row: row("a", WireState::Completed),
            prompt: "Add a file".into(),
            task: Task {
                id: "a".into(),
                context_id: String::new(),
                status: TaskStatus {
                    state: WireState::Completed,
                    message: None,
                    timestamp: None,
                },
                artifacts: vec![Artifact {
                    artifact_id: "r".into(),
                    name: Some("result".into()),
                    parts: vec![
                        Part::text(" Done. "),
                        Part::data(json!({"changedFiles": [
                            {"path": "CONTRIBUTORS", "change": "added"}
                        ]})),
                    ],
                    description: None,
                    metadata: Default::default(),
                }],
                history: vec![nh_a2a::types::Message::text(
                    nh_a2a::types::Role::Agent,
                    "Running the tests",
                )],
                metadata: Default::default(),
            },
            version: 7,
            question: None,
            parent: None,
            children: Vec::new(),
        };
        let info = TaskInfo::from(detail);
        assert!(info.item.ended);
        assert_eq!(info.summary.as_deref(), Some("Done."));
        assert_eq!(
            info.changed_files,
            Some(vec![ChangedFile {
                path: "CONTRIBUTORS".into(),
                change: "added".into(),
            }])
        );
        assert_eq!(info.history[0].text, "Running the tests");
    }

    #[test]
    fn the_card_gives_projects_profiles_and_harnesses() {
        let card: AgentCard = serde_json::from_value(json!({
            "name": "mac-1",
            "description": "MacBook",
            "version": "1",
            "capabilities": {"extensions": [
                {"uri": uri::PROJECTS, "params": {"projects": [
                    {"id": "neohar", "path": "/src/neohar", "description": ""}
                ]}},
                {"uri": uri::PROFILES, "params": {
                    "profiles": ["edit-in-folder", "read-only"],
                    "custom": [{"id": "desktop", "base": "edit-in-folder", "allow": ["Bash(open -a *)"]}]
                }},
                {"uri": uri::HARNESSES, "params": {"harnesses": [
                    {"id": "claude", "version": "2.1"}
                ]}}
            ]},
            "skills": []
        }))
        .expect("card");
        let card = NodeCard::from(card);
        assert_eq!(card.projects[0].id, "neohar");
        assert_eq!(card.profiles, ["edit-in-folder", "read-only", "desktop"]);
        assert_eq!(card.harnesses, ["claude"]);
        assert!(card.lines[0].starts_with("mac-1"));
    }
}
