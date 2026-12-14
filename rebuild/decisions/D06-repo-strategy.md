---
title: D06 where the new code lives
description: this repository or a new one, and what happens to the old app
status: proposed
---

# D06 - Where does the new code live?

## Question
The old app works and is released (v2.1.0). The rebuild shares almost no runtime with it.

## Options
| Option | For | Against |
|---|---|---|
| This repository: tag the last old release, build the new system in new top-level folders, delete the old code when slice 1 replaces daily use | keeps the name, the history, the CI and the release flow; the reusable parts are next door | for a while two systems share CI, `mise` tasks and `AGENTS.md` |
| A new repository | clean start, no old CI noise (main CI is red now from cargo-deny advisories and a hook test) | loses history; copies tooling by hand |

## Recommendation
This repository, with the old app frozen at its last tag. Before slice 1 lands, fix or gate the red CI checks so the new code starts on a green main.

## Decision

## Consequences
Decides where stage 04's slices put their code and whether `AGENTS.md` at the root changes in slice 1.
