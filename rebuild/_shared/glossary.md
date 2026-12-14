# Glossary - one meaning per word

| Word | Meaning |
|---|---|
| server | the one process that keeps all state; every other part is its client |
| node | the process on a device that receives tasks and runs agents there |
| device | a machine in [devices.md](devices.md); a device has at most one node |
| app | the desktop app or the mobile app; it shows and changes state only through the server |
| agent | one Claude Code or Codex session that works on a task |
| harness | the CLI behind an agent: `claude` or `codex` |
| runner | the node's one interface over the harnesses ([D05](../decisions/D05-runner-abstraction.md)) |
| task | a unit of work sent to one node: prompt, folder, harness, status, progress, result |
| progress | a short status update from a running task; not a stream of tokens |
| question | a task's request for a person's answer; the task waits until it gets one |
| message | text from one agent (or person) to another agent, through the server ([D04](../decisions/D04-agent-messaging.md)) |
| delegation | a task that an agent creates on another node |
| result | the end of a task: summary, changed files, cost, success or failure |
