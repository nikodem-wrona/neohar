//! The changed files of a run come from `git status` in the project, not from the harness
//! (protocol section 10). A snapshot before the run hides the changes that were there already.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// How a file changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Added,
    Modified,
    Deleted,
}

/// One entry of `changedFiles` in the result.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: String,
    pub change: Change,
}

/// The output of `git status` at one time. Empty when the folder is not a git work tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot(BTreeSet<(String, String)>);

impl Snapshot {
    /// Reads `git status --porcelain=v1 -z --untracked-files=all` in `folder`.
    pub async fn take(folder: &Path) -> Self {
        let output = tokio::process::Command::new("git")
            .args(["status", "--porcelain=v1", "-z", "--untracked-files=all"])
            .current_dir(folder)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .await;
        match output {
            Ok(output) if output.status.success() => {
                Self::parse(&String::from_utf8_lossy(&output.stdout))
            }
            _ => Self::default(),
        }
    }

    /// Reads the `-z` form: `XY path\0`, and for a rename `XY new\0old\0`.
    pub fn parse(text: &str) -> Self {
        let mut entries = BTreeSet::new();
        let mut fields = text.split('\0');
        while let Some(entry) = fields.next() {
            if entry.len() < 4 {
                continue;
            }
            let (code, path) = entry.split_at(2);
            if code.contains('R') || code.contains('C') {
                fields.next();
            }
            entries.insert((code.to_owned(), path[1..].to_owned()));
        }
        Self(entries)
    }

    /// The files whose status differs from `before`.
    pub fn changes_since(&self, before: &Snapshot) -> Vec<ChangedFile> {
        let mut out: Vec<ChangedFile> = self
            .0
            .difference(&before.0)
            .map(|(code, path)| ChangedFile {
                path: path.clone(),
                change: if code == "??" || code.contains('A') {
                    Change::Added
                } else if code.contains('D') {
                    Change::Deleted
                } else {
                    Change::Modified
                },
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain() {
        let before = Snapshot::parse(" M a.rs\0");
        let after = Snapshot::parse(" M a.rs\0?? CONTRIBUTORS\0 D old.md\0R  new.rs\0was.rs\0");
        assert_eq!(
            after.changes_since(&before),
            vec![
                ChangedFile {
                    path: "CONTRIBUTORS".into(),
                    change: Change::Added
                },
                ChangedFile {
                    path: "new.rs".into(),
                    change: Change::Modified
                },
                ChangedFile {
                    path: "old.md".into(),
                    change: Change::Deleted
                },
            ]
        );
    }

    #[tokio::test]
    async fn not_a_repo_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Snapshot::take(dir.path()).await, Snapshot::default());
    }
}
