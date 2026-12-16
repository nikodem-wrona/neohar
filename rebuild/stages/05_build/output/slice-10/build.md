# Slice 10 - The Mac app: build notes

Status: built, waiting for the demo on the Mac. The plan is [slices.md](../../../04_slices/output/slices.md), section 10. Nikodem started it on 2026-12-16, when `nh tui` worked on the Mac ([D11](../../../../decisions/D11-terminal-ui-first.md)). The framework is the one of [D10](../../../../decisions/D10-native-apps.md): SwiftUI, one Swift package, and a Rust client behind UniFFI.

## What exists now

| Part | Where | What it does |
|---|---|---|
| Client | `crates/nh-client` | `card_lines` moved here from the CLI, so the CLI, `nh tui` and the apps show the same node page. `Client::take_changes` gives the `changed` notifications to one task while other tasks share the client for calls. |
| Bindings | `crates/nh-apple` | `nh-client` behind UniFFI. `Swarm` keeps one connection (its own tokio runtime), connects again every 2 s after a loss, subscribes to `nodes`, `tasks` and the open task again on each new connection, and gives `connected`, `disconnected` and `changed` to a `Listener` of the app. Its calls (`nodes`, `tasks`, `task`, `node_card`, `create`, `answer`, `cancel`, `retry`) are `async` in Swift. The records (`TaskItem`, `TaskInfo`, `TaskQuestion`, `NodeCard`, ...) are flat shapes made from the app API types of `nh-a2a`, which stay the only home of the wire. `tasks` also gives the alerts: a task that waits for the person (not for a child) or that ended since the last list, with the open question. `load_config` reads `cli.toml` as the CLI does. `answer_text` turns "2" into the second option, as `nh tui` does. |
| Swift package | `apps/apple/Package.swift` | `nh_appleFFI` (the C header and the module map of `libnh_apple.a`), `NeoharKit` (the generated bindings, `SwarmStore`, the settings and the labels; for the Mac app and the later iPhone app), `NeoharMac` (the SwiftUI app) and `NeoharKitTests`. |
| Store | `apps/apple/Sources/NeoharKit/SwarmStore.swift` | An `@Observable` store on the main actor: the nodes, the tasks, the open task, the cards, the status line. It reads again what `changed` names; a change during a read gives one more read, not one for each change. |
| Mac app | `apps/apple/Sources/NeoharMac` | A three-column window: the sidebar (filters by state with counts, the nodes with online, running and queued), the task list, and the task page (prompt, the open question with its options or Allow, Always allow and Deny, a free answer, the delegated tasks and the parent, the result, the changed files, the history). The toolbar cancels (with a confirmation) or retries (with an optional text). ⌘N opens the new task form: the node, and the projects, profiles and harnesses of its card. "Show Card" on a node shows its page. The settings (⌘,) take a server, a token and an app id; empty fields use `cli.toml`. The Dock badge counts the tasks that wait for the person. |
| Notifications | `apps/apple/Sources/NeoharMac/Notifier.swift` | A notification for each alert. A question has an "Answer" field (a number picks an option); a permission request has Allow, Always allow and Deny. A click opens the task. |
| Build | `apps/apple/build.sh`, `mise run build:mac`, `mise run test:mac` | Builds `uniffi-bindgen` and `nh-apple` (release), writes the Swift bindings, runs `swift build` (and `swift test`), and makes `target/apple/neohar.app` (bundle id `dev.neohar.mac`), signed ad hoc. `--install` copies it to `~/Applications`. |
| CI | `.github/workflows/ci.yml`, job `mac-app` | `mise run test:mac` on `macos-15`. |

## Proof in CI

- `crates/nh-apple/tests/swarm.rs`: a `Swarm` against a fake app API on 127.0.0.1 says `hello` with the token, subscribes, reads the nodes, gets a `changed`, and connects again after the server closes the connection. With no token it says so and does not connect.
- `crates/nh-apple/src/model.rs` and `config.rs`: the alerts (questions and ends only, none for a wait for a child, none on the first list), the result and the changed files of a task, the projects, profiles and harnesses of a card, the number of an option, and the order of `cli.toml` and the environment.
- `apps/apple/Tests/NeoharKitTests`: the times of the server, a call into the Rust library through the bindings (so the link works), the settings over `cli.toml`, and a label.

## How to run the demo on the devices

1. On `mac-1`: `mise install`, then `mise run build:mac -- --install`. It needs the Xcode command line tools (Swift 5.10 or later).
2. Open `~/Applications/neohar.app`. Allow its notifications. The status bar says "Connected to ws://pi:7700/app" when `cli.toml` has the server and the app token of `nh tui`; else put them in the settings (⌘,).
3. ⌘N: node `win`, a project of its card, and a prompt that makes the agent ask a question, for example "Ask me which of two names to use for a new file, then make it".
4. Switch to another app. The notification "win waits for you" comes with the question; type the answer (or the number of an option) in it.
5. The task goes on. Read the result and the changed files on its page.

## Where the code differs from the plan or the architecture

| What | Why |
|---|---|
| The UniFFI layer is a new crate, `nh-apple`, on top of `nh-client`, not attributes in `nh-client`. | The CLI and `nh tui` do not need UniFFI, its build-time code generator, or a `staticlib`. The wire types stay in `nh-a2a`; `nh-apple` has only the shapes that the apps show. |
| The Swift package builds with `swift build` and `build.sh`, with no Xcode project. | A project file is hard to review and to merge. The command line tools are enough, also on CI. The iOS target will need an Xcode project or `xcodebuild` for signing. |
| The app finds the server in `cli.toml`, or in its settings (in the user defaults). | A Mac where `nh tui` works needs no setup. The token in the user defaults is as safe as the one in `cli.toml`; the Keychain would ask again after each ad hoc signed build. |
| The alerts come from `Swarm::tasks`, in Rust. | The rule (questions and ends, not a wait for a child, not on the first list) is the same for the Mac and the iPhone, and it has unit tests. |
| `push.register` and APNs are not here. | They come with the iPhone app ([D11](../../../../decisions/D11-terminal-ui-first.md)). The Mac app notifies while it runs; it stays open when its window closes. |

## Known limits

- The app reads the newest 200 tasks, as `nh tui`.
- The app is signed ad hoc: the first open may need a right click and Open.
- No iPhone target yet; `NeoharKit` is ready for it.
- With the command line tools only (no Xcode), `build.sh` builds against the newest SDK where `@State` is not a macro, because the SwiftUI macro plugin comes only with Xcode. The tests use Swift Testing, because the command line tools have no XCTest. On `mac-1` (macOS 27, Swift 6.4) the command line tools also had stale `PackageDescription` interface files of Swift 5.10 that stop every `Package.swift` from loading; reinstall the command line tools (or remove those two files) to fix it.
