# decisions - the shelf of choices that shape the rebuild

One file per decision, each a copy of `../_templates/decision.md`, named `Dnn-kebab-slug.md`. Never renumber: a new decision takes the next free number.

## Lifecycle
`status: proposed` (options and a recommendation) -> `accepted` (Nikodem chose; the Decision section says what and when) -> `superseded` (a later decision replaces it; link to it).

## Rules
- Only Nikodem moves a decision to `accepted`. An agent may write options and a recommendation.
- One home per fact: stage outputs link to a decision, they do not restate its reasoning.
- After a change of any status line, run `python -I _tools/index.py decisions` from `rebuild/`. Never edit `_index.md` by hand.
