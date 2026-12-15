//! The store of the server: the node registry, the replica of every task, the replica log,
//! the outbox and the answers to repeated app requests.

use std::path::Path;

use nh_a2a::app::{NodeRow, TaskPage, TaskRow};
use nh_a2a::ext::{LoggedEvent, TaskInfo, key, reason, reason_of};
use nh_a2a::types::{AgentCard, Metadata, StreamResponse, Task, TaskState, TaskStatus};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::Result;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS nodes (
    node_id       TEXT PRIMARY KEY,
    url           TEXT NOT NULL,
    card          TEXT,
    card_version  TEXT,
    last_seq      INTEGER NOT NULL DEFAULT 0,
    last_seen     TEXT,
    online        INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS tasks (
    node_id      TEXT NOT NULL,
    task_id      TEXT NOT NULL,
    state        TEXT NOT NULL,
    reason       TEXT,
    title        TEXT NOT NULL,
    prompt       TEXT NOT NULL,
    project      TEXT,
    harness      TEXT NOT NULL,
    status_text  TEXT,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    version      INTEGER NOT NULL DEFAULT 0,
    task         TEXT NOT NULL,
    PRIMARY KEY (node_id, task_id)
);
CREATE INDEX IF NOT EXISTS tasks_newest ON tasks (task_id DESC);
CREATE TABLE IF NOT EXISTS events (
    node_id  TEXT NOT NULL,
    seq      INTEGER NOT NULL,
    task_id  TEXT NOT NULL,
    event    TEXT NOT NULL,
    PRIMARY KEY (node_id, seq)
);
CREATE TABLE IF NOT EXISTS outbox (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    message_id  TEXT NOT NULL UNIQUE,
    node_id     TEXT NOT NULL,
    task_id     TEXT,
    method      TEXT NOT NULL,
    params      TEXT NOT NULL,
    state       TEXT NOT NULL DEFAULT 'pending',
    attempts    INTEGER NOT NULL DEFAULT 0,
    next_try    INTEGER NOT NULL DEFAULT 0,
    last_error  TEXT,
    created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS outbox_due ON outbox (state, next_try);
CREATE TABLE IF NOT EXISTS answers (
    message_id   TEXT PRIMARY KEY,
    node_id      TEXT NOT NULL,
    task_id      TEXT NOT NULL,
    question_id  TEXT NOT NULL,
    text         TEXT NOT NULL,
    app_id       TEXT NOT NULL,
    state        TEXT NOT NULL DEFAULT 'queued',
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS answers_question ON answers (node_id, task_id, question_id);
CREATE TABLE IF NOT EXISTS requests (
    request_id  TEXT PRIMARY KEY,
    result      TEXT NOT NULL
);
";

/// The result of a delegated task for its parent (see [`ServerStore::child_results_due`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildResult {
    pub parent_node: String,
    pub parent_task: String,
    /// `<node>/<taskId>` of the child.
    pub child: String,
    pub state: TaskState,
    /// The summary of a `COMPLETED` child, else its status text.
    pub text: String,
}

fn waits_for_child(status: &TaskStatus) -> bool {
    status.state == TaskState::InputRequired && reason_of(status) == Some(reason::WAITING_FOR_CHILD)
}

fn child_result(parent_node: &str, parent_task: &str, node_id: &str, child: &Task) -> ChildResult {
    let summary = child
        .artifacts
        .iter()
        .find(|artifact| artifact.name.as_deref() == Some("result"))
        .and_then(|artifact| artifact.parts.iter().find_map(|part| part.text.clone()));
    let text = summary
        .or_else(|| {
            child
                .status
                .message
                .as_ref()
                .map(nh_a2a::types::Message::text_content)
        })
        .unwrap_or_default();
    ChildResult {
        parent_node: parent_node.to_owned(),
        parent_task: parent_task.to_owned(),
        child: format!("{node_id}/{}", child.id),
        state: child.status.state,
        text,
    }
}

/// What [`ServerStore::apply_event`] did with a pushed or pulled event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    /// The event was the next one; the replica of the task changed.
    Applied { task_id: String, seq: u64 },
    /// The replica has the event already.
    Old,
    /// One or more events before this one are missing: pull after `last_seq`.
    Gap { last_seq: u64 },
}

/// A node in the registry.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeRecord {
    pub node_id: String,
    pub url: String,
    pub card: Option<AgentCard>,
    pub last_seq: u64,
    pub online: bool,
}

/// A message that waits for its node.
#[derive(Clone, Debug, PartialEq)]
pub struct OutboxRow {
    pub id: i64,
    pub message_id: String,
    pub node_id: String,
    pub task_id: Option<String>,
    pub method: String,
    pub params: Value,
    pub attempts: u32,
}

/// The server store.
pub struct ServerStore {
    conn: Connection,
}

impl ServerStore {
    pub fn open(path: &Path) -> Result<Self> {
        Self::with(crate::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::with(Connection::open_in_memory()?)
    }

    fn with(conn: Connection) -> Result<Self> {
        conn.execute_batch(SCHEMA)?;
        // Slice 7 adds the parent of a task; a database of an older server lacks the column.
        let has_parent: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('tasks') WHERE name = 'parent'",
            [],
            |row| row.get(0),
        )?;
        if !has_parent {
            conn.execute_batch("ALTER TABLE tasks ADD COLUMN parent TEXT")?;
        }
        conn.execute_batch("CREATE INDEX IF NOT EXISTS tasks_parent ON tasks (parent)")?;
        Ok(Self { conn })
    }

    /// Writes a backup of the tables that only the server has (the registry, the outbox, the
    /// delivery records of answers, the repeated requests) to `path`, as an SQLite file. The
    /// replica is left out: after a restore, the server reads it again from the nodes.
    pub fn backup_to(&self, path: &Path) -> Result<()> {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        let target = path.to_string_lossy();
        self.conn.execute("VACUUM INTO ?1", [target.as_ref()])?;
        let copy = Connection::open(path)?;
        copy.execute_batch(
            "DELETE FROM tasks; DELETE FROM events;
             UPDATE nodes SET last_seq = 0, online = 0, card = NULL, card_version = NULL;
             VACUUM;",
        )?;
        Ok(())
    }

    // ---- registry ----

    /// Adds a node from `server.toml`, or changes its URL. Every node starts offline.
    pub fn upsert_node(&self, node_id: &str, url: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO nodes (node_id, url) VALUES (?1, ?2)
             ON CONFLICT (node_id) DO UPDATE SET url = excluded.url, online = 0",
            params![node_id, url],
        )?;
        Ok(())
    }

    pub fn node(&self, node_id: &str) -> Result<Option<NodeRecord>> {
        self.conn
            .query_row(
                "SELECT node_id, url, card, last_seq, online FROM nodes WHERE node_id = ?1",
                [node_id],
                node_record,
            )
            .optional()?
            .transpose()
    }

    pub fn nodes(&self) -> Result<Vec<NodeRecord>> {
        let mut stmt = self
            .conn
            .prepare("SELECT node_id, url, card, last_seq, online FROM nodes ORDER BY node_id")?;
        let rows = stmt.query_map([], node_record)?;
        let mut nodes = Vec::new();
        for row in rows {
            nodes.push(row??);
        }
        Ok(nodes)
    }

    /// Stores a card. Returns whether its version changed.
    pub fn set_card(&self, node_id: &str, card: &AgentCard) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE nodes SET card = ?2, card_version = ?3
             WHERE node_id = ?1 AND (card_version IS NULL OR card_version != ?3)",
            params![node_id, serde_json::to_string(card)?, card.version],
        )?;
        Ok(changed > 0)
    }

    /// Records a sign of life or a failure. Returns whether `online` changed.
    pub fn set_online(&self, node_id: &str, online: bool) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE nodes SET online = ?2 WHERE node_id = ?1 AND online != ?2",
            params![node_id, online],
        )?;
        if online {
            self.conn.execute(
                "UPDATE nodes SET last_seen = ?2 WHERE node_id = ?1",
                params![node_id, nh_a2a::now()],
            )?;
        }
        Ok(changed > 0)
    }

    /// The rows of `nodes.list`.
    pub fn node_rows(&self) -> Result<Vec<NodeRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT n.node_id, n.card, n.card_version, n.online, n.last_seen,
               (SELECT COUNT(*) FROM tasks t WHERE t.node_id = n.node_id
                  AND t.state IN ('TASK_STATE_SUBMITTED', 'TASK_STATE_WORKING')),
               (SELECT COUNT(*) FROM outbox o WHERE o.node_id = n.node_id AND o.state = 'pending')
             FROM nodes n ORDER BY n.node_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, u32>(5)?,
                row.get::<_, u32>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (node, card, card_version, online, last_seen, busy, queued) = row?;
            let card: Option<AgentCard> = card.map(|c| serde_json::from_str(&c)).transpose()?;
            let harnesses = card
                .as_ref()
                .and_then(|card| card.extension(nh_a2a::ext::uri::HARNESSES))
                .and_then(|params| params.get("harnesses"))
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|h| h.get("id").and_then(Value::as_str))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            out.push(NodeRow {
                node,
                description: card.map(|card| card.description).unwrap_or_default(),
                online,
                busy,
                harnesses,
                card_version,
                last_seen,
                queued,
            });
        }
        Ok(out)
    }

    // ---- replica ----

    /// Adds the row of a task that the server asked for and that the node has not taken yet.
    /// The first event of the node fills in the rest.
    pub fn add_pending_task(&self, node_id: &str, task_id: &str, info: &TaskInfo) -> Result<()> {
        let task = Task {
            id: task_id.to_owned(),
            context_id: String::new(),
            status: TaskStatus {
                state: TaskState::Submitted,
                message: None,
                timestamp: Some(info.created_at.clone()),
            },
            artifacts: Vec::new(),
            history: Vec::new(),
            metadata: Metadata::new(),
        };
        self.conn.execute(
            "INSERT OR IGNORE INTO tasks (node_id, task_id, state, title, prompt, project, harness,
               created_at, updated_at, task, parent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10)",
            params![
                node_id,
                task_id,
                TaskState::Submitted.as_wire(),
                info.title,
                info.prompt,
                info.project,
                info.harness,
                info.created_at,
                serde_json::to_string(&task)?,
                info.parent_task_id,
            ],
        )?;
        Ok(())
    }

    /// Ends the row of a task that the node never took (its message failed for good). Rows
    /// that have events of the node are not changed: the node owns them.
    pub fn fail_pending_task(&self, node_id: &str, task_id: &str, text: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE tasks SET state = ?3, reason = 'not_delivered', status_text = ?4,
               updated_at = ?5
             WHERE node_id = ?1 AND task_id = ?2 AND version = 0",
            params![
                node_id,
                task_id,
                TaskState::Failed.as_wire(),
                text,
                nh_a2a::now()
            ],
        )?;
        Ok(())
    }

    /// The `last_seq` of a node.
    pub fn last_seq(&self, node_id: &str) -> Result<u64> {
        let seq: Option<i64> = self
            .conn
            .query_row(
                "SELECT last_seq FROM nodes WHERE node_id = ?1",
                [node_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(seq.unwrap_or(0) as u64)
    }

    /// Applies one event of a node to the replica, in order of `seq` (D09 rule 3).
    pub fn apply_event(&mut self, node_id: &str, logged: &LoggedEvent) -> Result<Applied> {
        let tx = self.conn.transaction()?;
        let last: i64 = tx.query_row(
            "SELECT last_seq FROM nodes WHERE node_id = ?1",
            [node_id],
            |row| row.get(0),
        )?;
        let last = last as u64;
        if logged.seq <= last {
            return Ok(Applied::Old);
        }
        if logged.seq != last + 1 {
            return Ok(Applied::Gap { last_seq: last });
        }
        tx.execute(
            "INSERT INTO events (node_id, seq, task_id, event) VALUES (?1, ?2, ?3, ?4)",
            params![
                node_id,
                logged.seq as i64,
                logged.task_id,
                serde_json::to_string(&logged.event)?
            ],
        )?;
        apply_to_replica(&tx, node_id, logged)?;
        tx.execute(
            "UPDATE nodes SET last_seq = ?2 WHERE node_id = ?1",
            params![node_id, logged.seq as i64],
        )?;
        tx.commit()?;
        Ok(Applied::Applied {
            task_id: logged.task_id.clone(),
            seq: logged.seq,
        })
    }

    /// Writes the replica of a task as the node has it now (a full resync with `ListTasks`).
    /// `info` comes from the `neohar.task` metadata of the task.
    pub fn resync_task(&mut self, node_id: &str, task: &Task, info: &TaskInfo) -> Result<()> {
        let status_text = task
            .status
            .message
            .as_ref()
            .map(|message| message.text_content())
            .filter(|text| !text.is_empty());
        let mut stored = task.clone();
        stored.metadata.remove(key::TASK);
        self.conn.execute(
            "INSERT INTO tasks (node_id, task_id, state, reason, title, prompt, project, harness,
               status_text, created_at, updated_at, task, parent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT (node_id, task_id) DO UPDATE SET state = excluded.state,
               reason = excluded.reason, title = excluded.title, prompt = excluded.prompt,
               project = excluded.project, harness = excluded.harness,
               status_text = excluded.status_text, updated_at = excluded.updated_at,
               task = excluded.task, parent = excluded.parent",
            params![
                node_id,
                task.id,
                task.status.state.as_wire(),
                reason_of(&task.status),
                info.title,
                info.prompt,
                info.project,
                info.harness,
                status_text,
                info.created_at,
                task.status.timestamp.clone().unwrap_or_else(nh_a2a::now),
                serde_json::to_string(&stored)?,
                info.parent_task_id,
            ],
        )?;
        Ok(())
    }

    /// Sets the last `seq` of a node after a full resync.
    pub fn set_last_seq(&self, node_id: &str, seq: u64) -> Result<()> {
        self.conn.execute(
            "UPDATE nodes SET last_seq = ?2 WHERE node_id = ?1",
            params![node_id, seq as i64],
        )?;
        Ok(())
    }

    /// A page of task rows, newest first. The cursor is the task id of the last row.
    pub fn task_rows(
        &self,
        node: Option<&str>,
        state: Option<TaskState>,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<TaskPage> {
        let limit = limit.clamp(1, 500);
        let mut stmt = self.conn.prepare(
            "SELECT node_id, task_id, title, state, reason, project, harness, created_at,
                    updated_at, status_text,
                    EXISTS (SELECT 1 FROM outbox o WHERE o.node_id = t.node_id
                            AND o.task_id = t.task_id AND o.state = 'pending'
                            AND o.method = 'SendMessage')
             FROM tasks t
             WHERE (?1 IS NULL OR node_id = ?1)
               AND (?2 IS NULL OR state = ?2)
               AND (?3 IS NULL OR task_id < ?3)
             ORDER BY task_id DESC LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![node, state.map(TaskState::as_wire), cursor, limit + 1],
            task_row,
        )?;
        let mut tasks = Vec::new();
        for row in rows {
            tasks.push(row?);
        }
        let next_cursor = if tasks.len() > limit as usize {
            tasks.truncate(limit as usize);
            tasks.last().map(|row| row.task_id.clone())
        } else {
            None
        };
        Ok(TaskPage { tasks, next_cursor })
    }

    /// One task of the replica: its row, its prompt, the A2A task and its version.
    pub fn task(
        &self,
        node_id: &str,
        task_id: &str,
    ) -> Result<Option<(TaskRow, String, Task, u64)>> {
        self.conn
            .query_row(
                "SELECT node_id, task_id, title, state, reason, project, harness, created_at,
                        updated_at, status_text,
                        EXISTS (SELECT 1 FROM outbox o WHERE o.node_id = t.node_id
                                AND o.task_id = t.task_id AND o.state = 'pending'
                                AND o.method = 'SendMessage'),
                        prompt, task, version
                 FROM tasks t WHERE node_id = ?1 AND task_id = ?2",
                params![node_id, task_id],
                |row| {
                    Ok((
                        task_row(row)?,
                        row.get::<_, String>(11)?,
                        row.get::<_, String>(12)?,
                        row.get::<_, i64>(13)?,
                    ))
                },
            )
            .optional()?
            .map(|(row, prompt, task, version)| {
                Ok((row, prompt, serde_json::from_str(&task)?, version as u64))
            })
            .transpose()
    }

    /// `<node>/<taskId>` of the parent of a task, if it has one.
    pub fn parent_of(&self, node_id: &str, task_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT parent FROM tasks WHERE node_id = ?1 AND task_id = ?2",
                params![node_id, task_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    /// The rows of the tasks that a task delegated, oldest first.
    pub fn children_of(&self, node_id: &str, task_id: &str) -> Result<Vec<TaskRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT node_id, task_id, title, state, reason, project, harness, created_at,
                    updated_at, status_text,
                    EXISTS (SELECT 1 FROM outbox o WHERE o.node_id = t.node_id
                            AND o.task_id = t.task_id AND o.state = 'pending'
                            AND o.method = 'SendMessage')
             FROM tasks t WHERE parent = ?1 ORDER BY created_at, task_id",
        )?;
        let rows = stmt.query_map([format!("{node_id}/{task_id}")], task_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// The results of delegated tasks that the parent waits for, after an event of task
    /// `node_id/task_id` (the sure path of protocol section 9): when this task ended and its
    /// parent is `INPUT_REQUIRED` / `waiting_for_child`, its own result; when this task waits
    /// for a child, the results of its children that ended.
    pub fn child_results_due(&self, node_id: &str, task_id: &str) -> Result<Vec<ChildResult>> {
        let Some((_, _, task, _)) = self.task(node_id, task_id)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        if task.status.state.is_final()
            && let Some(parent) = self.parent_of(node_id, task_id)?
            && let Some((parent_node, parent_task)) = parent.split_once('/')
            && let Some((_, _, parent_state, _)) = self.task(parent_node, parent_task)?
            && waits_for_child(&parent_state.status)
        {
            out.push(child_result(parent_node, parent_task, node_id, &task));
        }
        if waits_for_child(&task.status) {
            for row in self.children_of(node_id, task_id)? {
                if !row.state.is_final() {
                    continue;
                }
                if let Some((_, _, child, _)) = self.task(&row.node, &row.task_id)? {
                    out.push(child_result(node_id, task_id, &row.node, &child));
                }
            }
        }
        Ok(out)
    }

    // ---- outbox ----

    /// Puts a message in the outbox. A second call with the same `message_id` does nothing.
    pub fn outbox_add(
        &self,
        message_id: &str,
        node_id: &str,
        task_id: Option<&str>,
        method: &str,
        params: &Value,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO outbox (message_id, node_id, task_id, method, params, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                message_id,
                node_id,
                task_id,
                method,
                serde_json::to_string(params)?,
                nh_a2a::now()
            ],
        )?;
        Ok(())
    }

    /// The pending messages whose time has come (`next_try <= now_ms`), oldest first.
    /// With `node`, only that node's, and all of them whatever their time.
    pub fn outbox_due(&self, now_ms: i64, node: Option<&str>) -> Result<Vec<OutboxRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, message_id, node_id, task_id, method, params, attempts FROM outbox
             WHERE state = 'pending' AND (?2 IS NULL AND next_try <= ?1 OR node_id = ?2)
             ORDER BY id",
        )?;
        let rows = stmt.query_map(params![now_ms, node], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, u32>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, message_id, node_id, task_id, method, params, attempts) = row?;
            out.push(OutboxRow {
                id,
                message_id,
                node_id,
                task_id,
                method,
                params: serde_json::from_str(&params)?,
                attempts,
            });
        }
        Ok(out)
    }

    /// Ends a message: `delivered`, or `failed` when the node refused it for good.
    pub fn outbox_done(&self, id: i64, delivered: bool, error: Option<&str>) -> Result<()> {
        self.conn.execute(
            "UPDATE outbox SET state = ?2, last_error = ?3, attempts = attempts + 1 WHERE id = ?1",
            params![id, if delivered { "delivered" } else { "failed" }, error],
        )?;
        Ok(())
    }

    /// Plans the next try of a message.
    pub fn outbox_retry(&self, id: i64, next_try_ms: i64, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE outbox SET attempts = attempts + 1, next_try = ?2, last_error = ?3 WHERE id = ?1",
            params![id, next_try_ms, error],
        )?;
        Ok(())
    }

    /// The state of the message with this id: `pending`, `delivered` or `failed`.
    pub fn outbox_state(&self, message_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT state FROM outbox WHERE message_id = ?1",
                [message_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    // ---- answers (delivery records) ----

    /// Records an answer as `queued`.
    pub fn answer_add(
        &self,
        message_id: &str,
        node_id: &str,
        task_id: &str,
        question_id: &str,
        text: &str,
        app_id: &str,
    ) -> Result<()> {
        let now = nh_a2a::now();
        self.conn.execute(
            "INSERT INTO answers (message_id, node_id, task_id, question_id, text, app_id,
               created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![message_id, node_id, task_id, question_id, text, app_id, now],
        )?;
        Ok(())
    }

    /// Whether the question has an answer that is `queued` or `delivered`.
    pub fn answer_open(&self, node_id: &str, task_id: &str, question_id: &str) -> Result<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM answers WHERE node_id = ?1 AND task_id = ?2
               AND question_id = ?3 AND state IN ('queued', 'delivered')",
            params![node_id, task_id, question_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// Sets the state of the answer with this message id, if it is an answer.
    pub fn answer_state(&self, message_id: &str, state: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE answers SET state = ?2, updated_at = ?3 WHERE message_id = ?1",
            params![message_id, state, nh_a2a::now()],
        )?;
        Ok(())
    }

    // ---- repeated requests ----

    pub fn request_result(&self, request_id: &str) -> Result<Option<Value>> {
        self.conn
            .query_row(
                "SELECT result FROM requests WHERE request_id = ?1",
                [request_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|text| Ok(serde_json::from_str(&text)?))
            .transpose()
    }

    pub fn put_request_result(&self, request_id: &str, result: &Value) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO requests (request_id, result) VALUES (?1, ?2)",
            params![request_id, serde_json::to_string(result)?],
        )?;
        Ok(())
    }
}

fn node_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<NodeRecord>> {
    let card: Option<String> = row.get(2)?;
    let last_seq: i64 = row.get(3)?;
    let node_id: String = row.get(0)?;
    let url: String = row.get(1)?;
    let online: bool = row.get(4)?;
    Ok((|| {
        Ok(NodeRecord {
            node_id,
            url,
            card: card.map(|c| serde_json::from_str(&c)).transpose()?,
            last_seq: last_seq as u64,
            online,
        })
    })())
}

fn task_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRow> {
    let state: String = row.get(3)?;
    Ok(TaskRow {
        node: row.get(0)?,
        task_id: row.get(1)?,
        title: row.get(2)?,
        state: TaskState::parse(&state).unwrap_or(TaskState::Unspecified),
        reason: row.get(4)?,
        project: row.get(5)?,
        harness: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        status_text: row.get(9)?,
        queued: row.get(10)?,
    })
}

/// Changes the replica row of the task of one event.
fn apply_to_replica(
    tx: &rusqlite::Transaction<'_>,
    node_id: &str,
    logged: &LoggedEvent,
) -> Result<()> {
    let task_id = &logged.task_id;
    // The first event of a task carries its facts.
    if let Some(info) = logged.event.metadata().get(key::TASK) {
        let info: TaskInfo = serde_json::from_value(info.clone())?;
        let task = Task {
            id: task_id.clone(),
            context_id: String::new(),
            status: TaskStatus {
                state: TaskState::Submitted,
                message: None,
                timestamp: None,
            },
            artifacts: Vec::new(),
            history: Vec::new(),
            metadata: Metadata::new(),
        };
        tx.execute(
            "INSERT INTO tasks (node_id, task_id, state, title, prompt, project, harness,
               created_at, updated_at, task, parent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10)
             ON CONFLICT (node_id, task_id) DO UPDATE SET title = excluded.title,
               prompt = excluded.prompt, project = excluded.project, harness = excluded.harness,
               parent = excluded.parent",
            params![
                node_id,
                task_id,
                TaskState::Submitted.as_wire(),
                info.title,
                info.prompt,
                info.project,
                info.harness,
                info.created_at,
                serde_json::to_string(&task)?,
                info.parent_task_id,
            ],
        )?;
    }
    let text: Option<String> = tx
        .query_row(
            "SELECT task FROM tasks WHERE node_id = ?1 AND task_id = ?2",
            params![node_id, task_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(text) = text else {
        // An event of a task that the replica never saw start: keep the event, skip the row.
        return Ok(());
    };
    let mut task: Task = serde_json::from_str(&text)?;
    let now = nh_a2a::now();
    match &logged.event {
        StreamResponse::StatusUpdate(event) => {
            task.context_id = event.context_id.clone();
            task.status = event.status.clone();
            if let Some(message) = &event.status.message {
                task.history.push(message.clone());
            }
            let status_text = event
                .status
                .message
                .as_ref()
                .map(|message| message.text_content())
                .filter(|text| !text.is_empty());
            tx.execute(
                "UPDATE tasks SET state = ?3, reason = ?4,
                   status_text = COALESCE(?5, status_text), updated_at = ?6, version = ?7, task = ?8
                 WHERE node_id = ?1 AND task_id = ?2",
                params![
                    node_id,
                    task_id,
                    event.status.state.as_wire(),
                    reason_of(&event.status),
                    status_text,
                    now,
                    logged.seq as i64,
                    serde_json::to_string(&task)?,
                ],
            )?;
        }
        StreamResponse::ArtifactUpdate(event) => {
            task.context_id = event.context_id.clone();
            task.artifacts
                .retain(|old| old.artifact_id != event.artifact.artifact_id);
            task.artifacts.push(event.artifact.clone());
            tx.execute(
                "UPDATE tasks SET updated_at = ?3, version = ?4, task = ?5
                 WHERE node_id = ?1 AND task_id = ?2",
                params![
                    node_id,
                    task_id,
                    now,
                    logged.seq as i64,
                    serde_json::to_string(&task)?
                ],
            )?;
        }
        StreamResponse::Task(_) | StreamResponse::Message(_) => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::{NewTask, NodeStore};
    use nh_a2a::types::{Message, Role};

    fn info() -> TaskInfo {
        TaskInfo {
            title: "t".into(),
            prompt: "p".into(),
            project: Some("neohar".into()),
            harness: "claude".into(),
            profile: "edit-in-folder".into(),
            origin: None,
            created_at: nh_a2a::now(),
            parent_task_id: None,
            depth: 0,
        }
    }

    /// A node log with a task that ran: SUBMITTED, WORKING with a progress line, COMPLETED.
    fn node_log() -> NodeStore {
        let mut node = NodeStore::in_memory("mac-1").unwrap();
        node.create_task(NewTask {
            task_id: "t1".into(),
            context_id: "c1".into(),
            message: Message::text(Role::User, "p"),
            info: info(),
            folder: None,
        })
        .unwrap();
        node.set_status(
            "t1",
            TaskStatus {
                state: TaskState::Working,
                message: Some(Message::text(Role::Agent, "Using Edit")),
                timestamp: None,
            },
        )
        .unwrap();
        node.set_status(
            "t1",
            TaskStatus {
                state: TaskState::Completed,
                message: None,
                timestamp: None,
            },
        )
        .unwrap();
        node
    }

    #[test]
    fn applies_in_order_and_finds_gaps() {
        let node = node_log();
        let events = node.events_after(0, 100).unwrap();
        let mut server = ServerStore::in_memory().unwrap();
        server.upsert_node("mac-1", "http://mac-1:7710").unwrap();

        // Event 2 first: a gap.
        assert_eq!(
            server.apply_event("mac-1", &events[1]).unwrap(),
            Applied::Gap { last_seq: 0 }
        );
        for event in &events {
            assert!(matches!(
                server.apply_event("mac-1", event).unwrap(),
                Applied::Applied { .. }
            ));
        }
        // A repeat is old.
        assert_eq!(
            server.apply_event("mac-1", &events[0]).unwrap(),
            Applied::Old
        );
        assert_eq!(server.last_seq("mac-1").unwrap(), 3);

        let (row, prompt, task, version) = server.task("mac-1", "t1").unwrap().unwrap();
        assert_eq!(row.state, TaskState::Completed);
        assert_eq!(row.status_text.as_deref(), Some("Using Edit"));
        assert_eq!(prompt, "p");
        assert_eq!(task.history.len(), 1);
        assert_eq!(version, 3);
    }

    #[test]
    fn a_backup_has_the_server_tables_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::open(&dir.path().join("server.db")).unwrap();
        store.upsert_node("mac-1", "http://mac-1:7710").unwrap();
        store.add_pending_task("mac-1", "t1", &info()).unwrap();
        store
            .outbox_add(
                "m1",
                "mac-1",
                Some("t1"),
                "SendMessage",
                &serde_json::json!({}),
            )
            .unwrap();
        let backup = dir.path().join("backup.db");
        store.backup_to(&backup).unwrap();
        let copy = ServerStore::open(&backup).unwrap();
        assert_eq!(copy.nodes().unwrap().len(), 1);
        assert!(
            copy.task_rows(None, None, None, 10)
                .unwrap()
                .tasks
                .is_empty()
        );
        assert_eq!(copy.outbox_due(i64::MAX, None).unwrap().len(), 1);
        // Windows cannot delete a file that is open.
        drop(copy);
        // A second backup replaces the first.
        store.backup_to(&backup).unwrap();
    }

    #[test]
    fn pending_rows_and_outbox() {
        let server = ServerStore::in_memory().unwrap();
        server.upsert_node("mac-1", "http://mac-1:7710").unwrap();
        server.add_pending_task("mac-1", "t9", &info()).unwrap();
        server
            .outbox_add(
                "m1",
                "mac-1",
                Some("t9"),
                "SendMessage",
                &serde_json::json!({}),
            )
            .unwrap();
        server
            .outbox_add(
                "m1",
                "mac-1",
                Some("t9"),
                "SendMessage",
                &serde_json::json!({}),
            )
            .unwrap();
        let page = server.task_rows(None, None, None, 10).unwrap();
        assert_eq!(page.tasks.len(), 1);
        assert!(page.tasks[0].queued);
        let due = server.outbox_due(0, None).unwrap();
        assert_eq!(due.len(), 1);
        server.outbox_retry(due[0].id, 10_000, "offline").unwrap();
        assert!(server.outbox_due(5_000, None).unwrap().is_empty());
        assert_eq!(server.outbox_due(5_000, Some("mac-1")).unwrap().len(), 1);
        server.outbox_done(due[0].id, true, None).unwrap();
        assert_eq!(
            server.outbox_state("m1").unwrap().as_deref(),
            Some("delivered")
        );
        let rows = server.node_rows().unwrap();
        assert_eq!(rows[0].busy, 1);
        assert_eq!(rows[0].queued, 0);
    }

    #[test]
    fn pages_are_newest_first() {
        let server = ServerStore::in_memory().unwrap();
        for id in ["a", "b", "c"] {
            server.add_pending_task("n", id, &info()).unwrap();
        }
        let first = server.task_rows(None, None, None, 2).unwrap();
        assert_eq!(
            first
                .tasks
                .iter()
                .map(|t| t.task_id.as_str())
                .collect::<Vec<_>>(),
            ["c", "b"]
        );
        let next = server
            .task_rows(None, None, first.next_cursor.as_deref(), 2)
            .unwrap();
        assert_eq!(next.tasks[0].task_id, "a");
        assert!(next.next_cursor.is_none());
        let working = server
            .task_rows(None, Some(TaskState::Working), None, 10)
            .unwrap();
        assert!(working.tasks.is_empty());
    }

    #[test]
    fn finds_the_child_results_that_a_parent_waits_for() {
        let mut server = ServerStore::in_memory().unwrap();
        server.upsert_node("mac-1", "http://mac-1:7710").unwrap();
        server.upsert_node("pi", "http://pi:7710").unwrap();
        let mut parent = NodeStore::in_memory("mac-1").unwrap();
        let mut child = NodeStore::in_memory("pi").unwrap();
        let new = |id: &str, info: TaskInfo| NewTask {
            task_id: id.into(),
            context_id: "c".into(),
            message: Message::text(Role::User, "p"),
            info,
            folder: None,
        };
        parent.create_task(new("p1", info())).unwrap();
        let mut child_info = info();
        child_info.parent_task_id = Some("mac-1/p1".into());
        child_info.depth = 1;
        child.create_task(new("c1", child_info)).unwrap();
        let sync = |server: &mut ServerStore, node: &str, store: &NodeStore| {
            for event in store
                .events_after(server.last_seq(node).unwrap(), 100)
                .unwrap()
            {
                server.apply_event(node, &event).unwrap();
            }
        };
        sync(&mut server, "mac-1", &parent);
        sync(&mut server, "pi", &child);
        assert_eq!(
            server.parent_of("pi", "c1").unwrap().as_deref(),
            Some("mac-1/p1")
        );
        assert_eq!(server.children_of("mac-1", "p1").unwrap()[0].task_id, "c1");

        // The child ends first: the parent does not wait yet, so nothing is due.
        child
            .add_artifact(
                "c1",
                nh_a2a::types::Artifact {
                    artifact_id: "a".into(),
                    name: Some("result".into()),
                    description: None,
                    parts: vec![nh_a2a::types::Part::text("pong")],
                    metadata: Metadata::new(),
                },
            )
            .unwrap();
        child
            .set_status(
                "c1",
                TaskStatus {
                    state: TaskState::Completed,
                    message: None,
                    timestamp: None,
                },
            )
            .unwrap();
        sync(&mut server, "pi", &child);
        assert!(server.child_results_due("pi", "c1").unwrap().is_empty());

        // Then the parent waits: the result of the child is due for it.
        let mut waiting = Message::text(Role::Agent, "Waiting");
        waiting
            .metadata
            .insert(key::REASON.into(), reason::WAITING_FOR_CHILD.into());
        parent
            .set_status(
                "p1",
                TaskStatus {
                    state: TaskState::InputRequired,
                    message: Some(waiting),
                    timestamp: None,
                },
            )
            .unwrap();
        sync(&mut server, "mac-1", &parent);
        let due = server.child_results_due("mac-1", "p1").unwrap();
        assert_eq!(
            due,
            vec![ChildResult {
                parent_node: "mac-1".into(),
                parent_task: "p1".into(),
                child: "pi/c1".into(),
                state: TaskState::Completed,
                text: "pong".into(),
            }]
        );
        assert_eq!(server.child_results_due("pi", "c1").unwrap(), due);
    }
}
