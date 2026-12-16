//! The `codex` adapter: `codex exec --json` (protocol section 10). The events are the
//! `ThreadEvent`s of the Codex SDK: `thread.started`, `turn.completed`, `turn.failed`, `error`
//! and `item.*`. The node never sets `CODEX_API_KEY`: Codex uses the sign-in of the device.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{mpsc, watch};

use crate::{BoxFuture, Done, Outcome, RULES, RunEvent, RunRequest, Runner, clip, process};

/// The shortest time between two progress lines from commands and file changes.
const ITEM_PROGRESS_EVERY: Duration = Duration::from_secs(30);

const PROGRESS_MAX: usize = 200;

/// Codex cannot send its approvals out of `codex exec` (slice 9): the agent asks the node.
const COMMAND_RULE: &str = "When the sandbox blocks a command that the task needs (for \
example to open an app or to use the network), call request_command with the command: the \
node asks the person and runs it outside the sandbox.";

/// The Codex adapter.
#[derive(Clone, Debug)]
pub struct Codex {
    program: PathBuf,
}

/// A string as a TOML value for `-c key=value`. A JSON string is a TOML basic string.
fn toml_string(text: &str) -> String {
    Value::from(text).to_string()
}

impl Codex {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// The `--sandbox` of a profile.
    pub fn sandbox(profile: &str) -> &'static str {
        match profile {
            nh_a2a::ext::profile::READ_ONLY => "read-only",
            nh_a2a::ext::profile::FULL => "danger-full-access",
            _ => "workspace-write",
        }
    }

    fn args(&self, request: &RunRequest) -> Vec<String> {
        let mut args: Vec<String> = vec![
            "exec".into(),
            "--json".into(),
            "--skip-git-repo-check".into(),
            "--cd".into(),
            request.folder.to_string_lossy().into_owned(),
            "--sandbox".into(),
            Self::sandbox(&request.profile).into(),
            "-c".into(),
            "approval_policy=\"never\"".into(),
        ];
        if let Some(mcp) = &request.mcp {
            let list = |items: &[String]| {
                format!(
                    "[{}]",
                    items
                        .iter()
                        .map(|item| toml_string(item))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            let env = mcp
                .env
                .iter()
                .map(|(key, value)| format!("{key} = {}", toml_string(value)))
                .collect::<Vec<_>>()
                .join(", ");
            for setting in [
                format!(
                    "mcp_servers.neohar.command={}",
                    toml_string(&mcp.command.to_string_lossy())
                ),
                format!("mcp_servers.neohar.args={}", list(&mcp.args)),
                format!("mcp_servers.neohar.env={{{env}}}"),
                format!("mcp_servers.neohar.enabled_tools={}", list(&mcp.tools)),
            ] {
                args.push("-c".into());
                args.push(setting);
            }
        }
        for dir in &request.extra_dirs {
            args.push("--add-dir".into());
            args.push(dir.to_string_lossy().into_owned());
        }
        if let Some(session) = &request.resume {
            args.push("resume".into());
            args.push(session.clone());
        }
        // `-`: the prompt comes on stdin.
        args.push("-".into());
        args
    }

    /// Codex has no system prompt flag: the rules go before the first prompt.
    fn prompt(request: &RunRequest) -> String {
        if request.resume.is_some() {
            return request.prompt.clone();
        }
        let has_command = request
            .mcp
            .as_ref()
            .is_some_and(|mcp| mcp.tools.iter().any(|tool| tool == "request_command"));
        if has_command {
            format!("{RULES} {COMMAND_RULE}\n\n{}", request.prompt)
        } else {
            format!("{RULES}\n\n{}", request.prompt)
        }
    }

    async fn run_inner(
        &self,
        request: RunRequest,
        events: mpsc::UnboundedSender<RunEvent>,
        cancel: watch::Receiver<bool>,
    ) -> Outcome {
        let mut parser = Parser {
            session_id: request.resume.clone(),
            ..Parser::default()
        };
        let ended = process::run_lines(
            &self.program,
            &self.args(&request),
            &request.folder,
            &Self::prompt(&request),
            &[],
            cancel,
            |line| {
                for event in parser.line(line, Instant::now()) {
                    let _ = events.send(event);
                }
            },
        )
        .await;
        match ended {
            Err(message) => Outcome::Failed {
                message,
                session_id: None,
            },
            Ok(None) => Outcome::Canceled,
            Ok(Some(ended)) => parser.finish(ended.exit_ok, &ended.stderr),
        }
    }
}

impl Runner for Codex {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn detect(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(process::version(&self.program))
    }

    fn run(
        &self,
        request: RunRequest,
        events: mpsc::UnboundedSender<RunEvent>,
        cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'_, Outcome> {
        Box::pin(self.run_inner(request, events, cancel))
    }
}

/// Reads the JSON lines of one `codex exec --json` run.
#[derive(Debug, Default)]
struct Parser {
    session_id: Option<String>,
    last_item_progress: Option<Instant>,
    /// The last message of the agent: the summary.
    last_text: Option<String>,
    usage: Option<Value>,
    completed: bool,
    turns: u32,
    /// The error of `turn.failed` or `error`.
    error: Option<String>,
}

impl Parser {
    fn line(&mut self, line: &str, now: Instant) -> Vec<RunEvent> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let text = |pointer: &str| {
            value
                .pointer(pointer)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let mut out = Vec::new();
        match value.get("type").and_then(Value::as_str) {
            Some("thread.started") => {
                if let Some(id) = text("/thread_id")
                    && self.session_id.as_deref() != Some(id.as_str())
                {
                    self.session_id = Some(id.clone());
                    out.push(RunEvent::Session(id));
                }
            }
            Some("turn.completed") => {
                self.completed = true;
                self.turns += 1;
                self.usage = value.get("usage").cloned();
            }
            Some("turn.failed") => self.error = text("/error/message"),
            Some("error") => self.error = text("/message"),
            Some("item.started" | "item.completed") => {
                let item = value.get("item").cloned().unwrap_or_default();
                let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                let field = |key: &str| item.get(key).and_then(Value::as_str);
                let progress = match kind {
                    "agent_message" if value["type"] == "item.completed" => {
                        if let Some(text) = field("text").filter(|text| !text.trim().is_empty()) {
                            self.last_text = Some(text.to_owned());
                        }
                        None
                    }
                    "command_execution" if value["type"] == "item.started" => {
                        field("command").map(|command| {
                            format!(
                                "Running {}",
                                clip(command.lines().next().unwrap_or(""), 120)
                            )
                        })
                    }
                    "file_change" => item
                        .get("changes")
                        .and_then(Value::as_array)
                        .and_then(|changes| changes.first())
                        .and_then(|change| change.get("path"))
                        .and_then(Value::as_str)
                        .map(|path| format!("Editing {path}")),
                    _ => None,
                };
                let due = self
                    .last_item_progress
                    .is_none_or(|last| now.duration_since(last) >= ITEM_PROGRESS_EVERY);
                if let Some(progress) = progress
                    && due
                {
                    self.last_item_progress = Some(now);
                    out.push(RunEvent::Progress(clip(&progress, PROGRESS_MAX)));
                }
            }
            _ => {}
        }
        out
    }

    fn finish(self, exit_ok: bool, stderr: &str) -> Outcome {
        if self.completed && self.error.is_none() && exit_ok {
            return Outcome::Done(Done {
                summary: self.last_text.unwrap_or_default(),
                session_id: self.session_id,
                usage: self.usage.unwrap_or(Value::Null),
                turns: self.turns,
            });
        }
        let mut message = self.error.unwrap_or_else(|| {
            if exit_ok {
                "codex ended without a result".to_owned()
            } else {
                "codex ended with an error".to_owned()
            }
        });
        let stderr = stderr.trim();
        if !stderr.is_empty() && !message.contains(stderr) {
            message.push_str(": ");
            message.push_str(&clip(stderr, 1000));
        }
        let message = clip(&message, 2000);
        if crate::is_usage_limit(&message) {
            return Outcome::UsageLimit {
                until: None,
                message,
                session_id: self.session_id,
            };
        }
        Outcome::Failed {
            message,
            session_id: self.session_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTED: &str = r#"{"type":"thread.started","thread_id":"th1"}"#;
    const COMMAND: &str = r#"{"type":"item.started","item":{"id":"i1","type":"command_execution","command":"cargo test","aggregated_output":"","status":"in_progress"}}"#;
    const MESSAGE: &str = r#"{"type":"item.completed","item":{"id":"i2","type":"agent_message","text":"Added a README."}}"#;
    const DONE: &str = r#"{"type":"turn.completed","usage":{"input_tokens":5,"output_tokens":7}}"#;

    #[test]
    fn reads_a_good_run() {
        let mut parser = Parser::default();
        let now = Instant::now();
        assert_eq!(parser.line(STARTED, now), [RunEvent::Session("th1".into())]);
        assert_eq!(
            parser.line(COMMAND, now),
            [RunEvent::Progress("Running cargo test".into())]
        );
        assert!(parser.line(COMMAND, now).is_empty());
        parser.line(MESSAGE, now);
        parser.line(DONE, now);
        let Outcome::Done(done) = parser.finish(true, "") else {
            panic!("not done");
        };
        assert_eq!(done.summary, "Added a README.");
        assert_eq!(done.session_id.as_deref(), Some("th1"));
        assert_eq!(done.usage["output_tokens"], 7);
    }

    #[test]
    fn reads_a_failure_and_a_limit() {
        let mut parser = Parser::default();
        parser.line(STARTED, Instant::now());
        parser.line(
            r#"{"type":"turn.failed","error":{"message":"stream disconnected"}}"#,
            Instant::now(),
        );
        assert!(matches!(
            parser.finish(false, ""),
            Outcome::Failed { message, .. } if message == "stream disconnected"
        ));
        let mut parser = Parser::default();
        parser.line(
            r#"{"type":"error","message":"You've hit your usage limit. Try again later."}"#,
            Instant::now(),
        );
        assert!(matches!(
            parser.finish(false, ""),
            Outcome::UsageLimit { until: None, .. }
        ));
    }

    #[test]
    fn builds_the_args() {
        let request = RunRequest {
            task_id: "t".into(),
            prompt: "Add a README".into(),
            folder: "/w".into(),
            profile: "full".into(),
            resume: Some("th1".into()),
            extra_dirs: Vec::new(),
            mcp: Some(crate::McpServer {
                command: "/bin/nh".into(),
                args: vec!["mcp".into(), "--task".into(), "t".into()],
                env: vec![("NEOHAR_TASK_TOKEN".into(), "x\"y".into())],
                tools: vec!["ask_question".into()],
            }),
        };
        let args = Codex::new("codex").args(&request);
        let text = args.join(" ");
        assert!(text.starts_with("exec --json"), "{text}");
        assert!(text.contains("--sandbox danger-full-access"), "{text}");
        assert!(
            text.contains(r#"mcp_servers.neohar.args=["mcp", "--task", "t"]"#),
            "{text}"
        );
        assert!(
            text.contains(r#"mcp_servers.neohar.env={NEOHAR_TASK_TOKEN = "x\"y"}"#),
            "{text}"
        );
        assert!(text.ends_with("resume th1 -"), "{text}");
        assert_eq!(Codex::prompt(&request), "Add a README");
        let first = RunRequest {
            resume: None,
            ..request
        };
        assert!(Codex::prompt(&first).starts_with(RULES));
        assert!(!Codex::prompt(&first).contains("request_command"));
        let mut with_command = first.clone();
        if let Some(mcp) = &mut with_command.mcp {
            mcp.tools.push("request_command".into());
        }
        assert!(Codex::prompt(&with_command).contains(COMMAND_RULE));
    }
}
