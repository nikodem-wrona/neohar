---
title: D04 how agents talk to each other
description: through the server or directly, and with which tools
status: accepted
---

# D04 - How do agents talk to the server and to each other?

## Question
An agent must be able to report progress, ask a question, send a message to another agent and delegate a task to another node.

## Options
| Option | For | Against |
|---|---|---|
| Through the server only: the node gives each agent a small MCP server with tools such as `report_progress`, `ask_question`, `send_message`, `read_messages`, `delegate_task`, `list_nodes`; the node forwards each call to the server | one place records everything, so the apps can show it and nothing is lost when a node sleeps; works the same for both harnesses (both take MCP config) | one hop more |
| Direct node-to-node connections | lower latency | every node needs the address of every other one and open ports; state splits across devices |
| Shared files or a git repo as a mailbox | no protocol to build | no notifications, slow, hard to show in the apps |

## Recommendation
Through the server only, with MCP tools that the node provides. A delegated task is an ordinary task with a parent; its result goes back to the parent agent as a message.

## Decision
Through the server only. Nikodem, 2026-12-14. Revised the same day: Nikodem chose full A2A ([D08](D08-a2a.md)). Agents still never connect to anything themselves: they call MCP tools of their node. A delegation now goes from node to node over A2A, and the server sees it as a push target.

## Consequences
Stage 03 defines the tool list and the message shape. A delegation loop needs a depth limit. No spending limit (subscriptions, see [vision.md](../_shared/vision.md)).
