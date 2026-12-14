---
title: D05 the agent runner abstraction
description: the one interface over Claude Code and Codex, and how a question waits
status: proposed
---

# D05 - What is the one abstraction over Claude Code and Codex?

## Question
A node must run a task on either harness without streaming or live control, report progress, and stop for questions. Facts about the CLIs: [agent-clis.md](../_shared/agent-clis.md).

## Options for the interface
| Option | For | Against |
|---|---|---|
| Own small interface: `start(task) -> session`, events `progress / question / done / failed`, `resume(session, text)`, `cancel(session)`; one adapter per harness (Agent SDK for Claude Code, Codex SDK or `codex exec --json`) | small, fits the task model exactly, each adapter is a few hundred lines | we keep two adapters up to date with the CLIs |
| ACP (Agent Client Protocol) for both, through the community adapters | one protocol; the old Hermes code speaks it | adds adapter processes we do not control; built for live editor sessions, which are a non-goal |

## Options for how a question waits
| Option | For | Against |
|---|---|---|
| End and resume: the `ask_question` tool records the question and tells the agent to end its turn; the answer starts a new turn with `--resume` / `exec resume` | no process waits for hours; survives a node restart or a sleeping MacBook | the agent must stop cleanly; a short instruction in the task prompt covers it |
| Block in the tool call until the answer comes | simplest for the agent | a process held open for hours; lost if the node restarts |

## Recommendation
Own small interface, with end-and-resume for questions. With Rust ([D03](D03-tech-stack.md)), each adapter runs the CLI as a child process: `claude -p --output-format stream-json` and `codex exec --json`, and their `--resume` forms. The task model follows A2A ([D08](D08-a2a.md)). Permission prompts are never shown to Nikodem one by one: each task runs with a permission profile (for example `read-only`, `edit-in-folder`, `full`) that maps to `--permission-mode` / `--sandbox`.

## Decision

## Consequences
The task states in stage 03: `queued -> running -> waiting_for_answer -> running -> done | failed | cancelled`. The node stores the harness session id of each task.
