# 02_architecture - components, state, failure modes

One job: describe the system that the accepted decisions give, in one document a person can read in ten minutes.

## Inputs
- Working (this run): `../01_decide/output/check.md` (must say `pass`)
- Reference (every run): `../../decisions/`
- Reference (every run): `../../_shared/vision.md`
- Reference (every run): `../../_shared/devices.md`
- Reference (every run): `../../_shared/reuse.md`
- Reference (every run): `../../_shared/glossary.md`

Do NOT load: the full old crates (read only the files that `reuse.md` names, and only their module docs), `_shared/agent-clis.md` (stage 03).

## Process
1. If the check of 01 is missing or says fail, stop and say so.
2. Write `architecture.md` with these sections: Components (one paragraph each: server, node, runner, apps); State (what the server stores, as tables, and what a node may keep locally); Flows (one task end to end, a question and its answer, a delegation); Failure modes (node offline, server restart, harness crash, question never answered, delegation loop); Reuse (which rows of `reuse.md` become code, and in which new crate or folder).
3. Draw one diagram in a fenced `mermaid` block: devices, connections, the tailnet.
4. Link decisions by path; do not restate their reasoning.

## Outputs
- `architecture.md` -> `output/`

## Check
Nikodem reads `architecture.md` and either edits it in place or writes `pass` as the first line of `output/check.md`.
