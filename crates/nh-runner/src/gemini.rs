//! The `gemini` adapter: the Antigravity CLI `agy -p --output-format stream-json` (protocol
//! section 10). `agy` runs the agent loop itself; the node only starts it, reads its events and
//! resumes it with `--conversation`. It uses the sign-in of the device, never an API key.
//!
//! `agy` has no flag for a per-run MCP server: it reads `~/.gemini/config/mcp_config.json`.
//! With `mcp = false` (the default) the adapter asks for a JSON answer with `--json-schema`
//! instead, and a `question` in it becomes [`Outcome::Question`]. With `mcp = true` the person
//! has added the server `neohar` (`nh mcp`) to that file, and the adapter gives `nh mcp` the
//! task through the environment.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use crate::{BoxFuture, Done, Outcome, RULES, RunEvent, RunRequest, Runner, clip, process};

/// The shortest time between two progress lines from tool steps.
const TOOL_PROGRESS_EVERY: Duration = Duration::from_secs(30);

const PROGRESS_MAX: usize = 200;

/// The rules for a run without the node tools: questions go in the JSON answer.
pub const RULES_WITHOUT_TOOLS: &str = "You run as a task of neohar, without a person at the \
terminal. Work only in the current folder. End every turn with the JSON answer: status \"done\" \
and a short summary of what you changed; or, when you cannot go on without a person, status \
\"question\" with the question and, when there are few good answers, the options.";

/// The JSON schema of the answer of a run without the node tools.
pub fn answer_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "status": {"type": "string", "enum": ["done", "question"]},
            "summary": {"type": "string"},
            "question": {"type": "string"},
            "options": {"type": "array", "items": {"type": "string"}}
        },
        "required": ["status"]
    })
}

/// The Gemini adapter.
#[derive(Clone, Debug)]
pub struct Gemini {
    program: PathBuf,
    /// Whether `agy` loads the server `neohar` from its MCP config.
    mcp: bool,
}

impl Gemini {
    pub fn new(program: impl Into<PathBuf>, mcp: bool) -> Self {
        Self {
            program: program.into(),
            mcp,
        }
    }

    /// Whether the agent gets the node tools through MCP.
    pub fn has_mcp(&self) -> bool {
        self.mcp
    }

    /// Whether `agy` can run a task with this profile. `agy` has no read-only mode: in `auto`
    /// mode it can change files, so the node refuses `read-only` for this harness.
    pub fn supports(profile: &str) -> bool {
        profile != nh_a2a::ext::profile::READ_ONLY
    }

    fn args(&self, request: &RunRequest) -> Vec<String> {
        let mut args: Vec<String> = vec!["--output-format".into(), "stream-json".into()];
        // `edit-in-folder`: the terminal sandbox of `agy`; `full`: no sandbox.
        if request.profile != nh_a2a::ext::profile::FULL {
            args.push("--sandbox".into());
        }
        args.push("--dangerously-skip-permissions".into());
        if !self.uses_tools(request) {
            args.push("--json-schema".into());
            args.push(answer_schema().to_string());
        }
        if let Some(session) = &request.resume {
            args.push("--conversation".into());
            args.push(session.clone());
        }
        // `=`: a prompt that starts with `-` is not a flag.
        args.push(format!(
            "--prompt={}",
            Self::prompt(self.uses_tools(request), request)
        ));
        args
    }

    fn uses_tools(&self, request: &RunRequest) -> bool {
        self.mcp && request.mcp.is_some()
    }

    /// `agy` has no system prompt flag: the rules go before the first prompt.
    fn prompt(tools: bool, request: &RunRequest) -> String {
        if request.resume.is_some() {
            return request.prompt.clone();
        }
        let rules = if tools { RULES } else { RULES_WITHOUT_TOOLS };
        format!("{rules}\n\n{}", request.prompt)
    }

    /// The environment for `nh mcp`, which `agy` starts from its MCP config.
    fn env(&self, request: &RunRequest) -> Vec<(String, String)> {
        match &request.mcp {
            Some(mcp) if self.mcp => {
                let mut env = mcp.env.clone();
                env.push(("NEOHAR_TASK_ID".into(), request.task_id.clone()));
                env
            }
            _ => Vec::new(),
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
            "",
            &self.env(&request),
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

impl Runner for Gemini {
    fn id(&self) -> &'static str {
        "gemini"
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

/// Reads the NDJSON events of one `agy -p --output-format stream-json` run.
#[derive(Debug, Default)]
struct Parser {
    session_id: Option<String>,
    last_tool_progress: Option<Instant>,
    /// The `result` event of the turn.
    result: Option<Value>,
}

/// The text of an `error` that is a string or an object with a `message`.
fn error_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Object(_) => value
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| Some(value.to_string())),
        _ => None,
    }
}

impl Parser {
    fn line(&mut self, line: &str, now: Instant) -> Vec<RunEvent> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let event = value.get("event").and_then(Value::as_str).unwrap_or("");
        let payload = value.get(event).cloned().unwrap_or(Value::Null);
        let conversation = value
            .get("conversation_id")
            .or_else(|| payload.get("conversation_id"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(id) = conversation
            && self.session_id.as_deref() != Some(id.as_str())
        {
            self.session_id = Some(id.clone());
            out.push(RunEvent::Session(id));
        }
        match event {
            "step_update" => {
                let tool = payload
                    .get("tool_name")
                    .and_then(Value::as_str)
                    .filter(|_| payload["step_type"] == "tool" && payload["state"] == "DONE");
                let due = self
                    .last_tool_progress
                    .is_none_or(|last| now.duration_since(last) >= TOOL_PROGRESS_EVERY);
                if let Some(tool) = tool
                    && due
                    && !tool.contains("report_progress")
                {
                    self.last_tool_progress = Some(now);
                    out.push(RunEvent::Progress(clip(
                        &format!("Using {tool}"),
                        PROGRESS_MAX,
                    )));
                }
            }
            "result" => self.result = Some(payload),
            _ => {}
        }
        out
    }

    fn finish(self, exit_ok: bool, stderr: &str) -> Outcome {
        let result = self.result.unwrap_or(Value::Null);
        let status = result.get("status").and_then(Value::as_str).unwrap_or("");
        if status == "SUCCESS" && exit_ok {
            let structured = result.get("structured_output").cloned().unwrap_or_default();
            let usage = result.get("usage").cloned().unwrap_or(Value::Null);
            if structured.get("status").and_then(Value::as_str) == Some("question")
                && let Some(text) = structured
                    .get("question")
                    .and_then(Value::as_str)
                    .filter(|text| !text.trim().is_empty())
            {
                let options = structured
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .filter(|list| !list.is_empty());
                return Outcome::Question {
                    text: text.to_owned(),
                    options,
                    session_id: self.session_id,
                };
            }
            let summary = structured
                .get("summary")
                .and_then(Value::as_str)
                .or_else(|| result.get("response").and_then(Value::as_str))
                .unwrap_or("")
                .to_owned();
            let turns = result
                .get("num_turns")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(1);
            return Outcome::Done(Done {
                summary,
                session_id: self.session_id,
                usage,
                turns,
            });
        }
        let mut message =
            result
                .get("error")
                .and_then(error_text)
                .unwrap_or_else(|| match status {
                    "" if exit_ok => "agy ended without a result".to_owned(),
                    "" => "agy ended with an error".to_owned(),
                    other => format!("agy ended with {other}"),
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

    const INIT: &str = r#"{"event":"init","conversation_id":"conv-1","init":{"cwd":"/p","tools":["read_file"],"permission_mode":"always-proceed"}}"#;
    const TOOL: &str = r#"{"event":"step_update","step_update":{"conversation_id":"conv-1","step_index":2,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{},"output":"ok"}}}"#;

    fn request(profile: &str, resume: Option<&str>) -> RunRequest {
        RunRequest {
            task_id: "t1".into(),
            prompt: "-Add a README".into(),
            folder: "/p".into(),
            profile: profile.into(),
            resume: resume.map(str::to_owned),
            extra_dirs: Vec::new(),
            mcp: Some(crate::McpServer {
                command: "nh".into(),
                args: vec!["mcp".into(), "--task".into(), "t1".into()],
                env: vec![("NEOHAR_TASK_TOKEN".into(), "tok".into())],
                tools: vec!["ask_question".into()],
            }),
        }
    }

    #[test]
    fn builds_the_arguments() {
        let without = Gemini::new("agy", false);
        let args = without.args(&request("edit-in-folder", None));
        assert_eq!(args[..2], ["--output-format", "stream-json"]);
        assert!(args.contains(&"--sandbox".to_owned()));
        assert!(args.contains(&"--dangerously-skip-permissions".to_owned()));
        assert!(args.contains(&"--json-schema".to_owned()));
        let prompt = args.last().unwrap();
        assert!(prompt.starts_with("--prompt=You run as a task of neohar"));
        assert!(prompt.ends_with("\n\n-Add a README"));
        assert!(without.env(&request("full", None)).is_empty());

        let with = Gemini::new("agy", true);
        let args = with.args(&request("full", Some("conv-1")));
        assert!(!args.contains(&"--sandbox".to_owned()));
        assert!(!args.contains(&"--json-schema".to_owned()));
        assert!(args.windows(2).any(|w| w == ["--conversation", "conv-1"]));
        assert_eq!(args.last().unwrap(), "--prompt=-Add a README");
        let env = with.env(&request("full", None));
        assert!(env.contains(&("NEOHAR_TASK_ID".into(), "t1".into())));
        assert!(env.contains(&("NEOHAR_TASK_TOKEN".into(), "tok".into())));
        assert!(!Gemini::supports("read-only"));
    }

    #[test]
    fn reads_a_good_run() {
        let mut parser = Parser::default();
        let now = Instant::now();
        assert_eq!(parser.line(INIT, now), [RunEvent::Session("conv-1".into())]);
        assert_eq!(
            parser.line(TOOL, now),
            [RunEvent::Progress("Using run_command".into())]
        );
        assert!(parser.line(TOOL, now).is_empty(), "at most one in 30 s");
        parser.line(
            r#"{"event":"result","result":{"conversation_id":"conv-1","status":"SUCCESS","response":"{}","num_turns":3,"usage":{"total_tokens":9},"structured_output":{"status":"done","summary":"Added a README."}}}"#,
            now,
        );
        let Outcome::Done(done) = parser.finish(true, "") else {
            panic!("not done");
        };
        assert_eq!(done.summary, "Added a README.");
        assert_eq!(done.session_id.as_deref(), Some("conv-1"));
        assert_eq!(done.turns, 3);
    }

    #[test]
    fn reads_a_question_and_errors() {
        let mut parser = Parser::default();
        parser.line(INIT, Instant::now());
        parser.line(
            r#"{"event":"result","result":{"status":"SUCCESS","response":"","structured_output":{"status":"question","question":"Which color?","options":["red","blue"]}}}"#,
            Instant::now(),
        );
        assert_eq!(
            parser.finish(true, ""),
            Outcome::Question {
                text: "Which color?".into(),
                options: Some(vec!["red".into(), "blue".into()]),
                session_id: Some("conv-1".into()),
            }
        );

        let mut parser = Parser::default();
        parser.line(
            r#"{"event":"result","result":{"status":"ERROR","error":{"type":"quota","message":"Quota exceeded for this plan"}}}"#,
            Instant::now(),
        );
        assert!(matches!(
            parser.finish(false, ""),
            Outcome::UsageLimit { .. }
        ));

        let parser = Parser::default();
        let Outcome::Failed { message, .. } = parser.finish(false, "authentication required")
        else {
            panic!("not failed");
        };
        assert_eq!(message, "agy ended with an error: authentication required");
    }
}
