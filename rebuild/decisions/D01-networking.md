---
title: D01 networking between devices
description: how nodes, apps and the server reach each other at home and away
status: accepted
---

# D01 - How do the devices reach each other?

## Question
The server, four nodes and two apps must reach each other on the home network and away from it (the MacBook in a café, the phone on mobile data). Stage 02 cannot draw the connections without this.

## Options
| Option | For | Against |
|---|---|---|
| Tailscale tailnet: every device joins; nodes and apps dial the server's tailnet name | works through NAT with no open ports; encrypted; device identity for free; the old app already uses `tailscale serve` ([reuse.md](../_shared/reuse.md)); clients for macOS, Windows, Linux arm64, iOS, Android | depends on a third-party coordination service (free for personal use); the phone needs the Tailscale app on |
| Public server with TLS (VPS or port forward) | no client software on the devices | exposes the control plane of agents that run code to the internet; needs auth that must never fail |
| LAN only | simplest | nothing works away from home |

## Recommendation
Tailscale. Nodes and apps open one outbound connection (WebSocket over HTTPS) to the server and keep it open; no device needs an open port. A sleeping MacBook just shows as offline.

## Decision
Tailscale. Nikodem, 2026-12-14.

## Consequences
With full A2A ([D08](D08-a2a.md)), each node listens for A2A calls on its tailnet address, and the server listens for push notifications on its own. No port opens outside the tailnet. Auth still needs its own tokens ([D07](D07-auth.md)).
