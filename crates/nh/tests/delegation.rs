//! The demo of slice 7, on one machine: an agent on `mac-1` delegates a sub-task to `pi` and
//! uses its result. The child sends the parent a message on the way. In the second run `mac-1`
//! stops while `pi` works, and the result reaches the parent through the server when `mac-1`
//! starts again.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::{NODE_TOKEN, Setup, reference, wait_state};

/// A fake `claude` in Python. `DELEGATE <mode>` delegates `CHILD <mode>` to `pi` and ends its
/// turn. `CHILD` (on `pi`) sends a message to the parent, waits in `slow` mode, and answers
/// `pong`. A resumed turn ends with the prompt that it got.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, subprocess, sys, time

args = sys.argv[1:]
if args[:1] == ["--version"]:
    print("2.1.0 (Claude Code)")
    sys.exit(0)
prompt = sys.stdin.read().strip()

def out(value):
    print(json.dumps(value), flush=True)

def done(text):
    out({"type": "result", "subtype": "success", "is_error": False, "result": text, "num_turns": 1})
    sys.exit(0)

out({"type": "system", "subtype": "init", "session_id": "sess-" + str(os.getpid())})
if "--resume" in args:
    done("PARENT GOT: " + prompt.replace("\n", " | "))

server = json.loads(args[args.index("--mcp-config") + 1])["mcpServers"]["neohar"]
task_id = server["args"][server["args"].index("--task") + 1]
env = dict(os.environ)
env.update(server.get("env", {}))
mcp = subprocess.Popen([server["command"]] + server["args"], env=env, text=True,
                       stdin=subprocess.PIPE, stdout=subprocess.PIPE)

def call(id, method, params):
    mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": id, "method": method, "params": params}) + "\n")
    mcp.stdin.flush()
    return json.loads(mcp.stdout.readline())

def tool(id, name, arguments):
    return call(id, "tools/call", {"name": name, "arguments": arguments})["result"]

call(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "fake", "version": "1"}})
words = prompt.split()
if words[0] == "DELEGATE":
    reply = tool(2, "delegate_task", {"node": "pi", "project": "neohar",
                                      "prompt": "CHILD " + words[1] + " reply-to mac-1/" + task_id})
    assert not reply.get("isError"), reply
    mcp.stdin.close()
    mcp.wait()
    done("Delegated.")
if words[0] == "CHILD":
    if words[1] == "slow":
        time.sleep(3)
    # The parent may sleep: then the message fails, and the child goes on.
    tool(2, "send_message", {"task": words[3], "text": "hello from the child"})
    mcp.stdin.close()
    mcp.wait()
    done("pong")
done("unknown prompt")
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_parent_uses_the_result_of_a_delegated_task() {
    let setup = Setup::with(FAKE_CLAUDE, &["mac-1", "pi"], "");
    setup.append_node("mac-1", &format!("\n[peers]\npi = \"{NODE_TOKEN}\"\n"));
    setup.append_node("pi", &format!("\n[peers]\nmac-1 = \"{NODE_TOKEN}\"\n"));
    let mut server = setup.spawn("server");
    let mut mac1 = setup.spawn_node("mac-1");
    let mut pi = setup.spawn_node("pi");
    setup.wait_for_server().await;
    setup.wait_node("mac-1", true).await;
    setup.wait_node("pi", true).await;

    // Fast path: both nodes are up; the child pushes its result to mac-1.
    let output = setup
        .nh(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--project",
            "neohar",
            "DELEGATE fast",
        ])
        .output()
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    for needle in [
        "INPUT_REQUIRED",
        "waiting_for_child",
        "COMPLETED",
        "PARENT GOT: Delegated task pi/",
        "ended with COMPLETED: pong",
        "From pi/",
        "hello from the child",
    ] {
        assert!(text.contains(needle), "no {needle:?} in:\n{text}");
    }
    let parent = reference(&text);
    let shown = setup.run(&["task", "show", &parent]).await;
    assert!(shown.contains("child pi/"), "{shown}");
    let child = shown
        .split_whitespace()
        .find(|word| word.starts_with("pi/"))
        .unwrap()
        .to_owned();
    let child_shown = setup.run(&["task", "show", &child]).await;
    assert!(
        child_shown.contains(&format!("delegated by {parent}")),
        "{child_shown}"
    );

    // Sure path: mac-1 stops while pi works; the server keeps the result for it.
    let output = setup
        .run(&[
            "task",
            "new",
            "--detach",
            "--node",
            "mac-1",
            "--project",
            "neohar",
            "DELEGATE slow",
        ])
        .await;
    let parent = reference(&output);
    wait_state(&setup, &parent, "waiting_for_child").await;
    mac1.kill().await.unwrap();
    mac1.wait().await.unwrap();
    let shown = setup.run(&["task", "show", &parent]).await;
    let child = shown
        .split_whitespace()
        .find(|word| word.starts_with("pi/"))
        .unwrap()
        .to_owned();
    wait_state(&setup, &child, "COMPLETED").await;

    let mut mac1 = setup.spawn_node("mac-1");
    let done = wait_state(&setup, &parent, "PARENT GOT").await;
    assert!(
        done.contains(&format!(
            "Delegated task {child} ended with COMPLETED: pong"
        )),
        "{done}"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;

    server.kill().await.unwrap();
    mac1.kill().await.unwrap();
    pi.kill().await.unwrap();
}
