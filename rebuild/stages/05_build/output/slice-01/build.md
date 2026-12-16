# Slice 1 - one task, end to end: build notes

Status: built, waiting for the demo on the real devices. The plan is [slices.md](../../../04_slices/output/slices.md), section 1.

## What exists now

| Part | Where | What it does |
|---|---|---|
| Clean slate | the root of the repository | The old app, crates, packages, tools, website, tests and their `mise` tasks are gone ([D06](../../../../decisions/D06-repo-strategy.md)). `crates/nh-redact/` stays as it was. The tailnet lookup of `nh-web/src/tailscale.rs` lives on in `crates/nh/src/tailnet.rs`. |
| `nh-a2a` | `crates/nh-a2a/` | The A2A v1.0 objects in proto3 JSON (checked against `specification/a2a.proto`), the `neohar` keys, URNs and error codes, the JSON-RPC envelopes, the app API types. |
| `nh-store` | `crates/nh-store/` | The node store (tasks, events with `seq`, seen message ids) and the server store (nodes, replica, replica log, outbox, repeated requests). A state change and its event are one transaction. |
| `nh-runner` | `crates/nh-runner/` | The `Runner` trait and the `claude` adapter: `claude -p --output-format stream-json --verbose --permission-mode acceptEdits`, the prompt on stdin, the rules in `--append-system-prompt`, its own process group so a cancel kills the tree. Changed files come from `git status` before and after the run. |
| `nh-node` | `crates/nh-node/` | `POST /a2a` (`SendMessage`, `GetTask`, `CancelTask`, `neohar/GetEvents`), the public card, the run of a task with progress at most every 5 s, redaction, the push of every event to the server with back-off. |
| `nh-server` | `crates/nh-server/` | `POST /push/<node-id>`, the catch-up with `neohar/GetEvents`, liveness, the outbox with back-off from 5 s to 5 min, and the app API on `ws://<server>:7700/app` (`hello`, `nodes.list`, `tasks.list`, `tasks.get`, `tasks.create`, `tasks.cancel`, `subscribe`, `changed`). |
| `nh-client` | `crates/nh-client/` | The WebSocket client of the app API. |
| `nh` | `crates/nh/` | `nh server`, `nh node`, `nh nodes`, `nh task new/ls/show/cancel`, `nh token new`. `--follow` reconnects every 2 s when the server goes away. |
| CI | `.github/workflows/ci.yml` | fmt, clippy, cargo-deny and the links of `rebuild/` on Linux; the tests on Linux and macOS. The commits workflow stays. |
| Docs | `AGENTS.md`, `README.md`, `CLAUDE.md`, `CONTRIBUTING.md`, `SECURITY.md` | Written again for the new system. `README.md` has the set-up steps for `pi` and `mac-1`. |

## Proof in CI

`crates/nh/tests/demo.rs` runs the demo on one machine: `nh server`, `nh node` with a fake `claude` and `nh task new`, each a real process on `127.0.0.1`. It kills the server while the task runs, starts it again after the task has ended on the node, and checks that the CLI shows `SUBMITTED`, `WORKING`, the progress line, `COMPLETED`, the result and the changed file. `mise run test` runs 41 tests; all pass.

A run of the real `claude` in the build container stopped at its sign-in, so the adapter learned one more case: a `result` with `subtype: "success"` and `is_error: true` is a failure.

## How to run the demo on the devices

1. Follow "Set up" in [README.md](../../../../../README.md): tokens, `server.toml` on `pi`, `node.toml` and `cli.toml` on `mac-1`.
2. On `pi`: `nh server`. On `mac-1`: `nh node`. `nh nodes` on `mac-1` shows `mac-1 online`.
3. On `mac-1`: `nh task new --node mac-1 --project neohar "Add a CONTRIBUTORS file"`. It shows `SUBMITTED`, `WORKING`, progress lines, then the result with the changed files.
4. Again with a longer task, and stop `nh server` while it shows `WORKING`. The CLI says that it lost the server. Start `nh server` again: the CLI shows the task `COMPLETED` with every line, and `nh task ls` shows it too.

## Where the code differs from the protocol or the architecture

Each change of the wire is also in [protocol.md](../../../03_protocol/output/protocol.md).

| What | Why |
|---|---|
| A new key `neohar.taskId` in the message of a new task: the server chooses the task id. | `tasks.create` must return a `taskId` also when the node sleeps and the message waits in the outbox. |
| The first event of a task carries `neohar.task` (title, prompt, project, harness, profile, origin, time). | A2A events do not carry these facts; without them a replica rebuilt from the nodes has no titles or prompts. |
| `server.toml` has two tokens for each node: `token` (node to server) and `call_token` (server to node). | The protocol named one server token for all nodes, but each node checks its own `token`. Two tokens per link keep each direction separate. |
| The server reads the card of an offline node every 5 s, not 30 s. | With 30 s, a node that starts after the server waits up to 30 s to be seen. |
| A push with a gap gets HTTP 409, then the server pulls. | The node keeps the event unpushed and tries again; by then the pull has stored it. |
| The card needs the bearer token, also the public card. | Section 1: every request carries the token. The card version is a hash of the card, with no time. |
| On start, a node sets tasks in `SUBMITTED` or `WORKING` to `FAILED` with `node_restart`. | The resume with "continue" is slice 4 ([D09](../../../../decisions/D09-sync-and-recovery.md) rule 6 in full). |
| Only the profile `edit-in-folder` runs; the others get `REJECTED` / `bad_profile`. | The slice plan: one profile in slice 1, all three in slice 2. |
| Two more reasons: `no_prompt` (`REJECTED`) and `not_delivered` (the server's row of a task that the node refused). | A task with no text, and a message that the node refused before it made a task. |
| `nodes.card`, `tasks.answer`, `tasks.retry`, `ListTasks`, `GetExtendedAgentCard` and the MCP tools are not built. | They belong to slices 2, 4 and 6. |
| Progress comes only from tool uses ("Using Write (CONTRIBUTORS)"), at most one every 30 s in the adapter and every 5 s in the node. | `report_progress` comes with the MCP server of slice 2. |
| CI runs on Linux and macOS, not on macOS only. | The server runs on Linux (`pi`); the nodes run on macOS. Windows comes with slice 5. |

## Known limits

- When `nh node` stops with Ctrl-C, the harness process of a running task gets a kill, but its children can live on. Windows job objects and a clean stop come with slices 4 and 5.
- The changed files compare `git status` before and after the run, so a file that was already changed before the task and changed again does not show.
- No release builds yet: build `nh` from the source on each device (slice 5 adds them).
