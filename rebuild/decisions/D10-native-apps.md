---
title: D10 framework of the native apps
description: which native toolkit the desktop app and the phone app use
status: accepted
---

# D10 - Which framework do the native apps use?

## Question
Nikodem chose native apps (2026-12-14, [D03](D03-tech-stack.md)). The desktop app runs on a MacBook. The phone is an iPhone (Nikodem, 2026-12-14; [devices.md](../_shared/devices.md)).

## Options
| Option | For | Against |
|---|---|---|
| SwiftUI for macOS and iOS, one shared Swift package; a Rust client crate with the wire types, exposed with UniFFI | one UI codebase for Mac and iPhone; best native feel, notifications and widgets; the Rust types stay the one home of the protocol | Apple only: an Android phone would need a second app |
| Kotlin Multiplatform with Compose Multiplatform | Android, iOS and desktop from one codebase | less native on macOS; a JVM-side toolchain next to Rust |
| Flutter | one codebase everywhere | not truly native widgets; Dart next to Rust |
| Tauri 2 (desktop and mobile) | Rust all the way; the old team knows it | a webview, which is the opposite of "native" |

## Recommendation
SwiftUI with a shared Rust client crate, if the phone is an iPhone. If it is Android, Kotlin Multiplatform.

## Decision
SwiftUI for macOS and iOS, one shared Swift package, with a Rust client crate exposed through UniFFI. Nikodem, 2026-12-14 (the phone is an iPhone).

## Later
Deferred on 2026-12-15 by [D11](D11-terminal-ui-first.md): a terminal UI comes first, and the native apps come after a working product. The choice of SwiftUI stays.

Resumed on 2026-12-16 (Nikodem: "lets build native mac os desktop app now"), when the terminal UI worked: slice 10 builds the Mac app; the iPhone app comes later.

## Consequences
Stage 02 names the client crate and the app targets. The server sends push notifications through APNs to the iPhone and the Mac, which replaces the Web Push of the old app. The apps build with Xcode on a MacBook; CI for them needs a macOS runner.
