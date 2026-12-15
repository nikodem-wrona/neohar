//! The demo of slice 6, on one machine: two nodes push their cards, `nh nodes <node>` shows a
//! card, and an agent on `mac-1` finds the node that builds the Unity game with `find_nodes`
//! and reads its tools with `get_node_card`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::Setup;

/// A fake `claude` in Python that asks the swarm which node builds Unity, and with what.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, subprocess, sys

args = sys.argv[1:]
if args[:1] == ["--version"]:
    print("2.1.0 (Claude Code)")
    sys.exit(0)
sys.stdin.read()

def out(value):
    print(json.dumps(value), flush=True)

out({"type": "system", "subtype": "init", "session_id": "sess-discovery"})
server = json.loads(args[args.index("--mcp-config") + 1])["mcpServers"]["neohar"]
env = dict(os.environ)
env.update(server.get("env", {}))
mcp = subprocess.Popen([server["command"]] + server["args"], env=env, text=True,
                       stdin=subprocess.PIPE, stdout=subprocess.PIPE)

def call(id, method, params):
    mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": id, "method": method, "params": params}) + "\n")
    mcp.stdin.flush()
    return json.loads(mcp.stdout.readline())

def tool(id, name, arguments):
    reply = call(id, "tools/call", {"name": name, "arguments": arguments})
    assert not reply["result"].get("isError"), reply
    return json.loads(reply["result"]["content"][0]["text"])

call(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "fake", "version": "1"}})
nodes = tool(2, "find_nodes", {"tags": ["unity"]})
answer = []
for i, node in enumerate(nodes):
    card = tool(10 + i, "get_node_card", {"node": node["node"]})
    tools = next(ext["params"]["tools"] for ext in card["capabilities"]["extensions"]
                 if ext["uri"] == "urn:neohar:ext:tools:v1")
    device = next(ext["params"] for ext in card["capabilities"]["extensions"]
                  if ext["uri"] == "urn:neohar:ext:device:v1")
    names = ", ".join(t["name"] for t in tools)
    answer.append(node["node"] + " (" + device["os"] + ") builds Unity with: " + names)
mcp.stdin.close()
mcp.wait()
out({"type": "result", "subtype": "success", "is_error": False,
     "result": "FOUND " + str(len(nodes)) + ": " + "; ".join(answer), "num_turns": 1})
"#;

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_finds_the_node_that_builds_unity() {
    let setup = Setup::with(FAKE_CLAUDE, &["mac-1", "mac-2"], "");
    setup.append_node(
        "mac-2",
        r#"
[[skills]]
id = "unity-build"
name = "Unity builds"
description = "Build and test the Unity game."
tags = ["unity", "gpu"]

[tools]
extra = ["unity"]
"#,
    );
    let mut server = setup.spawn("server");
    let mut mac1 = setup.spawn_node("mac-1");
    let mut mac2 = setup.spawn_node("mac-2");
    setup.wait_for_server().await;
    setup.wait_node("mac-1", true).await;
    setup.wait_node("mac-2", true).await;

    // The card of mac-2 has its tools once the node has detected them and pushed the card.
    let mut card = String::new();
    for _ in 0..150 {
        card = setup.run(&["nodes", "mac-2"]).await;
        if card
            .lines()
            .any(|line| line.starts_with("Tools:") && line.contains("unity"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    for needle in [
        "mac-2",
        "Device:",
        "Harnesses: claude 2.1.0",
        "Profiles:  edit-in-folder",
        "unity-build: Unity builds [unity, gpu]",
        "Projects:",
        "neohar:",
    ] {
        assert!(card.contains(needle), "no {needle:?} in:\n{card}");
    }
    let tools_line = card.lines().find(|l| l.starts_with("Tools:")).unwrap();
    assert!(tools_line.contains("unity"), "{tools_line}");
    let json = setup.run(&["nodes", "mac-2", "--json"]).await;
    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed["name"], "mac-2");

    let output = setup
        .nh(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--project",
            "neohar",
            "Which of my machines can build the Unity game, and with which tools?",
        ])
        .output()
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("COMPLETED"), "{text}");
    let found = text
        .lines()
        .find(|line| line.contains("FOUND "))
        .unwrap_or_else(|| panic!("no result in:\n{text}"));
    assert!(found.contains("FOUND 1: mac-2"), "{found}");
    assert!(found.contains("builds Unity with:"), "{found}");
    assert!(found.contains("unity"), "{found}");

    server.kill().await.unwrap();
    mac1.kill().await.unwrap();
    mac2.kill().await.unwrap();
}
