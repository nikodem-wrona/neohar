//! The demo of slice 2, on one machine: the agent asks a question through `nh mcp`, the node
//! restarts while the task waits, the person answers with `nh task answer`, and the agent goes
//! on with the answer. A second answer to the same question gets `already answered`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::process::Stdio;
use std::time::Duration;

use common::{APP_TOKEN, Setup, read_until};
use nh_a2a::app::{AnswerTask, Delivery};
use tokio::io::{AsyncBufReadExt, BufReader};

/// A fake `claude` in Python. The first turn starts the MCP server of the node from
/// `--mcp-config`, asks a question and ends. The resumed turn writes the answer to a file.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, subprocess, sys

args = sys.argv[1:]
if args[:1] == ["--version"]:
    print("2.1.0 (Claude Code)")
    sys.exit(0)
prompt = sys.stdin.read()

def out(value):
    print(json.dumps(value), flush=True)

out({"type": "system", "subtype": "init", "session_id": "sess-questions"})
if "--resume" in args:
    answer = prompt.split("Answer: ", 1)[1].strip()
    with open("COLOR", "w") as file:
        file.write(answer + "\n")
    out({"type": "result", "subtype": "success", "is_error": False,
         "result": "Wrote " + answer + " to COLOR.", "num_turns": 1})
    sys.exit(0)

server = json.loads(args[args.index("--mcp-config") + 1])["mcpServers"]["neohar"]
env = dict(os.environ)
env.update(server.get("env", {}))
mcp = subprocess.Popen([server["command"]] + server["args"], env=env, text=True,
                       stdin=subprocess.PIPE, stdout=subprocess.PIPE)

def call(id, method, params):
    mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": id, "method": method, "params": params}) + "\n")
    mcp.stdin.flush()
    return json.loads(mcp.stdout.readline())

call(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "fake", "version": "1"}})
tools = [tool["name"] for tool in call(2, "tools/list", {})["result"]["tools"]]
assert "ask_question" in tools, tools
call(3, "tools/call", {"name": "report_progress", "arguments": {"text": "Reading the style guide"}})
reply = call(4, "tools/call", {"name": "ask_question",
                               "arguments": {"text": "Which color?", "options": ["red", "blue"]}})
assert not reply["result"].get("isError"), reply
mcp.stdin.close()
mcp.wait()
out({"type": "result", "subtype": "success", "is_error": False,
     "result": "I asked which color.", "num_turns": 1})
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_question_survives_a_node_restart() {
    let setup = Setup::new(FAKE_CLAUDE);
    let mut server = setup.spawn("server");
    let mut node = setup.spawn("node");
    setup.wait_for_server().await;
    setup.wait_online().await;

    let mut cli = setup
        .nh(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--project",
            "neohar",
            "Paint the button",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(cli.stdout.take().unwrap()).lines();
    let mut all = Vec::new();
    read_until(&mut lines, "Answer with:", &mut all).await;
    let task_ref = all[0].split_whitespace().next().unwrap().to_owned();
    let text = all.join("\n");
    for needle in ["INPUT_REQUIRED", "Which color?", "1. red", "2. blue"] {
        assert!(text.contains(needle), "no {needle:?} in:\n{text}");
    }

    // The node restarts while the task waits; the question stays open.
    node.kill().await.unwrap();
    node.wait().await.unwrap();
    let mut node = setup.spawn("node");
    setup.wait_online().await;

    let output = setup
        .nh(&["task", "answer", &task_ref, "2"])
        .output()
        .await
        .unwrap();
    let answered = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{answered}");
    assert!(
        answered.contains("Answered: blue") || answered.contains("Queued"),
        "{answered}"
    );

    read_until(&mut lines, "Wrote blue to COLOR.", &mut all).await;
    let status = tokio::time::timeout(Duration::from_secs(30), cli.wait())
        .await
        .unwrap()
        .unwrap();
    while let Ok(Some(line)) = lines.next_line().await {
        all.push(line);
    }
    let text = all.join("\n");
    assert!(status.success(), "the CLI failed:\n{text}");
    for needle in ["COMPLETED", "added     COLOR"] {
        assert!(text.contains(needle), "no {needle:?} in:\n{text}");
    }
    let color = std::fs::read_to_string(setup.project().join("COLOR")).unwrap();
    assert_eq!(color.trim(), "blue");

    // The CLI refuses a second answer: the task has no open question.
    let output = setup
        .nh(&["task", "answer", &task_ref, "red"])
        .output()
        .await
        .unwrap();
    assert!(!output.status.success());

    // An app that answers the old question gets `already answered` from the node.
    let (node_id, task_id) = task_ref.split_once('/').unwrap();
    let client = nh_client::Client::connect(
        &format!("ws://127.0.0.1:{}/app", setup.server_port),
        APP_TOKEN,
        "test",
    )
    .await
    .unwrap();
    let detail = client.task(node_id, task_id).await.unwrap();
    let question_id = detail
        .task
        .history
        .iter()
        .flat_map(|message| &message.parts)
        .find_map(|part| part.data.as_ref()?.get("questionId")?.as_str())
        .unwrap()
        .to_owned();
    let delivered = client
        .answer(&AnswerTask {
            node: node_id.to_owned(),
            task_id: task_id.to_owned(),
            question_id,
            text: "red".into(),
            request_id: Some(nh_a2a::new_id()),
        })
        .await
        .unwrap();
    assert_eq!(delivered.delivery, Delivery::AlreadyAnswered);

    server.kill().await.unwrap();
    node.kill().await.unwrap();
}
