# CLAUDE.md

@AGENTS.md

## Skills of Claude Code

- `/install-app` (optional, macOS only) builds `neohar.app` from the working tree, installs it in `~/Applications` (the panes continue to run during the update) and installs the hooks of Claude Code and Codex again. It never stops or replaces an `nh daemon`.
- `/icm-architect` (third party, MIT, from [RinDig/icm-architect](https://github.com/RinDig/icm-architect) at commit `8bc2f56`) designs an ICM workspace, where the folder structure is the agent architecture, or restructures a folder into one. Its `scripts/` are optional Python 3. The page that `viz.py` writes loads Cytoscape and marked from cdn.jsdelivr.net.

## Agents of Claude Code

- `docs-updater` (`.claude/agents/docs-updater.md`) makes the documentation agree with the code. It knows each place of the documentation: `README.md`, `AGENTS.md`, `CLAUDE.md`, `CONTRIBUTING.md`, `SECURITY.md`, the GitHub templates, `website/`, the READMEs under `tests/` and `.claude/`. It runs the generators, edits the hand-written pages and runs `mise run check:docs`. It does not commit unless you ask.
