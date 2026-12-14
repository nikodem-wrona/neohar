---
title: D09 state sync and recovery
description: who owns which state, how the server's replica stays current, and how each part recovers after a crash or sleep
status: accepted
---

# D09 - How do state sync and recovery work when nodes own their tasks?

## Question
With full A2A ([D08](D08-a2a.md)), a task's state lives on the node that runs it. The apps still need one view of everything, a MacBook sleeps, and any process can crash. Stage 02 needs the ownership and sync rules before it can draw the system.

## Options
| Option | For | Against |
|---|---|---|
| A. One writer per task, event logs with cursors: the node that runs a task is the only writer of it; each node appends every change to a local log with a sequence number; the server pulls and is pushed these events and keeps a replica | no conflicts to merge, because nothing has two writers; simple to test; a lost server is rebuilt from the nodes | one more A2A extension (`events since cursor`) |
| B. Replicated database (for example CRDTs or a synced SQLite) on every device | any device can write anything | conflict rules for tasks that run real code are hard to reason about; heavy for the Pi |
| C. Only push notifications, no cursors | no extension | a missed webhook (server down, node asleep) is a silent hole |

## Recommendation
A. The rules:

1. **Ownership.** A node owns its tasks: status, progress, questions, artifacts, harness session ids. The server owns the node registry, the apps' sign-ins, the outbox of messages that wait for a sleeping node, and the delivery record of each answer. Nobody else writes these.
2. **Log.** Each node stores tasks in SQLite with an append-only event log: `(node_id, seq, task_id, event)`, where the event is an A2A `TaskStatusUpdateEvent` or `TaskArtifactUpdateEvent`. The state row and its event go in one transaction (the transactional outbox of the old `nh-store`, see [reuse.md](../_shared/reuse.md)).
3. **Live sync.** Each event goes to the server as an A2A push notification, with its `seq`. The server applies events in order and stores the last `seq` of each node.
4. **Catch-up.** When the server sees a gap in `seq`, when a node comes back online, or when the server starts, it calls a small A2A extension on the node: events after `seq`, in pages. `ListTasks` is the fallback for a full resync.
5. **Delivery to a sleeping node.** The server keeps each `SendMessage` for an offline node in its outbox and retries with back-off. Every message has a `messageId`; the node ignores an id it has seen, so a retry never starts a task twice.
6. **Node restart.** On start, a node reads its log. A task that was `WORKING` when the node stopped resumes its harness session with a "continue" prompt if the session id exists, else it goes to `FAILED` with the reason. A task in `INPUT_REQUIRED` stays there.
7. **Server loss.** Delete the replica and resync from every node's log (rule 4). Only server-owned state needs a backup: the registry, sign-ins and the outbox.
8. **Clocks.** Order comes from `seq` per node, never from wall clocks across devices.

## Decision
The recommendation, as proposed. Nikodem, 2026-12-14.

## Consequences
Stage 03 defines the cursor extension, the push payload with `seq`, and the dedup of `messageId`. Stage 04 puts recovery tests (kill the server, sleep a node, drop a webhook) in the slice that adds the second node.
