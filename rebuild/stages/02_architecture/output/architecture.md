# Architecture - the neohar agent swarm

Status: draft for Nikodem's review (stage 02). Decisions are linked, not restated; `D` numbers point into [decisions/](../../../decisions/_index.md).

## Picture

```mermaid
flowchart LR
  subgraph tailnet["Tailscale tailnet (D01)"]
    subgraph pi["pi: Raspberry Pi"]
      S["nh server<br/>registry, replica, outbox, push"]
      NP["nh node"]
    end
    N1["mac-1: nh node"]
    N2["mac-2: nh node"]
    NW["win: nh node (native)"]
    MA["nh tui on any device<br/>(native apps later)"]
  end
  IP["iPhone: ssh to nh tui<br/>Tailscale on"]

  S -- "A2A calls" --> NP & N1 & N2 & NW
  NP & N1 & N2 & NW -- "A2A push: events with seq" --> S
  N1 -- "A2A delegation" --> NW
  MA -- "app API (WebSocket)" --> S
  IP -- "ssh" --> MA
```

## Components

**One binary, `nh`, in three roles.** `nh server`, `nh node` and `nh` as a CLI share one Rust build for macOS (arm64), Windows (x64) and Linux (arm64). One binary keeps install and update the same on every device. The Pi runs both `nh server` and `nh node`.

**Server (`nh server`, on `pi`, [D02](../../../decisions/D02-server-host.md)).** Axum on the tailnet address only. It owns the registry of nodes and their Agent Cards, the replica of every task, the outbox for offline nodes, the delivery record of each answer, the app tokens and the APNs device tokens ([D09](../../../decisions/D09-sync-and-recovery.md) rule 1). It is an A2A client of every node and the push-notification target of every task ([D08](../../../decisions/D08-a2a.md)). It serves the apps through the app API (below). It never runs an agent.

**Node (`nh node`, on every device).** An A2A server on the device's tailnet address. It publishes an Agent Card that says what the node is and what it can do (see [Node cards and discovery](#node-cards-and-discovery)). It owns its tasks: it stores them in a local SQLite log, runs them through the runner, and pushes every event to the server. It gives each agent an MCP server with `ask_question`, `report_progress`, `send_message`, `delegate_task`, `find_nodes`, `get_node_card`, `ask_node` ([D05](../../../decisions/D05-runner-abstraction.md)). Before any text leaves the device, the node redacts secrets.

**Runner (inside the node).** One Rust trait, three adapters that run the CLIs as child processes ([D05](../../../decisions/D05-runner-abstraction.md), facts in [agent-clis.md](../../../_shared/agent-clis.md)):
- `claude`: `claude -p --output-format stream-json --resume <id> --mcp-config <node tools> --permission-mode <from profile>`.
- `codex`: `codex exec --json` / `codex exec resume <id>` with `--sandbox <from profile>` and the node's MCP tools in its config.
- `gemini`: the Antigravity CLI, `agy -p --output-format stream-json --conversation <id> --mode <from profile>`, on the Google subscription. If `agy` cannot load the node's MCP tools, the adapter uses `--json-schema` so each turn ends as `done` or `question`; delegation and messages then are not open to Gemini agents until MCP works.
The adapter maps the CLI's JSON events to `progress`, `question` (from the `ask_question` tool), `done` (final message, changed files, usage) and `failed`.

**Terminal UI first ([D11](../../../decisions/D11-terminal-ui-first.md)).** `nh tui` (Rust, ratatui) is the first control surface: the same screens as below, in a terminal, on any device; on the iPhone through ssh over the tailnet. It rings the bell and, on macOS, shows a native notification when a question comes. The native apps come after a working product.

**Apps later (SwiftUI, [D10](../../../decisions/D10-native-apps.md)).** One Swift package for macOS and iOS. A Rust crate `nh-client` (exposed with UniFFI) holds the app API types and the connection, so the protocol has one home. The apps talk only to the server, never to a node. Screens: nodes (online, busy, harnesses), tasks (by node and by state), a task (progress, questions, result, children), new task, answer.

**App API.** Not A2A: the apps need lists, subscriptions and the replica, which A2A does not have. JSON-RPC over one WebSocket to the server, with `subscribe` for live changes. Creating a task in an app becomes an A2A `SendMessage` from the server to the node.

## Node cards and discovery

Each node describes itself in an A2A Agent Card, so agents on other nodes can pick where to delegate and whom to ask.

**What a card holds.**

| Part | A2A field | Source | Example |
|---|---|---|---|
| name and description | `name`, `description` | Nikodem, by hand | "win: Windows PC with an RTX GPU. Unity and game builds, Windows-only tools." |
| skills: the kinds of tasks the node is good at | `skills[]`: `id`, `name`, `description`, `tags`, `examples` | Nikodem, by hand | `unity-build`: "Build and test the Unity projects", tags `unity, gpu, windows` |
| projects: the folders a task may run in, each with a line of what it is | extension `neohar/projects` | Nikodem, by hand (also the allowlist) | `C:\dev\game`: "the Unity game" |
| harnesses | extension `neohar/harnesses` | detected | `claude 2.x signed in`, `codex`, `agy` |
| tools on the device | extension `neohar/tools` | detected from a probe list (`git`, `docker`, `node`, `bun`, `cargo`, `python`, `xcodebuild`, `unity`, `gh`, ...) plus extra names Nikodem adds | `docker 27.1`, `xcodebuild 17` |
| hardware and OS | extension `neohar/device` | detected | `windows x64, 32 GB, RTX 4080` |
| permission profiles | extension `neohar/profiles` | Nikodem, by hand | `read-only`, `edit-in-folder`, `full` |
| live status | not in the card: from the server's registry | the server | online, busy with 2 tasks |

The public card holds name, description, skills and harnesses. Project paths and tool details are in the extended card (`GetExtendedAgentCard`), which needs the bearer token ([D07](../../../decisions/D07-auth.md)).

**Who edits it.** Both, with one writer per part. Nikodem writes `node.toml` on each device: description, skills, projects, profiles, extra tools. The node detects harnesses, tools and hardware at start, when `node.toml` changes, and every hour, then merges both into the card. A hand-written line always wins over a detected one. The node owns its card (the single-writer rule of [D09](../../../decisions/D09-sync-and-recovery.md)); later an app can edit `node.toml` by sending the change to the node, never by writing the card on the server.

**How it spreads.** Each new card version gets a hash and goes to the server with a push. The server keeps the latest card of every node in its registry, with the live status, and sends changes to the apps. An offline node's last card stays in the registry, marked offline.

**How an agent uses it.** Through the node's MCP tools, which ask the server's registry (and fall back to a local copy when the server is down):
- `find_nodes(need)`: the cards of all nodes, short form, with online status. The cards are small, so the agent reads them all and chooses; no ranking in code. An optional `tags` filter narrows the list.
- `get_node_card(node)`: one full card, with projects and tools.
- `delegate_task(node, prompt, project?)`: give the node work ([Flows](#flows)).
- `ask_node(node, question)`: a short, read-only task on that node that answers a question about what the node knows or has ("Which Unity version is the game on?"). It runs with the `read-only` profile and returns the answer as its result.

## Crate layout (replaces the old tree, [D06](../../../decisions/D06-repo-strategy.md))

| Crate | Job | Async |
|---|---|---|
| `nh-a2a` | A2A v1.0 types from `a2a.proto` and our extensions (event cursor, question) as serde types; JSON-RPC envelopes | no |
| `nh-store` | SQLite: state tables plus event log in one transaction, cursors, outbox; used by node and server | no |
| `nh-runner` | the runner trait and the `claude` and `codex` adapters | yes |
| `nh-node` | A2A server, task lifecycle, MCP tool server, push to the server, recovery on start | yes |
| `nh-server` | registry, replica sync, outbox, app API, APNs | yes |
| `nh-client` | app API types and client, used by the CLI and `nh tui`; UniFFI bindings for Swift later | yes |
| `nh-redact` | secret redaction (kept from the old code) | no |
| `nh` | the binary: `server`, `node`, `tui`, CLI commands | yes |
| `apps/apple/` | later: the SwiftUI package and the Mac and iPhone targets | - |

## State

**On each node** (single writer, [D09](../../../decisions/D09-sync-and-recovery.md)):

| Table | Holds |
|---|---|
| `tasks` | `task_id`, `context_id`, A2A state, harness, folder, permission profile, harness `session_id`, `parent_task_id`, `origin` (app, node, server), depth, timestamps |
| `events` | `seq` (per node, no gaps), `task_id`, A2A status or artifact event, `pushed` flag |
| `questions` | `question_id`, `task_id`, text, options, answer, answered at |
| `seen_messages` | `message_id` of every incoming `SendMessage`, for dedup |
| `push_targets` | where to push events for each task (always the server) |

**On the server:**

| Table | Holds |
|---|---|
| `nodes` | node id, A2A URL, latest Agent Card and its hash, token, `last_seq`, last seen, online, running tasks |
| `tasks` | the replica: the latest state of every task on every node |
| `events` | the replica log, for the apps' history views |
| `outbox` | `message_id`, target node, A2A request, attempts, next try, state |
| `answers` | delivery record of each answer: `queued`, `delivered`, `failed` |
| `clients` | app tokens and APNs device tokens |

Only the server's own tables need a backup (nightly copy of the SQLite file to `mac-1`); the replica is rebuilt from the nodes ([D09](../../../decisions/D09-sync-and-recovery.md) rule 7).

## Flows

**A task.** (1) Nikodem picks `win` and a project in `nh tui` and writes the prompt. (2) The server writes an outbox row and sends A2A `SendMessage` to `win` with a new `message_id` and itself as push target. (3) `win` checks the folder against its allowlist, writes the task as `SUBMITTED`, answers with the task, starts the runner, sets `WORKING`. (4) Each progress event goes to the log and to the server as a push with its `seq`; the server updates the replica and the apps' subscriptions. (5) At the end the node writes the result as an artifact (summary, changed files) and sets `COMPLETED`; the server tells every open client (and, with the native apps, sends an APNs notification).

**A question** ([D05](../../../decisions/D05-runner-abstraction.md)). The agent calls `ask_question`; the node sets `INPUT_REQUIRED` and the agent ends its turn. The push reaches the server, which notifies both apps. Nikodem answers in either app; the server records the answer as `queued` and sends `SendMessage(task_id, answer)`; the node resumes the harness session and sets `WORKING`; the server marks the answer `delivered`. An answer from the second app for the same question gets "already answered".

**A delegation.** The agent on `mac-1` calls `delegate_task(node: "pi", prompt)`. The `mac-1` node sends A2A `SendMessage` to `pi` with `parent_task_id`, depth + 1 and the server as push target. The parent task waits like a question (`INPUT_REQUIRED` with reason `waiting_for_child`) so no process stays open. When the child completes, `mac-1` gets the result as a push from `pi` and resumes the parent with it. If `pi` is offline, `mac-1` hands the message to the server's outbox.

**A message between agents.** `send_message(task_id, text)` becomes A2A `SendMessage` to the node that owns that task. The receiving node adds it to the task's inbox; the agent reads it with the next resume. A message never interrupts a running turn.

## Ownership and sync

The rules are [D09](../../../decisions/D09-sync-and-recovery.md). In short: the node that runs a task is its only writer; every change is an event with a per-node `seq`; the server applies pushes in order and pulls `events after seq` on a gap, on reconnect and on its own start; every `SendMessage` carries a `message_id` and is applied once.

## Failure modes

| Failure | What happens | Recovery |
|---|---|---|
| Node asleep (MacBook lid closed) | the server's calls fail; the node shows offline | outbox retries with back-off; on wake the node's next push or the server's probe triggers catch-up. While a task runs, the node holds a sleep assertion (macOS power assertion, Windows `SetThreadExecutionState`) so an idle MacBook on power does not sleep mid-task |
| Node restart or crash | running harness processes die | on start the node reads its log: `WORKING` tasks resume their session with "continue", or go to `FAILED` with the reason; `INPUT_REQUIRED` stays |
| Server down or Pi lost | apps cannot connect; nodes keep working and keep events with `pushed = false` | on start the server pulls from every node after its `last_seq`; a new Pi restores the server tables from backup and rebuilds the replica |
| Push lost | the server's replica misses an event | the next event shows a gap in `seq`, the server pulls the missing range |
| Harness crash | the adapter sees a non-zero exit or an error event | the task goes to `FAILED` with the error; a "retry" in the app sends a new message that resumes the session |
| Subscription usage limit | the harness reports a rate or usage limit | the task stays `WORKING` with the status "limited until <time>"; the node resumes the session after that time, or tries the other harness only if the task allows it |
| Question never answered | the task stays `INPUT_REQUIRED` | no timeout by default; the app shows its age; Nikodem can cancel |
| Delegation loop | tasks create tasks without end | a depth limit (default 2), checked by the node before `delegate_task`. No spending limit: the harnesses run on subscriptions ([vision.md](../../../_shared/vision.md)) |
| Two apps answer the same question | two `SendMessage` calls | the first one wins on the node; the second gets "already answered" |
| Windows paths and processes | other path rules; child processes outlive a kill | the runner uses a Windows job object so `cancel` kills the whole tree; folders are stored as native paths |

## Security

The tailnet is the outer wall ([D01](../../../decisions/D01-networking.md)). Every A2A call and app connection carries a bearer token set by hand at first ([D07](../../../decisions/D07-auth.md)). Each node only runs tasks in its allowlisted folders and with a permission profile from its card. Progress, questions and results pass through `nh-redact` on the node.

## Reuse ([reuse.md](../../../_shared/reuse.md))

| Old part | Becomes |
|---|---|
| `crates/nh-store/` outbox and cursor patterns | rewritten into the new `nh-store` (the schema is all new) |
| `crates/nh-redact/` | kept as is |
| `crates/nh-web/src/tailscale.rs` | the server's and node's tailnet address lookup |
| `crates/nh-web/src/push/` retry and allowlist logic | the APNs sender's retries |
| `crates/nh-core/src/interaction/` delivery records | the `answers` table and its states |
| `crates/nh-agents/` version checks | the runner's harness detection for the Agent Card (`claude`, `codex`, `agy`) |

Everything else is deleted in slice 1.

## Open points for stage 03

- The exact URIs and payloads of the two A2A extensions (event cursor, question).
- Whether the app API reuses JSON-RPC envelopes from `nh-a2a`.
- The MCP transport between the node and each agent (stdio subprocess or local HTTP).
- The URIs and schemas of the card extensions (`neohar/projects`, `neohar/harnesses`, `neohar/tools`, `neohar/device`, `neohar/profiles`) and the format of `node.toml`.
- How `agy` loads MCP servers, and whether `agy` runs natively on Windows and Linux arm64 ([agent-clis.md](../../../_shared/agent-clis.md)).
