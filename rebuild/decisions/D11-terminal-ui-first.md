---
title: D11 terminal UI first, native apps later
description: the first control surface is a terminal UI that talks to the server; the SwiftUI apps wait for a working product
status: accepted
---

# D11 - What is the first control surface?

## Question
[D10](D10-native-apps.md) picked SwiftUI apps for the Mac and the iPhone. Two native apps are a lot of work before the swarm itself works.

## Options
| Option | For | Against |
|---|---|---|
| A terminal UI first (`nh tui`, Rust, ratatui), a client of the app API; the native apps after a working product | one language, in the same workspace as the server and the node; tests the app API early; runs on every device, and on the iPhone through ssh over the tailnet | no push notifications to the phone until the iPhone app; less pleasant on a phone screen |
| Native apps from the start | best experience from day one | two apps to build before the core is proven |

## Recommendation
The terminal UI first.

## Decision
Terminal UI first. Nikodem, 2026-12-15: "lets first create frontend in terminal that will talk to the server instead of native desktop and mobile apps. These will come later when we have working product." [D10](D10-native-apps.md) still holds for the later apps.

## Consequences
- `nh tui` speaks the app API ([protocol](../stages/03_protocol/output/protocol.md), section 11), the same as the later apps. The app API does not change.
- `nh-client` is a plain Rust crate used by the CLI and the TUI; its UniFFI bindings and `apps/apple/` come with the native apps.
- APNs and `push.register` come with the native apps. Until then a question reaches Nikodem when the TUI is open: the TUI rings the terminal bell and, on macOS, shows a native notification. From the phone, Nikodem can run `nh tui` over ssh (for example in an iOS ssh client) on the tailnet.
