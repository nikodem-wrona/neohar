# Contributing to neohar

neohar is a personal project. Issues and pull requests are welcome. Read [AGENTS.md](AGENTS.md) first: it gives the layout, the commands and the fixed choices.

## Set up

```bash
mise install     # Rust, Bun, cargo-nextest, cargo-deny
mise run setup   # the commit-msg hook
```

## Send a pull request

1. Make a branch from `main`.
2. Run `mise run check` and `mise run test`. Both must pass.
3. If the change affects the wire, change `rebuild/stages/03_protocol/output/protocol.md` in the same pull request.
4. Give the pull request a title that is a Conventional Commit. GitHub squashes it into one commit with that title.

## Commit messages

`<type>(<scope>): <description>`, with at most 72 characters in the header. `scripts/commits.ts` has the types and the scopes. The description is an instruction in Simplified Technical English that starts with a verb in lowercase and has no period. A breaking change gets a `!` and a `BREAKING CHANGE:` footer. The commit-msg hook and CI lint each message.

## Conventions

- `thiserror` in libraries, `anyhow` only in the `nh` binary.
- No `unwrap()` outside tests. No `unsafe`.
- Wire types live only in `nh-a2a`.
- A test never reads or writes the real config or data folders, never uses the network outside `127.0.0.1`, and never runs a real harness: it uses a fake script.
- No `#[ignore]` to make a check pass.

## Report a bug

Open an issue. Give the version (`nh --version`), the operating system of each device, the steps, and what occurred. Remove tokens from the config files that you paste.

## License

By contributing, you agree that your contribution is under the [Apache License 2.0](LICENSE).
