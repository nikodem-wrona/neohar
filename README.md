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

1. Get `nh` on each device: download it from the [releases](https://github.com/nikodem-wrona/neohar/releases) (macOS arm64, Windows x64, Linux arm64), or build it: `mise install && mise run build:nh` (the binary is `target/release/nh`). On macOS, run `xattr -d com.apple.quarantine nh` after a download from a browser.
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

   A task with no project goes to the default project. Set it with `default_project = "neohar"` above `[server]`. When the node has one project only, that project is the default.

   Tell the swarm what the device can do. Agents read this with `find_nodes` and `get_node_card`. The node also finds its tools (git, python3, node, cargo, docker and others) and its hardware (OS, CPU, memory, GPU) by itself:

   ```toml
   [[skills]]
   id = "unity-build"
   name = "Unity builds"
   description = "Build and test the Unity game."
   tags = ["unity", "gpu"]

   [tools]
   extra = ["unity"]       # tools that the node cannot find by itself
   ```

5. On the Mac, write `~/.config/neohar/cli.toml`:

   ```toml
   server = "ws://pi:7700/app"
   token = "nh_..."        # the token of [[apps]] in server.toml
   app_id = "cli-mac-1"
   ```

6. Start `nh server` on the Pi and `nh node` on the Mac. `nh nodes` shows `mac-1 online`.
7. For a second Mac, the Windows PC or a node on the Pi, add a `[[nodes]]` entry with its own tokens to `server.toml` and write its `node.toml` the same way. On Windows the files are in `%APPDATA%\neohar` and the data in `%LOCALAPPDATA%\neohar`; use single quotes for Windows paths in TOML (`path = 'C:\dev\game'`).

   Let agents give work to each other: in the `node.toml` of each node, put the tokens of the nodes that it may call. An agent then uses `delegate_task`, `ask_node` and `send_message`, and gets the result of a sub-task as its next prompt, also when its own device slept in the meantime. `[delegation] max_depth` (default 2) limits a chain of delegations.

   To use Gemini, install the Antigravity CLI (`agy`) on the device and sign in once with `agy`. The node finds it as the harness `gemini`. Read the Antigravity terms first: neohar starts the unmodified `agy -p` for one person, which the terms of 2026-12-01 allow as reported, but Google can suspend Antigravity access. `agy` has no read-only mode, so a `gemini` task needs `edit-in-folder` or `full`. A Gemini agent asks its questions in its answer; for the other node tools, add `neohar` to `~/.gemini/config/mcp_config.json` and set `gemini_mcp = true` in `[harnesses]`:

   ```json
   {"mcpServers": {"neohar": {"command": "nh", "args": ["mcp"]}}}
   ```

   ```toml
   [peers]
   pi = "nh_..."           # the token of pi (its `token` in its node.toml)
   win = "nh_..."
   ```
   An agent with no person at its terminal asks you when it needs a permission, for example to run `open -a Steam`. The task shows `INPUT_REQUIRED` with the command. In `nh tui`, press `y` to allow, `A` to always allow it in this project, or `n` to deny. With the CLI, answer `1`, `2` or `3`. The agent waits up to 10 minutes for you; then it stops its turn, and your answer starts it again. To allow commands with no question, give rules in `node.toml`. A rule is `Tool` or `Tool(pattern)`, and `*` stands for any text:

   ```toml
   [profiles]
   allowed = ["edit-in-folder", "desktop"]

   [[profiles.custom]]
   id = "desktop"          # use it with --profile desktop
   base = "edit-in-folder"
   allow = ["Bash(open -a *)"]

   [permissions]
   wait_secs = 600         # how long an agent waits for your answer
   ```

   A project can have rules too: `allow = ["Bash(cargo *)"]` in its `[[projects]]` entry. A rule with `*` never allows a command that has `;`, `&`, `|` or a redirect. Codex cannot send its questions out of its sandbox, so a Codex agent asks with the tool `request_command`, and the node runs the command when you allow it.
8. Start each part with the session and again after a crash: `nh service install server` on the Pi, `nh service install node` on each node. This writes a launchd agent (macOS), a systemd user service (Linux) or a scheduled task at log-on (Windows). `nh service print node` shows the file first; `nh service uninstall node` removes it. On the Pi, also run `sudo loginctl enable-linger $USER`, so the services run without a log-in.
9. Back up the server to a Mac: add this to `server.toml`. Each day the server sends its own tables (the nodes, the outbox, the answers) to `mac-1`, which keeps the newest seven in `backups/` of its data folder.

   ```toml
   [backup]
   node = "mac-1"
   ```

The data is in `~/.local/share/neohar` on Linux and `~/Library/Application Support/neohar` on macOS. `NEOHAR_CONFIG_DIR` and `NEOHAR_DATA_DIR` change the folders.

## When something stops

- **A harness at its usage limit.** The task stays `WORKING` with the reason `usage_limit` and the time of the end of the limit. The node resumes the session at that time. A task with `--harness any` goes to a harness that is not at its limit.
- **A node that restarts.** A task that was `WORKING` resumes its harness session with a "continue" prompt. A task with no session goes to `FAILED` (`node_restart`); `nh task retry` runs it again. A question stays open.
- **A Mac that sleeps.** A task for it waits in the outbox of the server and runs once when the Mac is back. While a task runs, the node keeps the Mac awake (`caffeinate -i`), but a closed lid on battery still sleeps.
- **A lost server.** Copy the newest `backups/server-*.db` from `mac-1` to the new Pi, run `nh server restore <file>`, and start the server: it reads every task back from the nodes. Without a backup, the tasks still come back, but the outbox and the delivery records of answers are lost.

## Commands

| Command | What it does |
|---|---|
| `nh server` | Runs the server. |
| `nh node` | Runs the node of this device. |
| `nh nodes` | Lists the nodes: online or offline, busy, harnesses. |
| `nh nodes <node> [--json]` | Shows the card of a node: its skills, projects, tools, hardware and profiles. |
| `nh task new --node <n> [--project <p>] <prompt>` | Sends a task and follows it to the end. With no `--project`, the task goes to the default project of the node. `--detach` prints the reference and stops. `--profile` sets `read-only`, `edit-in-folder` or `full` (the node must allow it in `[profiles]`). `--harness` sets `claude` (the default), `codex`, `gemini` or `any`. |
| `nh task ls [--node <n>] [--state <s>]` | Lists the tasks, newest first. |
| `nh task show <node>/<taskId> [--follow]` | Shows a task. `--follow` prints each change until the task ends. |
| `nh task cancel <node>/<taskId>` | Cancels a task. The node kills the harness. |
| `nh task answer <node>/<taskId> <text>` | Answers the open question or permission request of a task. A number picks an option (for a permission: 1 allow, 2 always allow, 3 deny). The agent continues. |
| `nh task retry <node>/<taskId> [text]` | Runs a failed task again, in the same session of the harness when it has one. |
| `nh tui` | Opens the terminal UI: the nodes, the tasks by node and state, one task with its question and result, the card of a node (Enter on a node), a new task, answer, cancel and retry. It rings the bell (and on macOS shows a notification) when a task asks a question or ends. Press `?` for the keys. |
| `nh token new` | Prints a new token. |

## The Mac app

`apps/apple/` is a native SwiftUI app for macOS 14 or later with everything of `nh tui` in a window: the nodes, the tasks by state and node, one task with its question, result and changed files, a new task with the projects and profiles of the node card, cancel, retry and the card of a node. A notification comes when a task asks or ends, and you can answer a question in the notification. The app reads the same `cli.toml` as the CLI, so it needs no setup where `nh tui` works; the settings (⌘,) can name another server or token.

```console
$ mise run build:mac              # target/apple/neohar.app
$ mise run build:mac -- --install # also copy it to ~/Applications
```

The build needs macOS, Rust and Swift 5.10 or later (the Xcode command line tools).

## What comes next

The iPhone app and push notifications. See [the slices](rebuild/stages/04_slices/output/slices.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).

## License

[Apache License 2.0](LICENSE). See also [TERMS.md](TERMS.md).
