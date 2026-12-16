# Slice 3 - the terminal UI: build notes

Status: built, waiting for the demo on the real devices. The plan is [slices.md](../../../04_slices/output/slices.md), section 3. As for slice 2, Nikodem asked to build on before the checks of the earlier slices.

## What exists now

| Part | Where | What it does |
|---|---|---|
| `nh tui` | `crates/nh/src/tui/` | A ratatui screen on `nh-client`. It reads the same `cli.toml` (or `--server`, `NEOHAR_SERVER`, `NEOHAR_TOKEN`) as the CLI. |
| State and keys | `tui/app.rs` | The nodes, the tasks (the newest 200, filtered by node and by state on the device), the open task, and the boxes for a new task, an answer, a retry and a cancel. A key gives an action; no input or output here, so the tests need no terminal. |
| Screens | `tui/ui.rs` | Left: the nodes with online, busy and queued. Right: the tasks with state, node, title and time. A task: prompt, history, the question with its options, the result and the changed files. |
| Live updates | `tui/mod.rs` | Subscribes to `nodes`, `tasks` and the open task, and reads again what changed. When the server goes away, it says so and tries again every 2 s. |
| Alerts | `tui/notify.rs` | The terminal bell when a task asks a question, completes, fails or is rejected. On macOS also a native notification through `osascript`. |

The keys: `n` new task, `Enter` open, `Tab` nodes or tasks, `s` the state filter, `a` answer (a number picks an option), `c` cancel, `r` retry, `Esc` back, `?` help, `q` quit.

## Proof in CI

`crates/nh/tests/tui.rs` starts a server and a node with a fake `claude`, then a `python3` script runs `nh tui` in a pseudo terminal of 120 x 30. It waits for the node, opens the form with `n`, types the project and the prompt, sends with Enter, and waits until the screen shows `COMPLETED`, the result and the changed files. Unit tests check the alerts, the filters, the form, the answer by number, and what the screens draw (with the `TestBackend` of ratatui). `mise run test` runs 52 tests; all pass.

## How to run the demo on the devices

1. Update `nh` on `pi` and `mac-1`. Start `nh server` on `pi` and `nh node` on `mac-1`.
2. On `mac-1`: `nh tui`. Press `n`, choose `mac-1`, write the project `neohar` and the prompt "Add a CONTRIBUTORS file. Ask me first which of two names to put in it: Nikodem or Niko.", press Enter.
3. On the iPhone: open an ssh client (for example Blink or Termius), connect to `mac-1` over the tailnet, run `nh tui`. Open the task, press `a`, type `2`, press Enter.
4. On `mac-1` the bell rings and a notification shows when the task completes. The task shows the result and the changed file.

## Where the code differs from the protocol or the architecture

| What | Why |
|---|---|
| The TUI reads the newest 200 tasks and filters them on the device, not with `tasks.list` filters. | One list gives the alerts for every task, whatever filter is on the screen. A page of 200 is small. |
| No node page yet. | The cards come with slice 6. |
| The harness of a new task is always `claude`. | Codex comes with slice 4. |

## Known limits

- Tasks older than the newest 200 do not show. `nh task ls --limit` and `nh task show` still find them.
- No scroll in the prompt field of the form: a long prompt wraps in the box.
