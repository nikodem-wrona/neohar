# Slice 2 - questions and answers: build notes

Status: built, waiting for the demo on the real devices. The plan is [slices.md](../../../04_slices/output/slices.md), section 2.

The check of slice 1 is still `pending`. Nikodem asked to build all the slices one after another without a stop, so this slice starts before that `pass`. The demos of the devices stay for Nikodem.

## What exists now

| Part | Where | What it does |
|---|---|---|
| `nh mcp --task <id>` | `crates/nh-node/src/mcp.rs`, `crates/nh/src/main.rs` | The MCP server (stdio) that each `claude` run gets in `--mcp-config`, with the tools `report_progress` and `ask_question`. It sends each call to the local listener of its node. |
| Local listener | `crates/nh-node/src/local.rs` | `POST /local/<taskId>` on `127.0.0.1`, with a token for each task. `report_progress` makes a progress event (at most one in 5 s). `ask_question` redacts the question, stores it and sets `INPUT_REQUIRED` / `question` in one transaction. |
| Questions in the store | `crates/nh-store/src/node.rs`, `server.rs` | The node keeps each question and its one answer. The server keeps a delivery record for each answer (`queued`, `delivered`, `already_answered`, `failed`). |
| Answers | `crates/nh-node/src/rpc.rs`, `crates/nh-server/src/sync.rs`, `app.rs` | `tasks.answer` on the app API. The node stores the answer and resumes the session with `--resume`. A second answer gets `neohar.already_answered`. An answer that comes while the turn still runs gets `neohar.busy`, and the outbox sends it again. |
| Retry | the same files | `tasks.retry` and `nh task retry`: a `FAILED` task runs again, in its session when it has one (`continue` or the given text), else with its first prompt. |
| Profiles | `crates/nh-runner/src/claude.rs`, `crates/nh-node/src/rpc.rs` | All three profiles run. `read-only` uses `--permission-mode dontAsk` with `Read`, `Grep`, `Glob` and the node tools only, and needs no project. `full` uses `auto`. A node allows `edit-in-folder` only until `[profiles] allowed` says more. |
| CLI | `crates/nh/src/cli.rs` | `nh task answer` (a number picks an option), `nh task retry`. A followed task shows the question, its options and the command that answers it. |

## Proof in CI

`crates/nh/tests/questions.rs` runs the demo on one machine with real `nh` processes and a fake `claude` in Python. The fake starts `nh mcp` from `--mcp-config`, lists the tools, reports progress and asks "Which color?" with two options. The test kills the node while the task waits, starts it again, answers `2` with `nh task answer`, and checks that the resumed run writes `blue` to a file and the CLI shows `COMPLETED`. A second answer from the CLI fails, and an app that answers the old question gets `already_answered`. `crates/nh-node/src/tests.rs` checks a retry in the session and the refusal of a retry of a task that has not failed. `mise run test` runs 44 tests; all pass.

## How to run the demo on the devices

1. Update `nh` on `pi` and `mac-1`. Start `nh server` on `pi` and `nh node` on `mac-1`.
2. On `mac-1`: `nh task new --node mac-1 --project neohar "Add a CONTRIBUTORS file. Ask me first which of two names to put in it: Nikodem or Niko."`. The CLI shows `INPUT_REQUIRED`, the question, the options and `Answer with: ...`.
3. Close the CLI with Ctrl-C. Stop `nh node` and start it again. `nh task show <ref>` still shows the question.
4. `nh task answer <ref> 2`. `nh task show <ref> --follow` shows `WORKING`, then `COMPLETED` with the file.
5. `nh task answer <ref> 1` now says that the task has no open question.

## Where the code differs from the protocol or the architecture

Each change of the wire is also in [protocol.md](../../../03_protocol/output/protocol.md).

| What | Why |
|---|---|
| The "local socket" of `nh mcp` is an HTTP listener on `127.0.0.1` with a random port and a token for each task (`NEOHAR_LOCAL_URL`, `NEOHAR_TASK_TOKEN`). | One code path on macOS, Linux and Windows. The token lets a tool act on its own task only. |
| A new error `neohar.busy` (-32054). | The agent calls `ask_question`, then ends its turn. An answer can come before the turn ends; the node waits 30 s, then asks the server to try again. |
| `tasks.get` returns the open question. | The CLI needs the `questionId` to answer. |
| A `Done` from the harness after a question leaves the task in `INPUT_REQUIRED`. | The agent ends its turn after the question, which `claude` reports as a success. |

## Known limits

- The question tool works only with `claude`; Codex and Gemini come with slices 4 and 8.
- A tool token lives in memory: a harness that outlives a restart of its node cannot call the tools. Slice 4 resumes such tasks.
