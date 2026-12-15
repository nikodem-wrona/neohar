# Slice 5 - Windows and the Pi as nodes, and backups: build notes

Status: built, waiting for the demo on the real devices. The plan is [slices.md](../../../04_slices/output/slices.md), section 5. Nikodem asked to build on before the checks of the earlier slices.

## What exists now

| Part | Where | What it does |
|---|---|---|
| Job objects | `crates/nh-runner/src/process.rs` | On Windows each harness runs in a job object with "kill on close" (crate `win32job`, which has no `unsafe` in our code). A cancel, or the end of the harness, kills the whole tree. On Unix the process group stays. |
| Harness lookup | the same file | On Windows a bare `claude` or `codex` also finds `claude.exe` or the `codex.cmd` of npm on the `PATH`. |
| Sleep assertion | `crates/nh-node/src/awake.rs` | Windows: `SetThreadExecutionState` through the crate `keepawake`, held by one thread while a task runs. macOS: `caffeinate -i -w <pid>` as in slice 4. Linux: none. |
| Windows paths | `crates/nh/src/dirs.rs`, `crates/nh-node/src/rpc.rs` | Config in `%APPDATA%\neohar`, data in `%LOCALAPPDATA%\neohar`; the home folder from `std::env::home_dir`. Project paths are plain `PathBuf`s, so `C:\dev\game` works. |
| `nh service` | `crates/nh/src/service.rs` | `install`, `uninstall` and `print` for `server` or `node`: a launchd agent (`~/Library/LaunchAgents/io.neohar.<role>.plist`), a systemd user service (`~/.config/systemd/user/neohar-<role>.service`), or a scheduled task at log-on (`neohar <role>`). It keeps the `PATH` of the shell, so the node finds the harnesses. |
| Backup | `crates/nh-server/src/backup.rs`, `crates/nh-node/src/backup.rs`, `ServerStore::backup_to` | Each `every_hours` the server writes its own tables (no replica) with `VACUUM INTO` and sends the file to the node of `[backup]`. The node keeps the newest seven. |
| Restore | `nh server restore <file> [--force]` | Puts the backup in place of `server.db` (the old one stays as `server.db.old`). The server then reads the tasks from the nodes. |
| Release | `scripts/release.ts`, `mise run release`, `.github/workflows/release.yml` | The release flow of the old app, back: the commits since the last tag give the version and the section of `CHANGELOG.md`. The tag builds `nh` for macOS arm64, Windows x64 and Linux arm64 (on Ubuntu 22.04 for the glibc of Raspberry Pi OS) and publishes them with `SHA256SUMS`. `mise run check:version` is in `mise run check` and in CI. |
| CI | `.github/workflows/ci.yml` | Tests on Linux x64, Linux arm64, macOS and Windows. |

## Proof in CI

- `crates/nh/tests/backup.rs`: a server with `[backup] delay_secs = 1` sends a backup to `mac-1`; the server database breaks; `nh server restore` refuses without `--force` and works with it; after a start, `nh task ls` shows the task `COMPLETED` again.
- `crates/nh-runner/src/process.rs`: a cancel ends a run that sleeps, with `sh` on Unix and `cmd` on Windows (the job object path).
- Unit tests for the service files of each platform, the seven backups, and a backup without the replica.
- The Linux arm64 runner runs every test, as the Pi would.
- `mise run test` runs 66 Rust tests and 32 script tests; all pass here (Linux x64). The Windows and arm64 jobs run on GitHub.

## How to run the demo on the devices

1. Download `nh` for each device from the release of the tag (or build it). On `win`, install Claude Code and Codex and sign in.
2. On `win`: write `%APPDATA%\neohar\node.toml` (a project like `path = 'C:\dev\game'`), then `nh service install node`. On `pi`: write a `node.toml` next to `server.toml`, then `nh service install server` and `nh service install node`, and `sudo loginctl enable-linger $USER`.
3. `nh nodes` shows four nodes with their harnesses. `nh task new --node win --project game ...` and `--node pi ...` work as on the Macs. Cancel a task on `win` that runs a long command: no process of it stays in the Task Manager.
4. Add `[backup] node = "mac-1"` to `server.toml`. The next day `mac-1` has `backups/server-*.db`.
5. Restore on a fresh SD card: install `nh`, copy `server.toml` and the newest backup, `nh server restore <file>`, `nh service install server`. `nh task ls` shows the tasks again after the nodes answer.

## Where the code differs from the plan or the architecture

| What | Why |
|---|---|
| The backup goes to a node over HTTP, not with a tool like `rsync`. | The nodes listen on the tailnet already, with a token; no ssh keys between the Pi and the Mac. |
| `nh service` makes a scheduled task at log-on on Windows, not a Windows service. | A service runs without the session of the person, so the harnesses would not find their sign-ins. |
| `deny.toml` lists the platforms of the swarm and ignores three advisories of D-Bus crates. | `keepawake` lists `zbus` for Linux; neohar uses `keepawake` only on Windows, so no build has those crates. |

## Known limits

- The code for Windows compiles and runs in CI, but no end-to-end test runs on Windows: the fake harnesses are shell scripts.
- A process that the harness starts in the moment before it enters the job object can escape it.
- Rust refuses some arguments for `.cmd` files. If `codex.cmd` fails to start, set `codex` in `[harnesses]` to the path of the native `codex.exe`.
- The macOS binary is not signed by Apple.
