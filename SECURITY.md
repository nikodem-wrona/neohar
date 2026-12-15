# Security policy

## Supported versions

Only the latest commit of `main` is supported while the rebuild is in progress.

## Report a vulnerability

Do not report a vulnerability in a public issue, a pull request or a discussion. Use the private vulnerability reporting of GitHub: open the **Security** tab of the repository and click **Report a vulnerability**. Give the commit, the operating system, the steps to reproduce the problem and its effect.

## Scope

In scope:

- **The node** (`nh node`): the A2A endpoint, the check of the bearer token, the allowlist of project folders and the permission profiles, the redaction of text before it leaves the device.
- **The server** (`nh server`): the push endpoint, the app API, the tokens of nodes and apps.
- **The CLI** (`nh`) and its config files.

Not in scope:

- Claude Code, Codex, Gemini and their permission systems. Report a problem in a harness to its vendor.
- Tailscale. neohar trusts the tailnet as its outer wall.
- An attacker who can already read your config files or run code as your user.
