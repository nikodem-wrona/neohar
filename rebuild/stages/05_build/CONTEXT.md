# 05_build - build one slice

One job: build the next slice of the plan in the code outside `rebuild/`, and prove it with its demo.

## Inputs
- Working (this run): `../04_slices/output/slices.md`, the section of the slice
- Working (this run): `../03_protocol/output/protocol.md`
- Working (this run): `../02_architecture/output/architecture.md`
- Reference (every run): `../../_shared/agent-clis.md`
- Reference (slice 1 only): `../../_shared/reuse.md`, `../../decisions/D06-repo-strategy.md`

Do NOT load: the other slices' build notes, unless the slice depends on a change they record.

## Process
1. If an input is missing or empty, stop and say which.
2. Make a folder `output/slice-NN/`.
3. Build what the slice adds, in the crates of the architecture. Run `mise run check` and `mise run test` until both pass.
4. Write `output/slice-NN/build.md`: what exists now, how to run the demo, and each place where the code differs from the protocol or the architecture, with the reason. A difference that changes the wire also goes into `protocol.md` in the same pull request.
5. Open one pull request for the slice.

## Outputs
- `build.md` -> `output/slice-NN/`
- `check.md` -> `output/slice-NN/`

## Check
Nikodem runs the demo of the slice on the real devices, and writes `pass` (or `fail: <why>`) as the first line of `output/slice-NN/check.md`. The next slice starts only after `pass`.
