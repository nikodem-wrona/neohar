# Reuse - what the old neohar gives the rebuild

The old code is a supervisor of interactive terminal panes on one Mac. The rebuild is a server with headless nodes. So most of the old code does not carry over as-is, but some parts solve the same problem. Paths are from the root of this repository. The stack stays Rust ([D03](../decisions/D03-tech-stack.md)), and slice 1 deletes the old code ([D06](../decisions/D06-repo-strategy.md)): copy a carry-over part into the new crates before that.

## Carry over (same problem, small change)

| Old path | What it does | Use in the rebuild |
|---|---|---|
| `crates/nh-store/` | SQLite, state tables plus an event log in one transaction (transactional outbox), cursors, retention | the server's store: tasks, questions, messages, events. The pattern carries over even if the code does not. |
| `crates/nh-web/src/push/` | Web Push to phones: RFC 8291 encryption, VAPID (RFC 8292), retries, allowlist | only the retry and allowlist logic: native apps use APNs or FCM ([D10](../decisions/D10-native-apps.md)) |
| `crates/nh-web/src/tailscale.rs` | reads `tailscale status`, maps a port with `tailscale serve` | the server's listener on the tailnet ([D01](../decisions/D01-networking.md)) |
| `crates/nh-web/` pairing (`phone.pair_begin`, `POST /api/pair`) | pairs a phone with a one-time code | later, when sign-in stops being manual ([D07](../decisions/D07-auth.md)) |
| `crates/nh-redact/` | removes secrets from text | the node redacts progress, questions and results before they leave the device |
| `crates/nh-core/src/interaction/` | approvals, questions and plan reviews as `Interaction` objects with a recoverable delivery | the model of a question and its answer, with delivery records |

## Learn from, do not copy

| Old path | Why not copy |
|---|---|
| `crates/nh-agents/` | manifests and hook adapters for interactive `claude` and `codex` in a PTY. The rebuild runs them headless ([agent-clis.md](agent-clis.md)); the version and capability checks are still useful. |
| `crates/nh-core/src/hermes/` | an ACP client. ACP is one option for the runner ([D05](../decisions/D05-runner-abstraction.md)). |
| `crates/nh-remote/` | links to other machines over ssh with a framed protocol and reconnects. The rebuild uses A2A over the tailnet; the reconnect and queue logic is the part worth reading for the outbox of [D09](../decisions/D09-sync-and-recovery.md). |
| `crates/nh-proto/` | one crate owns every wire type and generates the TypeScript. Keep the rule, not the types. |
| `tools/eslint-plugin-neohar/` | enforces the thin-presentation rule. Keep the rule for the new apps. |

## Drop

`crates/nh-hold/`, `crates/nh-term/`, `packages/proto-wasm/`, the WebGL renderer and the pane layout: they exist for terminal panes, which are a non-goal ([vision.md](vision.md)). `apps/web/` and `packages/ui/`: the apps are native ([D10](../decisions/D10-native-apps.md)).
