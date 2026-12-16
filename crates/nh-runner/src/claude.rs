//! The `claude` adapter: `claude -p --output-format stream-json` (protocol section 10).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{mpsc, watch};

use crate::{BoxFuture, Done, Outcome, RULES, RunEvent, RunRequest, Runner, clip, process};

/// The shortest time between two "Using <tool>" lines.
const TOOL_PROGRESS_EVERY: Duration = Duration::from_secs(30);

/// The longest progress line (protocol section 4).
const PROGRESS_MAX: usize = 200;

/// The node tool that answers the permission requests of `claude` (slice 9).
const PERMISSION_TOOL: &str = "approve";

/// The Claude Code adapter.
#[derive(Clone, Debug)]
pub struct Claude {
    program: PathBuf,
}

impl Claude {
    /// `program` is the `claude` CLI: a name on the `PATH` or a path.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// The `--permission-mode` of a profile. With the node tool `approve`, a request that the
    /// mode does not allow goes to the node, which asks the person (slice 9).
    pub fn permission_mode(profile: &str) -> &'static str {
        match profile {
            nh_a2a::ext::profile::READ_ONLY => "dontAsk",
            nh_a2a::ext::profile::FULL => "auto",
            _ => "acceptEdits",
        }
    }

    fn args(&self, request: &RunRequest) -> Vec<String> {
        let mut args: Vec<String> = [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-mode",
            Self::permission_mode(&request.profile),
            "--append-system-prompt",
            RULES,
        ]
        .map(str::to_owned)
        .to_vec();
        let mut allowed: Vec<String> = Vec::new();
        if request.profile == nh_a2a::ext::profile::READ_ONLY {
            allowed.extend(["Read", "Grep", "Glob"].map(str::to_owned));
        }
        if let Some(mcp) = &request.mcp {
            let env: serde_json::Map<String, Value> = mcp
                .env
                .iter()
                .map(|(k, v)| (k.clone(), Value::from(v.clone())))
                .collect();
            let config = serde_json::json!({"mcpServers": {"neohar": {
                "type": "stdio",
                "command": mcp.command.to_string_lossy(),
                "args": mcp.args,
                "env": env,
            }}});
            args.push("--mcp-config".into());
            args.push(config.to_string());
            // Slice 9: the node answers the permission requests; the agent does not call it.
            if mcp.tools.iter().any(|tool| tool == PERMISSION_TOOL) {
                args.push("--permission-prompt-tool".into());
                args.push(format!("mcp__neohar__{PERMISSION_TOOL}"));
            }
            allowed.extend(
                mcp.tools
                    .iter()
                    .filter(|tool| *tool != PERMISSION_TOOL)
                    .map(|tool| format!("mcp__neohar__{tool}")),
            );
        }
        if !allowed.is_empty() {
            args.push("--allowedTools".into());
            args.push(allowed.join(","));
        }
        for dir in &request.extra_dirs {
            args.push("--add-dir".into());
            args.push(dir.to_string_lossy().into_owned());
        }
        if let Some(session) = &request.resume {
            args.push("--resume".into());
            args.push(session.clone());
        }
        args
    }

    async fn run_inner(
        &self,
        request: RunRequest,
        events: mpsc::UnboundedSender<RunEvent>,
        cancel: watch::Receiver<bool>,
    ) -> Outcome {
        let mut parser = Parser::default();
        let ended = process::run_lines(
            &self.program,
            &self.args(&request),
            &request.folder,
            &request.prompt,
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
            Ok(Some(ended)) => parser.finish(ended.exit_ok, &ended.stderr, ended.status),
        }
    }
}

impl Runner for Claude {
    fn id(&self) -> &'static str {
        "claude"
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

/// Reads the stream-json lines of one run.
#[derive(Debug, Default)]
struct Parser {
    session_id: Option<String>,
    last_tool_progress: Option<Instant>,
    /// The `result` message, when it came.
    result: Option<Value>,
    /// The last text of the assistant, for a run that ends with no `result`.
    last_text: Option<String>,
    /// The reset time (Unix seconds) of a `rate_limit_event` that refused the run.
    limit_until: Option<i64>,
}

impl Parser {
    fn line(&mut self, line: &str, now: Instant) -> Vec<RunEvent> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(session) = value.get("session_id").and_then(Value::as_str)
            && self.session_id.as_deref() != Some(session)
        {
            self.session_id = Some(session.to_owned());
            out.push(RunEvent::Session(session.to_owned()));
        }
        match value.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                let content = value
                    .pointer("/message/content")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for block in content {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(text) = block.get("text").and_then(Value::as_str)
                                && !text.trim().is_empty()
                            {
                                self.last_text = Some(text.to_owned());
                            }
                        }
                        Some("tool_use") => {
                            let due = self
                                .last_tool_progress
                                .is_none_or(|last| now.duration_since(last) >= TOOL_PROGRESS_EVERY);
                            if due && let Some(name) = block.get("name").and_then(Value::as_str) {
                                self.last_tool_progress = Some(now);
                                out.push(RunEvent::Progress(clip(
                                    &format!("Using {}", tool_label(name, &block)),
                                    PROGRESS_MAX,
                                )));
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("result") => self.result = Some(value),
            Some("rate_limit_event") => {
                let info = value.get("rate_limit_info");
                let status = info
                    .and_then(|info| info.get("status"))
                    .and_then(Value::as_str);
                if status == Some("rejected") {
                    self.limit_until = info
                        .and_then(|info| info.get("resetsAt"))
                        .and_then(Value::as_i64);
                }
            }
            _ => {}
        }
        out
    }

    fn finish(
        self,
        exit_ok: bool,
        stderr: &str,
        status: Option<std::process::ExitStatus>,
    ) -> Outcome {
        if let Some(result) = &self.result {
            let is_error = result
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let subtype = result.get("subtype").and_then(Value::as_str).unwrap_or("");
            let text = result
                .get("result")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if !is_error && subtype == "success" {
                return Outcome::Done(Done {
                    summary: if text.is_empty() {
                        self.last_text.unwrap_or_default()
                    } else {
                        text
                    },
                    session_id: self.session_id,
                    usage: result.get("usage").cloned().unwrap_or(Value::Null),
                    turns: result
                        .get("num_turns")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(0),
                });
            }
            let errors = result
                .get("errors")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default();
            // An error can come with `subtype: "success"` and `is_error: true` (for example a
            // harness that is not signed in): then the subtype says nothing.
            let subtype = if subtype == "success" { "" } else { subtype };
            let message = [subtype, &text, &errors]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(": ");
            if self.limit_until.is_some() || crate::is_usage_limit(&message) {
                // The old form ends with `|<unix time>`.
                let until = self.limit_until.or_else(|| {
                    text.rsplit_once('|')
                        .and_then(|(_, time)| time.trim().parse::<i64>().ok())
                });
                return Outcome::UsageLimit {
                    until: until.and_then(crate::unix_time),
                    message: clip(&message, 2000),
                    session_id: self.session_id,
                };
            }
            return Outcome::Failed {
                message: clip(&message, 2000),
                session_id: self.session_id,
            };
        }
        let mut message = match status {
            Some(status) if !exit_ok => format!("claude ended with {status}"),
            Some(_) => "claude ended without a result".to_owned(),
            None => "claude ended in an unknown way".to_owned(),
        };
        let stderr = stderr.trim();
        if !stderr.is_empty() {
            message.push_str(": ");
            message.push_str(&clip(stderr, 1000));
        }
        Outcome::Failed {
            message,
            session_id: self.session_id,
        }
    }
}

/// `Edit (src/lib.rs)`, `Bash (cargo test)`, or the tool name alone.
fn tool_label(name: &str, block: &Value) -> String {
    let input = block.get("input");
    let detail = ["file_path", "path", "command", "pattern", "url"]
        .iter()
        .find_map(|key| {
            input
                .and_then(|input| input.get(*key))
                .and_then(Value::as_str)
        });
    match detail {
        Some(detail) => format!(
            "{name} ({})",
            clip(detail.lines().next().unwrap_or(""), 120)
        ),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s1","tools":[]}"#;
    const TOOL: &str = r#"{"type":"assistant","session_id":"s1","message":{"content":[{"type":"text","text":"I add it."},{"type":"tool_use","name":"Write","input":{"file_path":"/w/CONTRIBUTORS","content":"x"}}]}}"#;
    const DONE: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"Added CONTRIBUTORS.","session_id":"s1","num_turns":3,"usage":{"output_tokens":10}}"#;

    #[test]
    fn reads_a_good_run() {
        let mut parser = Parser::default();
        let start = Instant::now();
        assert_eq!(
            parser.line(INIT, start),
            vec![RunEvent::Session("s1".into())]
        );
        assert_eq!(
            parser.line(TOOL, start),
            vec![RunEvent::Progress("Using Write (/w/CONTRIBUTORS)".into())]
        );
        // A second tool use soon after: no line.
        assert!(parser.line(TOOL, start + Duration::from_secs(5)).is_empty());
        assert_eq!(parser.line(TOOL, start + Duration::from_secs(31)).len(), 1);
        assert!(parser.line("not json", start).is_empty());
        parser.line(DONE, start);
        let Outcome::Done(done) = parser.finish(true, "", None) else {
            panic!("not done");
        };
        assert_eq!(done.summary, "Added CONTRIBUTORS.");
        assert_eq!(done.session_id.as_deref(), Some("s1"));
        assert_eq!(done.turns, 3);
    }

    #[test]
    fn reads_an_error_result() {
        let mut parser = Parser::default();
        parser.line(
            r#"{"type":"result","subtype":"error_max_turns","is_error":true,"session_id":"s2"}"#,
            Instant::now(),
        );
        let Outcome::Failed {
            message,
            session_id,
        } = parser.finish(false, "", None)
        else {
            panic!("not failed");
        };
        assert_eq!(message, "error_max_turns");
        assert_eq!(session_id.as_deref(), Some("s2"));
    }

    #[test]
    fn reads_a_sign_in_error() {
        let mut parser = Parser::default();
        parser.line(
            r#"{"type":"result","subtype":"success","is_error":true,"result":"Authentication error","session_id":"s3"}"#,
            Instant::now(),
        );
        let Outcome::Failed { message, .. } = parser.finish(true, "", None) else {
            panic!("not failed");
        };
        assert_eq!(message, "Authentication error");
    }

    #[test]
    fn reads_a_usage_limit() {
        let mut parser = Parser::default();
        let start = Instant::now();
        parser.line(
            r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1781520000},"session_id":"s4"}"#,
            start,
        );
        parser.line(
            r#"{"type":"result","subtype":"success","is_error":true,"result":"You've hit your limit","session_id":"s4"}"#,
            start,
        );
        let Outcome::UsageLimit {
            until, session_id, ..
        } = parser.finish(true, "", None)
        else {
            panic!("not a limit");
        };
        assert_eq!(until.as_deref(), Some("2026-06-15T10:40:00Z"));
        assert_eq!(session_id.as_deref(), Some("s4"));

        let mut parser = Parser::default();
        parser.line(
            r#"{"type":"result","subtype":"success","is_error":true,"result":"Claude AI usage limit reached|1781520000"}"#,
            start,
        );
        assert!(matches!(
            parser.finish(true, "", None),
            Outcome::UsageLimit { until: Some(_), .. }
        ));
    }

    #[test]
    fn a_run_without_result_fails_with_stderr() {
        let parser = Parser::default();
        let Outcome::Failed { message, .. } = parser.finish(false, "not signed in\n", None) else {
            panic!("not failed");
        };
        assert!(message.ends_with("not signed in"), "{message}");
    }

    #[test]
    fn profiles_map_to_modes() {
        assert_eq!(Claude::permission_mode("edit-in-folder"), "acceptEdits");
        let claude = Claude::new("claude");
        let args = claude.args(&RunRequest {
            task_id: "t".into(),
            prompt: "p".into(),
            folder: ".".into(),
            profile: "edit-in-folder".into(),
            resume: Some("s1".into()),
            extra_dirs: Vec::new(),
            mcp: Some(crate::McpServer {
                command: "/bin/nh".into(),
                args: vec!["mcp".into()],
                env: vec![("K".into(), "V".into())],
                tools: vec!["ask_question".into(), "approve".into()],
            }),
        });
        assert!(args.contains(&"mcp__neohar__ask_question".to_owned()));
        // The permission requests go to the node; the agent does not get the tool.
        let at = args
            .iter()
            .position(|a| a == "--permission-prompt-tool")
            .unwrap();
        assert_eq!(args[at + 1], "mcp__neohar__approve");
        let allowed = &args[args.iter().position(|a| a == "--allowedTools").unwrap() + 1];
        assert!(!allowed.contains("approve"), "{allowed}");
        assert!(args.iter().any(|a| a.contains("\"command\":\"/bin/nh\"")));
        assert!(args.ends_with(&["--resume".to_owned(), "s1".to_owned()]));
        assert!(!args.contains(&"p".to_owned()));
    }

    /// A fake `claude` that prints a run and writes a file, so the process code runs for real.
    #[cfg(unix)]
    #[tokio::test]
    async fn runs_a_fake_cli() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("claude");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\ncat > prompt.txt\necho '{INIT}'\necho '{TOOL}'\necho hi > CONTRIBUTORS\necho '{DONE}'\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let work = dir.path().join("work");
        std::fs::create_dir(&work).unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let outcome = Claude::new(&fake)
            .run(
                RunRequest {
                    task_id: "t".into(),
                    prompt: "-add a file".into(),
                    folder: work.clone(),
                    profile: "edit-in-folder".into(),
                    resume: None,
                    extra_dirs: Vec::new(),
                    mcp: None,
                },
                tx,
                cancel,
            )
            .await;
        assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
        assert_eq!(
            std::fs::read_to_string(work.join("prompt.txt")).unwrap(),
            "-add a file"
        );
        assert_eq!(rx.recv().await, Some(RunEvent::Session("s1".into())));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cancel_kills_the_run() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("claude");
        std::fs::write(&fake, format!("#!/bin/sh\necho '{INIT}'\nsleep 30\n")).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let (cancel_tx, cancel) = watch::channel(false);
        let claude = Claude::new(&fake);
        let run = claude.run(
            RunRequest {
                task_id: "t".into(),
                prompt: "p".into(),
                folder: dir.path().into(),
                profile: "edit-in-folder".into(),
                resume: None,
                extra_dirs: Vec::new(),
                mcp: None,
            },
            tx,
            cancel,
        );
        let started = Instant::now();
        let (outcome, _) = tokio::join!(run, async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            cancel_tx.send(true).unwrap();
        });
        assert_eq!(outcome, Outcome::Canceled);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
