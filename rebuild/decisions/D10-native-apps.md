---
title: D10 framework of the native apps
description: which native toolkit the desktop app and the phone app use
status: proposed
---

# D10 - Which framework do the native apps use?

## Question
Nikodem chose native apps (2026-12-14, [D03](D03-tech-stack.md)). The desktop app runs on a MacBook. The phone platform is still open in [devices.md](../_shared/devices.md): the answer decides this.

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

## Consequences
Stage 02 names the client crate and the app targets. Push notifications go through APNs (iPhone, Mac) or FCM (Android) from the server, which replaces the Web Push of the old app.
