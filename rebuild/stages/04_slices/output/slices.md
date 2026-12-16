# Slices - the build plan of the neohar agent swarm

Status: draft (stage 04), for Nikodem to pick slice 1. Built on the approved [architecture](../../02_architecture/output/architecture.md) and [protocol](../../03_protocol/output/protocol.md). Each slice runs end to end on real devices and is useful on its own. Sizes: S about a day, M a few days, L about a week of agent work with reviews.

The order puts daily use first: one task on one Mac, then questions, then the terminal UI, then more devices, then agents working with each other. The native apps come after that ([D11](../../../decisions/D11-terminal-ui-first.md)): the Mac app is slice 10, the iPhone app comes later.

## 1. One task, end to end (L)

**Goal.** From a terminal on `mac-1`, send a task to the node on `mac-1`, watch its progress, read its result. The server runs on `pi`.

**Adds.**
- Clean slate ([D06](../../../decisions/D06-repo-strategy.md)): copy `crates/nh-redact/` and the parts of `crates/nh-web/src/tailscale.rs` that [reuse.md](../../../_shared/reuse.md) keeps into the new tree, then delete the old app, crates, packages, tools, website and their `mise` tasks. `rebuild/` stays.
- A new Cargo workspace: `nh-a2a` (A2A types and the task keys), `nh-store` (log, cursors, outbox), `nh-runner` (trait plus the `claude` adapter), `nh-node`, `nh-server`, `nh` (binary: `server`, `node`, CLI).
- Protocol: `SendMessage`, `GetTask`, `CancelTask`, push with `seq`, `neohar/GetEvents`, liveness, the outbox; the app API methods `nodes.list`, `tasks.create`, `tasks.list`, `tasks.get`, `tasks.cancel`, `subscribe`. The CLI is the first app-API client: `nh task new`, `nh task ls`, `nh task show --follow`.
- Tokens in `server.toml` and `node.toml` by hand; `nh token new`.
- Permission profile `edit-in-folder` only; projects from `node.toml`.
- A new CI that fits the new code: fmt, clippy, tests, cargo-deny, the commit lint. It starts green.
- New `AGENTS.md`, `README.md` and `CLAUDE.md` at the root for the new system.

**Devices.** `pi` (server), `mac-1` (node and CLI).

**Demo.** `nh task new --node mac-1 --project neohar "Add a CONTRIBUTORS file"` shows `SUBMITTED`, progress lines and the result with the changed files. Stop the server mid-task, start it again: the CLI shows the task completed, with no event lost.

## 2. Questions and answers (M)

**Goal.** An agent can stop and ask; the answer resumes it.

**Adds.** `nh mcp --task` with `ask_question` and `report_progress`; `INPUT_REQUIRED` with `neohar.reason: question`; `tasks.answer` with delivery records and `already_answered`; resume with `--resume`. All three permission profiles. Task retry (`FAILED -> WORKING`).

**Devices.** `pi`, `mac-1`.

**Demo.** A task told to ask which of two names to use asks, waits while the CLI is closed, and continues after `nh task answer`. Kill the node while it waits; after a restart the question is still open and the answer still works.

## 3. The terminal UI (M)

**Goal.** One screen for the swarm, in a terminal, on any device ([D11](../../../decisions/D11-terminal-ui-first.md)).

**Adds.** `nh tui` (ratatui) on `nh-client`: nodes, tasks (by node and state), task detail (progress, question, result, changed files), new task, answer, cancel, retry. Live updates through `subscribe`. The terminal bell and, on macOS, a native notification for a new question or an ended task.

**Devices.** `mac-1`, and the iPhone through an ssh client over the tailnet.

**Demo.** Send a task to `mac-1` from `nh tui`, answer its question from the iPhone through ssh, read the result.

## 4. Codex, a second Mac and recovery (M)

**Goal.** Two nodes and two harnesses, with the recovery of [D09](../../../decisions/D09-sync-and-recovery.md) proven.

**Adds.** The `codex` adapter; `harness: any`; the `usage_limit` state with auto-resume, for both adapters; node restart rules (resume `WORKING` with "continue", or `FAILED: node_restart`); `ListTasks` full resync; the sleep assertion on macOS while a task runs.

**Devices.** `pi`, `mac-1`, `mac-2`.

**Demo.** Recovery tests that run in CI with two nodes on one machine, plus the same by hand on real devices: kill the server; close the lid of `mac-2` with a task queued for it; drop a push on purpose. After each, the replica equals the nodes' logs and every queued task runs once.

## 5. Windows and the Pi as nodes, and backups (M)

**Goal.** All four devices in the swarm.

**Adds.** A native Windows build of `nh`: job objects so `cancel` kills the whole process tree, Windows paths in projects, the Windows sleep request (`SetThreadExecutionState`), a Windows service or start-up task. A Linux arm64 node on `pi` next to the server. Release builds for macOS arm64, Windows x64 and Linux arm64 from CI. A nightly backup of the server's own tables to `mac-1`.

**Devices.** all four.

**Demo.** `nh task new --node win ...` and `--node pi ...` work like on the Macs; `nh nodes` shows four nodes with their harnesses. Restore the server on a fresh SD card from last night's backup and watch the replica rebuild from the nodes.

## 6. Node cards and discovery (M)

**Goal.** Each node says what it is and what it can do; Nikodem and agents can read it.

**Adds.** The full `node.toml` (description, skills, projects, profiles, extra tools); detection of harnesses, tools and hardware; the public and extended cards with the `neohar` extensions; card push and the server registry; `find_nodes` and `get_node_card` MCP tools; a node page in `nh tui`.

**Devices.** all.

**Demo.** Ask an agent on `mac-1` "Which of my machines can build the Unity game, and with which tools?" and get the answer from the cards.

## 7. Delegation and agent messages (L)

**Goal.** Agents work with each other.

**Adds.** `delegate_task`, `ask_node`, `send_message`; `waiting_for_child`; the fast and sure paths of a child result; the inbox of a task; `max_depth`; the parent and children of a task in `nh tui`.

**Devices.** all.

**Demo.** The *Done looks like* of [vision.md](../../../_shared/vision.md), second half: an agent on `mac-1` delegates a sub-task to `pi` and uses its answer, also when `mac-1` sleeps while `pi` works.

## 8. Gemini (M)

**Goal.** The third harness on the Google subscription.

**Adds.** First check the open points of [agent-clis.md](../../../_shared/agent-clis.md): the terms for running `agy` from another program, how `agy` loads MCP servers, and `agy` on Windows and Linux arm64. Then the `gemini` adapter, with the `--json-schema` fallback for questions if MCP does not load.

**Devices.** every device where `agy` runs.

**Demo.** The same task as slice 2 with `--harness gemini`.

## 9. Permission requests (M)

**Goal.** A headless agent that needs a permission asks the person, and no task fails in silence because nobody was at the terminal. Added after the demo of slice 8 on the Mac, where `open -a Steam` was blocked.

**Adds.** The node tool `approve`, which `claude` calls through `--permission-prompt-tool`. The node checks the allow-lists first: the rules of a custom profile (for example a `desktop` profile with `Bash(open -a *)`), the rules of the project, and the rules that a person added with "always allow". Else the task goes to `INPUT_REQUIRED` with the reason `permission`, and the person answers Allow, Always allow or Deny in `nh tui` or with `nh task answer`. The agent waits for the answer for a time; after that it ends its turn, and the answer resumes it. Codex has no way to send its approvals out of `codex exec`, so a Codex agent gets the tool `request_command`: the node asks in the same way and runs the command outside the sandbox.

**Devices.** the Mac.

**Demo.** `nh task new --node mac-1 "open Steam"`: the TUI shows the command, Allow opens Steam. With the `desktop` profile, the same task opens Steam with no question.

## 10. The Mac app (L)

**Goal.** Everything of the terminal UI in a native window ([D10](../../../decisions/D10-native-apps.md)). Started on 2026-12-16, when the terminal UI worked on the Mac ([D11](../../../decisions/D11-terminal-ui-first.md)).

**Adds.** `nh-client` (app-API types and connection) with UniFFI bindings; `apps/apple/` with the shared Swift package and the macOS target ([D10](../../../decisions/D10-native-apps.md)). Screens: nodes, tasks (by node and state), task detail (progress, question, result, changed files), new task, answer, cancel, retry, the card of a node. Native notifications on the Mac from the open app. No change of the app API.

**Devices.** `mac-1` (app), all nodes.

**Demo.** Send a task to `win` from the Mac app, answer its question from a notification, read the result.

## Later: the iPhone app ([D10](../../../decisions/D10-native-apps.md), [D11](../../../decisions/D11-terminal-ui-first.md))

### The iPhone app and push (M)

**Goal.** Control the swarm from the phone, also when the app is closed.

**Adds.** The iOS target of the Swift package; `push.register`; APNs from the server for questions, ended tasks and nodes offline for long with queued work; the iPhone joins the tailnet.

**Devices.** `phone`, `pi`, any node.

**Demo.** The *Done looks like* of [vision.md](../../../_shared/vision.md), first half: from the phone, send a task to `win`, close the app, get the push for its question, answer, later read the result.

## Optional

- Enrollment codes instead of tokens copied by hand ([D07](../../../decisions/D07-auth.md)).
- Edit `node.toml` from an app (the change goes to the node, which owns the card).
- An outside A2A client (another tool) drives a node directly.
- `nh self-update` on every device.
