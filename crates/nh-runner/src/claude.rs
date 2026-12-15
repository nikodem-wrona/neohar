//! The `claude` adapter: `claude -p --output-format stream-json` (protocol section 10).

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, watch};

use crate::{BoxFuture, Done, Outcome, RULES, RunEvent, RunRequest, Runner, clip, process};

/// The shortest time between two "Using <tool>" lines.
const TOOL_PROGRESS_EVERY: Duration = Duration::from_secs(30);

/// The longest progress line (protocol section 4).
const PROGRESS_MAX: usize = 200;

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

    /// The `--permission-mode` of a profile.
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
            allowed.extend(mcp.tools.iter().map(|tool| format!("mcp__neohar__{tool}")));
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
        mut cancel: watch::Receiver<bool>,
    ) -> Outcome {
        let mut command = tokio::process::Command::new(&self.program);
        command
            .args(self.args(&request))
            .current_dir(&request.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        process::own_group(&mut command);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                return Outcome::Failed {
                    message: format!("could not start {}: {error}", self.program.display()),
                    session_id: None,
                };
            }
        };
        // The prompt goes through stdin, so a prompt that starts with `-` is not a flag.
        if let Some(mut stdin) = child.stdin.take() {
            let prompt = request.prompt.clone();
            tokio::spawn(async move {
                let _ = stdin.write_all(prompt.as_bytes()).await;
                let _ = stdin.shutdown().await;
            });
        }
        let stderr = child.stderr.take().map(|mut stderr| {
            tokio::spawn(async move {
                let mut text = String::new();
                let _ = stderr.read_to_string(&mut text).await;
                text
            })
        });
        let Some(stdout) = child.stdout.take() else {
            process::kill_tree(&mut child).await;
            return Outcome::Failed {
                message: "no stdout".into(),
                session_id: None,
            };
        };
        let mut lines = BufReader::new(stdout).lines();
        let mut parser = Parser::default();
        loop {
            tokio::select! {
                () = cancelled(&mut cancel) => {
                    process::kill_tree(&mut child).await;
                    return Outcome::Canceled;
                }
                line = lines.next_line() => match line {
                    Ok(Some(line)) => {
                        for event in parser.line(&line, Instant::now()) {
                            let _ = events.send(event);
                        }
                    }
                    Ok(None) | Err(_) => break,
                },
            }
        }
        let status = tokio::select! {
            status = child.wait() => status.ok(),
            () = cancelled(&mut cancel) => {
                process::kill_tree(&mut child).await;
                return Outcome::Canceled;
            }
        };
        let stderr = match stderr {
            Some(handle) => handle.await.unwrap_or_default(),
            None => String::new(),
        };
        parser.finish(
            status.is_some_and(|status| status.success()),
            &stderr,
            status,
        )
    }
}

/// Ends when `cancel` becomes `true`. A dropped sender can cancel nothing: then it never ends.
async fn cancelled(cancel: &mut watch::Receiver<bool>) {
    if cancel.wait_for(|cancelled| *cancelled).await.is_err() {
        std::future::pending::<()>().await;
    }
}

impl Runner for Claude {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn detect(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async move {
            let output = tokio::time::timeout(
                Duration::from_secs(10),
                tokio::process::Command::new(&self.program)
                    .arg("--version")
                    .stdin(Stdio::null())
                    .output(),
            )
            .await
            .ok()?
            .ok()?;
            if !output.status.success() {
                return None;
            }
            let text = String::from_utf8_lossy(&output.stdout);
            Some(text.split_whitespace().next().unwrap_or("").to_owned())
        })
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
                tools: vec!["ask_question".into()],
            }),
        });
        assert!(args.contains(&"mcp__neohar__ask_question".to_owned()));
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
