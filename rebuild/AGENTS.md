# neohar rebuild - the agent swarm workspace

This workspace plans the rebuild of neohar as a personal agent swarm: a node on each device is an A2A agent that runs Claude Code, Codex and Gemini, a server on the Pi keeps the registry and a replica of every task, and native desktop and phone apps control them. What leaves it: accepted decisions, an architecture, a protocol and a build plan of vertical slices.

## Where things live

| Folder | What it holds |
|---|---|
| `_shared/` | factory: the vision, the devices, the glossary, the agent CLIs, what the old code gives us |
| `decisions/` | shelf: one file per open or settled decision, each with a `status:` line |
| `stages/` | the design pipeline, in execution order; each stage writes to its `output/` |
| `_templates/` | blank starters: a new decision is a copy of `decision.md` |
| `_tools/` | `links.py` checks every link and input path; `index.py` writes `decisions/_index.md` |

## Route by what just happened

| If | Go to | Then stop at |
|---|---|---|
| starting, or a decision is still `proposed` | [01_decide](stages/01_decide/CONTEXT.md) | Nikodem accepts each decision |
| a new question comes up | copy [decision.md](_templates/decision.md) into `decisions/` | Nikodem accepts it |
| 01_decide passed its check | [02_architecture](stages/02_architecture/CONTEXT.md) | Nikodem reads the architecture |
| 02_architecture passed | [03_protocol](stages/03_protocol/CONTEXT.md) | the walk-through of one task |
| 03_protocol passed | [04_slices](stages/04_slices/CONTEXT.md) | Nikodem picks slice 1 |
| 04_slices passed, or the last slice's check passed | [05_build](stages/05_build/CONTEXT.md), the next slice | Nikodem runs the slice's demo |
| asked for status | `decisions/_index.md`, then `stages/*/output/` and any `check.md` | report what exists |

The pipeline and its rules in one screen: [CONTEXT.md](CONTEXT.md).

## The one rule

Nothing moves to the next stage until the last one's check passes. Slice 1 may delete the old app outside `rebuild/` ([D06](decisions/D06-repo-strategy.md)); copy what [reuse.md](_shared/reuse.md) keeps first.
