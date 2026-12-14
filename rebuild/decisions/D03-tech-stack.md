---
title: D03 tech stack
description: languages and frameworks for the server, the node and the two apps
status: accepted
---

# D03 - Which tech stack?

## Question
The server must run on a Pi, the node on macOS, Windows and Linux arm64, the apps on a Mac and a phone. The old app is Rust plus React.

## Options
| Option | For | Against |
|---|---|---|
| A. TypeScript on Bun for server and node; React web UI | the official Claude Agent SDK and the Codex SDK are TypeScript, so the node uses them directly; one language end to end; shared types without a generator; `bun build --compile` makes one binary for each platform | less of the old Rust code carries over; long-running Bun on Windows is less proven |
| B. Rust for server and node; React web UI | reuses `nh-store`, `nh-web` push and pairing, `nh-redact`; small, robust binaries on the Pi | the node must drive the CLIs as child processes and parse their JSON events itself; two languages and a type generator again |
| C. Rust server, TypeScript node | each part in its best language | two languages and a protocol schema to keep in step |

For the apps, in every option:

| Option | For | Against |
|---|---|---|
| One React web app, served by the server: a PWA on the phone, a Tauri shell on the Mac | one UI to build; `apps/web/` and `packages/ui/` carry over; Web Push works on iOS for installed PWAs | a PWA is less native on the phone |
| A native mobile app (Expo or Swift) plus a desktop app | best phone feel | two or three UIs for one person |

## Recommendation
A for server and node, and one React web app for both screens. The node's main job is to drive Claude Code and Codex, and both ship TypeScript SDKs; speed of building beats reuse of Rust code that solved a different problem.

## Decision
Keep Rust (option B) for the server and the node. Nikodem, 2026-12-14. The node drives `claude` and `codex` as child processes and parses their JSON event output ([agent-clis.md](../_shared/agent-clis.md)). Apps: native, Nikodem, 2026-12-14 (which framework: [D10](D10-native-apps.md)). The `win` node runs natively on Windows, not in WSL, Nikodem, 2026-12-14.

## Consequences
Sets the language of the protocol types (stage 03) and which rows of [reuse.md](../_shared/reuse.md) are code and which are only patterns. Decide native Windows or WSL for the `win` node in the same answer.
