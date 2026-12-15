# neohar

**A personal agent swarm.** A node on each of your devices runs coding agents on your own subscriptions. A small server on a Raspberry Pi keeps track of every task. You send work to any device and read the result from any device.

[![CI](https://github.com/nikodem-wrona/neohar/actions/workflows/ci.yml/badge.svg)](https://github.com/nikodem-wrona/neohar/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

> neohar is a rebuild. Version 2.1.0 was a desktop app that supervised agent panes on one Mac; its code is in the tag `v2.1.0`. The new system is built in slices. The design and the plan are in [`rebuild/`](rebuild/AGENTS.md).

## What works now (slice 1)

From a terminal, send a task to the node on a device. The node runs Claude Code in a project folder of that device. The CLI shows the state, the progress lines and the result with the changed files. The server can stop in the middle of a task: the node keeps every event, and the server gets them back when it starts again.

```console
$ nh task new --node mac-1 --project neohar "Add a CONTRIBUTORS file"
mac-1/01a27a6e-9264-7116-ab5c-b5fae785acc1  Add a CONTRIBUTORS file  (neohar, claude)
15:59:56  SUBMITTED
15:59:56  WORKING
          Using Write (CONTRIBUTORS)
16:00:41  COMPLETED

Result:
Added a CONTRIBUTORS file.

Changed files:
  added     CONTRIBUTORS
```

## How it works

```
 nh CLI ──app API (WebSocket)──▶ nh server (pi) ──A2A SendMessage──▶ nh node (mac-1) ──▶ claude -p
                                      ▲                                   │
                                      └────── A2A push, events with seq ──┘
```

- **The node** (`nh node`) is an [A2A](https://a2a-protocol.org) server. It owns its tasks: it keeps each change in a local SQLite log with a sequence number, and pushes every event to the server. It runs a task only in a project folder of its `node.toml`.
- **The server** (`nh server`) keeps the registry of nodes, a replica of every task and an outbox. When a push is missing, or when it starts, it pulls the events that it does not have from the node.
- **The CLI** (`nh task`, `nh nodes`) talks only to the server.
- **The tailnet** is the outer wall: each part listens on its Tailscale address only, and each request carries a bearer token.

## Set up

You need [Tailscale](https://tailscale.com) on each device, and Claude Code or Codex (or both) signed in on each node. The node finds `claude` and `codex` on the `PATH`; `[harnesses]` in `node.toml` can give other paths. Do not set `ANTHROPIC_API_KEY` or `CODEX_API_KEY`: the harnesses use the subscriptions.

1. Build `nh` on each device: `mise install && mise run build:nh`. The binary is `target/release/nh`.
2. Make one token for each link: `nh token new`.
3. On the Pi, write `~/.config/neohar/server.toml`:

   ```toml
   listen = "tailnet:7700"

   [[nodes]]
   id = "mac-1"
   url = "http://mac-1:7710"
   token = "nh_..."        # what mac-1 sends to the server
   call_token = "nh_..."   # what the server sends to mac-1

   [[apps]]
   id = "cli-mac-1"
   token = "nh_..."        # what the CLI sends to the server
   ```

4. On the Mac, write `~/.config/neohar/node.toml`:

   ```toml
   id = "mac-1"
   description = "Main MacBook"
   listen = "tailnet:7710"
   token = "nh_..."        # the call_token of server.toml

   [server]
   url = "http://pi:7700"
   token = "nh_..."        # the token of [[nodes]] mac-1 in server.toml

   [[projects]]
   id = "neohar"
   path = "/Users/you/code/neohar"
   description = "This repository"
   ```

5. On the Mac, write `~/.config/neohar/cli.toml`:

   ```toml
   server = "ws://pi:7700/app"
   token = "nh_..."        # the token of [[apps]] in server.toml
   app_id = "cli-mac-1"
   ```

6. Start `nh server` on the Pi and `nh node` on the Mac. `nh nodes` shows `mac-1 online`.
7. For a second Mac, add a `[[nodes]]` entry with its own tokens to `server.toml` and write its `node.toml` the same way.

The data is in `~/.local/share/neohar` on Linux and `~/Library/Application Support/neohar` on macOS. `NEOHAR_CONFIG_DIR` and `NEOHAR_DATA_DIR` change the folders.

## When something stops

- **A harness at its usage limit.** The task stays `WORKING` with the reason `usage_limit` and the time of the end of the limit. The node resumes the session at that time. A task with `--harness any` goes to a harness that is not at its limit.
- **A node that restarts.** A task that was `WORKING` resumes its harness session with a "continue" prompt. A task with no session goes to `FAILED` (`node_restart`); `nh task retry` runs it again. A question stays open.
- **A Mac that sleeps.** A task for it waits in the outbox of the server and runs once when the Mac is back. While a task runs, the node keeps the Mac awake (`caffeinate -i`), but a closed lid on battery still sleeps.
- **A lost server.** Delete its data and start it again: it reads every task back from the nodes.

## Commands

| Command | What it does |
|---|---|
| `nh server` | Runs the server. |
| `nh node` | Runs the node of this device. |
| `nh nodes` | Lists the nodes: online or offline, busy, harnesses. |
| `nh task new --node <n> --project <p> <prompt>` | Sends a task and follows it to the end. `--detach` prints the reference and stops. `--profile` sets `read-only`, `edit-in-folder` or `full` (the node must allow it in `[profiles]`). `--harness` sets `claude` (the default), `codex` or `any`. |
| `nh task ls [--node <n>] [--state <s>]` | Lists the tasks, newest first. |
| `nh task show <node>/<taskId> [--follow]` | Shows a task. `--follow` prints each change until the task ends. |
| `nh task cancel <node>/<taskId>` | Cancels a task. The node kills the harness. |
| `nh task answer <node>/<taskId> <text>` | Answers the open question of a task. A number picks an option. The agent continues. |
| `nh task retry <node>/<taskId> [text]` | Runs a failed task again, in the same session of the harness when it has one. |
| `nh tui` | Opens the terminal UI: the nodes, the tasks by node and state, one task with its question and result, a new task, answer, cancel and retry. It rings the bell (and on macOS shows a notification) when a task asks a question or ends. Press `?` for the keys. |
| `nh token new` | Prints a new token. |

## What comes next

Windows and the Pi as nodes (slice 5), node cards (slice 6), and agents that delegate to each other (slice 7). See [the slices](rebuild/stages/04_slices/output/slices.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).

## License

[Apache License 2.0](LICENSE). See also [TERMS.md](TERMS.md).
