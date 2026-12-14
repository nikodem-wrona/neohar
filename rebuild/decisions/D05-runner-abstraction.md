---
title: D05 the agent runner and how a question waits
description: the one interface over Claude Code, Codex and Gemini, and the flow of a question through A2A
status: accepted
---

# D05 - What is the one abstraction over Claude Code, Codex and Gemini, and how does an agent wait for an answer?

## Question
A node must run a task on either harness without streaming or live control, report progress, and stop for questions. Nikodem asked for a proposal (2026-12-14). Facts about the CLIs: [agent-clis.md](../_shared/agent-clis.md).

## Options for the interface
| Option | For | Against |
|---|---|---|
| Own small Rust trait: `start(task) -> session`, events `progress / question / done / failed`, `resume(session, text)`, `cancel(session)`; one adapter per harness that runs the CLI as a child process (`claude -p --output-format stream-json`, `codex exec --json`, and their resume forms) | small; fits A2A task states one to one; no SDK runtime in the node | two adapters to keep up to date with the CLIs |
| ACP for both, through community adapter processes | one protocol | adapter processes we do not control; built for live editor sessions, a non-goal |

## Options for how a question waits
| Option | For | Against |
|---|---|---|
| End and resume: the agent calls the `ask_question` MCP tool; the node records the question, sets the A2A task to `INPUT_REQUIRED` and the tool tells the agent to end its turn; the answer arrives as `SendMessage` with the same `taskId`; the node starts a new turn with `--resume` / `exec resume` and the answer as the prompt | no process waits for hours; survives a node restart and a sleeping MacBook; the A2A state says exactly what is going on | the agent must end its turn cleanly; a short rule in the task prompt covers it |
| Block in the tool call until the answer comes | simplest for the agent | a process held open for hours; lost when the node restarts |

## Recommendation
Own trait, end and resume. The flow:

1. The agent calls `ask_question(text, options?)`. The node writes the question to its log and sets the task to `INPUT_REQUIRED` with the question as the status message. The tool returns "Question sent. End your turn now; the answer will come as the next message."
2. The push notification takes the question to the server ([D09](D09-sync-and-recovery.md)); the server sends a push notification to the phone and the Mac.
3. Nikodem answers in an app. The server sends `SendMessage(taskId, answer, messageId)` to the node, or keeps it in its outbox while the node sleeps.
4. The node sets the task to `WORKING` and resumes the harness session with the answer.
5. A question with no answer after a time set in the task (default: none) moves the task to `FAILED`, never to a guess.

Approvals are not questions. Each task runs with a permission profile (`read-only`, `edit-in-folder`, `full`) that maps to `--permission-mode` / `--sandbox`; an action outside the profile is denied, and the agent may ask a question about it.

## Decision
The recommendation, as proposed. Nikodem, 2026-12-14.

Added the same day: Gemini is a third harness, on Nikodem's Google subscription. Its adapter runs the Antigravity CLI (`agy -p --output-format stream-json`, resume with `--conversation <id>`), because Google moved Google AI Pro and Ultra access from Gemini CLI to Antigravity CLI. Facts and open points: [agent-clis.md](../_shared/agent-clis.md). If `agy` cannot load the node's MCP tools, its adapter asks questions through `--json-schema` instead: the agent ends each turn with `{status: done | question, text}`.

## Consequences
The node gives each agent an MCP server with `ask_question`, `report_progress`, `send_message`, `delegate_task`, `find_nodes`, `get_node_card`, `ask_node` (the cards they read: stage 02 architecture, "Node cards and discovery"). The node stores the harness session id of each task.
