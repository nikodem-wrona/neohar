//! The node tables of slice 9: the rules that a person added with "always allow", and the
//! one-time grants of a task (an "allow" that came after the agent ended its turn).

use rusqlite::params;

use super::NodeStore;
use crate::Result;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS permission_rules (
    project   TEXT NOT NULL,
    tool      TEXT NOT NULL,
    detail    TEXT NOT NULL,
    added_by  TEXT NOT NULL,
    added_at  TEXT NOT NULL,
    PRIMARY KEY (project, tool, detail)
);
CREATE TABLE IF NOT EXISTS permission_grants (
    task_id  TEXT NOT NULL,
    tool     TEXT NOT NULL,
    detail   TEXT NOT NULL,
    PRIMARY KEY (task_id, tool, detail)
);
";

impl NodeStore {
    /// Keeps an "always allow" of a person: this exact tool and detail are allowed in the
    /// project from now on. `project` is empty for a task with no project.
    pub fn add_permission_rule(
        &self,
        project: &str,
        tool: &str,
        detail: &str,
        added_by: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO permission_rules (project, tool, detail, added_by, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![project, tool, detail, added_by, nh_a2a::now()],
        )?;
        Ok(())
    }

    /// Whether a person allowed this exact tool and detail in the project for always.
    pub fn has_permission_rule(&self, project: &str, tool: &str, detail: &str) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) > 0 FROM permission_rules
             WHERE project = ?1 AND tool = ?2 AND detail = ?3",
            params![project, tool, detail],
            |row| row.get(0),
        )?)
    }

    /// Keeps an "allow" for the next request of a task with this tool and detail.
    pub fn add_permission_grant(&self, task_id: &str, tool: &str, detail: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO permission_grants (task_id, tool, detail) VALUES (?1, ?2, ?3)",
            params![task_id, tool, detail],
        )?;
        Ok(())
    }

    /// Uses a grant of [`Self::add_permission_grant`]: `true` once, then `false`.
    pub fn take_permission_grant(&self, task_id: &str, tool: &str, detail: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "DELETE FROM permission_grants WHERE task_id = ?1 AND tool = ?2 AND detail = ?3",
            params![task_id, tool, detail],
        )? > 0)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn keeps_rules_and_uses_a_grant_once() {
        let store = NodeStore::in_memory("mac-1").unwrap();
        assert!(
            !store
                .has_permission_rule("demo", "Bash", "open -a Steam")
                .unwrap()
        );
        store
            .add_permission_rule("demo", "Bash", "open -a Steam", "tui")
            .unwrap();
        store
            .add_permission_rule("demo", "Bash", "open -a Steam", "tui")
            .unwrap();
        assert!(
            store
                .has_permission_rule("demo", "Bash", "open -a Steam")
                .unwrap()
        );
        assert!(
            !store
                .has_permission_rule("other", "Bash", "open -a Steam")
                .unwrap()
        );

        store.add_permission_grant("t1", "Bash", "say hi").unwrap();
        assert!(!store.take_permission_grant("t2", "Bash", "say hi").unwrap());
        assert!(store.take_permission_grant("t1", "Bash", "say hi").unwrap());
        assert!(!store.take_permission_grant("t1", "Bash", "say hi").unwrap());
    }
}
