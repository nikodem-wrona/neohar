# Agent CLIs - the headless modes the runner can use

Checked on 2026-12-14 against the official pages below. All three harnesses run on Nikodem's subscriptions, signed in on each device, never on API keys ([vision.md](vision.md)). The CLIs change often: check the flags again before stage 03 and before each slice that touches the runner.

## Claude Code

Source: <https://code.claude.com/docs/en/headless> (the Agent SDK via `claude -p`).

- `claude -p "<prompt>"` runs one task without a terminal UI. Exit code 0 on success.
- `--output-format json` gives the result, `session_id` and usage (its cost figure is an estimate; the swarm ignores it). `stream-json` gives one JSON event per line; a `result` message ends each turn.
- `--resume <session_id>` continues a specific session with a new prompt. This is how a node sends the answer to a question.
- `--json-schema '<schema>'` with `--output-format json` puts schema-valid output in `structured_output`.
- `--permission-mode auto | acceptEdits | dontAsk`, `--allowedTools`, `--permission-prompts none` control approvals in an unattended run. A run that needs an approval and has no host for it is denied.
- `--mcp-config <file-or-json>` gives the agent MCP servers: the node can give each agent a small MCP server for `ask_question`, `send_message`, `delegate` ([D04](../decisions/D04-agent-messaging.md)).
- Do not use `--bare`: it needs `ANTHROPIC_API_KEY` and does not use the subscription login.
- Agent SDK for TypeScript and Python: the same loop as a library, with a `canUseTool` callback for approvals.

## Codex

Source: <https://learn.chatgpt.com/docs/non-interactive-mode> (redirect of developers.openai.com/codex/noninteractive).

- `codex exec "<prompt>"` runs one task. `-` reads the prompt from stdin. `-C <dir>` sets the folder.
- `--json` gives JSON Lines: `thread.started`, `turn.started`, `turn.completed`, `turn.failed`, `item.*` (agent messages, commands, file changes, MCP tool calls, plan updates), `error`.
- `codex exec resume <SESSION_ID> "<prompt>"` continues a session.
- `--sandbox workspace-write | danger-full-access` (default read-only); `--approve-for-me` routes approvals through automatic review.
- `--output-schema <file>` enforces a JSON Schema on the final message; `-o <path>` writes the final message to a file.
- A TypeScript SDK exists. Do not set `CODEX_API_KEY`: the node uses the ChatGPT sign-in of the device.

## Gemini (Antigravity CLI, `agy`)

Sources: <https://antigravity.google/docs/cli/headless/>; the Gemini CLI README (<https://unpkg.com/@google/gemini-cli@0.71.1/README.md>) says Google AI Pro and Ultra access moved to Antigravity CLI, and Gemini CLI is for Gemini Code Assist Standard or Enterprise and API keys. So the Gemini harness of a subscription is `agy`, not `gemini`.

- `agy -p "<prompt>"` runs one prompt and exits. `--print-timeout` limits it (default: no limit).
- `--output-format json` gives `conversation_id`, `status` (`SUCCESS, ERROR, CANCELED, INTERRUPTED, INVALID, WAITING, RUNNING`), `response`, `usage`. `stream-json` gives NDJSON events `init`, `step_update` (steps of type `user_input`, `agent_response`, `tool`, `checkpoint`, subagent), `result`.
- `--conversation <id>` continues a specific conversation; `--continue` the most recent one. `--input-format stream-json` keeps several turns in one process.
- `--json-schema` puts schema-valid output in `structured_output`.
- Permissions: `--mode` (default `auto` where available), `--dangerously-skip-permissions`, `--sandbox`, and `permissions.allow` rules in `~/.gemini/antigravity-cli/settings.json`. An action that needs approval and gets none is soft-denied; the run goes on.
- Auth: headless runs use the cached credentials of an earlier interactive `agy` login on the device; with none, the run fails with `authentication required`.
- Use from another program: a reply on the Google AI developers forum (2026-09-15, not an official document) says a local app may run `agy -p` as a child process with the cached sign-in, on the same subscription limits: <https://discuss.ai.google.dev/t/is-external-orchestration-of-antigravity-cli-headless-mode-supported-with-account-based-usage/183051>. Check the terms before slice work on this adapter.

Checked again on 2026-12-15, for slice 8:

- **Terms.** Google changed the Antigravity terms on 2026-12-01. Reports of the change say that the unmodified `agy` may run headless and as a tool or subagent of another harness, configured with MCP servers, hooks and rules. Not allowed: OAuth tokens outside the official runtime, a changed or bypassed runtime, `agy` as a raw model proxy for another agent loop, and one subscription for more than one person. A violation suspends Antigravity access (not the Google account), with an appeal. Before 2026-12-01, forum replies said the opposite for consumer plans, and users still report suspensions. neohar starts the unmodified `agy -p`, which runs its own loop, for one person. Sources: <https://thenewstack.io/google-antigravity-orchestration-terms/>, <https://mangodeveloper.com/articles/google-antigravity-december-1-terms-update-agent-harnesses-bans>, <https://discuss.ai.google.dev/t/section-6-b-clarification-technical-boundary-between-permitted-headless-agy-cli-hooks-mcp-and-prohibited-raw-model-proxy/210790> (forum, not an official document). Nikodem reads the terms at <https://antigravity.google/terms> before he turns the harness on.
- **MCP.** <https://antigravity.google/docs/cli/mcp>: `agy` reads `~/.gemini/config/mcp_config.json` and `<workspace>/.agents/mcp_config.json` (`mcpServers` with `command`, `args`, `env`). There is no flag for one run. Tools load lazily through `call_mcp_tool` unless `"eager": true`. So the adapter cannot give each task its own server; see protocol section 10.
- **Platforms.** <https://learn.arm.com/install-guides/antigravity/> installs `agy` on Linux arm64 and macOS with `curl -fsSL https://antigravity.google/cli/install.sh | bash`. A community Chocolatey package (not from Google) installs Google's native `cli_windows_x64.exe` or `cli_windows_arm64.exe`, so `agy` runs natively on Windows.
- **Headless flags.** <https://antigravity.google/docs/cli/headless/>: no read-only mode; `--sandbox`, `--dangerously-skip-permissions`, `--conversation`, `--json-schema`; events `init`, `step_update`, `result` with `status`, `response`, `error`, `structured_output`. The form of a quota error is not documented.

## What all three give the runner

Start with a prompt in a folder, get a session id, read structured events, end with a final message (or schema-valid output), resume the session with a new prompt. Claude Code and Codex also attach MCP tools; for `agy` that is not confirmed. That common shape is the runner interface of [D05](../decisions/D05-runner-abstraction.md).
