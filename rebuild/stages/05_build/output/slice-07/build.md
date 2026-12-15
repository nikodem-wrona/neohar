# Slice 7 - Delegation and agent messages: build notes

Status: built, waiting for the demo on the real devices. The plan is [slices.md](../../../04_slices/output/slices.md), section 7. Nikodem asked to build on before the checks of the earlier slices.

## What exists now

| Part | Where | What it does |
|---|---|---|
| Wire | `crates/nh-a2a/src/ext.rs`, `app.rs` | The keys `neohar.parentTaskId`, `neohar.kind`, `neohar.from`, `neohar.childTaskId`, `neohar.childState`; the reason `waiting_for_child`; `parentTaskId` and `depth` in the task facts; `parent` and `children` in `tasks.get`. |
| Agent tools | `crates/nh-node/src/local.rs`, `mcp.rs`, `delegate.rs` | `delegate_task`, `ask_node` (read-only, no project) and `send_message`. The node finds the other node with its token in `[peers]` and its URL in the card of the registry. |
| Waiting | `crates/nh-node/src/run.rs` | A turn that ends with a child that has no result puts the task in `INPUT_REQUIRED` / `waiting_for_child`. A result that came during the turn resumes the task at the end of the turn. |
| Fast path | `crates/nh-node/src/delegate.rs` (`forward`, `push`) | The node of the child sends each event of the child to `/push` of the parent's node, once and in order, with a token per child. |
| Sure path | `crates/nh-server/src/sync.rs` (`queue_child_results`), `ServerStore::child_results_due` | After a state change, the server puts the result of a child that ended in its outbox for the parent that waits for it. One `messageId` per child, so the parent acts once. |
| Inbox | `crates/nh-store/src/node/delegation.rs` | The node keeps the agent messages of a task and adds the unread ones to the prompt of its next resume. |
| Stores | the same file, `crates/nh-store/src/server.rs` | Node tables `children`, `inbox`, `push_configs`; the server column `tasks.parent` (added to an old database at start). |
| CLI and TUI | `crates/nh/src/cli.rs`, `crates/nh/src/tui/ui.rs` | `nh task show` and the task page of `nh tui` show "delegated by" and the delegated tasks with their states. |

## Proof in CI

- `crates/nh/tests/delegation.rs`: `mac-1` and `pi`. An agent on `mac-1` delegates to `pi`; the child sends a message to the parent and ends with `pong`; the parent resumes with the result and the message. In a second run `mac-1` stops while the child works; when `mac-1` starts again, the result comes through the outbox of the server and the parent completes.
- `crates/nh-store`: the node tables, and `child_results_due` when the child ends before or after the parent waits.
- `crates/nh/src/tui/ui.rs`: the parent and the children on the task page.

## How to run the demo on the devices

1. In the `node.toml` of `mac-1`, add `[peers] pi = "<the token of pi>"`; in the `node.toml` of `pi`, add `[peers] mac-1 = "<the token of mac-1>"`. Restart both nodes.
2. `nh task new --node mac-1 --project neohar "Ask pi to list the largest files in its home folder with ask_node, then tell me the top three"`. `nh tui` shows the parent `INPUT_REQUIRED` (waiting_for_child) and the child on `pi`; then the parent completes with the answer.
3. Again with a longer sub-task (`delegate_task` to a project on `pi`), and close the lid of `mac-1` while `pi` works. Open it after the child ended: the parent resumes and completes.

## Where the code differs from the plan or the architecture

| What | Why |
|---|---|
| The fast path sends an event to the parent only after the server took it. | One loop pushes the log in order; a second queue would need its own cursor. When the server is down, the sure path is down too, so nothing is lost. |
| The status `waiting_for_child` names only the newest child. | A task can delegate more than once in a turn; each result resumes it, and the task waits again while a child has no result. |
| `delegate_task` fails at once when the other node does not answer. | The agent can choose another node or wait; the server's outbox is for messages from apps. |

## Known limits

- A cancel of a parent does not cancel its children.
- `ask_node` runs in the home folder of the other node, with read access to every project of that node.
