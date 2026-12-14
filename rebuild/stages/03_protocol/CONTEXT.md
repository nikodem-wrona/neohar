# 03_protocol - the wire between server, nodes, apps, agents

One job: fix every message that crosses a process boundary, and the task state machine.

## Inputs
- Working (this run): `../02_architecture/output/architecture.md`
- Reference (every run): `../../decisions/D04-agent-messaging.md`
- Reference (every run): `../../decisions/D05-runner-abstraction.md`
- Reference (every run): `../../decisions/D07-auth.md`
- Reference (every run): `../../decisions/D08-a2a.md`
- Reference (every run): `../../_shared/agent-clis.md`
- Reference (every run): `../../_shared/glossary.md`

Do NOT load: `_shared/reuse.md`, the old `crates/nh-proto/` types (D08 says which names to use).

## Process
1. If an input is missing or empty, stop and say which.
2. Check the CLI flags in `agent-clis.md` against the current official pages; update that file if they changed.
3. Write `protocol.md`: the connections (node to server, app to server) and their auth; the task state machine; each message as a table of fields with types; the MCP tools that a node gives an agent; the events each harness adapter maps to progress, question, done, failed.
4. Use the A2A names of D08 for tasks, messages, parts and artifacts.

## Outputs
- `protocol.md` -> `output/`

## Check
A small model (or Nikodem) walks one task through `protocol.md` only: the phone sends a task to `win`, the agent asks a question, the phone answers, the agent delegates to `pi`, the result comes back. Every step must name its message. Write `output/check.md`: `pass`, or `fail: <the step with no message>`.
