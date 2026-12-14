# Agent CLIs - the headless modes the runner can use

Checked on 2026-12-14 against the official pages below. Both harnesses run on Nikodem's subscriptions, signed in on each device, never on API keys ([vision.md](vision.md)). The CLIs change often: check the flags again before stage 03 and before each slice that touches the runner.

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

## What both give the runner

Start with a prompt in a folder, get a session id, read structured events, end with a final message, resume the session with a new prompt, attach MCP tools. That common shape is the runner interface of [D05](../decisions/D05-runner-abstraction.md).
