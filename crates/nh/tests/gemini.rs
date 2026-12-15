//! The demo of slice 8, on one machine: the task of slice 2 with `--harness gemini`. The fake
//! `agy` has no node tools (no MCP), so it asks its question in the JSON answer of
//! `--json-schema`; `nh task answer` resumes it with `--conversation`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use common::{Setup, script};

/// A fake `agy` in Python that checks the flags of the adapter.
const FAKE_AGY: &str = r#"#!/usr/bin/env python3
import json, sys

args = sys.argv[1:]
if args[:1] == ["--version"]:
    print("1.5.31")
    sys.exit(0)
assert args[:2] == ["--output-format", "stream-json"], args
assert "--sandbox" in args and "--dangerously-skip-permissions" in args, args
schema = json.loads(args[args.index("--json-schema") + 1])
assert schema["properties"]["status"]["enum"] == ["done", "question"], schema
prompt = [a for a in args if a.startswith("--prompt=")][0][len("--prompt="):]

def out(value):
    print(json.dumps(value), flush=True)

if "--conversation" in args:
    conv = args[args.index("--conversation") + 1]
    assert conv == "conv-gemini", conv
    answer = prompt.split("Answer: ", 1)[1].strip()
    with open("COLOR", "w") as file:
        file.write(answer + "\n")
    out({"event": "init", "conversation_id": conv, "init": {"cwd": ".", "tools": []}})
    out({"event": "result", "result": {"conversation_id": conv, "status": "SUCCESS",
         "response": "{}", "num_turns": 2,
         "structured_output": {"status": "done", "summary": "Wrote " + answer + " to COLOR."}}})
    sys.exit(0)

assert "ask in the JSON answer" not in prompt
assert "status \"question\"" in prompt, prompt
out({"event": "init", "conversation_id": "conv-gemini", "init": {"cwd": ".", "tools": ["read_file"]}})
out({"event": "step_update", "step_update": {"conversation_id": "conv-gemini", "step_index": 1,
     "state": "DONE", "step_type": "tool", "tool_name": "read_file"}})
out({"event": "result", "result": {"conversation_id": "conv-gemini", "status": "SUCCESS",
     "response": "{}", "num_turns": 1,
     "structured_output": {"status": "question", "question": "Which color?",
                           "options": ["red", "blue"]}}})
"#;

/// A fake `claude` that is never used here.
const FAKE_CLAUDE: &str = "#!/bin/sh\necho '2.1.0 (Claude Code)'\n";

#[tokio::test(flavor = "multi_thread")]
async fn a_gemini_task_asks_and_goes_on_with_the_answer() {
    let setup = Setup::new(FAKE_CLAUDE);
    let agy = script(setup.dir.path(), "agy", FAKE_AGY);
    setup.append_node("mac-1", &format!("gemini = \"{}\"\n", agy.display()));
    let mut server = setup.spawn("server");
    let mut node = setup.spawn("node");
    setup.wait_for_server().await;
    setup.wait_online().await;
    let nodes = setup.run(&["nodes"]).await;
    assert!(nodes.contains("gemini"), "{nodes}");

    let output = setup
        .run(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--project",
            "neohar",
            "--harness",
            "gemini",
            "--detach",
            "Paint the button",
        ])
        .await;
    let task = common::reference(&output);
    let shown = common::wait_state(&setup, &task, "Which color?").await;
    assert!(shown.contains("INPUT_REQUIRED"), "{shown}");
    assert!(shown.contains("2. blue"), "{shown}");

    let answered = setup.run(&["task", "answer", &task, "2"]).await;
    assert!(answered.contains("blue"), "{answered}");
    let done = common::wait_state(&setup, &task, "Wrote blue to COLOR.").await;
    assert!(done.contains("COMPLETED"), "{done}");
    let color = std::fs::read_to_string(setup.project().join("COLOR")).unwrap();
    assert_eq!(color.trim(), "blue");

    // agy has no read-only mode: the node refuses the profile for gemini.
    let output = setup
        .nh(&[
            "task",
            "new",
            "--node",
            "mac-1",
            "--profile",
            "read-only",
            "--project",
            "neohar",
            "--harness",
            "gemini",
            "Read the code",
        ])
        .output()
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("REJECTED"), "{text}");

    server.kill().await.unwrap();
    node.kill().await.unwrap();
}
