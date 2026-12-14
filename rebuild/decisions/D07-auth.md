---
title: D07 auth of nodes and apps
description: how the server knows a node or an app is Nikodem's
status: accepted
---

# D07 - How does the server trust a node or an app?

## Question
A node runs code on a device. Anyone who can send it a task controls that device, so the server must know each client.

## Options
| Option | For | Against |
|---|---|---|
| Enrollment: the server shows a one-time code; the node or app trades it for a long-lived token, stored in the OS keychain; tokens can be revoked per device | the old app pairs phones this way ([reuse.md](../_shared/reuse.md)); works with or without Tailscale | one more screen |
| Tailscale identity only (`tailscale whois` on each connection) | no tokens | ties security to one vendor; any device on the tailnet is trusted |

## Recommendation
Enrollment tokens, on top of the tailnet of [D01](D01-networking.md). Each task records which client created it.

## Decision
Manual to start. Nikodem, 2026-12-14: Nikodem sets up the trust by hand at first. Proposal for that manual step: a shared secret per device in a config file, sent as a bearer token on every A2A call, on top of the tailnet. Enrollment codes can come later as their own decision.

## Consequences
Stage 03 puts a bearer token on every A2A call and every app connection. The Agent Card of each node declares that scheme. The node also enforces a list of folders where tasks may run.
