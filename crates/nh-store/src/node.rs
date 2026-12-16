//! The store of a node: its tasks, its event log with a per-node `seq`, and the ids of the
//! messages it has seen.

use std::path::Path;

use nh_a2a::ext::{LoggedEvent, TaskInfo, key};
use nh_a2a::types::{
    Artifact, Message, Metadata, StreamResponse, Task, TaskArtifactUpdateEvent, TaskState,
    TaskStatus, TaskStatusUpdateEvent,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::{Error, Result};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS tasks (
    task_id     TEXT PRIMARY KEY,
    context_id  TEXT NOT NULL,
    state       TEXT NOT NULL,
    info        TEXT NOT NULL,
    folder      TEXT,
    session_id  TEXT,
    task        TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
    seq      INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id  TEXT NOT NULL,
    event    TEXT NOT NULL,
    pushed   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS events_unpushed ON events (pushed, seq);
CREATE TABLE IF NOT EXISTS questions (
    question_id  TEXT PRIMARY KEY,
    task_id      TEXT NOT NULL,
    text         TEXT NOT NULL,
    options      TEXT,
    asked_at     TEXT NOT NULL,
    answer       TEXT,
    answered_by  TEXT,
    answered_at  TEXT
);
CREATE TABLE IF NOT EXISTS seen_messages (
    message_id  TEXT PRIMARY KEY,
    task_id     TEXT NOT NULL,
    seen_at     TEXT NOT NULL
);
";

mod delegation;
mod permission;

pub use delegation::{Child, ChildState, InboxMessage};

/// What a node needs to start a task.
#[derive(Clone, Debug)]
pub struct NewTask {
    pub task_id: String,
    pub context_id: String,
    pub message: Message,
    pub info: TaskInfo,
    /// The folder on this device where the harness runs.
    pub folder: Option<String>,
}

/// A task as the node keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredTask {
    pub task: Task,
    pub info: TaskInfo,
    pub folder: Option<String>,
    pub session_id: Option<String>,
}

/// What [`NodeStore::answer`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerResult {
    /// The answer is stored; resume the harness with it.
    Stored,
    /// The question had an answer.
    AlreadyAnswered,
    /// The task has no such question.
    NoQuestion,
}

/// The node store. One writer: the node process.
pub struct NodeStore {
    conn: Connection,
    node_id: String,
}

impl NodeStore {
    /// Opens (or makes) the store at `path`.
    pub fn open(path: &Path, node_id: &str) -> Result<Self> {
        Self::with(crate::open(path)?, node_id)
    }

    /// A store in memory, for tests.
    pub fn in_memory(node_id: &str) -> Result<Self> {
        Self::with(Connection::open_in_memory()?, node_id)
    }

    fn with(conn: Connection, node_id: &str) -> Result<Self> {
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(delegation::SCHEMA)?;
        conn.execute_batch(permission::SCHEMA)?;
        // Slice 9: a permission request keeps what the agent asked to do.
        let has_permission: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('questions') WHERE name = 'permission'",
            [],
            |row| row.get(0),
        )?;
        if !has_permission {
            conn.execute_batch("ALTER TABLE questions ADD COLUMN permission TEXT")?;
        }
        Ok(Self {
            conn,
            node_id: node_id.to_owned(),
        })
    }

    pub fn node_id(&self) -> &str {
        &self.node_id
    }

    /// The task that a message id made, when the node has seen the id.
    pub fn seen_message(&self, message_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT task_id FROM seen_messages WHERE message_id = ?1",
                [message_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Writes a new task in `SUBMITTED`, the id of its message and its first event, in one
    /// transaction. The event carries the [`TaskInfo`] under `neohar.task`.
    pub fn create_task(&mut self, new: NewTask) -> Result<(Task, LoggedEvent)> {
        let now = nh_a2a::now();
        let mut first = new.message.clone();
        first.task_id = Some(new.task_id.clone());
        first.context_id = Some(new.context_id.clone());
        let status = TaskStatus {
            state: TaskState::Submitted,
            message: None,
            timestamp: Some(now.clone()),
        };
        let task = Task {
            id: new.task_id.clone(),
            context_id: new.context_id.clone(),
            status: status.clone(),
            artifacts: Vec::new(),
            history: vec![first],
            metadata: Metadata::new(),
        };
        let mut metadata = Metadata::new();
        metadata.insert(key::TASK.into(), serde_json::to_value(&new.info)?);
        let event = StreamResponse::StatusUpdate(TaskStatusUpdateEvent {
            task_id: new.task_id.clone(),
            context_id: new.context_id.clone(),
            status,
            metadata,
        });
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO tasks (task_id, context_id, state, info, folder, task, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                new.task_id,
                new.context_id,
                TaskState::Submitted.as_wire(),
                serde_json::to_string(&new.info)?,
                new.folder,
                serde_json::to_string(&task)?,
                now,
            ],
        )?;
        tx.execute(
            "INSERT INTO seen_messages (message_id, task_id, seen_at) VALUES (?1, ?2, ?3)",
            params![new.message.message_id, new.task_id, now],
        )?;
        let logged = append(&tx, &self.node_id, &new.task_id, event)?;
        tx.commit()?;
        Ok((task, logged))
    }

    /// Sets the status of a task and logs the status event. A status message goes into the
    /// history of the task.
    pub fn set_status(&mut self, task_id: &str, status: TaskStatus) -> Result<LoggedEvent> {
        let tx = self.conn.transaction()?;
        let logged = set_status_in(&tx, &self.node_id, task_id, status)?;
        tx.commit()?;
        Ok(logged)
    }

    /// Sets the status only when the task is in `expected` now. Returns `None` when it is not.
    pub fn set_status_if(
        &mut self,
        task_id: &str,
        expected: &[TaskState],
        status: TaskStatus,
    ) -> Result<Option<LoggedEvent>> {
        let tx = self.conn.transaction()?;
        let task = load_task(&tx, task_id)?;
        if !expected.contains(&task.status.state) {
            return Ok(None);
        }
        let logged = set_status_in(&tx, &self.node_id, task_id, status)?;
        tx.commit()?;
        Ok(Some(logged))
    }

    /// Adds an artifact to a task and logs the artifact event.
    pub fn add_artifact(&mut self, task_id: &str, artifact: Artifact) -> Result<LoggedEvent> {
        let tx = self.conn.transaction()?;
        let mut task = load_task(&tx, task_id)?;
        task.artifacts
            .retain(|old| old.artifact_id != artifact.artifact_id);
        task.artifacts.push(artifact.clone());
        tx.execute(
            "UPDATE tasks SET task = ?2, updated_at = ?3 WHERE task_id = ?1",
            params![task_id, serde_json::to_string(&task)?, nh_a2a::now()],
        )?;
        let event = StreamResponse::ArtifactUpdate(TaskArtifactUpdateEvent {
            task_id: task_id.to_owned(),
            context_id: task.context_id.clone(),
            artifact,
            append: false,
            last_chunk: true,
            metadata: Metadata::new(),
        });
        let logged = append(&tx, &self.node_id, task_id, event)?;
        tx.commit()?;
        Ok(logged)
    }

    /// Records a message id that changed a task (an answer, a retry), so a repeat is ignored.
    pub fn mark_seen(&self, message_id: &str, task_id: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO seen_messages (message_id, task_id, seen_at) VALUES (?1, ?2, ?3)",
            params![message_id, task_id, nh_a2a::now()],
        )?;
        Ok(())
    }

    /// Stores a question of the agent and sets the task to `INPUT_REQUIRED`, in one transaction.
    pub fn ask(&mut self, task_id: &str, question: &nh_a2a::ext::Question) -> Result<LoggedEvent> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO questions (question_id, task_id, text, options, asked_at, permission)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                question.question_id,
                task_id,
                question.text,
                question
                    .options
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                question.asked_at,
                question
                    .permission
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
            ],
        )?;
        let status = TaskStatus {
            state: TaskState::InputRequired,
            message: Some(question.to_message()),
            timestamp: Some(nh_a2a::now()),
        };
        let logged = set_status_in(&tx, &self.node_id, task_id, status)?;
        tx.commit()?;
        Ok(logged)
    }

    /// Stores the answer to a question, once. The caller then resumes the harness.
    pub fn answer(
        &mut self,
        task_id: &str,
        question_id: &str,
        text: &str,
        answered_by: &str,
        message_id: &str,
    ) -> Result<AnswerResult> {
        let tx = self.conn.transaction()?;
        let answered: Option<Option<String>> = tx
            .query_row(
                "SELECT answer FROM questions WHERE question_id = ?1 AND task_id = ?2",
                params![question_id, task_id],
                |row| row.get(0),
            )
            .optional()?;
        let result = match answered {
            None => AnswerResult::NoQuestion,
            Some(Some(_)) => AnswerResult::AlreadyAnswered,
            Some(None) => {
                let now = nh_a2a::now();
                tx.execute(
                    "UPDATE questions SET answer = ?2, answered_by = ?3, answered_at = ?4
                     WHERE question_id = ?1",
                    params![question_id, text, answered_by, now],
                )?;
                tx.execute(
                    "INSERT OR IGNORE INTO seen_messages (message_id, task_id, seen_at)
                     VALUES (?1, ?2, ?3)",
                    params![message_id, task_id, now],
                )?;
                AnswerResult::Stored
            }
        };
        tx.commit()?;
        Ok(result)
    }

    /// The question of a task that has no answer yet, if any.
    pub fn open_question(&self, task_id: &str) -> Result<Option<nh_a2a::ext::Question>> {
        self.conn
            .query_row(
                "SELECT question_id, text, options, asked_at, permission FROM questions
                 WHERE task_id = ?1 AND answer IS NULL ORDER BY asked_at DESC LIMIT 1",
                [task_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()?
            .map(|(question_id, text, options, asked_at, permission)| {
                Ok(nh_a2a::ext::Question {
                    question_id,
                    text,
                    options: options.map(|o| serde_json::from_str(&o)).transpose()?,
                    asked_at,
                    permission: permission.map(|p| serde_json::from_str(&p)).transpose()?,
                })
            })
            .transpose()
    }

    /// Keeps the harness session id of a task, for a later resume.
    pub fn set_session(&mut self, task_id: &str, session_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE tasks SET session_id = ?2 WHERE task_id = ?1",
            params![task_id, session_id],
        )?;
        Ok(())
    }

    /// One task.
    pub fn task(&self, task_id: &str) -> Result<Option<StoredTask>> {
        self.conn
            .query_row(
                "SELECT task, info, folder, session_id FROM tasks WHERE task_id = ?1",
                [task_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?
            .map(|(task, info, folder, session_id)| {
                Ok(StoredTask {
                    task: serde_json::from_str(&task)?,
                    info: serde_json::from_str(&info)?,
                    folder,
                    session_id,
                })
            })
            .transpose()
    }

    /// A page of tasks in the order of their ids, after the id `after`.
    pub fn list_tasks(&self, after: Option<&str>, limit: u32) -> Result<Vec<StoredTask>> {
        let mut stmt = self.conn.prepare(
            "SELECT task_id FROM tasks WHERE (?1 IS NULL OR task_id > ?1)
             ORDER BY task_id LIMIT ?2",
        )?;
        let ids = stmt
            .query_map(params![after, limit], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut tasks = Vec::new();
        for id in ids {
            if let Some(task) = self.task(&id)? {
                tasks.push(task);
            }
        }
        Ok(tasks)
    }

    /// The number of tasks.
    pub fn task_count(&self) -> Result<u32> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM tasks", [], |row| row.get(0))?)
    }

    /// Deletes the pushed events older than the newest `keep`. The `seq` of new events goes
    /// on from the last one. Returns the number of deleted events.
    pub fn trim(&self, keep: u64) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM events WHERE pushed = 1
               AND seq <= (SELECT MAX(seq) FROM events) - ?1",
            [keep as i64],
        )?)
    }

    /// The ids of the tasks in one of `states`, oldest first.
    pub fn tasks_in(&self, states: &[TaskState]) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT task_id, state FROM tasks ORDER BY task_id")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut ids = Vec::new();
        for row in rows {
            let (id, state) = row?;
            if TaskState::parse(&state).is_some_and(|state| states.contains(&state)) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    /// The events after `after_seq`, at most `limit`, in order.
    pub fn events_after(&self, after_seq: u64, limit: u32) -> Result<Vec<LoggedEvent>> {
        self.read_events(
            "SELECT seq, task_id, event FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2",
            params![after_seq as i64, limit],
        )
    }

    /// The events that the server has not taken yet, in order.
    pub fn unpushed(&self, limit: u32) -> Result<Vec<LoggedEvent>> {
        self.read_events(
            "SELECT seq, task_id, event FROM events WHERE pushed = 0 ORDER BY seq LIMIT ?1",
            params![limit],
        )
    }

    /// Records that the server took the event `seq`.
    pub fn mark_pushed(&self, seq: u64) -> Result<()> {
        self.conn
            .execute("UPDATE events SET pushed = 1 WHERE seq = ?1", [seq as i64])?;
        Ok(())
    }

    /// The last `seq` of the log, 0 when the log is empty.
    pub fn last_seq(&self) -> Result<u64> {
        let seq: Option<i64> = self
            .conn
            .query_row("SELECT MAX(seq) FROM events", [], |row| row.get(0))?;
        Ok(seq.unwrap_or(0) as u64)
    }

    /// The first `seq` that the log still has, or `None` when it is empty.
    pub fn first_seq(&self) -> Result<Option<u64>> {
        let seq: Option<i64> = self
            .conn
            .query_row("SELECT MIN(seq) FROM events", [], |row| row.get(0))?;
        Ok(seq.map(|seq| seq as u64))
    }

    fn read_events(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<LoggedEvent>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut events = Vec::new();
        for row in rows {
            let (seq, task_id, event) = row?;
            let mut event: StreamResponse = serde_json::from_str(&event)?;
            stamp(&mut event, &self.node_id, seq as u64);
            events.push(LoggedEvent {
                seq: seq as u64,
                task_id,
                event,
            });
        }
        Ok(events)
    }
}

/// Puts `neohar.seq` and `neohar.nodeId` in the metadata of an event.
fn stamp(event: &mut StreamResponse, node_id: &str, seq: u64) {
    let metadata = event.metadata_mut();
    metadata.insert(key::SEQ.into(), Value::from(seq));
    metadata.insert(key::NODE_ID.into(), Value::from(node_id));
}

fn append(
    tx: &rusqlite::Transaction<'_>,
    node_id: &str,
    task_id: &str,
    mut event: StreamResponse,
) -> Result<LoggedEvent> {
    tx.execute(
        "INSERT INTO events (task_id, event) VALUES (?1, ?2)",
        params![task_id, serde_json::to_string(&event)?],
    )?;
    let seq = tx.last_insert_rowid() as u64;
    stamp(&mut event, node_id, seq);
    Ok(LoggedEvent {
        seq,
        task_id: task_id.to_owned(),
        event,
    })
}

fn set_status_in(
    tx: &rusqlite::Transaction<'_>,
    node_id: &str,
    task_id: &str,
    status: TaskStatus,
) -> Result<LoggedEvent> {
    let mut task = load_task(tx, task_id)?;
    task.status = status.clone();
    if let Some(message) = &status.message {
        task.history.push(message.clone());
    }
    tx.execute(
        "UPDATE tasks SET state = ?2, task = ?3, updated_at = ?4 WHERE task_id = ?1",
        params![
            task_id,
            status.state.as_wire(),
            serde_json::to_string(&task)?,
            nh_a2a::now()
        ],
    )?;
    let event = StreamResponse::StatusUpdate(TaskStatusUpdateEvent {
        task_id: task_id.to_owned(),
        context_id: task.context_id.clone(),
        status,
        metadata: Metadata::new(),
    });
    append(tx, node_id, task_id, event)
}

fn load_task(tx: &rusqlite::Transaction<'_>, task_id: &str) -> Result<Task> {
    let text: Option<String> = tx
        .query_row(
            "SELECT task FROM tasks WHERE task_id = ?1",
            [task_id],
            |row| row.get(0),
        )
        .optional()?;
    let text = text.ok_or_else(|| Error::NoTask(task_id.to_owned()))?;
    Ok(serde_json::from_str(&text)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nh_a2a::types::{Part, Role};

    fn info() -> TaskInfo {
        TaskInfo {
            title: "Add a file".into(),
            prompt: "Add a file".into(),
            project: Some("neohar".into()),
            harness: "claude".into(),
            profile: "edit-in-folder".into(),
            origin: None,
            created_at: nh_a2a::now(),
            parent_task_id: None,
            depth: 0,
        }
    }

    fn new_task(store: &mut NodeStore, id: &str) -> (Task, LoggedEvent) {
        let message = Message::text(Role::User, "Add a file");
        store
            .create_task(NewTask {
                task_id: id.into(),
                context_id: "ctx".into(),
                message,
                info: info(),
                folder: Some("/tmp".into()),
            })
            .unwrap()
    }

    #[test]
    fn events_have_seq_without_gaps() {
        let mut store = NodeStore::in_memory("mac-1").unwrap();
        let (task, first) = new_task(&mut store, "t1");
        assert_eq!(task.status.state, TaskState::Submitted);
        assert_eq!(first.seq, 1);
        assert_eq!(first.event.metadata()[key::NODE_ID], "mac-1");
        assert!(first.event.metadata().contains_key(key::TASK));
        let working = store
            .set_status(
                "t1",
                TaskStatus {
                    state: TaskState::Working,
                    message: Some(Message::text(Role::Agent, "Using Edit")),
                    timestamp: None,
                },
            )
            .unwrap();
        assert_eq!(working.seq, 2);
        let artifact = store
            .add_artifact(
                "t1",
                Artifact {
                    artifact_id: "a".into(),
                    name: Some("result".into()),
                    description: None,
                    parts: vec![Part::text("done")],
                    metadata: Metadata::new(),
                },
            )
            .unwrap();
        assert_eq!(artifact.seq, 3);
        assert_eq!(store.last_seq().unwrap(), 3);

        let after = store.events_after(1, 10).unwrap();
        assert_eq!(after.iter().map(|e| e.seq).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(nh_a2a::ext::seq_of(after[0].event.metadata()), Some(2));

        let stored = store.task("t1").unwrap().unwrap();
        assert_eq!(stored.task.status.state, TaskState::Working);
        assert_eq!(stored.task.history.len(), 2);
        assert_eq!(stored.task.artifacts.len(), 1);
        assert_eq!(stored.folder.as_deref(), Some("/tmp"));
    }

    #[test]
    fn push_marks_and_dedup() {
        let mut store = NodeStore::in_memory("n").unwrap();
        let (task, _) = new_task(&mut store, "t1");
        let message_id = task.history[0].message_id.clone();
        assert_eq!(
            store.seen_message(&message_id).unwrap().as_deref(),
            Some("t1")
        );
        assert_eq!(store.unpushed(10).unwrap().len(), 1);
        store.mark_pushed(1).unwrap();
        assert!(store.unpushed(10).unwrap().is_empty());
        assert_eq!(store.tasks_in(&[TaskState::Submitted]).unwrap(), ["t1"]);
        assert!(
            store
                .set_status(
                    "nope",
                    TaskStatus {
                        state: TaskState::Working,
                        message: None,
                        timestamp: None
                    }
                )
                .is_err()
        );
    }

    #[test]
    fn survives_a_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.db");
        {
            let mut store = NodeStore::open(&path, "n").unwrap();
            new_task(&mut store, "t1");
            store.set_session("t1", "sess").unwrap();
        }
        let store = NodeStore::open(&path, "n").unwrap();
        assert_eq!(store.last_seq().unwrap(), 1);
        assert_eq!(
            store.task("t1").unwrap().unwrap().session_id.as_deref(),
            Some("sess")
        );
    }
}

#[cfg(test)]
mod question_tests {
    use super::*;
    use nh_a2a::ext::Question;
    use nh_a2a::types::Role;

    #[test]
    fn a_question_gets_one_answer() {
        let mut store = NodeStore::in_memory("n").unwrap();
        store
            .create_task(NewTask {
                task_id: "t1".into(),
                context_id: "c".into(),
                message: Message::text(Role::User, "p"),
                info: TaskInfo {
                    title: "p".into(),
                    prompt: "p".into(),
                    project: None,
                    harness: "claude".into(),
                    profile: "edit-in-folder".into(),
                    origin: None,
                    created_at: nh_a2a::now(),
                    parent_task_id: None,
                    depth: 0,
                },
                folder: None,
            })
            .unwrap();
        let question = Question {
            question_id: "q1".into(),
            text: "Which name?".into(),
            options: Some(vec!["a".into(), "b".into()]),
            asked_at: nh_a2a::now(),
            permission: None,
        };
        store.ask("t1", &question).unwrap();
        let task = store.task("t1").unwrap().unwrap().task;
        assert_eq!(Question::from_status(&task.status), Some(question.clone()));
        assert_eq!(store.open_question("t1").unwrap(), Some(question));
        assert_eq!(
            store.answer("t1", "q9", "a", "app", "m1").unwrap(),
            AnswerResult::NoQuestion
        );
        assert_eq!(
            store.answer("t1", "q1", "a", "app", "m1").unwrap(),
            AnswerResult::Stored
        );
        assert_eq!(
            store.answer("t1", "q1", "b", "app", "m2").unwrap(),
            AnswerResult::AlreadyAnswered
        );
        assert_eq!(store.seen_message("m1").unwrap().as_deref(), Some("t1"));
        assert!(store.open_question("t1").unwrap().is_none());
        let moved = store
            .set_status_if(
                "t1",
                &[TaskState::Failed],
                TaskStatus {
                    state: TaskState::Working,
                    message: None,
                    timestamp: None,
                },
            )
            .unwrap();
        assert!(moved.is_none());
    }
}
