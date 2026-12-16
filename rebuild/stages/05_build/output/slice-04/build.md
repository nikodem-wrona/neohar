# Slice 4 - Codex, a second Mac and recovery: build notes

Status: built, waiting for the demo on the real devices. The plan is [slices.md](../../../04_slices/output/slices.md), section 4. Nikodem asked to build on before the checks of the earlier slices.

## What exists now

| Part | Where | What it does |
|---|---|---|
| `codex` adapter | `crates/nh-runner/src/codex.rs` | `codex exec --json --skip-git-repo-check --cd <folder> --sandbox <profile> -c approval_policy="never"`, the node tools as `-c mcp_servers.neohar.*`, the prompt on stdin, `resume <id>` for a resume. It reads the `ThreadEvent`s of the Codex SDK: `thread.started` (session), `item.*` (progress from commands and file changes), `turn.completed`, `turn.failed`, `error`. The rules go before the first prompt. |
| Shared process code | `crates/nh-runner/src/process.rs` | One loop for both adapters: start in its own process group, prompt on stdin, lines from stdout, kill the tree on cancel, `--version`. |
| Usage limit | `nh-runner` (`Outcome::UsageLimit`), `crates/nh-node/src/run.rs` | `claude`: a `rate_limit_event` with `status: "rejected"` and its `resetsAt`, or an error result that says "limit". `codex`: an error that says "usage limit", "rate limit" or "quota". The task stays `WORKING` with `usage_limit` and `neohar.until`; the node resumes the session with "continue" at that time (30 min when the harness gives no time, at most 24 h). |
| `harness: any` | `crates/nh-node/src/lib.rs` | The first installed harness of `claude`, `codex` that is not at its limit. |
| Node restart (D09 rule 6) | `run::recover` | `SUBMITTED` starts; `WORKING` resumes its session with "The node of this task restarted while you worked. Continue the task where you stopped.", or goes to `FAILED` / `node_restart` with no session; a `usage_limit` waits for its time; `INPUT_REQUIRED` stays. |
| Full resync | `rpc.rs` (`ListTasks`), `crates/nh-server/src/sync.rs` (`resync`) | The node trims pushed events beyond `log_keep`. A server whose cursor is older than the log gets `cursor_too_old` with `lastSeq`, reads every task with `ListTasks`, and pulls on from `lastSeq`. |
| Sleep assertion | `Inner::update_awake` | On macOS, `caffeinate -i -w <node pid>` while one or more tasks run. |
| Clients | `nh task new --harness`, `nh tui` | `claude`, `codex` or `any`. |

## Proof in CI

- `crates/nh/tests/recovery.rs`: a server and two nodes, each a real `nh` process. (1) `mac-2` is down; a task for it is queued, runs when `mac-2` starts, and runs once. (2) `mac-1` is killed while a task runs; after the restart the task resumes with `--resume` and the restart prompt and completes. (3) The server loses its data while both nodes keep one event in their logs (`log_keep = 1`); after a restart, `nh task ls` shows both tasks `COMPLETED` again, from a full resync.
- `crates/nh-node/src/tests.rs`: a usage limit of 2 s, then the resume; a fake `codex` that completes a task; `any` that takes `claude`, then `codex` while `claude` is at its limit; `ListTasks` in pages.
- `crates/nh-runner`: the parsers of both adapters, the usage limits, the args of `codex`.
- `mise run test` runs 59 tests; all pass.

## How to run the demo on the devices

1. Install Codex on `mac-2` and sign in with ChatGPT. Add `mac-2` to `server.toml` with its own tokens, write its `node.toml`, start `nh node` on `mac-1` and `mac-2`. `nh nodes` shows both, with their harnesses.
2. `nh task new --node mac-2 --project neohar --harness codex "Add a CONTRIBUTORS file"`: it completes with Codex.
3. Close the lid of `mac-2`. Send a task to it with `--detach`: it shows `QUEUED`. Open the lid: the task runs once.
4. Start a long task on `mac-1`, stop `nh node` with Ctrl-C while it shows `WORKING`, and start it again: the task resumes and completes.
5. Stop `nh server`, move its data folder away, start it again: `nh task ls` shows every task again.
6. `nh task ls` and the TUI show the same tasks as `nh task show` on each node, and no task ran twice.

## Where the code differs from the protocol or the architecture

Each change of the wire is also in [protocol.md](../../../03_protocol/output/protocol.md).

| What | Why |
|---|---|
| `cursor_too_old` carries `data: {firstSeq, lastSeq}`. | The server needs the cursor to go on from after a full resync. |
| `ListTasks` pages by task id; `statusTimestampAfter` is not used. | A full resync reads everything; a filter by time gives nothing more. |
| `log_keep` in `node.toml` (default 100000). | The protocol says that a log can lose old events, but not when. |
| A usage limit with no time waits 30 min; the longest wait is 24 h. | Codex gives no reset time in its JSON events. |
| The Codex rules go before the first prompt, and the tools come through `-c` settings. | `codex exec` has no system prompt flag and no MCP config flag. |
| The sleep assertion is `caffeinate -i`, not `-s`. | `-s` works only on AC power. A closed lid on battery still sleeps the Mac; the outbox covers that. |

## Known limits

- The usage-limit texts of Claude Code and Codex are matched by words ("limit", "quota"). A new text from a harness can make a limit look like a plain failure; `nh task retry` then runs it again.
- A task that changes while a full resync runs can show one history line twice.
- The sleep assertion is for macOS; Windows comes with slice 5.
