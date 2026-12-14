# Vision - what the rebuilt neohar is

Source: Nikodem's request of 2026-12-14 in the project thread. Change this file only when Nikodem changes the goal.

## In one paragraph

neohar becomes personal agent swarm software. Nikodem has several devices and wants to use all of them at the same time, controlled from one place: the MacBook and the phone. A central server manages everything and keeps the state. Each device runs a node that talks to the server. Each node has Claude Code and Codex installed, behind one abstraction. Nikodem sends a task to one node ("implement X on the MacBook"); the node reports progress and asks questions when needed. Agents can talk to the server and to each other.

## Components

| Component | Runs on | Job |
|---|---|---|
| server | one always-on host ([D02](../decisions/D02-server-host.md)) | the single source of truth: devices, tasks, messages, questions, results |
| node | every device in [devices.md](devices.md) | connects to the server, runs tasks through the agent runner, reports back |
| agent runner | inside each node | one interface over Claude Code and Codex ([D05](../decisions/D05-runner-abstraction.md)) |
| desktop app | MacBook | the control surface: devices, tasks, questions, results |
| mobile app | phone | the same control surface, plus notifications for questions |

## What we keep from the old neohar

The values, not the code by default: agents survive when a client quits, questions reach Nikodem on any device, every answer has a delivery record, the core owns the state and the UI only paints it. What code carries over: [reuse.md](reuse.md).

## Non-goals

- No terminal streaming and no live control of a Claude Code or Codex session. A task is a unit of work with progress, questions and a result.
- No multi-user, no teams, no hosted service. One person and the devices of that person.
- No plugin system or external adapter protocol: each agent CLI has its own adapter in the node.

## Done looks like

From the phone, Nikodem sends a task to the Windows PC, closes the app, gets a notification when the agent asks a question, answers it, and later reads the result and the diff summary. At the same time an agent on one MacBook delegates a sub-task to the Raspberry Pi and uses its answer.
