# neohar rebuild - the design pipeline

The flow in one line: settle the decisions, draw the system, fix the wire protocol, cut it into slices that each ship something usable.

| Stage | Job |
|---|---|
| `01_decide` | settle the open decisions |
| `02_architecture` | components, state, failure modes |
| `03_protocol` | messages between server, nodes, apps, agents |
| `04_slices` | the build plan in vertical slices |
| `05_build` | build one slice, prove it with its demo; runs once per slice |

Each stage's own `CONTEXT.md` holds its inputs, outputs and check.

Factory (stable, every run): `_shared/vision.md`, `_shared/devices.md`, `_shared/glossary.md`, `_shared/agent-clis.md`, `_shared/reuse.md`.
Shelf (accumulates): `decisions/`, one file per decision, `status: proposed | accepted | superseded`.
Product (new each pass): each stage's `output/`; `05_build/output/` has one folder per slice.

Status is whatever exists: a stage is complete when its `output/` holds an artifact and `check.md` there says `pass`. The `.gitkeep` that keeps an empty folder in git does not count. A decision is settled when its `status:` line says `accepted`; `python -I _tools/index.py decisions` rebuilds `decisions/_index.md` from those lines.

If a later stage finds a decision wrong, do not edit the stage output around it: set the decision to `superseded`, add a new one, and run the stages after it again.
