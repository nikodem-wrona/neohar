//! A node with a fake `claude`, served on `127.0.0.1`, called over HTTP.

use std::path::Path;
use std::time::Duration;

use nh_a2a::ext::{GetEventsResponse, key};
use nh_a2a::rpc;
use nh_a2a::types::{Message, Role, SendMessageResponse, Task, TaskState};
use serde_json::{Value, json};

use crate::{Node, NodeConfig};

const TOKEN: &str = "nh_test_node_token_0001";

/// Writes a fake `claude` that answers `--version`, writes a file and ends with a result.
#[cfg(unix)]
fn fake_claude(dir: &Path, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join("claude");
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "9.9.9 (Claude Code)"; exit 0; fi
cat > /dev/null
echo '{{"type":"system","subtype":"init","session_id":"sess-1"}}'
echo '{{"type":"assistant","message":{{"content":[{{"type":"tool_use","name":"Write","input":{{"file_path":"CONTRIBUTORS"}}}}]}}}}'
{body}
echo '{{"type":"result","subtype":"success","is_error":false,"result":"Added CONTRIBUTORS. key sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","num_turns":2}}'
"#
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

struct Harness {
    _dir: tempfile::TempDir,
    url: String,
    project: std::path::PathBuf,
    node: Node,
}

#[cfg(unix)]
async fn start(body: &str) -> Harness {
    start_with(body, None).await
}

/// A node with a fake `claude` and, when `codex` is given, a fake `codex` with that script.
#[cfg(unix)]
async fn start_with(body: &str, codex: Option<&str>) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let init = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&project)
        .status()
        .unwrap();
    assert!(init.success());
    let claude = fake_claude(dir.path(), body);
    let codex = match codex {
        Some(script) => {
            use std::os::unix::fs::PermissionsExt as _;
            let path = dir.path().join("codex");
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }
        None => dir.path().join("no-codex"),
    };
    let config = NodeConfig::parse(&format!(
        r#"
id = "mac-1"
description = "test node"
token = "{TOKEN}"
[server]
url = "http://127.0.0.1:9"
token = "nh_unused_server_token"
[[projects]]
id = "neohar"
path = "{}"
[harnesses]
claude = "{}"
codex = "{}"
"#,
        project.display(),
        claude.display(),
        codex.display()
    ))
    .unwrap();
    let node = Node::open(config, &dir.path().join("node.db"))
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(node.clone().serve(listener));
    Harness {
        _dir: dir,
        url,
        project,
        node,
    }
}

async fn call(url: &str, method: &str, params: Value) -> Result<Value, rpc::Error> {
    let response: rpc::Response = reqwest::Client::new()
        .post(format!("{url}/a2a"))
        .bearer_auth(TOKEN)
        .json(&rpc::Request::new(1, method, params))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    response.into_result()
}

fn new_task_message(project: &str) -> Value {
    let mut message = Message::text(Role::User, "Add a CONTRIBUTORS file");
    message
        .metadata
        .insert(key::HARNESS.into(), json!("claude"));
    message.metadata.insert(key::PROJECT.into(), json!(project));
    message
        .metadata
        .insert(key::TASK_ID.into(), json!("task-1"));
    json!({"message": message, "configuration": {"returnImmediately": true}})
}

async fn wait_for(url: &str, task_id: &str, state: TaskState) -> Task {
    for _ in 0..200 {
        let task: Task =
            serde_json::from_value(call(url, "GetTask", json!({"id": task_id})).await.unwrap())
                .unwrap();
        if task.status.state == state {
            return task;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("task {task_id} never reached {state:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn runs_a_task_to_the_end() {
    let h = start("echo hi > CONTRIBUTORS").await;
    let params = new_task_message("neohar");
    let first: SendMessageResponse =
        serde_json::from_value(call(&h.url, "SendMessage", params.clone()).await.unwrap()).unwrap();
    let SendMessageResponse::Task(task) = first else {
        panic!("no task");
    };
    assert_eq!(task.id, "task-1");
    assert_eq!(task.status.state, TaskState::Submitted);

    let done = wait_for(&h.url, "task-1", TaskState::Completed).await;
    let result = &done.artifacts[0];
    assert_eq!(result.name.as_deref(), Some("result"));
    let summary = result.parts[0].text.as_deref().unwrap();
    assert!(summary.starts_with("Added CONTRIBUTORS."));
    assert!(!summary.contains("sk-ant-api03"), "not redacted: {summary}");
    assert_eq!(
        result.parts[1].data.as_ref().unwrap()["changedFiles"],
        json!([{"path": "CONTRIBUTORS", "change": "added"}])
    );
    assert!(h.project.join("CONTRIBUTORS").exists());

    // The same message again: the same task, no second run.
    let again: SendMessageResponse =
        serde_json::from_value(call(&h.url, "SendMessage", params).await.unwrap()).unwrap();
    let SendMessageResponse::Task(again) = again else {
        panic!("no task");
    };
    assert_eq!(again.id, "task-1");

    // The log: SUBMITTED, WORKING, progress, artifact, COMPLETED, with seq 1..=5.
    let events: GetEventsResponse = serde_json::from_value(
        call(&h.url, "neohar/GetEvents", json!({"afterSeq": 0}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(events.last_seq, 5);
    assert_eq!(
        events.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(h.node.last_seq().unwrap(), 5);
}

#[cfg(unix)]
#[tokio::test]
async fn runs_a_task_with_no_project_in_the_default_project() {
    let h = start("echo hi > CONTRIBUTORS").await;
    let task: Value = call(&h.url, "SendMessage", new_task_message(""))
        .await
        .unwrap();
    assert_eq!(task["task"]["status"]["state"], "TASK_STATE_SUBMITTED");
    wait_for(&h.url, "task-1", TaskState::Completed).await;
    assert!(h.project.join("CONTRIBUTORS").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_an_unknown_project_and_a_bad_token() {
    let h = start("").await;
    let task: Value = call(&h.url, "SendMessage", new_task_message("other"))
        .await
        .unwrap();
    assert_eq!(task["task"]["status"]["state"], "TASK_STATE_REJECTED");
    assert_eq!(
        task["task"]["status"]["message"]["metadata"]["neohar.reason"],
        "bad_project"
    );
    let status = reqwest::Client::new()
        .get(format!("{}/.well-known/agent-card.json", h.url))
        .bearer_auth("nh_wrong_token_00000000")
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, 401);
    let card: Value = reqwest::Client::new()
        .get(format!("{}/.well-known/agent-card.json", h.url))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(card["name"], "mac-1");
    assert_eq!(
        card["capabilities"]["extensions"][3]["params"]["harnesses"][0]["version"],
        "9.9.9"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn cancels_a_running_task() {
    let h = start("sleep 30").await;
    call(&h.url, "SendMessage", new_task_message("neohar"))
        .await
        .unwrap();
    wait_for(&h.url, "task-1", TaskState::Working).await;
    let task: Task = serde_json::from_value(
        call(&h.url, "CancelTask", json!({"id": "task-1"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(task.status.state, TaskState::Canceled);
    let error = call(&h.url, "CancelTask", json!({"id": "task-1"}))
        .await
        .unwrap_err();
    assert_eq!(error.code, nh_a2a::ext::code::TASK_NOT_CANCELABLE);
}

#[cfg(unix)]
#[tokio::test]
async fn retries_a_failed_task_in_its_session() {
    // The first run fails; the retry resumes the session and ends well.
    let h = start(
        r#"if [ ! -f .tried ]; then touch .tried; echo '{"type":"result","subtype":"error_during_execution","is_error":true,"result":"The disk is full.","num_turns":1}'; exit 1; fi
case "$*" in *"--resume sess-1"*) ;; *) echo "no resume: $*" >&2; exit 3;; esac
echo hi > CONTRIBUTORS"#,
    )
    .await;
    call(&h.url, "SendMessage", new_task_message("neohar"))
        .await
        .unwrap();
    wait_for(&h.url, "task-1", TaskState::Failed).await;

    let mut retry = Message::text(Role::User, "");
    retry.task_id = Some("task-1".into());
    retry.metadata.insert(key::RETRY.into(), json!(true));
    let params = json!({"message": retry});
    call(&h.url, "SendMessage", params.clone()).await.unwrap();
    wait_for(&h.url, "task-1", TaskState::Completed).await;
    assert!(h.project.join("CONTRIBUTORS").exists());

    // A retry of a task that is not FAILED is refused.
    let error = call(
        &h.url,
        "SendMessage",
        json!({"message": {
            "messageId": nh_a2a::new_id(), "role": "ROLE_USER", "taskId": "task-1",
            "parts": [], "metadata": {"neohar.retry": true}
        }}),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, nh_a2a::ext::code::INVALID_REQUEST);
}

fn task_message(id: &str, harness: &str) -> Value {
    let mut params = new_task_message("neohar");
    params["message"]["metadata"]["neohar.taskId"] = json!(id);
    params["message"]["metadata"]["neohar.harness"] = json!(harness);
    params
}

fn result_harness(task: &Task) -> String {
    task.artifacts[0].parts[1].data.as_ref().unwrap()["harness"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[cfg(unix)]
#[tokio::test]
async fn waits_for_a_usage_limit_and_resumes() {
    // The first run hits the limit for 2 s; the resumed run ends well.
    let h = start(
        r#"case "$*" in
  *--resume*) echo hi > CONTRIBUTORS;;
  *) echo "{\"type\":\"rate_limit_event\",\"rate_limit_info\":{\"status\":\"rejected\",\"resetsAt\":$(( $(date +%s) + 2 ))}}"
     echo '{"type":"result","subtype":"success","is_error":true,"result":"You have hit your limit"}'
     exit 1;;
esac"#,
    )
    .await;
    call(&h.url, "SendMessage", new_task_message("neohar"))
        .await
        .unwrap();
    let mut limited = None;
    for _ in 0..100 {
        let task: Task = serde_json::from_value(
            call(&h.url, "GetTask", json!({"id": "task-1"}))
                .await
                .unwrap(),
        )
        .unwrap();
        let message = task.status.message.clone();
        if message
            .as_ref()
            .and_then(|m| m.meta_str(key::REASON))
            .is_some_and(|reason| reason == "usage_limit")
        {
            limited = message;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let limited = limited.expect("no usage_limit status");
    assert!(limited.meta_str(key::UNTIL).is_some());
    assert!(h.node.inner.limits().contains_key("claude"));
    let done = wait_for(&h.url, "task-1", TaskState::Completed).await;
    assert!(h.project.join("CONTRIBUTORS").exists());
    assert_eq!(result_harness(&done), "claude");
}

const FAKE_CODEX: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "codex-cli 0.177.4"; exit 0; fi
cat > /dev/null
echo '{"type":"thread.started","thread_id":"th-1"}'
echo '{"type":"item.started","item":{"id":"1","type":"command_execution","command":"touch README","status":"in_progress"}}'
echo hi > README
echo '{"type":"item.completed","item":{"id":"2","type":"agent_message","text":"Wrote a README."}}'
echo '{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":2}}'
"#;

#[cfg(unix)]
#[tokio::test]
async fn runs_codex_and_picks_a_harness_for_any() {
    let h = start_with("echo hi > CONTRIBUTORS", Some(FAKE_CODEX)).await;
    let card: Value = reqwest::Client::new()
        .get(format!("{}/.well-known/agent-card.json", h.url))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        card["capabilities"]["extensions"][3]["params"]["harnesses"][1]["version"],
        "0.177.4"
    );

    call(&h.url, "SendMessage", task_message("task-codex", "codex"))
        .await
        .unwrap();
    let done = wait_for(&h.url, "task-codex", TaskState::Completed).await;
    assert_eq!(result_harness(&done), "codex");
    assert_eq!(
        done.artifacts[0].parts[0].text.as_deref(),
        Some("Wrote a README.")
    );

    // `any` takes claude first, and codex while claude is at its limit.
    call(&h.url, "SendMessage", task_message("task-any-1", "any"))
        .await
        .unwrap();
    let done = wait_for(&h.url, "task-any-1", TaskState::Completed).await;
    assert_eq!(result_harness(&done), "claude");
    h.node.inner.limits().insert(
        "claude".into(),
        jiff::Timestamp::now()
            .saturating_add(jiff::SignedDuration::from_hours(1))
            .unwrap(),
    );
    call(&h.url, "SendMessage", task_message("task-any-2", "any"))
        .await
        .unwrap();
    let done = wait_for(&h.url, "task-any-2", TaskState::Completed).await;
    assert_eq!(result_harness(&done), "codex");

    // `ListTasks` gives every task in pages, each with its facts.
    let first: Value = call(&h.url, "ListTasks", json!({"pageSize": 2}))
        .await
        .unwrap();
    assert_eq!(first["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(first["totalSize"], 3);
    assert_eq!(
        first["tasks"][0]["metadata"]["neohar.task"]["harness"],
        "claude"
    );
    let token = first["nextPageToken"].as_str().unwrap();
    assert!(!token.is_empty());
    let second: Value = call(
        &h.url,
        "ListTasks",
        json!({"pageSize": 2, "pageToken": token}),
    )
    .await
    .unwrap();
    assert_eq!(second["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(second["nextPageToken"], "");
}

#[cfg(unix)]
#[tokio::test]
async fn gives_the_extended_card_with_the_same_version() {
    let h = start("echo hi > CONTRIBUTORS").await;
    let public: nh_a2a::types::AgentCard = reqwest::Client::new()
        .get(format!("{}/.well-known/agent-card.json", h.url))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(public.capabilities.extended_agent_card);
    assert!(public.extension(nh_a2a::ext::uri::DEVICE).is_none());
    assert!(public.extension(nh_a2a::ext::uri::PROJECTS).is_none());
    let extended: nh_a2a::types::AgentCard = serde_json::from_value(
        call(&h.url, "GetExtendedAgentCard", json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(extended.version, public.version);
    let projects = extended.extension(nh_a2a::ext::uri::PROJECTS).unwrap();
    assert_eq!(projects["projects"][0]["id"], "neohar");
    assert_eq!(
        projects["projects"][0]["path"],
        h.project.display().to_string()
    );
    let profiles = extended.extension(nh_a2a::ext::uri::PROFILES).unwrap();
    assert_eq!(profiles["profiles"], json!(["edit-in-folder"]));
    assert!(extended.extension(nh_a2a::ext::uri::TOOLS).is_some());
    let device = extended.extension(nh_a2a::ext::uri::DEVICE).unwrap();
    assert_eq!(device["os"], std::env::consts::OS);
    assert_eq!(device["arch"], std::env::consts::ARCH);
}
