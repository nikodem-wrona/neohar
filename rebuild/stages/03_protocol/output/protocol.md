# Protocol - the wire of the neohar agent swarm

Status: draft (stage 03). Built on the approved [architecture](../../02_architecture/output/architecture.md). A2A names and fields follow A2A v1.0 (`specification/a2a.proto` in the a2aproject/A2A repository, read 2026-12-15). Only the `neohar` extensions are ours. CLI facts: [agent-clis.md](../../../_shared/agent-clis.md) (checked 2026-12-14).

## 1. Conventions

- JSON everywhere, with the proto3 JSON names of A2A (`taskId`, `contextId`, `messageId`). Ids are UUIDv7 strings. Times are RFC 3339 in UTC.
- Every connection is plain HTTP on a tailnet address; WireGuard encrypts it ([D01](../../../decisions/D01-networking.md)). Nothing listens outside the tailnet.
- Every request carries `Authorization: Bearer <token>` ([D07](../../../decisions/D07-auth.md)). A missing or wrong token gets HTTP 401 and nothing else.
- Our extensions use URNs: `urn:neohar:ext:<name>:v1`. A field we add to an A2A object goes in its `metadata` under a `neohar.` key.

## 2. Connections

| From | To | Endpoint | Protocol |
|---|---|---|---|
| server, node | node | `http://<node>:7710/a2a` | A2A JSON-RPC 2.0 |
| anyone | node | `http://<node>:7710/.well-known/agent-card.json` | A2A public card (GET) |
| node | server | `http://pi:7700/push/<node-id>` | A2A push notification (POST of a `StreamResponse`): every event of every task |
| node | node | `http://<node>:7710/push` | A2A push notification: the events of a child task to the parent's node |
| node | server | `http://pi:7700/registry` | JSON-RPC 2.0: the card registry for agents (section 9) |
| app | server | `ws://pi:7700/app` | JSON-RPC 2.0 over one WebSocket (section 11) |
| agent | its node | stdio of `nh mcp --task <taskId>` | MCP (section 9) |

`<node>` is the tailnet name of the device (`pi`, `mac-1`, `mac-2`, `win`). The Pi runs the server on 7700 and its node on 7710.

### Tokens (manual at first)

| File | Holds |
|---|---|
| `server.toml` on `pi` | for each node: its URL, the token it sends to the server (`token`) and the token the server sends to it (`call_token`, the node's own `token`); one token per app |
| `node.toml` on each device | the node's id, its token (which the server and other nodes send to it), the server's URL and token, and the tokens of the other nodes it may call |

Nikodem makes the tokens (`nh token new`) and copies them by hand. The server rejects a push whose `<node-id>` does not match the token.

## 3. The node card

The node builds its card from `node.toml` and from detection ([architecture](../../02_architecture/output/architecture.md), "Node cards and discovery"). The public card:

```json
{
  "name": "win",
  "description": "Windows PC with an RTX GPU. Unity and game builds, Windows-only tools.",
  "version": "2026-12-15T10:02:11Z#a1b2c3",
  "supportedInterfaces": [{"url": "http://win:7710/a2a", "protocolBinding": "JSONRPC", "protocolVersion": "1.0"}],
  "capabilities": {
    "streaming": false,
    "pushNotifications": true,
    "extendedAgentCard": true,
    "extensions": [
      {"uri": "urn:neohar:ext:events:v1", "required": false},
      {"uri": "urn:neohar:ext:question:v1", "required": false},
      {"uri": "urn:neohar:ext:task:v1", "required": true},
      {"uri": "urn:neohar:ext:harnesses:v1", "params": {"harnesses": [
        {"id": "claude", "version": "2.1.310", "signedIn": true},
        {"id": "codex", "version": "0.99.0", "signedIn": true},
        {"id": "gemini", "cli": "agy", "version": "1.6.0", "mcp": false}
      ]}}
    ]
  },
  "securitySchemes": {"bearer": {"httpAuthSecurityScheme": {"scheme": "Bearer"}}},
  "securityRequirements": [{"schemes": {"bearer": {}}}],
  "defaultInputModes": ["text/plain"],
  "defaultOutputModes": ["text/plain", "application/json"],
  "skills": [
    {"id": "unity-build", "name": "Unity builds", "description": "Build and test the Unity projects.",
     "tags": ["unity", "gpu", "windows"], "examples": ["Build the game for Windows and run the play-mode tests"]}
  ]
}
```

`version` is a hash of the extended card (16 hex digits). The public card and the extended card carry the same `version`, so a reader of the public card knows when the extended card changed; the server stores a card only when the hash changes. The extended card (`GetExtendedAgentCard`, token needed) adds these extensions to `capabilities.extensions`:

| URI | `params` |
|---|---|
| `urn:neohar:ext:projects:v1` | `projects: [{id, path, description}]`. The allowlist: a task runs only in one of these paths. |
| `urn:neohar:ext:tools:v1` | `tools: [{name, version?}]`, detected plus the extra names of `node.toml`. An extra name that does not print a version has no `version`. |
| `urn:neohar:ext:device:v1` | `{os, arch, cpu?, cpus, memoryGb?, gpu?}`. `os` and `arch` are the names of Rust (`macos`, `windows`, `linux`; `aarch64`, `x86_64`). |

**Detection** (slice 6). At start and then every hour, the node runs `--version` (or `version`, `-version`) of the tools that it knows: git, gh, python3, node, bun, deno, cargo, go, java, dotnet, swift, docker, ffmpeg, and of each extra name. It reads the hardware from `/proc` and `nvidia-smi` (Linux), `sysctl` and `system_profiler` (macOS) or `Get-CimInstance` (Windows).
| `urn:neohar:ext:profiles:v1` | `profiles: ["read-only", "edit-in-folder", "full", "desktop"]`, `custom: [{id, base, description, allow}]` (slice 9: the custom profiles of the node and their permission rules) |

### `node.toml`

```toml
id = "win"
description = "Windows PC with an RTX GPU. Unity and game builds, Windows-only tools."
listen = "win:7710"
token = "nh_..."                      # what callers send to this node

[server]
url = "http://pi:7700"
token = "nh_..."                      # what this node sends to the server

[peers]                               # tokens for node-to-node delegation
pi = "nh_..."
mac-1 = "nh_..."

[[skills]]
id = "unity-build"
name = "Unity builds"
description = "Build and test the Unity projects."
tags = ["unity", "gpu", "windows"]
examples = ["Build the game for Windows and run the play-mode tests"]

[[projects]]
id = "game"
path = 'C:\dev\game'
description = "The Unity game"
allow = ["Bash(dotnet *)"]            # slice 9: rules for every task in this project

[tools]
extra = ["unity"]

[profiles]
default = "edit-in-folder"
allowed = ["read-only", "edit-in-folder", "full", "desktop"]

[[profiles.custom]]                   # slice 9: a built-in profile plus permission rules
id = "desktop"
base = "edit-in-folder"               # edit-in-folder or full
description = "Open apps on the desktop"
allow = ["Bash(open -a *)"]

[permissions]
wait_secs = 600                       # how long an agent waits for an answer, then ends its turn

[delegation]
max_depth = 2

[harnesses]                           # where the CLIs are; default: the name on the PATH
claude = "claude"
codex = "codex"

log_keep = 100000                     # pushed events that the log keeps (top level, before [server])
```

## 4. Tasks

### What a new task carries (`urn:neohar:ext:task:v1`)

A task starts with `SendMessage` whose `message` has no `taskId`. The node reads these keys from `message.metadata`:

| Key | Type | Required | Meaning |
|---|---|---|---|
| `neohar.harness` | `"claude" \| "codex" \| "gemini" \| "any"` | yes | `any`: the node picks a signed-in harness |
| `neohar.project` | string | no | a project id from the node's card. With no project (or an empty one), a task gets the node's default project: `default_project` in `node.toml`, or the only project of the node. A `read-only` task with no project gets no default and may read every project path. With no project and no default, the node rejects the task with `bad_project` |
| `neohar.profile` | string | no | a permission profile; default from `node.toml` |
| `neohar.origin` | `{kind: "app" \| "node", id}` | yes | who asked: an app id or `<node>/<taskId>` |
| `neohar.parentTaskId` | string | no | for a delegation: `<node>/<taskId>` of the parent |
| `neohar.depth` | int | no | 0 for a task from an app; the parent's depth + 1 for a delegation |
| `neohar.title` | string | no | a short title for the apps; else the node makes one from the prompt |
| `neohar.taskId` | string | no | the task id that the caller chose (the server sets it, so `tasks.create` can return the id while the message waits in the outbox); the node uses it when it is free, else it makes one |

The text parts of the message are the prompt. The node pushes every event to the server anyway (section 8), so a task from the server has no `configuration.taskPushNotificationConfig`. A delegation names the parent's node there: `{url: "http://<parent-node>:7710/push", token: <random per task>}`. `configuration.returnImmediately` is `true`: the node answers with the `Task` in `SUBMITTED` at once and runs it in the background.

The node rejects the task (state `REJECTED`, reason in `status.message`) when the project is not in its card, the harness is not signed in, the profile is not allowed, or `depth` is more than `max_depth`.

### States

| A2A state | `neohar.reason` in `status.message.metadata` | Meaning |
|---|---|---|
| `TASK_STATE_SUBMITTED` | - | accepted, not started |
| `TASK_STATE_WORKING` | - | the harness runs a turn |
| `TASK_STATE_WORKING` | `usage_limit` (+ `neohar.until`) | the subscription is at its limit; the node resumes after `until` |
| `TASK_STATE_INPUT_REQUIRED` | `question` | an agent question waits for a person ([D05](../../../decisions/D05-runner-abstraction.md)) |
| `TASK_STATE_INPUT_REQUIRED` | `waiting_for_child` (+ `neohar.childTaskId`) | a delegation is running; no answer from a person is expected |
| `TASK_STATE_INPUT_REQUIRED` | `permission` | the agent asks for a permission (slice 9, section 6) |
| `TASK_STATE_COMPLETED` | - | done; the result artifact exists |
| `TASK_STATE_FAILED` | `harness_error`, `node_restart`, `no_session` | ended with an error |
| `TASK_STATE_CANCELED` | - | cancelled by a person (`CancelTask`) |
| `TASK_STATE_REJECTED` | `bad_project`, `bad_harness`, `bad_profile`, `too_deep` | refused at start |

```mermaid
stateDiagram-v2
  [*] --> SUBMITTED
  SUBMITTED --> REJECTED
  SUBMITTED --> WORKING
  WORKING --> WORKING: progress / usage_limit
  WORKING --> INPUT_REQUIRED: question / waiting_for_child / permission
  INPUT_REQUIRED --> WORKING: answer / child result
  WORKING --> COMPLETED
  WORKING --> FAILED
  SUBMITTED --> CANCELED
  WORKING --> CANCELED
  INPUT_REQUIRED --> CANCELED
  FAILED --> WORKING: retry
```

The first event of every task (`SUBMITTED`) carries `metadata.neohar.task`: `{title, prompt, project, harness, profile, origin, createdAt, parentTaskId?, depth?}` (`depth` is left out when it is 0). With it, the server can build its replica from the events alone ([D09](../../../decisions/D09-sync-and-recovery.md) rule 7).

`FAILED --> WORKING` is ours (A2A treats `FAILED` as final): a retry is a `SendMessage` to the same `taskId` with `neohar.retry = true`, and the node resumes the harness session. Clients that do not know the extension never see it.

### Progress

A `TaskStatusUpdateEvent` in `WORKING` whose `status.message` has one text part of at most 200 characters ("Running the tests (3 of 5 failed)"). The node sends at most one every 5 seconds per task and drops the ones between.

### Result

At `COMPLETED` the task has one artifact with `name: "result"`:

| Part | Content |
|---|---|
| text | the summary: the harness's final message |
| data | `{"changedFiles": [{"path", "change": "added" \| "modified" \| "deleted"}], "harness": "claude", "usage": {...}, "turns": 4}` |

`usage` is what the harness reports, for information only: no limits ([vision.md](../../../_shared/vision.md)).

## 5. A2A methods in use

| Method | Caller | Use |
|---|---|---|
| `SendMessage` | server, node | start a task; answer a question; send an agent message; retry |
| `GetTask` | server, app (via server) | read one task with its history |
| `ListTasks` | server | full resync of a node (`statusTimestampAfter`, pages) |
| `CancelTask` | server | cancel from an app; the node kills the harness process tree |
| `GetExtendedAgentCard` | server, node | read projects, tools, device and profiles |

`SendStreamingMessage` and `SubscribeToTask` are not used: no streaming ([vision.md](../../../_shared/vision.md)). Error replies use the A2A JSON-RPC errors (for example `TaskNotFoundError`); ours are in section 12.

## 6. Questions and answers (`urn:neohar:ext:question:v1`)

**A question** is a `TaskStatusUpdateEvent` to `INPUT_REQUIRED` whose `status.message` has:
- a text part: the question as the agent wrote it;
- a data part: `{"questionId", "options": ["...", "..."] | null, "askedAt"}`;
- `metadata`: `{"neohar.reason": "question"}`.

**An answer** is `SendMessage` with the same `taskId` and `contextId`, `role: ROLE_USER`, a text part with the answer, and `metadata: {"neohar.questionId": "...", "neohar.answeredBy": "<app id>"}`. The node:
1. ignores a `messageId` it has seen (returns the task as it is);
2. returns `neohar.already_answered` (section 12) when the question has an answer;
3. else stores the answer, sets `WORKING`, and resumes the harness with the answer as the prompt.

While a turn of the task still runs (the agent asked and has not ended its turn yet), the node waits up to 30 s, then answers `neohar.busy` (section 12); the server keeps the answer in its outbox and sends it again. The prompt of the resume is `The person answered your question.\nQuestion: <question>\nAnswer: <answer>`.

### Permission requests (slice 9)

A headless agent cannot ask at a terminal. When it needs a permission, it asks its node: `claude` through `--permission-prompt-tool mcp__neohar__approve`, the other harnesses with the tool `request_command` (section 9). The node allows at once when a rule allows: a rule of the custom profile of the task, a rule of its project (`[[projects]] allow`), a rule that a person added with "Always allow" in that project, or a grant of an earlier answer (below). Else it asks the person.

**A rule** is `Tool` (every use of the tool) or `Tool(pattern)`. `*` in the pattern stands for any text. The pattern is matched against the detail of the request: the command of `Bash`, the path of `Read`, `Write`, `Edit` and `MultiEdit`, the URL of `WebFetch`, the query of `WebSearch`, the pattern of `Glob` and `Grep`. A pattern with `*` never matches a command that has `;`, `&`, `|`, `` ` ``, `$(`, `<`, `>` or a new line, so `Bash(open -a *)` does not allow `open -a Steam; rm -rf ~`. "Always allow" keeps the exact tool and detail, not a pattern.

**A permission request** is a question (as above) with the reason `permission`. The text part says what the agent asks to do, the options are `["Allow", "Always allow", "Deny"]`, and the data part has `permission: {tool, detail}` too. An answer is the same `SendMessage` as for a question. "Allow" (or `yes`, `y`) allows once; "Always allow" (or `always`) allows and keeps a rule; "Deny" (or `no`, `n`) denies; any other text denies, and the agent reads the text.

The agent waits for the answer up to `[permissions] wait_secs` (default 600). An answer in that time goes to the agent at once: the node does not wait for the end of the turn, the task goes back to `WORKING`, and the agent goes on. After that time the agent gets "The person has not answered the permission request yet. End your turn now." and the task stays `INPUT_REQUIRED`. A later answer resumes the harness session: "Allow" keeps a one-time grant of the exact tool and detail for the task and gives the prompt `The person allowed <what>. Do it again now.`; a deny gives a prompt that says not to try again.

`approve` gives Claude Code `{"behavior": "allow", "updatedInput": <input>}` or `{"behavior": "deny", "message": "..."}` as JSON text. `request_command` runs an allowed command with `sh -c` (`cmd /C` on Windows) in the task folder, outside the sandbox of the harness, for at most 5 minutes, and gives `exit code <n>` and the redacted output (at most 8000 characters).

## 7. Messages between agents

`send_message(taskRef, text)` from an agent becomes `SendMessage` to the node that owns the task, with `taskId` set, `role: ROLE_AGENT`, and `metadata: {"neohar.kind": "agent_message", "neohar.from": "<node>/<taskId>"}`. The receiving node stores it in the task's inbox and adds every unread inbox message to the prompt of the next resume. It never interrupts a running turn and never changes the state. The sending node finds the receiving node with the token in its `[peers]` and the URL in the card of the registry. The unread messages go after the prompt of a resume as `Messages from other agents while you waited:` and one line `- From <node>/<taskId>: <text>` each. A message to an unknown task gets `TaskNotFoundError`.

## 8. Sync (`urn:neohar:ext:events:v1`, [D09](../../../decisions/D09-sync-and-recovery.md))

**Push.** For every event in its log, the node POSTs the A2A `StreamResponse` (`statusUpdate` or `artifactUpdate`) to `http://pi:7700/push/<node-id>` with its bearer token, whatever push config the task has. If the task has a push config (a delegation), the node also POSTs the event there with the config's token in the `X-A2A-Notification-Token` header, once, in order, after the server took it (so the fast path waits while the server is down). The event's `metadata` carries `{"neohar.seq": 1234, "neohar.nodeId": "win"}`. The server answers 204 after it stored the event (or when it has it already); anything else leaves the event unpushed and the node retries. When the `seq` is not `last + 1`, the server answers 409 and pulls (below); the retry of the node then finds the event stored.

**Card push.** When its card hash changes, the node POSTs `{"kind": "card", "card": <extended card>}` to `http://pi:7700/push/<node-id>`. The server answers 204, or 403 when the `name` of the card is not the node of the token. When the push fails, the node tries again every 30 s.

**Catch-up.** The server calls this method on the node:

```json
{"jsonrpc": "2.0", "id": 1, "method": "neohar/GetEvents", "params": {"afterSeq": 1200, "pageSize": 500}}
```

Result: `{"events": [{"seq", "taskId", "event": <StreamResponse>}], "lastSeq": 1234}`. The server calls it when a pushed `seq` is not `last + 1`, when a node comes back online, and at its own start. If the node's log no longer has `afterSeq + 1`, it returns `neohar.cursor_too_old` and the server runs a full resync with `ListTasks`.

The node deletes pushed events beyond the newest `log_keep` (default 100000). The `cursor_too_old` error has `data: {firstSeq, lastSeq}`. The full resync reads `ListTasks` `{pageSize, pageToken}` -> `{tasks, nextPageToken, pageSize, totalSize}` in pages (`nextPageToken` is empty on the last page); each task has its `neohar.task` facts in `metadata`. The server writes each task into its replica as the node gives it, sets the cursor of the node to `lastSeq`, and pulls on from there.

**Outbox.** The server keeps every `SendMessage` it could not deliver. It retries after 5 s, doubling up to 5 min, without limit, and at once when the node pushes anything. The `messageId` stays the same on every retry.

**Liveness.** The server calls `GET /.well-known/agent-card.json` on each online node every 30 s, and on each offline node every 5 s, so a node that starts or wakes is seen soon. Three failures in a row mark the node offline. When the `version` of the public card is not the version of the stored card, the server reads the extended card with `GetExtendedAgentCard` and stores it.

**Backup** (slice 5). With `[backup] node = "<node>"` in `server.toml` (and `every_hours`, default 24; `delay_secs`, default 600), the server writes its own tables (the registry, the outbox, the answers, the repeated requests; no replica) to one SQLite file and sends it as `POST http://<node>/backup/server` with the `call_token` of that node and the file as the body. The node answers 204 and keeps the newest seven files as `backups/server-<time>.db` next to its database. `nh server restore <file>` puts a file in place of `server.db`; the replica then comes back from the nodes (catch-up from `seq` 0, or a full resync).

## 9. Agent tools (MCP) and the registry

Each harness gets the MCP server `nh mcp --task <taskId>` (stdio), which talks to its node over a local socket. In slice 2 the socket is an HTTP listener of the node on `127.0.0.1` with a random port: the node gives `nh mcp` the address in `NEOHAR_LOCAL_URL` and a token for this task only in `NEOHAR_TASK_TOKEN`, and `nh mcp` sends each tool call as `POST /local/<taskId>` `{tool, arguments}` with that token. The token stops working when the node restarts. For `agy`, if MCP cannot load, the adapter uses `--json-schema` instead (section 10).

| Tool | Input | Output | Does |
|---|---|---|---|
| `report_progress` | `{text}` | `ok` | a progress event (section 4) |
| `ask_question` | `{text, options?}` | "Question sent. End your turn now." | section 6 |
| `find_nodes` | `{tags?}` | `[{node, description, skills: [{id, name, tags}], harnesses, online, busy}]` | reads the server registry |
| `get_node_card` | `{node}` | the extended card | reads the server registry |
| `delegate_task` | `{node, prompt, project, harness?, profile?}` | "Delegated as <node>/<taskId>. End your turn now." | `SendMessage` to that node (section 4) with `depth + 1`; parent goes to `INPUT_REQUIRED` / `waiting_for_child` |
| `ask_node` | `{node, question}` | same as `delegate_task` | a delegation with `profile: "read-only"` and no project; the child's result text comes back as the answer |
| `send_message` | `{task: "<node>/<taskId>", text}` | `ok` | section 7 |
| `approve` | `{tool_name, input, tool_use_id}` | `{"behavior": "allow", "updatedInput"}` or `{"behavior": "deny", "message"}` | only for `claude`, as its `--permission-prompt-tool`; section 6, permission requests |
| `request_command` | `{command, reason?}` | `exit code <n>` and the output | only for `codex` and `gemini`; asks like `approve`, then runs the command outside the sandbox |

`nh mcp` lists only the tools in `NEOHAR_TOOLS` (a comma list that the node sets for each run): the tools above, `approve` for `claude` or `request_command` for the others, and neither for a `read-only` task.

The registry endpoint on the server (`/registry`, JSON-RPC, the token of any node) has two methods: `registry.find({tags?})` and `registry.card({node})`. With `tags`, `registry.find` gives only the nodes with a skill that has one of the tags (letter case does not matter). `registry.card` gives `-32061` for a node that is not in `server.toml` and `-32052` when the server has no card of the node yet. The node caches the last answer to each call and uses it when the server is down, with a note that it can be old.

**Child result back to the parent.** Two paths, so a sleeping parent node loses nothing:
1. Fast path: the parent's node names its own `/push` endpoint in the delegation's `taskPushNotificationConfig`. The child's node posts the child's events there once each, best effort, with no retry.
2. Sure path: when the server's replica shows a child in a final state whose parent is still `INPUT_REQUIRED` / `waiting_for_child` for it, the server puts `SendMessage(taskId: parent, metadata: {"neohar.kind": "child_result", "neohar.childTaskId"})` with the child's result text in its outbox for the parent's node (section 8).

The parent's node acts on the first of the two and ignores the other (same `childTaskId`). It resumes the parent with: "Delegated task <ref> ended with <state>: <result text>".

**How it runs** (slice 7):
- `delegate_task` needs `project` (an id from the card of that node); `harness` is `any` when not given. The parent's node writes the child (its ref and a random push token) to its store before it sends `SendMessage` with `neohar.taskId` set, so an early push of the child finds it. A refused or failed `SendMessage` gives the agent an error and forgets the child.
- The node checks `depth` before it sends, too: a parent at `max_depth` gets an error from the tool.
- When the turn of the agent ends and the task has a child with no result, the task goes to `INPUT_REQUIRED` / `waiting_for_child` with `neohar.childTaskId` of the newest child, and no result artifact. A result that comes while a turn runs waits for the end of the turn. Each result resumes the parent once; the results that are there together go in one prompt.
- The fast path: `POST http://<parent-node>:7710/push` with the event of the child and its token in `X-A2A-Notification-Token`. The node keeps the text of the `result` artifact and acts on the final status; it answers 204, or 401 for an unknown child or a wrong token.
- The sure path: the server sends `SendMessage` with `messageId` `child-result-<node>-<taskId>` (one per child), `taskId` of the parent, `role: ROLE_AGENT`, the summary of the child (or its status text) as the text part, and `metadata: {"neohar.kind": "child_result", "neohar.childTaskId": "<node>/<taskId>", "neohar.childState": "COMPLETED"}`. The server checks after each state change of a task and after a full resync: a child that ended and whose parent waits, or a parent that waits and has children that ended.
- The app API: `tasks.get` adds `parent` (`<node>/<taskId>`) and `children` (task rows, oldest first).

## 10. Harness adapters

| Runner event | `claude -p --output-format stream-json` | `codex exec --json` | `agy -p --output-format stream-json` |
|---|---|---|---|
| session id | `session_id` of `system/init` | `thread.started` | `conversation_id` of `init` |
| progress | the node's `report_progress` tool; else a tool use every 30 s as "Using <tool>" | `report_progress`; else `item.*` of type command or file change | `report_progress` with `gemini_mcp`; else a `step_update` of type `tool` in state `DONE`, every 30 s as "Using <tool>" |
| question | the `ask_question` tool call | the `ask_question` tool call | `ask_question` with `gemini_mcp`; else `structured_output.status == "question"` with `question` and `options` |
| done | `result` message, success | `turn.completed` | `result` with `status: SUCCESS` (and `structured_output.status == "done"` in the fallback) |
| failed | `result` with an error, or exit code not 0 | `turn.failed`, `error` | a `status` other than `SUCCESS` (the `error` of the `result`, a string or `{type, message}`), or exit code not 0 |
| usage limit | a `rate_limit_event` with `status: "rejected"` (its `resetsAt` gives `neohar.until`), or an error result that says "limit" (the old `...|<unix time>` form too) | a `turn.failed` or `error` that says "usage limit", "rate limit" or "quota"; no time, so the node waits 30 min | an error that says "quota", "usage limit" or "rate limit" (the docs do not give the form); no time, so the node waits 30 min |
| resume | `--resume <id>` | `codex exec [options] resume <id> -` (the prompt on stdin) | `--conversation <id>` |
| rules and tools | `--append-system-prompt`, `--mcp-config`, `--allowedTools` (the node tools but `approve`), `--permission-prompt-tool mcp__neohar__approve` | the rules before the first prompt (no system prompt flag), with a rule to use `request_command` for a command that the sandbox blocks; `-c mcp_servers.neohar.{command,args,env,enabled_tools}=...`; `-c approval_policy="never"`: `codex exec` has no way to send an approval out | the rules before the first prompt; the prompt in `--prompt=<text>`. `agy` has no flag for a run's MCP server: with `[harnesses] gemini_mcp = true` the person adds `neohar` (`nh mcp`, no `--task`) to `~/.gemini/config/mcp_config.json`, and the adapter gives the task in `NEOHAR_TASK_ID`, `NEOHAR_LOCAL_URL` and `NEOHAR_TASK_TOKEN` in the environment of `agy`. Else `--json-schema` with `{status: done \| question, summary, question, options}` and rules that say to ask in it; the other node tools are not there |
| profile to flags | `read-only`: `--permission-mode dontAsk` with read tools only; `edit-in-folder`: `acceptEdits`; `full`: `auto`. A custom profile uses the flags of its `base` | `read-only`: default sandbox; `edit-in-folder`: `--sandbox workspace-write`; `full`: `--sandbox danger-full-access` | `read-only`: refused (`bad_profile`): `agy` has no mode that cannot write; `edit-in-folder`: `--sandbox --dangerously-skip-permissions`; `full`: `--dangerously-skip-permissions` |

Every run gets the rule text: "When you need a person, call ask_question and then end your turn. When you delegate, end your turn after delegate_task." The changed files of the result come from `git status` in the project after the run, not from the harness.

## 11. App API (server only)

JSON-RPC 2.0 over `ws://pi:7700/app`; the first frame is `{"method": "hello", "params": {"token", "appId", "version"}}`.

| Method | Params | Result |
|---|---|---|
| `nodes.list` | - | `[{node, description, online, busy, harnesses, cardVersion}]` |
| `nodes.card` | `{node}` | the extended card |
| `tasks.list` | `{node?, state?, rootOnly?, cursor?}` | a page of task rows, newest first, sorted by the server |
| `tasks.get` | `{node, taskId}` | the task with history, artifacts, children and open question |
| `tasks.create` | `{node, prompt, project, harness, profile?, title?}` | `{node, taskId}` (the server sends `SendMessage`, or queues it) |
| `tasks.answer` | `{node, taskId, questionId, text}` | `{delivery: "queued" \| "delivered" \| "already_answered"}` |
| `tasks.cancel` | `{node, taskId}` | `{delivery}` |
| `tasks.retry` | `{node, taskId, text?}` | `{delivery}` |
| `subscribe` | `{topics: ["nodes", "tasks", "task:<node>/<taskId>"]}` | `ok` |
| `push.register` | `{apnsToken, platform: "ios" \| "macos"}` | `ok`. Later, with the native apps ([D11](../../../decisions/D11-terminal-ui-first.md)) |

Server notifications: `{"method": "changed", "params": {"topic", "id", "version"}}`. The app then reads what changed; the server sends no partial state. Each `tasks.*` write carries a client `requestId`; a repeat returns the first answer.

`hello` answers `{serverVersion}`. `tasks.list` also takes `limit` (default 50) and returns `{tasks, nextCursor}`. `tasks.get` returns `{row, prompt, task, version}`, where `version` is the `seq` of the last event that the replica applied to the task. `delivery` can also be `failed`: the node refused the message, and the server does not retry it. `tasks.get` also returns `question`, the open question (`{questionId, text, options, askedAt}`), or `null`.

**APNs** (with the native apps, [D11](../../../decisions/D11-terminal-ui-first.md)) goes to every registered device for: a new question, a task that ended (`COMPLETED`, `FAILED`, `REJECTED`), and a node that stayed offline with tasks in the outbox for more than one hour.

## 12. Error codes (ours)

| Code | Name | When |
|---|---|---|
| -32050 | `neohar.already_answered` | an answer to a question that has one |
| -32051 | `neohar.cursor_too_old` | `neohar/GetEvents` with a cursor before the log start |
| -32052 | `neohar.node_offline` | an app call that needs the node now (none in v1; `tasks.*` queue instead) |
| -32053 | `neohar.not_allowed` | a project, profile or harness that the card does not allow |
| -32060 | `neohar.unauthorized` | app API: a first frame that is not `hello` with a known app token; the server closes the connection |
| -32061 | `neohar.unknown_node` | app API: a node that is not in `server.toml` |
| -32054 | `neohar.busy` | an answer that comes while a turn of the task still runs; the server tries again |
