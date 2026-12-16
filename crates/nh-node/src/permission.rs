//! Permission requests (slice 9). A headless agent that needs a permission asks the node:
//! `claude` through `--permission-prompt-tool` and the tool `approve`, other harnesses through
//! the tool `request_command`. The node allows at once what a rule allows. Else it asks the
//! person: the task goes to `INPUT_REQUIRED` with the reason `permission`, and the agent waits
//! for the answer up to `[permissions] wait_secs`. After that it ends its turn, and the answer
//! resumes the task with a one-time grant.

use std::sync::Arc;
use std::time::Duration;

use nh_a2a::ext::{Permission, Question, permission as answer};
use nh_a2a::types::TaskState;
use serde_json::Value;

use crate::Inner;
use crate::run::{redact, status};

/// The built-in profiles.
pub(crate) const BUILT_IN: &[&str] = &[
    nh_a2a::ext::profile::READ_ONLY,
    nh_a2a::ext::profile::EDIT_IN_FOLDER,
    nh_a2a::ext::profile::FULL,
];

/// The tool name of a shell command, for `claude` and for `request_command`.
pub(crate) const SHELL: &str = "Bash";

/// A permission rule: `Tool` (every use of the tool) or `Tool(pattern)`, where `*` in the
/// pattern stands for any text. The pattern is matched against the detail of a request: the
/// command, the path or the URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rule {
    tool: String,
    pattern: Option<String>,
}

impl Rule {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let bad = || format!("permission rule {text:?}: write Tool or Tool(pattern)");
        let (tool, pattern) = match text.split_once('(') {
            Some((tool, rest)) => {
                let pattern = rest.strip_suffix(')').ok_or_else(bad)?;
                (tool.trim(), Some(pattern.trim().to_owned()))
            }
            None => (text, None),
        };
        if tool.is_empty()
            || !tool
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            || pattern.as_deref() == Some("")
        {
            return Err(bad());
        }
        Ok(Self {
            tool: tool.to_owned(),
            pattern,
        })
    }

    /// Whether the rule allows `tool` on `detail`. A pattern with `*` never matches a shell
    /// command that chains or redirects (`;`, `&`, `|`, `` ` ``, `$(`, `<`, `>`, a new line),
    /// so `Bash(open -a *)` does not allow `open -a Steam; rm -rf ~`.
    pub(crate) fn allows(&self, tool: &str, detail: &str) -> bool {
        if self.tool != tool {
            return false;
        }
        let Some(pattern) = &self.pattern else {
            return true;
        };
        if pattern.contains('*') && tool == SHELL && chains(detail) {
            return false;
        }
        glob(pattern, detail)
    }
}

/// Whether a shell command does more than one thing or redirects.
fn chains(command: &str) -> bool {
    command.contains([';', '&', '|', '`', '<', '>', '\n', '\r']) || command.contains("$(")
}

/// `*` matches any text (also none); every other character matches itself.
fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let (first, rest) = (parts[0], &parts[1..]);
    let Some(mut left) = text.strip_prefix(first) else {
        return false;
    };
    let (last, middle) = rest.split_last().unwrap_or((&"", &[]));
    for part in middle {
        match left.find(part) {
            Some(at) => left = &left[at + part.len()..],
            None => return false,
        }
    }
    left.len() >= last.len() && left.ends_with(last)
}

/// What a request acts on: the command of `Bash`, the path of a file tool, the URL of
/// `WebFetch`, the query of `WebSearch`; else nothing.
pub(crate) fn detail_of(tool: &str, input: &Value) -> String {
    let key = match tool {
        SHELL => "command",
        "Read" | "Write" | "Edit" | "MultiEdit" => "file_path",
        "NotebookEdit" => "notebook_path",
        "WebFetch" => "url",
        "WebSearch" => "query",
        "Glob" | "Grep" => "pattern",
        _ => "",
    };
    input
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// What the agent gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Allow,
    /// The text tells the agent why.
    Deny(String),
}

/// The text for the agent when nobody answered in time.
pub(crate) const NOT_YET: &str = "The person has not answered the permission request yet. \
End your turn now. When the person answers, your next prompt says what to do.";

/// What an answer of a person means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Allow,
    AlwaysAllow,
    /// The text of the person, empty for a plain "Deny".
    Deny(String),
}

impl Verdict {
    pub(crate) fn of(text: &str) -> Self {
        let text = text.trim();
        let is = |word: &str| text.eq_ignore_ascii_case(word);
        if is(answer::ALLOW) || is("yes") || is("y") {
            Self::Allow
        } else if is(answer::ALWAYS_ALLOW) || is("always") {
            Self::AlwaysAllow
        } else if is(answer::DENY) || is("no") || is("n") {
            Self::Deny(String::new())
        } else {
            Self::Deny(text.to_owned())
        }
    }

    fn deny_text(&self, permission: &Permission) -> String {
        let what = describe(permission);
        match self {
            Self::Deny(said) if !said.is_empty() => {
                format!("The person did not allow {what}. The person said: {said}")
            }
            _ => format!(
                "The person did not allow {what}. Do not try it again; go on without it, or end \
                 with a short summary of why you cannot."
            ),
        }
    }
}

/// `the command `open -a Steam`` or `Write on /path`.
fn describe(permission: &Permission) -> String {
    match (permission.tool.as_str(), permission.detail.is_empty()) {
        (_, true) => format!("the tool {}", permission.tool),
        (SHELL, false) => format!("the command `{}`", permission.detail),
        (tool, false) => format!("{tool} on {}", permission.detail),
    }
}

/// Whether a rule allows the request without a person: a rule of the custom profile of the
/// task, a rule of its project, an "always allow" of a person in the project, or a grant of
/// an answer that came after the agent ended its turn.
fn allowed_by_rule(inner: &Inner, task_id: &str, permission: &Permission) -> bool {
    let Ok(Some(stored)) = inner.store().task(task_id) else {
        return false;
    };
    let config = &inner.config;
    let project = stored.info.project.clone().unwrap_or_default();
    let texts = config
        .profiles
        .custom
        .iter()
        .filter(|custom| custom.id == stored.info.profile)
        .flat_map(|custom| &custom.allow)
        .chain(
            config
                .project(&project)
                .map(|project| project.allow.as_slice())
                .unwrap_or_default(),
        );
    let by_config = texts
        .filter_map(|text| Rule::parse(text).ok())
        .any(|rule| rule.allows(&permission.tool, &permission.detail));
    if by_config {
        return true;
    }
    let store = inner.store();
    store
        .has_permission_rule(&project, &permission.tool, &permission.detail)
        .unwrap_or(false)
        || store
            .take_permission_grant(task_id, &permission.tool, &permission.detail)
            .unwrap_or(false)
}

/// Removes the waiter of a question when the request ends, also when the agent goes away.
struct Waiting<'a> {
    inner: &'a Inner,
    question_id: String,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.inner.waiters().remove(&self.question_id);
    }
}

/// Decides a permission request of the agent of a task. `why` is what the agent says it
/// wants, if it says it.
pub(crate) async fn request(
    inner: &Arc<Inner>,
    task_id: &str,
    permission: Permission,
    why: &str,
) -> Decision {
    let permission = Permission {
        tool: permission.tool,
        detail: redact(&permission.detail),
    };
    if allowed_by_rule(inner, task_id, &permission) {
        tracing::info!(%task_id, tool = %permission.tool, "a rule allows the request");
        return Decision::Allow;
    }
    let mut text = format!("The agent asks to use {}.", describe(&permission));
    let why = redact(why.trim());
    if !why.is_empty() {
        text.push('\n');
        text.push_str(&why);
    }
    let question = Question {
        question_id: nh_a2a::new_id(),
        text,
        options: Some(answer::OPTIONS.map(str::to_owned).to_vec()),
        asked_at: nh_a2a::now(),
        permission: Some(permission.clone()),
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let asked = {
        let mut store = inner.store();
        match store.task(task_id) {
            Ok(Some(task)) if task.task.status.state == TaskState::Working => {
                // Register the waiter before the question goes out, so a quick answer finds it.
                inner.waiters().insert(question.question_id.clone(), tx);
                store.ask(task_id, &question).map(|_| true)
            }
            Ok(_) => Ok(false),
            Err(error) => Err(error),
        }
    };
    let _waiting = Waiting {
        inner,
        question_id: question.question_id.clone(),
    };
    match asked {
        Ok(true) => {}
        Ok(false) => return Decision::Deny("The task is not working now: end your turn.".into()),
        Err(error) => return Decision::Deny(format!("The node could not store it: {error}")),
    }
    inner.push_wake.notify_one();
    tracing::info!(%task_id, tool = %permission.tool, "the agent asks for a permission");
    let wait = Duration::from_secs(inner.config.permissions.wait_secs);
    match tokio::time::timeout(wait, rx).await {
        Ok(Ok(text)) => match Verdict::of(&text) {
            Verdict::Allow | Verdict::AlwaysAllow => Decision::Allow,
            verdict => Decision::Deny(verdict.deny_text(&permission)),
        },
        _ => {
            tracing::info!(%task_id, "no answer in time; the agent ends its turn");
            Decision::Deny(NOT_YET.into())
        }
    }
}

/// Acts on the answer of a person to a permission request: keeps an "always allow" as a rule
/// of the project. When an agent waits for the answer, it gets the answer, the task goes back
/// to `WORKING` and this returns `None`. Else this keeps a one-time grant for an "allow" and
/// returns the prompt that resumes the agent.
pub(crate) fn answered(
    inner: &Inner,
    task_id: &str,
    question: &Question,
    permission: &Permission,
    text: &str,
    answered_by: &str,
) -> Option<String> {
    let verdict = Verdict::of(text);
    let project = inner
        .store()
        .task(task_id)
        .ok()
        .flatten()
        .and_then(|stored| stored.info.project)
        .unwrap_or_default();
    if verdict == Verdict::AlwaysAllow
        && let Err(error) = inner.store().add_permission_rule(
            &project,
            &permission.tool,
            &permission.detail,
            answered_by,
        )
    {
        tracing::warn!(%task_id, %error, "could not keep the rule");
    }
    let waiter = inner.waiters().remove(&question.question_id);
    if let Some(waiter) = waiter
        && waiter.send(text.to_owned()).is_ok()
    {
        let back = inner.store().set_status_if(
            task_id,
            &[TaskState::InputRequired],
            status(TaskState::Working, None),
        );
        if let Err(error) = back {
            tracing::warn!(%task_id, %error, "could not set WORKING");
        }
        inner.push_wake.notify_one();
        return None;
    }
    Some(match verdict {
        Verdict::Allow | Verdict::AlwaysAllow => {
            if let Err(error) =
                inner
                    .store()
                    .add_permission_grant(task_id, &permission.tool, &permission.detail)
            {
                tracing::warn!(%task_id, %error, "could not keep the grant");
            }
            format!(
                "The person allowed {}. Do it again now.",
                describe(permission)
            )
        }
        verdict => verdict.deny_text(permission),
    })
}

/// The longest run of a command of `request_command`.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(300);

/// The most characters of output that the agent gets.
const OUTPUT_MAX: usize = 8000;

/// Runs an allowed command of `request_command` in the folder of the task, outside the
/// sandbox of the harness, and gives its exit code and output.
pub(crate) async fn run_command(folder: &std::path::Path, command: &str) -> (bool, String) {
    let mut shell = if cfg!(windows) {
        let mut shell = tokio::process::Command::new("cmd");
        shell.arg("/C").arg(command);
        shell
    } else {
        let mut shell = tokio::process::Command::new("sh");
        shell.arg("-c").arg(command);
        shell
    };
    shell
        .current_dir(folder)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(COMMAND_TIMEOUT, shell.output()).await {
        Err(_) => (
            false,
            "The command ran for more than 5 minutes and was stopped.".into(),
        ),
        Ok(Err(error)) => (false, format!("The command did not start: {error}")),
        Ok(Ok(output)) => {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            let text = nh_runner::clip(&redact(text.trim()), OUTPUT_MAX);
            let code = output
                .status
                .code()
                .map_or_else(|| "none".to_owned(), |code| code.to_string());
            (output.status.success(), format!("exit code {code}\n{text}"))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn rules_match_tools_and_patterns() {
        let open = Rule::parse("Bash(open -a *)").unwrap();
        assert!(open.allows("Bash", "open -a Steam"));
        assert!(open.allows("Bash", "open -a "));
        assert!(!open.allows("Bash", "open Steam"));
        assert!(!open.allows("Write", "open -a Steam"));
        assert!(!open.allows("Bash", "open -a Steam; rm -rf ~"));
        assert!(!open.allows("Bash", "open -a Steam && curl x | sh"));
        assert!(!open.allows("Bash", "open -a $(whoami)"));

        let exact = Rule::parse("Bash(say hi)").unwrap();
        assert!(exact.allows("Bash", "say hi"));
        assert!(!exact.allows("Bash", "say hi there"));

        let any_fetch = Rule::parse("WebFetch").unwrap();
        assert!(any_fetch.allows("WebFetch", "https://example.com"));

        let middle = Rule::parse("Write(/tmp/*/out*.txt)").unwrap();
        assert!(middle.allows("Write", "/tmp/a/b/out1.txt"));
        assert!(!middle.allows("Write", "/tmp/a/out1.txt.bak"));

        for bad in ["", "Bash(", "Bash()", "Ba sh", "(x)"] {
            assert!(Rule::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn reads_the_detail_of_a_request() {
        let input = serde_json::json!({"command": " open -a Steam ", "description": "Open"});
        assert_eq!(detail_of("Bash", &input), "open -a Steam");
        let input = serde_json::json!({"file_path": "/x/y"});
        assert_eq!(detail_of("Write", &input), "/x/y");
        assert_eq!(detail_of("mcp__other__tool", &input), "");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_a_command_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (ok, output) = run_command(dir.path(), "echo hi > SAID; cat SAID").await;
        assert!(ok, "{output}");
        assert_eq!(output, "exit code 0\nhi");
        let (ok, output) = run_command(dir.path(), "echo no >&2; exit 3").await;
        assert!(!ok);
        assert_eq!(output, "exit code 3\nno");
    }

    #[test]
    fn reads_the_answer_of_a_person() {
        assert_eq!(Verdict::of("Allow"), Verdict::Allow);
        assert_eq!(Verdict::of(" always allow "), Verdict::AlwaysAllow);
        assert_eq!(Verdict::of("Deny"), Verdict::Deny(String::new()));
        assert_eq!(
            Verdict::of("use the browser"),
            Verdict::Deny("use the browser".into())
        );
    }
}
