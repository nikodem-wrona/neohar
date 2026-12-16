# AGENTS.md

This file gives guidance to coding agents that work in this repository. [CONTRIBUTING.md](CONTRIBUTING.md) gives the full rules for a contribution.

## What this repository is

neohar (always lowercase) is a personal agent swarm. A node on each device is an A2A agent that runs coding harnesses (Claude Code, Codex and Gemini through the Antigravity CLI `agy`) as child processes. A server on a Raspberry Pi keeps the registry of nodes, a replica of every task and an outbox for nodes that sleep. People control the swarm with the `nh` CLI, `nh tui` and the native Mac app, and later with an iPhone app. All devices talk over a Tailscale tailnet.

The design is in `rebuild/`, an ICM workspace. Start at [rebuild/AGENTS.md](rebuild/AGENTS.md). The approved architecture is `rebuild/stages/02_architecture/output/architecture.md`, the wire is `rebuild/stages/03_protocol/output/protocol.md`, and the build plan is `rebuild/stages/04_slices/output/slices.md`. Each slice is built as a run of the stage `rebuild/stages/05_build/`, which writes `output/slice-NN/build.md`.

The layout:

- `crates/`: the Cargo workspace.
  - `nh-a2a`: the A2A v1.0 types, the `neohar` extensions, the JSON-RPC envelopes and the app API types. The only home of wire types. No async code.
  - `nh-store`: the SQLite stores of the node and of the server. A state change and its event go in one transaction.
  - `nh-runner`: the `Runner` trait and the harness adapters (`claude`, `codex`, `gemini`).
  - `nh-node`: the A2A server of a device, the run of a task, the push of every event to the server.
  - `nh-server`: the registry, the replica, the catch-up, liveness, the outbox and the app API (WebSocket).
  - `nh-client`: the client of the app API, for the CLI, `nh tui` and the native apps.
  - `nh-apple`: `nh-client` behind UniFFI for the Swift apps: a `Swarm` object that keeps the connection and gives each change to the app.
  - `nh-redact`: the redaction of secrets (kept from the old app).
  - `nh`: the binary: `nh server`, `nh node`, `nh task`, `nh nodes`, `nh tui`, `nh mcp` (the tools of an agent), `nh service`, `nh token new`.
- `apps/apple/`: the Swift package of the native apps: `NeoharKit` (the store, shared with the later iPhone app) and `NeoharMac` (the SwiftUI Mac app). `build.sh` builds `nh-apple`, writes its Swift bindings and makes `target/apple/neohar.app`.
- `rebuild/`: the ICM workspace of the design.
- `scripts/`: the commit lint (`commits.ts`) and the test environment.
- `mise.toml`: the pinned toolchain and every task.

## Commands

Run every command from the root of the repository. `mise tasks` lists every task.

```bash
mise install        # Rust, Bun (for the commit lint), cargo-nextest, cargo-deny
mise run setup      # point git at the commit-msg hook
mise run check      # commit messages, fmt, clippy, cargo-deny, the links of rebuild/
mise run test       # the Rust tests (nextest) and the tests of scripts/
mise run fmt        # format the Rust sources
mise run build:nh   # the release nh binary
mise run build:mac  # the Mac app target/apple/neohar.app (macOS only)
mise run test:mac   # the Mac app and the tests of its Swift package (macOS only)
```

- `mise run test` sets `NEOHAR_CONFIG_DIR`, `NEOHAR_DATA_DIR` and `CLAUDE_CONFIG_DIR` to a new temporary directory (`scripts/with-test-env.sh`).
- `crates/nh/tests/demo.rs` is the demo of slice 1 on one machine: a server, a node with a fake `claude` and the CLI, each a real `nh` process. It kills the server while the task runs.
- `crates/nh/tests/questions.rs` is the demo of slice 2: the agent asks through `nh mcp`, the node restarts while the task waits, and `nh task answer` resumes it. Its fake `claude` needs `python3`.
- `crates/nh/tests/tui.rs` is the demo of slice 3: `python3` drives `nh tui` in a pseudo terminal, makes a task with the form and waits for its result.
- `crates/nh/tests/recovery.rs` is the recovery test of slice 4: two nodes, a node that sleeps, a node that restarts mid-task, and a server that loses its data.
- `crates/nh/tests/backup.rs` is the backup test of slice 5: the server sends a backup to its node, and `nh server restore` brings it back.
- `crates/nh/tests/gemini.rs` is the demo of slice 8: the task of slice 2 with a fake `agy` that asks in its `--json-schema` answer.
- `crates/nh/tests/permissions.rs` is the demo of slice 9: a fake `claude` asks for permissions through `approve`. A rule of a custom profile allows one command, the person allows one while the agent waits, and a late "always allow" resumes the task.
- `crates/nh/tests/delegation.rs` is the demo of slice 7: an agent on `mac-1` delegates to `pi`, gets a message and the result, and gets the result through the server when `mac-1` stops while `pi` works. Set `NH_TEST_LOG` (for example `info,nh_server=debug`) to change the logs of the `nh` processes in these tests.
- `crates/nh/tests/discovery.rs` is the demo of slice 6: two nodes push their cards, and an agent finds the node with a `unity` skill through `find_nodes` and `get_node_card`.
- `crates/nh-apple/tests/swarm.rs` tests the client of the apps against a fake app API: it connects, reads, gets a change and connects again after a loss. The Swift code builds only on macOS: the generated bindings (`Sources/NeoharKit/Generated`, `Sources/nh_appleFFI`) are not in git, and `build.sh` writes them. Do not edit them.
- CI (`.github/workflows/ci.yml`) runs the checks on Linux and the tests on Linux (x64 and arm64), macOS and Windows, and builds and tests the Mac app on macOS. The end-to-end tests use Unix shells, so Windows runs the unit tests only. The commits workflow lints the commit messages and the title of a pull request.

## Commits and versions

- **Conventional Commits.** Write each commit message as `<type>(<scope>): <description>`. The types and the scopes are in `scripts/commits.ts`. The description is an STE instruction that starts with a verb in lowercase and has no period. The header has at most 72 characters.
- **The checks.** The commit-msg hook in `.githooks/` refuses a message with a fault. Do not use `--no-verify`.
- **The type sets the version.** `feat` makes a minor release, `fix`, `perf` and `revert` a patch release. A breaking change gets a `!` and a `BREAKING CHANGE:` footer.
- **Never change a version by hand.** `mise run release` makes the release commit and the tag from the commits since the last tag; the push of the tag starts `.github/workflows/release.yml`, which builds `nh` for macOS arm64, Windows x64 and Linux arm64 and publishes the GitHub release.
- **Linear history.** Make no merge commits.

## Fixed choices

- **One binary, three roles.** `nh server`, `nh node` and the CLI share one build.
- **The node owns its tasks** (D09). The server never writes the state of a task: its replica changes only from the events of the node, in order of `seq`. A gap makes the server pull with `neohar/GetEvents`.
- **At-most-once start.** Every `SendMessage` has a `messageId`; the node ignores one that it has seen. The outbox sends the same `messageId` on every retry.
- **No text leaves a device without `nh-redact`.** The node redacts progress, errors and results before it stores them. The logs go through `RedactWriter`.
- **The tailnet is the outer wall.** `listen = "tailnet:<port>"` binds the tailnet address only. Every request carries a bearer token.
- **Harnesses on subscriptions.** Never set `ANTHROPIC_API_KEY` or use `--bare`. Each harness has its own adapter; no plugin system.
- **Name:** `neohar`, lowercase everywhere.

## Conventions

- **Rust:** `thiserror` in libraries, `anyhow` only in the `nh` binary. No `unwrap()` outside tests. `tracing` for logs. No `unsafe` (`unsafe_code = "deny"`).
- **Wire types** live only in `nh-a2a`. A change of the wire also changes `protocol.md` in the same pull request.
- **Temporary directories.** No test reads or writes the real config or data folders. No test uses the network outside `127.0.0.1`. A test that needs a harness uses a fake script, not the real CLI.
- **Gates, not skips.** No `#[ignore]` to make a check pass.
- **Writing:** `AGENTS.md`, `README.md`, `CONTRIBUTING.md` and the commit messages use Simplified Technical English.
