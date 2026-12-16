---
title: D02 where the server runs
description: Raspberry Pi, a MacBook or a small cloud VM
status: accepted
---

# D02 - Where does the server run?

## Question
The server keeps the registry, the replica of every task and the outbox, and the apps reach the swarm only through it, so it must be on whenever Nikodem works. A MacBook sleeps, so it is a poor host.

## Options
| Option | For | Against |
|---|---|---|
| Raspberry Pi at home | always on, cheap, at home, already in the swarm | SD cards fail under write load (use an SSD); home power or internet cuts stop everything; arm64 builds |
| Small cloud VM, on the tailnet only | best uptime, backups by the provider | monthly cost; state of private work leaves the house |
| One MacBook | fastest to start | sleeps; the swarm stops when the lid closes |

## Recommendation
The Raspberry Pi, with the database on an SSD and a nightly backup to another device. The Pi also runs a node. The server must stay small enough that moving it to a VM later is a copy of one binary and one database file.

## Decision
The Raspberry Pi. Nikodem, 2026-12-14.

## Consequences
The server builds for Linux arm64. It must run well with little memory: no heavy runtime.
