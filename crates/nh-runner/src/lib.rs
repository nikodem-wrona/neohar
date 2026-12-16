//! The runner: one trait, one adapter per harness ([D05], protocol section 10).
//!
//! An adapter runs a harness CLI as a child process in the task folder, reads its JSON events
//! and turns them into [`RunEvent`]s and one [`Outcome`]. Slice 4 has the `claude` and `codex` adapters.
//!
//! [D05]: ../../rebuild/decisions/D05-runner-abstraction.md

mod claude;
mod codex;
mod gemini;
mod git;
mod process;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use serde_json::Value;
use tokio::sync::{mpsc, watch};

pub use claude::Claude;
pub use codex::Codex;
pub use gemini::Gemini;
pub use git::{Change, ChangedFile, Snapshot};
pub use process::program_version;

/// The rule text that every run gets (protocol section 10).
pub const RULES: &str = "You run as a task of neohar, without a person at the terminal. \
Work only in the current folder. Call report_progress with a short line when you start a new \
step. When you need a person, call ask_question and then end your turn. When you delegate, end \
your turn after delegate_task. When you are done, end with a short summary of what you changed.";

/// The MCP server of the node for one task: `nh mcp --task <taskId>` (protocol section 9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServer {
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The tool names, without the `mcp__neohar__` prefix.
    pub tools: Vec<String>,
}

/// What a run needs.
#[derive(Clone, Debug)]
pub struct RunRequest {
    pub task_id: String,
    pub prompt: String,
    pub folder: PathBuf,
    /// A permission profile: `read-only`, `edit-in-folder` or `full`.
    pub profile: String,
    /// The harness session to resume, if any.
    pub resume: Option<String>,
    /// More folders that the agent may read (a `read-only` task with no project).
    pub extra_dirs: Vec<PathBuf>,
    /// The tools of the node, if the node gives them.
    pub mcp: Option<McpServer>,
}

/// What a run tells while it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunEvent {
    /// The harness session id: keep it for a resume.
    Session(String),
    /// A line of progress, at most 200 characters.
    Progress(String),
}

/// A run that ended well.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    /// The final message of the harness.
    pub summary: String,
    pub session_id: Option<String>,
    /// What the harness reports about its usage, for information only.
    pub usage: Value,
    pub turns: u32,
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done(Done),
    /// The harness failed: an error event or an exit code that is not 0.
    Failed {
        message: String,
        session_id: Option<String>,
    },
    /// The subscription of the harness is at its limit. The node resumes the session after
    /// `until` (a protocol time), or after a wait of its own when the harness did not say.
    UsageLimit {
        until: Option<String>,
        message: String,
        session_id: Option<String>,
    },
    /// The run was cancelled and its process tree killed.
    Canceled,
    /// The agent ended its turn with a question for a person, in its answer instead of the
    /// `ask_question` tool (a harness without the node tools).
    Question {
        text: String,
        options: Option<Vec<String>>,
        session_id: Option<String>,
    },
}

/// Whether an error text of a harness says that the subscription is at its limit.
pub fn is_usage_limit(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "usage limit",
        "hit your limit",
        "rate limit",
        "rate_limit",
        "quota",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

/// A Unix time in seconds as a protocol time.
pub fn unix_time(seconds: i64) -> Option<String> {
    jiff::Timestamp::from_second(seconds)
        .ok()
        .map(|ts| ts.to_string())
}

/// A boxed future, so a node can keep `Arc<dyn Runner>`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One harness adapter.
pub trait Runner: Send + Sync {
    /// The harness id: `claude`, `codex`, `gemini`.
    fn id(&self) -> &'static str;

    /// The version of the installed CLI, or `None` when it is not installed.
    fn detect(&self) -> BoxFuture<'_, Option<String>>;

    /// Runs one turn. Events go to `events`. When `cancel` becomes `true`, the adapter kills the
    /// process tree and returns [`Outcome::Canceled`].
    fn run(
        &self,
        request: RunRequest,
        events: mpsc::UnboundedSender<RunEvent>,
        cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'_, Outcome>;
}

/// Cuts `text` to at most `max` characters, with `…` at the end when it cut.
pub fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn clip_counts_chars() {
        assert_eq!(super::clip(" abc ", 5), "abc");
        assert_eq!(super::clip("abcdef", 4), "abc…");
        assert_eq!(super::clip("ąęść", 3), "ąę…");
    }
}
