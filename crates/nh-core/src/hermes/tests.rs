//! The chat model, with updates in the shape that Hermes 0.22.5 sent in the spike of 2026-10-31.

use nh_proto::api::model::{HermesAnswerState, HermesItemBody, HermesPlanStatus, HermesToolStatus};
use serde_json::{Value, json};

use super::{
    approvals_mode,
    thread::{AnswerError, Kind, Thread},
    worker::choices,
};

fn chunk(kind: &str, text: &str, message: Option<&str>) -> Value {
    let mut update = json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}});
    if let Some(message) = message {
        update["messageId"] = json!(message);
    }
    update
}

/// The entries, without the heads of the groups of steps.
fn texts(thread: &Thread) -> Vec<String> {
    thread
        .entries()
        .iter()
        .filter(|entry| !matches!(entry.kind, Kind::Steps))
        .map(|entry| match &entry.kind {
            Kind::Prompt { text, .. } => format!("prompt:{text}"),
            Kind::Assistant { text, .. } => format!("assistant:{text}"),
            Kind::Thought { text } => format!("thought:{text}"),
            Kind::Tool { title, status, .. } => format!("tool:{title}:{status:?}"),
            Kind::Plan { entries } => format!("plan:{}", entries.len()),
            Kind::Approval { title, state, .. } => format!("approval:{title}:{state:?}"),
            Kind::Notice { text } => format!("notice:{text}"),
            Kind::TurnEnd { text } => format!("end:{text}"),
            Kind::Steps => String::new(),
        })
        .collect()
}

#[test]
fn chunks_of_one_message_make_one_item() {
    let mut thread = Thread::default();
    thread.prompt("Say hi", Vec::new(), 1);
    thread.update(&chunk("agent_message_chunk", "\n\nDone", Some("m1")), 2);
    let outcome = thread.update(&chunk("agent_message_chunk", ".", Some("m1")), 3);
    assert!(outcome.agent_text);
    assert_eq!(texts(&thread), ["prompt:Say hi", "assistant:\n\nDone."]);
}

#[test]
fn a_chunk_with_the_full_text_replaces_it() {
    // A client that did not send the prompt gets the deltas, then the full text once more.
    let mut thread = Thread::default();
    for part in ["Could", "n’t", " create", " gone.txt."] {
        thread.update(&chunk("agent_message_chunk", part, Some("m1")), 1);
    }
    thread.update(
        &chunk(
            "agent_message_chunk",
            "Couldn’t create gone.txt.\n\nThe edit was denied.",
            Some("m1"),
        ),
        2,
    );
    assert_eq!(
        texts(&thread),
        ["assistant:Couldn’t create gone.txt.\n\nThe edit was denied."]
    );
}

#[test]
fn a_new_message_id_starts_a_new_item_and_a_replay_has_none() {
    let mut thread = Thread::default();
    thread.update(&chunk("user_message_chunk", "Reply with one", None), 1);
    thread.update(&chunk("agent_message_chunk", "one", None), 2);
    thread.prompt("Reply with two", Vec::new(), 3);
    thread.update(&chunk("agent_message_chunk", "two", Some("a")), 4);
    thread.update(&chunk("agent_message_chunk", "three", Some("b")), 5);
    assert_eq!(
        texts(&thread),
        [
            "prompt:Reply with one",
            "assistant:one",
            "prompt:Reply with two",
            "assistant:two",
            "assistant:three"
        ]
    );
}

#[test]
fn a_tool_call_starts_and_its_update_finishes_it_with_the_output() {
    let mut thread = Thread::default();
    thread.update(
        &json!({
            "sessionUpdate": "tool_call", "toolCallId": "call_1", "kind": "execute",
            "title": "terminal: cat hello.txt",
            "content": [{"type": "content", "content": {"type": "text", "text": "$ cat hello.txt"}}],
        }),
        1,
    );
    assert_eq!(texts(&thread), ["tool:terminal: cat hello.txt:Running"]);
    let outcome = thread.update(
        &json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "call_1", "status": "completed",
            "content": [{"type": "content", "content": {"type": "text",
                "text": "terminal result\n- **output:** hello\n- **exit_code:** 0"}}],
        }),
        2,
    );
    assert!(outcome.tool);
    assert_eq!(texts(&thread), ["tool:terminal: cat hello.txt:Done"]);
    let changes = thread.take_changes(false, 2);
    let Some(HermesItemBody::Tool { output, status, .. }) = changes
        .items
        .iter()
        .map(|item| &item.body)
        .find(|body| matches!(body, HermesItemBody::Tool { .. }))
    else {
        panic!("a tool item");
    };
    assert_eq!(*status, HermesToolStatus::Done);
    let html = &output.as_ref().expect("an output").html;
    assert!(html.contains("<strong>output:</strong>"), "{html}");
}

#[test]
fn the_tool_call_of_an_approval_makes_no_item() {
    let mut thread = Thread::default();
    let outcome = thread.update(
        &json!({"sessionUpdate": "tool_call_update", "toolCallId": "edit-approval-1",
                "status": "completed"}),
        1,
    );
    assert!(!outcome.tool);
    assert!(thread.entries().is_empty());
}

fn permission(id: &str) -> Value {
    json!({
        "options": [
            {"kind": "allow_once", "name": "Allow once", "optionId": "allow_once"},
            {"kind": "reject_once", "name": "Deny", "optionId": "deny"},
        ],
        "sessionId": "local-1",
        "toolCall": {
            "content": [{"type": "diff", "path": "/work/hello.txt", "oldText": "hi\n",
                         "newText": "hello\n"}],
            "kind": "edit", "status": "pending", "title": "Approve edit: /work/hello.txt",
            "toolCallId": id,
        },
    })
}

#[test]
fn an_approval_is_answered_once_with_one_of_its_options() {
    let mut thread = Thread::default();
    let request = thread.approval(json!(0), &permission("edit-approval-1"), 1, 301);
    assert_eq!(request, "edit-approval-1");
    assert_eq!(thread.open_approvals(), 1);
    assert_eq!(
        thread.answer(&request, "always"),
        Err(AnswerError::NoSuchOption)
    );
    let (rpc, option) = thread.answer(&request, "deny").expect("answered");
    assert_eq!((rpc, option.as_str()), (json!(0), "deny"));
    assert_eq!(
        thread.answer(&request, "deny"),
        Err(AnswerError::NotOpen(HermesAnswerState::Answered))
    );
    assert_eq!(thread.open_approvals(), 0);
    let changes = thread.take_changes(false, 0);
    let HermesItemBody::Approval {
        options,
        diff,
        answer,
        ..
    } = &changes.items[0].body
    else {
        panic!("an approval item");
    };
    assert_eq!(answer.as_deref(), Some("Deny"));
    assert!(options[0].allow && !options[1].allow);
    assert_eq!(diff.as_ref().expect("a diff").files.len(), 1);
}

#[test]
fn a_repeated_request_takes_the_new_rpc_id_and_the_deadline_expires_it() {
    let mut thread = Thread::default();
    thread.approval(json!(0), &permission("edit-approval-1"), 1, 301);
    // A new connection repeats the request under another JSON-RPC id.
    thread.approval(json!(7), &permission("edit-approval-1"), 2, 302);
    assert_eq!(thread.entries().len(), 1);
    assert!(!thread.expire(301));
    assert!(thread.expire(302));
    assert_eq!(
        thread.answer("edit-approval-1", "allow_once"),
        Err(AnswerError::NotOpen(HermesAnswerState::Expired))
    );
}

#[test]
fn the_plan_of_a_turn_is_one_item_that_changes() {
    let mut thread = Thread::default();
    thread.prompt("Plan it", Vec::new(), 1);
    let plan = |status: &str| {
        json!({"sessionUpdate": "plan", "entries": [
            {"content": "Create hello.txt", "priority": "medium", "status": status},
            {"content": "Run cat", "priority": "medium", "status": "pending"},
        ]})
    };
    thread.update(&plan("pending"), 2);
    thread.update(&plan("completed"), 3);
    assert_eq!(texts(&thread), ["prompt:Plan it", "plan:2"]);
    let Kind::Plan { entries } = &thread.entries()[1].kind else {
        panic!("a plan");
    };
    assert_eq!(entries[0].status, HermesPlanStatus::Completed);
    thread.prompt("Again", Vec::new(), 4);
    thread.update(&plan("pending"), 5);
    assert_eq!(texts(&thread).len(), 4, "a new turn has its own plan");
}

#[test]
fn a_reset_removes_every_item_and_new_keys_follow() {
    let mut thread = Thread::default();
    thread.prompt("one", Vec::new(), 1);
    thread.update(&chunk("agent_message_chunk", "two", None), 2);
    let first = thread.take_changes(false, 0);
    assert_eq!(first.items.len(), 2);
    assert_eq!(
        first.order.as_deref(),
        Some(&["1".to_owned(), "2".to_owned()][..])
    );
    thread.reset();
    thread.update(&chunk("user_message_chunk", "one", None), 3);
    let second = thread.take_changes(false, 0);
    assert_eq!(second.removed, ["1", "2"]);
    assert_eq!(second.order.as_deref(), Some(&["3".to_owned()][..]));
}

#[test]
fn a_history_that_ends_in_a_prompt_or_a_running_tool_is_an_open_turn() {
    let mut thread = Thread::default();
    assert!(!thread.ends_open());
    thread.update(&chunk("user_message_chunk", "Run sleep", None), 1);
    assert!(thread.ends_open());
    thread.update(
        &json!({"sessionUpdate": "tool_call", "toolCallId": "c", "title": "terminal: sleep 25"}),
        2,
    );
    thread.update(&chunk("agent_message_chunk", "Waiting", None), 3);
    assert!(thread.ends_open(), "the tool runs");
    thread.end_turn();
    assert!(!thread.ends_open());
    assert_eq!(texts(&thread)[1], "tool:terminal: sleep 25:Failed");
}

#[test]
fn the_streaming_flag_is_on_the_last_item_only() {
    let mut thread = Thread::default();
    thread.prompt("Hi", Vec::new(), 1);
    thread.update(&chunk("agent_message_chunk", "Hello", None), 2);
    let changes = thread.take_changes(true, 0);
    let streaming: Vec<bool> = changes
        .items
        .iter()
        .map(|item| {
            matches!(
                item.body,
                HermesItemBody::Assistant {
                    streaming: true,
                    ..
                }
            )
        })
        .collect();
    assert_eq!(streaming, [false, true]);
}

#[test]
fn the_approvals_mode_comes_from_the_top_level_block() {
    let text = "model:\n  default: x\n  mode: fast\napprovals:\n  # a comment\n  timeout: 60\n  \
                mode: manual  # ask\nterminal:\n  mode: y\n";
    assert_eq!(approvals_mode(text).as_deref(), Some("manual"));
    assert_eq!(approvals_mode("model:\n  mode: fast\n"), None);
    assert_eq!(
        approvals_mode("approvals:\n  mode: \"off\"\n").as_deref(),
        Some("off")
    );
}

fn tool(id: &str, kind: &str, title: &str) -> Value {
    json!({"sessionUpdate": "tool_call", "toolCallId": id, "kind": kind, "title": title})
}

fn done(id: &str) -> Value {
    json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "completed"})
}

fn steps_of(changes: &[nh_proto::api::model::HermesItem]) -> Vec<(String, String, bool)> {
    changes
        .iter()
        .filter_map(|item| match &item.body {
            HermesItemBody::Steps { text, running } => {
                Some((item.id.clone(), text.clone(), *running))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn steps_that_follow_each_other_are_one_group_with_a_head() {
    let mut thread = Thread::default();
    thread.prompt("Look", Vec::new(), 1);
    thread.update(&chunk("agent_thought_chunk", "Hmm", None), 2);
    thread.update(&tool("a", "read", "read a.txt"), 3);
    thread.update(&tool("b", "execute", "terminal: ls"), 4);
    thread.update(&tool("c", "read", "read b.txt"), 5);
    let changes = thread.take_changes(true, 5);
    let steps = steps_of(&changes.items);
    assert_eq!(steps.len(), 1);
    let (head, text, running) = &steps[0];
    assert_eq!(text, "Thought, read 2 files, ran 1 command");
    assert!(running, "the tools run");
    let members = changes
        .items
        .iter()
        .filter(|item| item.group.as_deref() == Some(head.as_str()))
        .count();
    assert_eq!(members, 4);
    let order = changes.order.expect("an order");
    assert_eq!(order[1], *head, "the head comes before its steps");

    for id in ["a", "b", "c"] {
        thread.update(&done(id), 6);
    }
    let steps = steps_of(&thread.take_changes(true, 6).items);
    assert!(steps[0].2, "the open group runs while the turn works");
    // Text of the agent ends the group, and a new tool starts another.
    thread.update(&chunk("agent_message_chunk", "Found it", None), 7);
    let steps = steps_of(&thread.take_changes(true, 7).items);
    assert_eq!(steps.len(), 1);
    assert!(
        !steps[0].2,
        "a closed group with no tool that runs does not run"
    );
    thread.update(&tool("d", "edit", "edit a.txt"), 8);
    let steps = steps_of(&thread.take_changes(true, 8).items);
    assert_eq!(steps.len(), 1);
    assert_ne!(steps[0].0, *head);
    assert_eq!(steps[0].1, "Edited 1 file");
}

#[test]
fn a_thought_tells_how_long_it_took() {
    let mut thread = Thread::default();
    thread.update(&chunk("agent_thought_chunk", "a", None), 1_000);
    let title = |thread: &mut Thread| {
        thread
            .take_changes(false, 0)
            .items
            .iter()
            .find_map(|item| match &item.body {
                HermesItemBody::Thought { title, .. } => Some(title.clone()),
                _ => None,
            })
    };
    assert_eq!(title(&mut thread).as_deref(), Some("Thought"));
    thread.update(&chunk("agent_thought_chunk", "b", None), 13_000);
    assert_eq!(title(&mut thread).as_deref(), Some("Thought for 12s"));
    thread.update(&chunk("agent_thought_chunk", "c", None), 73_400);
    assert_eq!(title(&mut thread).as_deref(), Some("Thought for 1m 12s"));
}

#[test]
fn an_open_approval_counts_down_to_its_deadline() {
    let mut thread = Thread::default();
    thread.approval(json!(0), &permission("edit-approval-1"), 1, 300_000);
    let text = |thread: &mut Thread, now: i64| {
        thread.touch_open_approvals();
        thread
            .take_changes(true, now)
            .items
            .iter()
            .find_map(|item| match &item.body {
                HermesItemBody::Approval { deadline_text, .. } => Some(deadline_text.clone()),
                _ => None,
            })
            .flatten()
    };
    assert_eq!(
        text(&mut thread, 28_000).as_deref(),
        Some("Hermes denies it in 4:32")
    );
    assert_eq!(
        thread.first_open_approval().as_deref(),
        Some(thread.entries()[0].key.as_str())
    );
    thread.answer("edit-approval-1", "deny").expect("answered");
    assert_eq!(text(&mut thread, 29_000), None);
    assert_eq!(thread.first_open_approval(), None);
}

fn edit(id: &str, path: &str, old: &str, new: &str) -> Value {
    json!({"sessionUpdate": "tool_call", "toolCallId": id, "kind": "edit", "title": "edit",
           "content": [{"type": "diff", "path": path, "oldText": old, "newText": new}]})
}

#[test]
fn the_files_add_up_the_edits_that_did_not_fail() {
    let mut thread = Thread::default();
    thread.update(&edit("a", "/work/src/a.rs", "1\n2\n", "1\n3\n4\n"), 1);
    thread.update(&done("a"), 2);
    thread.update(&edit("b", "/elsewhere/b.rs", "", "x\n"), 3);
    thread.update(&edit("c", "/work/src/a.rs", "1\n", ""), 4);
    thread.update(
        &json!({"sessionUpdate": "tool_call_update", "toolCallId": "b", "status": "failed"}),
        5,
    );
    let files = thread.files("/work");
    let rows: Vec<(&str, &str, u32, u32)> = files
        .iter()
        .map(|f| (f.path.as_str(), f.name.as_str(), f.added, f.removed))
        .collect();
    assert_eq!(rows, [("/work/src/a.rs", "src/a.rs", 2, 2)]);
}

#[test]
fn a_turn_with_steps_ends_with_a_line_and_one_without_has_none() {
    let mut thread = Thread::default();
    thread.prompt("Say hi", Vec::new(), 1);
    thread.update(&chunk("agent_message_chunk", "Hi", None), 2);
    assert!(!thread.turn_end("Worked for 1s", 3));
    thread.prompt("Look", Vec::new(), 4);
    thread.update(&tool("a", "read", "read a.txt"), 5);
    thread.update(&chunk("agent_message_chunk", "Done", None), 6);
    assert!(thread.turn_end("Worked for 12s", 7));
    assert_eq!(
        texts(&thread).last().map(String::as_str),
        Some("end:Worked for 12s")
    );
}

#[test]
fn a_prompt_or_an_answer_has_text_to_copy() {
    let mut thread = Thread::default();
    thread.prompt("**Say** hi", Vec::new(), 1);
    thread.update(&tool("a", "read", "read a.txt"), 2);
    let keys: Vec<String> = thread.entries().iter().map(|e| e.key.clone()).collect();
    assert_eq!(thread.source(&keys[0]).as_deref(), Ok("**Say** hi"));
    assert!(thread.source(&keys[1]).is_err(), "a head has no text");
    assert!(thread.source("nope").is_err());
}

#[test]
fn a_model_name_with_a_provider_splits_and_each_provider_comes_together() {
    let list = json!([
        {"modelId": "a:1", "name": "ChatGPT or Codex Subscription · gpt-5.5"},
        {"modelId": "b:1", "name": "OpenRouter · claude"},
        {"modelId": "a:2", "name": "ChatGPT or Codex Subscription · gpt-5.4"},
        {"modelId": "x", "name": "Plain"},
    ]);
    let found = choices(Some(&list), "modelId");
    let rows: Vec<(&str, Option<&str>, Option<&str>)> = found
        .iter()
        .map(|c| (c.id.as_str(), c.short.as_deref(), c.group.as_deref()))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "a:1",
                Some("gpt-5.5"),
                Some("ChatGPT or Codex Subscription")
            ),
            (
                "a:2",
                Some("gpt-5.4"),
                Some("ChatGPT or Codex Subscription")
            ),
            ("b:1", Some("claude"), Some("OpenRouter")),
            ("x", None, None),
        ]
    );
}
