//! The node tables of slice 7: the children of a task (its delegations), the inbox of agent
//! messages, and the push config of a task that another node delegated.

use rusqlite::{OptionalExtension, params};

use super::NodeStore;
use crate::Result;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS children (
    child_ref     TEXT PRIMARY KEY,
    parent_id     TEXT NOT NULL,
    token         TEXT NOT NULL,
    state         TEXT NOT NULL DEFAULT 'pending',
    result_state  TEXT,
    result_text   TEXT,
    created_at    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS children_parent ON children (parent_id, state);
CREATE TABLE IF NOT EXISTS inbox (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id      TEXT NOT NULL,
    sender       TEXT NOT NULL,
    text         TEXT NOT NULL,
    received_at  TEXT NOT NULL,
    read         INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS inbox_unread ON inbox (task_id, read);
CREATE TABLE IF NOT EXISTS push_configs (
    task_id  TEXT PRIMARY KEY,
    url      TEXT NOT NULL,
    token    TEXT NOT NULL
);
";

/// Where a delegated task is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildState {
    /// It runs; no result yet.
    Pending,
    /// Its result is here; the parent has not seen it yet.
    Arrived,
    /// The parent got the result in a prompt.
    Delivered,
}

impl ChildState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Arrived => "arrived",
            Self::Delivered => "delivered",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "arrived" => Self::Arrived,
            "delivered" => Self::Delivered,
            _ => Self::Pending,
        }
    }
}

/// A delegation of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    /// `<node>/<taskId>` of the child.
    pub child_ref: String,
    pub parent_id: String,
    /// The token that the node of the child sends with its pushes.
    pub token: String,
    pub state: ChildState,
    /// The final state of the child, for example `COMPLETED`.
    pub result_state: Option<String>,
    /// The summary of the child, or the text of its last status.
    pub result_text: Option<String>,
}

/// A message from another agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxMessage {
    /// `<node>/<taskId>` of the sender.
    pub sender: String,
    pub text: String,
}

fn child_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Child> {
    Ok(Child {
        child_ref: row.get(0)?,
        parent_id: row.get(1)?,
        token: row.get(2)?,
        state: ChildState::parse(&row.get::<_, String>(3)?),
        result_state: row.get(4)?,
        result_text: row.get(5)?,
    })
}

const CHILD_COLUMNS: &str =
    "child_ref, parent_id, token, state, result_state, result_text FROM children";

impl NodeStore {
    /// Records a delegation before the node sends it, so an early push of the child finds it.
    pub fn add_child(&self, parent_id: &str, child_ref: &str, token: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO children (child_ref, parent_id, token, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![child_ref, parent_id, token, nh_a2a::now()],
        )?;
        Ok(())
    }

    /// Forgets a delegation that the other node refused or never got.
    pub fn remove_child(&self, child_ref: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM children WHERE child_ref = ?1", [child_ref])?;
        Ok(())
    }

    /// Gives a delegation the task id that the other node chose.
    pub fn rename_child(&self, child_ref: &str, new_ref: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE children SET child_ref = ?2 WHERE child_ref = ?1",
            params![child_ref, new_ref],
        )?;
        Ok(())
    }

    pub fn child(&self, child_ref: &str) -> Result<Option<Child>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {CHILD_COLUMNS} WHERE child_ref = ?1"),
                [child_ref],
                child_row,
            )
            .optional()?)
    }

    /// Keeps the summary of a child that is still pending (its result artifact came first).
    pub fn set_child_text(&self, child_ref: &str, text: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE children SET result_text = ?2 WHERE child_ref = ?1 AND state = 'pending'",
            params![child_ref, text],
        )?;
        Ok(())
    }

    /// Records the end of a child. `text` replaces a kept summary only when it is given.
    /// Returns `false` when the child is unknown or its result is here already.
    pub fn child_arrived(&self, child_ref: &str, state: &str, text: Option<&str>) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE children SET state = 'arrived', result_state = ?2,
               result_text = COALESCE(?3, result_text)
             WHERE child_ref = ?1 AND state = 'pending'",
            params![child_ref, state, text],
        )?;
        Ok(changed > 0)
    }

    /// The delegations of a task in a state, oldest first.
    pub fn children(&self, parent_id: &str, states: &[ChildState]) -> Result<Vec<Child>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {CHILD_COLUMNS} WHERE parent_id = ?1 ORDER BY created_at, child_ref"
        ))?;
        let rows = stmt.query_map([parent_id], child_row)?;
        let mut out = Vec::new();
        for row in rows {
            let child = row?;
            if states.contains(&child.state) {
                out.push(child);
            }
        }
        Ok(out)
    }

    pub fn mark_delivered(&self, child_ref: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE children SET state = ?2 WHERE child_ref = ?1",
            params![child_ref, ChildState::Delivered.as_str()],
        )?;
        Ok(())
    }

    /// Puts an agent message in the inbox of a task. A `message_id` that the node has seen
    /// does nothing; returns whether the message is new.
    pub fn add_to_inbox(
        &self,
        task_id: &str,
        sender: &str,
        text: &str,
        message_id: &str,
    ) -> Result<bool> {
        if self.seen_message(message_id)?.is_some() {
            return Ok(false);
        }
        self.mark_seen(message_id, task_id)?;
        self.conn.execute(
            "INSERT INTO inbox (task_id, sender, text, received_at) VALUES (?1, ?2, ?3, ?4)",
            params![task_id, sender, text, nh_a2a::now()],
        )?;
        Ok(true)
    }

    /// The unread messages of a task, oldest first; they are read after this call.
    pub fn take_inbox(&self, task_id: &str) -> Result<Vec<InboxMessage>> {
        let mut stmt = self.conn.prepare(
            "SELECT sender, text FROM inbox WHERE task_id = ?1 AND read = 0 ORDER BY id",
        )?;
        let rows = stmt.query_map([task_id], |row| {
            Ok(InboxMessage {
                sender: row.get(0)?,
                text: row.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        self.conn
            .execute("UPDATE inbox SET read = 1 WHERE task_id = ?1", [task_id])?;
        Ok(out)
    }

    /// Where the events of a delegated task also go: the node of its parent.
    pub fn set_push_config(&self, task_id: &str, url: &str, token: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO push_configs (task_id, url, token) VALUES (?1, ?2, ?3)",
            params![task_id, url, token],
        )?;
        Ok(())
    }

    pub fn push_config(&self, task_id: &str) -> Result<Option<(String, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT url, token FROM push_configs WHERE task_id = ?1",
                [task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_children_and_the_inbox() {
        let store = NodeStore::in_memory("mac-1").unwrap();
        store.add_child("p1", "pi/c1", "tok").unwrap();
        store.add_child("p1", "pi/c2", "tok2").unwrap();
        store.set_child_text("pi/c1", "pong").unwrap();
        assert!(store.child_arrived("pi/c1", "COMPLETED", None).unwrap());
        assert!(!store.child_arrived("pi/c1", "FAILED", Some("x")).unwrap());
        let child = store.child("pi/c1").unwrap().unwrap();
        assert_eq!(child.state, ChildState::Arrived);
        assert_eq!(child.result_state.as_deref(), Some("COMPLETED"));
        assert_eq!(child.result_text.as_deref(), Some("pong"));
        let open = store
            .children("p1", &[ChildState::Pending, ChildState::Arrived])
            .unwrap();
        assert_eq!(open.len(), 2);
        store.mark_delivered("pi/c1").unwrap();
        assert_eq!(
            store.children("p1", &[ChildState::Arrived]).unwrap(),
            Vec::new()
        );
        store.rename_child("pi/c2", "pi/c3").unwrap();
        assert!(store.child("pi/c3").unwrap().is_some());
        store.remove_child("pi/c3").unwrap();
        assert!(store.child("pi/c3").unwrap().is_none());

        assert!(store.add_to_inbox("p1", "pi/c1", "hello", "m1").unwrap());
        assert!(!store.add_to_inbox("p1", "pi/c1", "hello", "m1").unwrap());
        let inbox = store.take_inbox("p1").unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].text, "hello");
        assert!(store.take_inbox("p1").unwrap().is_empty());

        store
            .set_push_config("c1", "http://mac-1:7710/push", "t")
            .unwrap();
        assert_eq!(
            store.push_config("c1").unwrap(),
            Some(("http://mac-1:7710/push".into(), "t".into()))
        );
    }
}
