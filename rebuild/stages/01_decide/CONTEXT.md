# 01_decide - settle the open decisions

One job: get every decision in `decisions/` to `accepted` (or `superseded`), so the later stages build on fixed ground.

## Inputs
- Working (this run): `../../decisions/_index.md`
- Working (this run): `../../decisions/`
- Reference (every run): `../../_shared/vision.md`
- Reference (every run): `../../_shared/devices.md`
- Reference (every run): `../../_shared/agent-clis.md`

Do NOT load: `_shared/reuse.md` (that is for stage 02), the old code under `crates/`.

## Process
1. Run `python -I _tools/index.py decisions` and read the index.
2. For each `proposed` decision: check its facts on the web if they can change (CLI flags, SDKs, protocols), tighten the options, keep one recommendation.
3. Put the open ones to Nikodem as short questions, at most four at a time. Write each answer into the decision's Decision section with the date, and set `status: accepted`.
4. A new question that comes up becomes a new decision file from `_templates/decision.md`.
5. Fill the `?` fields of `_shared/devices.md` from Nikodem's answers.

## Outputs
- the updated files in `decisions/` and `_shared/devices.md`
- `check.md` -> `output/`

## Check
A script-like act: every file in `decisions/` has `status: accepted` or `superseded`, and no `?` in `_shared/devices.md` changes a decision. A `?` that only names a model or a version may stay until the slice that touches that device. Write `output/check.md` with `pass` or `fail: <the decisions or fields still open>`.
