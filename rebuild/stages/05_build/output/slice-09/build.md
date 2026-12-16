# Slice 9 - Permission requests: build notes

Status: built, waiting for the demo on the Mac. The plan is [slices.md](../../../04_slices/output/slices.md), section 9. Nikodem asked for it after the demo of slice 8: a task "open steam" ended with "the launch command needs approval that this session can't give", because nobody was at the terminal of `claude`.

## What exists now

| Part | Where | What it does |
|---|---|---|
| Wire | `crates/nh-a2a/src/ext.rs` | The reason `permission`, the type `Permission {tool, detail}` in the data part of a question, and the answers `Allow`, `Always allow` and `Deny`. |
| Decision | `crates/nh-node/src/permission.rs` | Rules (`Tool` or `Tool(pattern)` with `*`), the check of the custom profile, the project, the "always allow" rules and the one-time grants, then the question to the person and the wait of `[permissions] wait_secs`. |
| Tools | `crates/nh-node/src/local.rs`, `crates/nh-node/src/mcp.rs` | `approve` for `claude` (its `--permission-prompt-tool`) and `request_command` for `codex` and `gemini`, which runs an allowed command outside the sandbox. `nh mcp` lists only the tools in `NEOHAR_TOOLS`. |
| Answers | `crates/nh-node/src/rpc.rs` | An answer goes to a waiting agent at once, also while its turn runs. A later answer resumes the session with a prompt; "Allow" keeps a one-time grant. |
| Store | `crates/nh-store/src/node/permission.rs` | The tables `permission_rules` and `permission_grants`, and the column `questions.permission`. |
| Config | `crates/nh-node/src/config.rs` | `[[profiles.custom]]` (`id`, `base`, `description`, `allow`), `[[projects]] allow` and `[permissions] wait_secs` (default 600). The card lists the custom profiles. |
| Adapters | `crates/nh-runner/src/claude.rs`, `crates/nh-runner/src/codex.rs` | `claude` gets `--permission-prompt-tool mcp__neohar__approve`; Codex gets a rule to use `request_command`. A custom profile runs with the flags of its `base`. |
| UI | `crates/nh/src/tui/`, `crates/nh/src/cli.rs` | The TUI shows the tool and the command; `y` allows, `A` always allows, `n` denies. The CLI prints the command and the numbers to answer with. |

## Proof in CI

- `crates/nh/tests/permissions.rs`: a fake `claude` checks the flags and calls `approve` three times. `say hi` passes on a rule of the profile `desktop`; `open -a Steam` waits, and `nh task answer <ref> 1` allows it while the turn runs; nobody answers `rm -rf build` in 5 s, so the agent ends its turn, and `nh task answer <ref> 2` resumes the task, which then completes.
- `crates/nh-node/src/permission.rs`: the rules (also that `Bash(open -a *)` does not allow `open -a Steam; rm -rf ~`), the detail of each tool, the answers, and a command run.
- `crates/nh-store/src/node/permission.rs`, the TUI tests and the adapter tests.

## How to run the demo on the devices

1. On `mac-1`, update `nh` and restart the node.
2. `nh task new --node mac-1 "open steam"`. `nh tui` shows the task in `INPUT_REQUIRED` with `Bash: open -a Steam`. Press `y`: Steam opens and the task completes.
3. Add to `node.toml`, restart the node, and run `nh task new --node mac-1 --profile desktop "open steam"`. Steam opens with no question.

   ```toml
   [profiles]
   allowed = ["edit-in-folder", "desktop"]

   [[profiles.custom]]
   id = "desktop"
   base = "edit-in-folder"
   allow = ["Bash(open -a *)"]
   ```

4. Optional: a task that needs a command, and no answer for 10 minutes. The task stays `INPUT_REQUIRED`; the answer resumes it.

## Where the code differs from the plan or the architecture

| What | Why |
|---|---|
| The agent waits for the answer a limited time, then ends its turn. | A person can be away for hours. The wait keeps the fast path when the person is there; the end of the turn keeps the task safe when the node restarts or sleeps. Claude Code's `defer` hook would also work, but it needs a hook config for each run. |
| Codex does not send its own approvals. Its agent calls `request_command`, and the node runs the command. | `codex exec` has no way to send an approval out of the process; `approval_policy` stays `never`. |
| "Always allow" keeps the exact command, not a pattern. | A pattern from one answer would allow more than the person saw. Patterns go in `node.toml`. |
| `profiles.allowed` must name profiles that exist. | A custom profile is checked at start, so a typo does not reject tasks later. |

## Known limits

- Gemini runs with `--dangerously-skip-permissions`, so it asks only with `request_command` when `gemini_mcp` is on.
- A `read-only` task does not ask: it stays in `dontAsk`.
