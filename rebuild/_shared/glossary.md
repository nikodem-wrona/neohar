# Glossary - one meaning per word

| Word | Meaning |
|---|---|
| server | the process on the Pi that keeps the node registry and a replica of every task; the apps talk only to it |
| node | the process on a device that runs agents there; an A2A agent that owns the state of its own tasks |
| device | a machine in [devices.md](devices.md); a device has at most one node |
| app | the desktop app or the mobile app; it shows and changes state only through the server |
| agent | one Claude Code, Codex or Gemini session that works on a task |
| harness | the CLI behind an agent: `claude`, `codex` or `agy` (Gemini) |
| runner | the node's one interface over the harnesses ([D05](../decisions/D05-runner-abstraction.md)) |
| card | a node's A2A Agent Card: its description, skills and projects (by Nikodem) and harnesses, tools and hardware (detected) |
| task | an A2A task on one node: prompt, folder, harness, state, progress, result |
| progress | a short status update from a running task; not a stream of tokens |
| question | a task's request for a person's answer; the task waits until it gets one |
| message | an A2A message from a person or an agent to a task ([D04](../decisions/D04-agent-messaging.md), [D08](../decisions/D08-a2a.md)) |
| replica | the server's copy of every node's tasks, kept current by events with a sequence number ([D09](../decisions/D09-sync-and-recovery.md)) |
| outbox | messages the server holds for a node that is offline |
| delegation | a task that an agent creates on another node |
| result | the end of a task: summary, changed files, success or failure |
