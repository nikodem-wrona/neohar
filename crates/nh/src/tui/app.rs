//! The state of `nh tui` and what each key does. No input or output here: a key gives an
//! [`Action`], and the event loop does the call to the server.

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use nh_a2a::app::{AnswerTask, CreateTask, NodeRow, RetryTask, TaskDetail, TaskRow};
use nh_a2a::types::TaskState;

/// The filters of the task list, in the order that `s` steps through them.
pub const STATES: [Option<TaskState>; 8] = [
    None,
    Some(TaskState::InputRequired),
    Some(TaskState::Working),
    Some(TaskState::Submitted),
    Some(TaskState::Completed),
    Some(TaskState::Failed),
    Some(TaskState::Canceled),
    Some(TaskState::Rejected),
];

/// The permission profiles of a new task. The first is the default of the node.
pub const PROFILES: [Option<&str>; 4] = [
    None,
    Some("edit-in-folder"),
    Some("read-only"),
    Some("full"),
];

/// The harnesses of a new task.
pub const HARNESSES: [&str; 4] = ["claude", "codex", "gemini", "any"];

/// A call that the event loop makes for a key.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Reload,
    Open {
        node: String,
        task_id: String,
    },
    Create(CreateTask),
    Answer(AnswerTask),
    Cancel {
        node: String,
        task_id: String,
    },
    Retry(RetryTask),
    /// Read the card of a node for its page.
    OpenNode(String),
}

/// Which list the arrow keys move in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Nodes,
    Tasks,
}

/// The fields of the new task form, in the order of Tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Node,
    Project,
    Profile,
    Harness,
    Prompt,
}

impl Field {
    fn next(self) -> Self {
        match self {
            Self::Node => Self::Project,
            Self::Project => Self::Profile,
            Self::Profile => Self::Harness,
            Self::Harness => Self::Prompt,
            Self::Prompt => Self::Node,
        }
    }

    fn previous(self) -> Self {
        match self {
            Self::Node => Self::Prompt,
            Self::Project => Self::Node,
            Self::Profile => Self::Project,
            Self::Harness => Self::Profile,
            Self::Prompt => Self::Harness,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewForm {
    pub node: usize,
    pub project: String,
    pub profile: usize,
    pub harness: usize,
    pub prompt: String,
    pub field: Field,
}

/// A box over the screen that takes the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Modal {
    New(NewForm),
    Answer(String),
    Retry(String),
    Cancel,
    Help,
}

/// A change that the person must see: a new question or a task that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub body: String,
}

pub struct App {
    pub server: String,
    pub server_version: Option<String>,
    pub connected: bool,
    pub nodes: Vec<NodeRow>,
    pub tasks: Vec<TaskRow>,
    pub focus: Focus,
    /// 0 is "all nodes", `i + 1` is `nodes[i]`.
    pub node_cursor: usize,
    /// An index into [`STATES`].
    pub state_filter: usize,
    /// An index into [`App::visible`].
    pub task_cursor: usize,
    pub detail: Option<TaskDetail>,
    /// The card of the node page, when it is open.
    pub card: Option<nh_a2a::types::AgentCard>,
    pub scroll: u16,
    pub modal: Option<Modal>,
    pub status: String,
    pub quit: bool,
    /// The state of each task at the last load, to find what changed.
    known: Option<HashMap<(String, String), TaskState>>,
}

impl App {
    pub fn new(server: String) -> Self {
        Self {
            server,
            server_version: None,
            connected: false,
            nodes: Vec::new(),
            tasks: Vec::new(),
            focus: Focus::Tasks,
            card: None,
            node_cursor: 0,
            state_filter: 0,
            task_cursor: 0,
            detail: None,
            scroll: 0,
            modal: None,
            status: "Connecting...".into(),
            quit: false,
            known: None,
        }
    }

    pub fn set_nodes(&mut self, nodes: Vec<NodeRow>) {
        let selected = self.node_filter().map(str::to_owned);
        self.nodes = nodes;
        self.node_cursor = selected
            .and_then(|node| self.nodes.iter().position(|row| row.node == node))
            .map_or(0, |index| index + 1);
    }

    /// Stores a new list of tasks and returns the alerts: each task that asks a question now
    /// or that ended since the last load. The first load gives no alerts.
    pub fn set_tasks(&mut self, tasks: Vec<TaskRow>) -> Vec<Alert> {
        let selected = self
            .selected_task()
            .map(|row| (row.node.clone(), row.task_id.clone()));
        let mut alerts = Vec::new();
        if let Some(known) = &self.known {
            for row in &tasks {
                let key = (row.node.clone(), row.task_id.clone());
                if known.get(&key) == Some(&row.state) {
                    continue;
                }
                let what = match row.state {
                    TaskState::InputRequired => "waits for you",
                    TaskState::Completed => "completed",
                    TaskState::Failed => "failed",
                    TaskState::Rejected => "was rejected",
                    _ => continue,
                };
                alerts.push(Alert {
                    title: format!("{} {what}", row.node),
                    body: row.title.clone(),
                });
            }
        }
        self.known = Some(
            tasks
                .iter()
                .map(|row| ((row.node.clone(), row.task_id.clone()), row.state))
                .collect(),
        );
        self.tasks = tasks;
        let visible = self.visible();
        self.task_cursor = selected
            .and_then(|(node, id)| {
                visible
                    .iter()
                    .position(|row| row.node == node && row.task_id == id)
            })
            .unwrap_or(self.task_cursor)
            .min(visible.len().saturating_sub(1));
        alerts
    }

    pub fn node_filter(&self) -> Option<&str> {
        self.node_cursor
            .checked_sub(1)
            .and_then(|index| self.nodes.get(index))
            .map(|row| row.node.as_str())
    }

    pub fn state(&self) -> Option<TaskState> {
        STATES.get(self.state_filter).copied().flatten()
    }

    /// The tasks that pass the filters, newest first.
    pub fn visible(&self) -> Vec<&TaskRow> {
        let node = self.node_filter();
        let state = self.state();
        self.tasks
            .iter()
            .filter(|row| node.is_none_or(|node| row.node == node))
            .filter(|row| state.is_none_or(|state| row.state == state))
            .collect()
    }

    pub fn selected_task(&self) -> Option<&TaskRow> {
        self.visible().get(self.task_cursor).copied()
    }

    pub fn set_status(&mut self, text: impl Into<String>) {
        self.status = text.into();
    }

    /// What a key does. Ctrl-C always quits.
    pub fn on_key(&mut self, key: KeyEvent) -> Option<Action> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return None;
        }
        if let Some(modal) = self.modal.take() {
            return self.on_modal_key(modal, key);
        }
        if self.card.is_some() {
            return self.on_card_key(key);
        }
        if self.detail.is_some() {
            return self.on_detail_key(key);
        }
        self.on_list_key(key)
    }

    fn on_list_key(&mut self, key: KeyEvent) -> Option<Action> {
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Char('g') | KeyCode::F(5) => return Some(Action::Reload),
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Left | KeyCode::Right => {
                self.focus = match self.focus {
                    Focus::Nodes => Focus::Tasks,
                    Focus::Tasks => Focus::Nodes,
                };
            }
            KeyCode::Up | KeyCode::Char('k') => self.step(-1),
            KeyCode::Down | KeyCode::Char('j') => self.step(1),
            KeyCode::Char('s') => {
                self.state_filter = (self.state_filter + 1) % STATES.len();
                self.task_cursor = 0;
            }
            KeyCode::Char('n') => self.open_new_form(),
            KeyCode::Enter => {
                if self.focus == Focus::Nodes {
                    match self
                        .node_cursor
                        .checked_sub(1)
                        .and_then(|i| self.nodes.get(i))
                    {
                        Some(node) => return Some(Action::OpenNode(node.node.clone())),
                        None => self.focus = Focus::Tasks,
                    }
                } else if let Some(row) = self.selected_task() {
                    return Some(Action::Open {
                        node: row.node.clone(),
                        task_id: row.task_id.clone(),
                    });
                }
            }
            _ => {}
        }
        None
    }

    fn step(&mut self, by: isize) {
        match self.focus {
            Focus::Nodes => {
                self.node_cursor = self
                    .node_cursor
                    .saturating_add_signed(by)
                    .min(self.nodes.len());
                self.task_cursor = 0;
            }
            Focus::Tasks => {
                let last = self.visible().len().saturating_sub(1);
                self.task_cursor = self.task_cursor.saturating_add_signed(by).min(last);
            }
        }
    }

    fn open_new_form(&mut self) {
        if self.nodes.is_empty() {
            self.set_status("No nodes yet: add one to server.toml and start nh node on it.");
            return;
        }
        let node = self
            .node_cursor
            .checked_sub(1)
            .or_else(|| self.nodes.iter().position(|row| row.online))
            .unwrap_or(0);
        self.modal = Some(Modal::New(NewForm {
            node,
            project: String::new(),
            profile: 0,
            harness: 0,
            prompt: String::new(),
            field: Field::Project,
        }));
    }

    fn on_card_key(&mut self, key: KeyEvent) -> Option<Action> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => {
                self.card = None;
                self.scroll = 0;
            }
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Up | KeyCode::Char('k') => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll = self.scroll.saturating_add(1),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(10),
            KeyCode::Char('g') | KeyCode::F(5) => {
                return self
                    .card
                    .as_ref()
                    .map(|card| Action::OpenNode(card.name.clone()));
            }
            _ => {}
        }
        None
    }

    fn on_detail_key(&mut self, key: KeyEvent) -> Option<Action> {
        let detail = self.detail.as_ref()?;
        let state = detail.row.state;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => {
                self.detail = None;
                self.scroll = 0;
                return Some(Action::Reload);
            }
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Up | KeyCode::Char('k') => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll = self.scroll.saturating_add(1),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(10),
            KeyCode::Char(key @ ('y' | 'n' | 'A'))
                if detail
                    .question
                    .as_ref()
                    .is_some_and(|question| question.permission.is_some()) =>
            {
                // Slice 9: one key answers a permission request.
                let text = match key {
                    'y' => nh_a2a::ext::permission::ALLOW,
                    'A' => nh_a2a::ext::permission::ALWAYS_ALLOW,
                    _ => nh_a2a::ext::permission::DENY,
                };
                let question = detail.question.as_ref()?;
                return Some(Action::Answer(AnswerTask {
                    node: detail.row.node.clone(),
                    task_id: detail.row.task_id.clone(),
                    question_id: question.question_id.clone(),
                    text: text.to_owned(),
                    request_id: Some(nh_a2a::new_id()),
                }));
            }
            KeyCode::Char('a') if detail.question.is_some() => {
                self.modal = Some(Modal::Answer(String::new()));
            }
            KeyCode::Char('a') => self.set_status("The task has no open question."),
            KeyCode::Char('c') if !state.is_final() => self.modal = Some(Modal::Cancel),
            KeyCode::Char('c') => self.set_status("The task has ended."),
            KeyCode::Char('r') if state == TaskState::Failed => {
                self.modal = Some(Modal::Retry(String::new()));
            }
            KeyCode::Char('r') => self.set_status("Only a FAILED task can be retried."),
            KeyCode::Char('g') | KeyCode::F(5) => {
                return Some(Action::Open {
                    node: detail.row.node.clone(),
                    task_id: detail.row.task_id.clone(),
                });
            }
            _ => {}
        }
        None
    }

    fn on_modal_key(&mut self, modal: Modal, key: KeyEvent) -> Option<Action> {
        match modal {
            Modal::Help => None,
            Modal::Cancel => match key.code {
                KeyCode::Char('y') => {
                    let row = &self.detail.as_ref()?.row;
                    Some(Action::Cancel {
                        node: row.node.clone(),
                        task_id: row.task_id.clone(),
                    })
                }
                _ => None,
            },
            Modal::Answer(mut text) => match key.code {
                KeyCode::Esc => None,
                KeyCode::Enter if !text.trim().is_empty() => {
                    let detail = self.detail.as_ref()?;
                    let question = detail.question.as_ref()?;
                    // "2" picks the second option.
                    if let (Ok(number), Some(options)) =
                        (text.trim().parse::<usize>(), &question.options)
                        && let Some(option) = number.checked_sub(1).and_then(|i| options.get(i))
                    {
                        text = option.clone();
                    }
                    Some(Action::Answer(AnswerTask {
                        node: detail.row.node.clone(),
                        task_id: detail.row.task_id.clone(),
                        question_id: question.question_id.clone(),
                        text,
                        request_id: Some(nh_a2a::new_id()),
                    }))
                }
                _ => {
                    edit(&mut text, key);
                    self.modal = Some(Modal::Answer(text));
                    None
                }
            },
            Modal::Retry(mut text) => match key.code {
                KeyCode::Esc => None,
                KeyCode::Enter => {
                    let row = &self.detail.as_ref()?.row;
                    let text = text.trim().to_owned();
                    Some(Action::Retry(RetryTask {
                        node: row.node.clone(),
                        task_id: row.task_id.clone(),
                        text: (!text.is_empty()).then_some(text),
                        request_id: Some(nh_a2a::new_id()),
                    }))
                }
                _ => {
                    edit(&mut text, key);
                    self.modal = Some(Modal::Retry(text));
                    None
                }
            },
            Modal::New(form) => self.on_form_key(form, key),
        }
    }

    fn on_form_key(&mut self, mut form: NewForm, key: KeyEvent) -> Option<Action> {
        match (key.code, form.field) {
            (KeyCode::Esc, _) => return None,
            (KeyCode::Tab | KeyCode::Down, _) => form.field = form.field.next(),
            (KeyCode::BackTab | KeyCode::Up, _) => form.field = form.field.previous(),
            (KeyCode::Left, Field::Node) => {
                form.node = (form.node + self.nodes.len() - 1) % self.nodes.len().max(1);
            }
            (KeyCode::Right | KeyCode::Char(' '), Field::Node) => {
                form.node = (form.node + 1) % self.nodes.len().max(1);
            }
            (KeyCode::Left, Field::Profile) => {
                form.profile = (form.profile + PROFILES.len() - 1) % PROFILES.len();
            }
            (KeyCode::Right | KeyCode::Char(' '), Field::Profile) => {
                form.profile = (form.profile + 1) % PROFILES.len();
            }
            (KeyCode::Left, Field::Harness) => {
                form.harness = (form.harness + HARNESSES.len() - 1) % HARNESSES.len();
            }
            (KeyCode::Right | KeyCode::Char(' '), Field::Harness) => {
                form.harness = (form.harness + 1) % HARNESSES.len();
            }
            (KeyCode::Enter, _) => {
                if form.prompt.trim().is_empty() {
                    form.field = Field::Prompt;
                    self.set_status("Write the prompt first.");
                } else if let Some(node) = self.nodes.get(form.node) {
                    let project = form.project.trim();
                    return Some(Action::Create(CreateTask {
                        node: node.node.clone(),
                        prompt: form.prompt.trim().to_owned(),
                        project: (!project.is_empty()).then(|| project.to_owned()),
                        harness: HARNESSES[form.harness].to_owned(),
                        profile: PROFILES[form.profile].map(str::to_owned),
                        title: None,
                        request_id: Some(nh_a2a::new_id()),
                    }));
                }
            }
            (_, Field::Project) => edit(&mut form.project, key),
            (_, Field::Prompt) => edit(&mut form.prompt, key),
            _ => {}
        }
        self.modal = Some(Modal::New(form));
        None
    }
}

/// Types into a text field.
fn edit(text: &mut String, key: KeyEvent) {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => text.push(c),
        KeyCode::Backspace => {
            text.pop();
        }
        _ => {}
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use nh_a2a::ext::Question;
    use nh_a2a::types::{Task, TaskStatus};

    pub fn row(node: &str, id: &str, state: TaskState) -> TaskRow {
        TaskRow {
            node: node.into(),
            task_id: id.into(),
            title: format!("Task {id}"),
            state,
            reason: None,
            project: Some("neohar".into()),
            harness: "claude".into(),
            created_at: "2026-12-15T10:00:00Z".into(),
            updated_at: "2026-12-15T10:01:00Z".into(),
            status_text: None,
            queued: false,
        }
    }

    pub fn node(name: &str, online: bool) -> NodeRow {
        NodeRow {
            node: name.into(),
            description: format!("{name} node"),
            online,
            busy: 0,
            harnesses: vec!["claude".into()],
            card_version: None,
            last_seen: None,
            queued: 0,
        }
    }

    pub fn detail(row: TaskRow, question: Option<Question>) -> TaskDetail {
        TaskDetail {
            task: Task {
                id: row.task_id.clone(),
                context_id: row.task_id.clone(),
                status: TaskStatus {
                    state: row.state,
                    message: None,
                    timestamp: None,
                },
                artifacts: Vec::new(),
                history: Vec::new(),
                metadata: Default::default(),
            },
            row,
            prompt: "Paint the button".into(),
            version: 3,
            question,
            parent: None,
            children: Vec::new(),
        }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            assert_eq!(app.on_key(key(KeyCode::Char(c))), None);
        }
    }

    #[test]
    fn alerts_come_for_questions_and_ends_only() {
        let mut app = App::new("ws://pi:7700/app".into());
        assert!(
            app.set_tasks(vec![row("mac-1", "a", TaskState::Working)])
                .is_empty()
        );
        let alerts = app.set_tasks(vec![
            row("mac-1", "a", TaskState::InputRequired),
            row("mac-1", "b", TaskState::Working),
        ]);
        assert_eq!(
            alerts,
            [Alert {
                title: "mac-1 waits for you".into(),
                body: "Task a".into()
            }]
        );
        let alerts = app.set_tasks(vec![
            row("mac-1", "a", TaskState::Completed),
            row("mac-1", "b", TaskState::Working),
        ]);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "mac-1 completed");
    }

    #[test]
    fn filters_by_node_and_state() {
        let mut app = App::new(String::new());
        app.set_nodes(vec![node("mac-1", true), node("pi", false)]);
        app.set_tasks(vec![
            row("pi", "c", TaskState::Failed),
            row("mac-1", "b", TaskState::Working),
            row("mac-1", "a", TaskState::Completed),
        ]);
        assert_eq!(app.visible().len(), 3);
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.node_filter(), Some("mac-1"));
        assert_eq!(app.visible().len(), 2);
        // `s` steps to INPUT_REQUIRED, then WORKING.
        app.on_key(key(KeyCode::Char('s')));
        app.on_key(key(KeyCode::Char('s')));
        assert_eq!(app.state(), Some(TaskState::Working));
        assert_eq!(app.visible()[0].task_id, "b");
        app.on_key(key(KeyCode::Tab));
        assert_eq!(
            app.on_key(key(KeyCode::Enter)),
            Some(Action::Open {
                node: "mac-1".into(),
                task_id: "b".into()
            })
        );
    }

    #[test]
    fn the_form_makes_a_task() {
        let mut app = App::new(String::new());
        app.set_nodes(vec![node("mac-1", true), node("pi", true)]);
        app.on_key(key(KeyCode::Char('n')));
        typed(&mut app, "neohar");
        app.on_key(key(KeyCode::BackTab));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Left));
        // No prompt yet: Enter goes to the prompt.
        assert_eq!(app.on_key(key(KeyCode::Enter)), None);
        typed(&mut app, "Add a README");
        let Some(Action::Create(create)) = app.on_key(key(KeyCode::Enter)) else {
            panic!("no task");
        };
        assert_eq!(create.node, "pi");
        assert_eq!(create.project.as_deref(), Some("neohar"));
        assert_eq!(create.profile.as_deref(), Some("read-only"));
        assert_eq!(create.prompt, "Add a README");
        assert_eq!(create.harness, "any");
        assert!(app.modal.is_none());
    }

    #[test]
    fn a_number_answers_with_its_option() {
        let mut app = App::new(String::new());
        let question = Question {
            question_id: "q1".into(),
            text: "Which color?".into(),
            options: Some(vec!["red".into(), "blue".into()]),
            asked_at: "2026-12-15T10:00:00Z".into(),
            permission: None,
        };
        app.detail = Some(detail(
            row("mac-1", "a", TaskState::InputRequired),
            Some(question),
        ));
        assert_eq!(app.on_key(key(KeyCode::Char('c'))), None);
        assert_eq!(app.modal, Some(Modal::Cancel));
        assert_eq!(app.on_key(key(KeyCode::Char('n'))), None);
        app.on_key(key(KeyCode::Char('a')));
        typed(&mut app, "2");
        let Some(Action::Answer(answer)) = app.on_key(key(KeyCode::Enter)) else {
            panic!("no answer");
        };
        assert_eq!(answer.text, "blue");
        assert_eq!(answer.question_id, "q1");
        // Retry is only for a FAILED task.
        assert_eq!(app.on_key(key(KeyCode::Char('r'))), None);
        assert!(app.modal.is_none());
    }

    #[test]
    fn one_key_answers_a_permission_request() {
        let mut app = App::new(String::new());
        let question = Question {
            question_id: "p1".into(),
            text: "The agent asks to use the command `open -a Steam`.".into(),
            options: Some(vec!["Allow".into(), "Always allow".into(), "Deny".into()]),
            asked_at: "2026-12-16T10:00:00Z".into(),
            permission: Some(nh_a2a::ext::Permission {
                tool: "Bash".into(),
                detail: "open -a Steam".into(),
            }),
        };
        app.detail = Some(detail(
            row("mac-1", "a", TaskState::InputRequired),
            Some(question),
        ));
        for (key_char, text) in [('y', "Allow"), ('A', "Always allow"), ('n', "Deny")] {
            let Some(Action::Answer(answer)) = app.on_key(key(KeyCode::Char(key_char))) else {
                panic!("no answer for {key_char}");
            };
            assert_eq!(answer.text, text);
            assert_eq!(answer.question_id, "p1");
        }
    }
}
