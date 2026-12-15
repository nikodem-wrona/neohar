# Vision - what the rebuilt neohar is

Source: Nikodem's request of 2026-12-14 in the project thread. Change this file only when Nikodem changes the goal.

## In one paragraph

neohar becomes personal agent swarm software. Nikodem has several devices and wants to use all of them at the same time, controlled from one place: the MacBook and the phone. A central server manages everything and gives one view of the state. Each device runs a node that talks to the server and to other nodes over the A2A protocol ([D08](../decisions/D08-a2a.md)). Each node has Claude Code, Codex and Gemini (through the Antigravity CLI) installed, behind one abstraction. Nikodem sends a task to one node ("implement X on the MacBook"); the node reports progress and asks questions when needed. Agents can talk to the server and to each other.

## Components

| Component | Runs on | Job |
|---|---|---|
| server | the Raspberry Pi ([D02](../decisions/D02-server-host.md)) | the registry of nodes, the replica of every task, the outbox for sleeping nodes, the push to the apps ([D09](../decisions/D09-sync-and-recovery.md)) |
| node | every device in [devices.md](devices.md) | an A2A agent: owns and runs its tasks through the agent runner, reports to the server |
| agent runner | inside each node | one interface over Claude Code, Codex and Gemini ([D05](../decisions/D05-runner-abstraction.md)) |
| terminal UI | any device, `nh tui` ([D11](../decisions/D11-terminal-ui-first.md)) | the first control surface: devices, tasks, questions, results; talks to the server only |
| desktop app | MacBook, SwiftUI ([D10](../decisions/D10-native-apps.md)), after a working product | the same control surface, native |
| mobile app | iPhone, SwiftUI, after a working product | the same, plus push notifications for questions |

## What we keep from the old neohar

The values, not the code by default: agents survive when a client quits, questions reach Nikodem on any device, every answer has a delivery record, the UI only paints what the server sends. What code carries over: [reuse.md](reuse.md). Nothing of the old code must stay ([D06](../decisions/D06-repo-strategy.md)).

## Non-goals

- No terminal streaming and no live control of a harness session. A task is a unit of work with progress, questions and a result.
- No multi-user, no teams, no hosted service. One person and the devices of that person.
- No rule that only the server keeps state: each node owns its tasks, and the server keeps a replica ([D08](../decisions/D08-a2a.md), [D09](../decisions/D09-sync-and-recovery.md)).
- No API keys and no spending limits: all three harnesses run on Nikodem's subscriptions, signed in on each device. A usage limit pauses a task; it never fails it.
- No plugin system or external adapter protocol: each agent CLI has its own adapter in the node.

## Done looks like

From the phone, Nikodem sends a task to the Windows PC, closes the app, gets a notification when the agent asks a question, answers it, and later reads the result and the diff summary. At the same time an agent on one MacBook delegates a sub-task to the Raspberry Pi and uses its answer.
