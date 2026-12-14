# 04_slices - the build plan in vertical slices

One job: cut the system into slices, each of which runs end to end on real devices and is useful on its own.

## Inputs
- Working (this run): `../03_protocol/output/protocol.md`
- Working (this run): `../02_architecture/output/architecture.md`
- Reference (every run): `../../decisions/D06-repo-strategy.md`
- Reference (every run): `../../_shared/devices.md`

Do NOT load: the old code, the other decisions (the architecture already carries them).

## Process
1. If an input is missing or empty, stop and say which.
2. Write `slices.md`: a numbered list of slices. Slice 1 is the thinnest path that works: delete the old app (D06), the server on `pi`, one node on `mac-1` as an A2A agent, one harness, a task from a CLI, progress and the result back. The native apps and the second node come in later slices; the recovery tests of D09 go in the slice that adds the second node.
3. For each slice: goal, what it adds (components and messages), which devices it touches, the demo that proves it, and the rough size (S, M, L).
4. Put anything optional at the end, marked optional.

## Outputs
- `slices.md` -> `output/`

## Check
Nikodem picks slice 1 and writes `pass` as the first line of `output/check.md`. Building starts there.
