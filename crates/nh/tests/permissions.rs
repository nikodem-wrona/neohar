//! The demo of slice 9, on one machine: a `claude` agent asks for permissions through the node
//! tool `approve` (`--permission-prompt-tool`). A rule of the custom profile `desktop` allows
//! `say hi` at once. The person allows `open -a Steam` while the agent waits. Nobody answers
//! for `rm -rf build` in time, so the agent ends its turn; the answer "always allow" resumes
//! the task, and the agent does it.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use common::{Setup, reference, wait_state};

/// A fake `claude` in Python that asks the node for permissions like Claude Code does.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, subprocess, sys

args = sys.argv[1:]
if args[:1] == ["--version"]:
    print("2.1.0 (Claude Code)")
    sys.exit(0)
prompt = sys.stdin.read()

def out(value):
    print(json.dumps(value), flush=True)

tool = args[args.index("--permission-prompt-tool") + 1]
assert tool == "mcp__neohar__approve", tool
allowed = args[args.index("--allowedTools") + 1]
assert "approve" not in allowed, allowed
server = json.loads(args[args.index("--mcp-config") + 1])["mcpServers"]["neohar"]
env = dict(os.environ)
env.update(server.get("env", {}))
mcp = subprocess.Popen([server["command"]] + server["args"], env=env, text=True,
                       stdin=subprocess.PIPE, stdout=subprocess.PIPE)

def call(id, method, params):
    mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": id, "method": method, "params": params}) + "\n")
    mcp.stdin.flush()
    return json.loads(mcp.stdout.readline())

def approve(id, command):
    reply = call(id, "tools/call", {"name": "approve", "arguments": {
        "tool_name": "Bash", "input": {"command": command, "description": "For the test"},
        "tool_use_id": "toolu_" + str(id)}})
    return json.loads(reply["result"]["content"][0]["text"])

call(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "fake", "version": "1"}})
tools = [tool["name"] for tool in call(2, "tools/list", {})["result"]["tools"]]
assert "approve" in tools and "request_command" not in tools, tools
out({"type": "system", "subtype": "init", "session_id": "sess-permissions"})

if "--resume" in args:
    assert "allowed the command `rm -rf build`" in prompt, prompt
    decision = approve(10, "rm -rf build")
    assert decision["behavior"] == "allow", decision
    open("REMOVED", "w").write("yes\n")
    out({"type": "result", "subtype": "success", "is_error": False,
         "result": "Removed the build.", "num_turns": 1})
    sys.exit(0)

decision = approve(3, "say hi")
assert decision["behavior"] == "allow", decision
assert decision["updatedInput"]["command"] == "say hi", decision
open("SAID", "w").write("yes\n")

decision = approve(4, "open -a Steam")
assert decision["behavior"] == "allow", decision
open("OPENED", "w").write("yes\n")

decision = approve(5, "rm -rf build")
assert decision["behavior"] == "deny", decision
assert "End your turn" in decision["message"], decision
mcp.stdin.close()
mcp.wait()
out({"type": "result", "subtype": "success", "is_error": False,
     "result": "I wait for the person.", "num_turns": 1})
"#;

/// The node config of the test: a short wait, and the profile `desktop`.
const NODE_EXTRA: &str = r#"
[permissions]
wait_secs = 5
[profiles]
default = "edit-in-folder"
allowed = ["edit-in-folder", "desktop"]
[[profiles.custom]]
id = "desktop"
base = "edit-in-folder"
allow = ["Bash(say *)"]
"#;

#[tokio::test(flavor = "multi_thread")]
async fn the_person_answers_permission_requests() {
    let setup = Setup::with(FAKE_CLAUDE, &["mac-1"], NODE_EXTRA);
    let mut server = setup.spawn("server");
    let mut node = setup.spawn("node");
    setup.wait_for_server().await;
    setup.wait_online().await;

    let output = setup
        .run(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--profile",
            "desktop",
            "--detach",
            "open steam",
        ])
        .await;
    let task = reference(&output);

    // `say hi` needs no person; `open -a Steam` waits for one.
    let shown = wait_state(&setup, &task, "Bash open -a Steam").await;
    assert!(shown.contains("INPUT_REQUIRED"), "{shown}");
    assert!(setup.project().join("SAID").exists());
    let answered = setup.run(&["task", "answer", &task, "1"]).await;
    assert!(answered.contains("Allow"), "{answered}");

    // Nobody answers `rm -rf build` in time: the agent ends its turn and the task waits.
    let shown = wait_state(&setup, &task, "Bash rm -rf build").await;
    assert!(setup.project().join("OPENED").exists());
    assert!(shown.contains("INPUT_REQUIRED"), "{shown}");
    // The agent waits 5 s for an answer, then ends its turn.
    tokio::time::sleep(std::time::Duration::from_secs(7)).await;
    let shown = setup.run(&["task", "show", &task]).await;
    assert!(shown.contains("INPUT_REQUIRED"), "{shown}");

    let answered = setup.run(&["task", "answer", &task, "2"]).await;
    assert!(answered.contains("Always allow"), "{answered}");
    let shown = wait_state(&setup, &task, "COMPLETED").await;
    assert!(shown.contains("Removed the build."), "{shown}");
    assert!(setup.project().join("REMOVED").exists());

    server.kill().await.unwrap();
    node.kill().await.unwrap();
}
