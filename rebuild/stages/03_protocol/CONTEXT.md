# 03_protocol - the wire between server, nodes, apps, agents

One job: fix every message that crosses a process boundary, and the task state machine.

## Inputs
- Working (this run): `../02_architecture/output/architecture.md`
- Reference (every run): `../../decisions/D04-agent-messaging.md`
- Reference (every run): `../../decisions/D05-runner-abstraction.md`
- Reference (every run): `../../decisions/D07-auth.md`
- Reference (every run): `../../decisions/D08-a2a.md`
- Reference (every run): `../../decisions/D09-sync-and-recovery.md`
- Reference (every run): `../../_shared/agent-clis.md`
- Reference (every run): `../../_shared/glossary.md`

Do NOT load: `_shared/reuse.md`, the old `crates/nh-proto/` types (D08 says which names to use).

## Process
1. If an input is missing or empty, stop and say which.
2. Check the CLI flags in `agent-clis.md` against the current official pages; update that file if they changed.
3. Write `protocol.md`: the connections (server to node and node to node over A2A, node to server push, app to server) and their auth; the Agent Card of a node with its extensions and the format of `node.toml`; the A2A extensions (event cursor of D09, the question of D05) with their URIs; the task state machine; each message as a table of fields with types; the MCP tools that a node gives an agent; the events each harness adapter maps to progress, question, done, failed.
4. Follow A2A v1.0 (`specification/a2a.proto` in the a2aproject/A2A repository) for every standard method and type; write only the extensions ourselves.

## Outputs
- `protocol.md` -> `output/`

## Check
A small model (or Nikodem) walks one task through `protocol.md` only: the phone sends a task to `win`, the agent asks a question, the phone answers, the agent delegates to `pi`, `win` sleeps and wakes, the result comes back. Every step must name its message, and the server's replica must be right at the end. Write `output/check.md`: `pass`, or `fail: <the step with no message>`.
