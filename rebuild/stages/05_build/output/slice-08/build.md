# Slice 8 - Gemini: build notes

Status: built, waiting for the demo on the real devices. The plan is [slices.md](../../../04_slices/output/slices.md), section 8. Nikodem asked to build on before the checks of the earlier slices.

## The open points, checked first

The results are in [agent-clis.md](../../../../_shared/agent-clis.md), "Checked again on 2026-12-15":

- **Terms.** Since 2026-12-01 the Antigravity terms, as reported, allow the unmodified `agy` headless and as a tool of another harness, for one person. A violation suspends Antigravity access, not the Google account. Earlier forum replies said no, and users still report suspensions. **Nikodem reads the terms before he signs in to `agy` on a node.** The node uses `gemini` only for a task that names it (or `any` when Claude and Codex are not there).
- **MCP.** `agy` reads MCP servers only from its config files; no flag for one run.
- **Platforms.** Native on macOS, Linux arm64 (the Pi) and Windows x64 and arm64.

## What exists now

| Part | Where | What it does |
|---|---|---|
| Adapter | `crates/nh-runner/src/gemini.rs` | `agy --output-format stream-json [--sandbox] --dangerously-skip-permissions [--json-schema ...] [--conversation <id>] --prompt=<text>`. Reads `init`, `step_update` and `result`; a quota error is a usage limit. |
| Fallback | the same file | Without MCP, the adapter asks for `{status, summary, question, options}`. A `question` becomes the new `Outcome::Question`, which the node stores as a normal question. |
| MCP | `crates/nh-node/src/config.rs`, `crates/nh/src/main.rs` | `[harnesses] gemini = "agy"`, `gemini_mcp = false`. With `gemini_mcp = true`, `nh mcp` with no `--task` reads the task from `NEOHAR_TASK_ID`, which the adapter puts in the environment of `agy`. |
| Profiles | `crates/nh-node/src/rpc.rs` | `agy` has no read-only mode, so the node refuses `read-only` for `gemini`. |
| Card and UI | `crates/nh-node/src/card.rs`, `crates/nh/src/tui/app.rs` | The card names `{"id": "gemini", "cli": "agy", "mcp": ...}`; the form of `nh tui` offers `gemini`. |

## Proof in CI

- `crates/nh/tests/gemini.rs`: the task of slice 2 with `--harness gemini` and a fake `agy` that checks the flags, asks "Which color?" in its JSON answer, and writes the answer after `nh task answer`. A `read-only` task for `gemini` is `REJECTED`.
- `crates/nh-runner/src/gemini.rs`: the arguments of each profile, a good run, a question, a quota error, and a failure with `authentication required`.

## How to run the demo on the devices

1. Read <https://antigravity.google/terms>. Install `agy` on `mac-1` and sign in once with `agy`. Restart the node: `nh nodes mac-1` lists `gemini`.
2. `nh task new --node mac-1 --project neohar --harness gemini "Ask me which color the button gets, then write it to COLOR"`. Answer with `nh task answer`.
3. Optional: add `neohar` to `~/.gemini/config/mcp_config.json` (see the README), set `gemini_mcp = true`, restart, and run a task that calls `report_progress`.

## Where the code differs from the plan or the architecture

| What | Why |
|---|---|
| `read-only` is refused for `gemini`. | The protocol mapped it to `--sandbox`, but the sandbox limits the terminal only; `agy` can still write files. |
| `edit-in-folder` uses `--sandbox --dangerously-skip-permissions`, not the default `auto` mode. | Without a person, an approval in `auto` mode is soft-denied and the run goes on without the action. |
| The MCP path is opt-in. | `agy` has no flag for a server of one run. The shared entry works only if `agy` gives its environment to the servers that it starts, which the docs do not say. |

## Known limits

- The form of a quota error is not documented; the adapter looks for "quota", "usage limit" and "rate limit" and waits 30 minutes.
- Without MCP, a Gemini agent has no `report_progress`, `find_nodes` or delegation tools.
- No test runs the real `agy`.
