# Slice 6 - Node cards and discovery: build notes

Status: built, waiting for the demo on the real devices. The plan is [slices.md](../../../04_slices/output/slices.md), section 6. Nikodem asked to build on before the checks of the earlier slices.

## What exists now

| Part | Where | What it does |
|---|---|---|
| Wire types | `crates/nh-a2a/src/ext.rs` | `ToolInfo`, `DeviceInfo`, `NodeSummary`, `FindNodes`, `NodeCardRequest`, `CardPush`; the URNs of the tools and device extensions; `GetExtendedAgentCard`, `registry.find`, `registry.card` and the app method `nodes.card`. |
| Detection | `crates/nh-node/src/detect.rs` | At start and every hour: the version of the tools that the node knows and of the extra names of `[tools]`; the OS, the architecture, the CPUs, the CPU name, the memory and the GPU. |
| Cards | `crates/nh-node/src/card.rs` | The extended card has the projects, the tools, the device and the profiles. The public card is the same without them. Both carry one `version`, a hash of the extended card. |
| Card push | `crates/nh-node/src/push.rs` | The node pushes its extended card to `/push/<node>` when the version changes, and tries again every 30 s until the server has it. |
| Registry | `crates/nh-server/src/registry.rs`, `crates/nh-server/src/sync.rs` | `/registry` (JSON-RPC, any node token): `registry.find({tags?})` and `registry.card({node})`. Liveness reads the extended card when the version of the public card changes. |
| Agent tools | `crates/nh-node/src/local.rs`, `crates/nh-node/src/mcp.rs` | `find_nodes` and `get_node_card`. The node keeps the last answer to each call and gives it, with a note, when the server is down. |
| CLI | `nh nodes <node> [--json]` | Shows the card of a node. |
| TUI | `crates/nh/src/tui/` | Enter on a node in the node list opens its card. |

## Proof in CI

- `crates/nh/tests/discovery.rs`: `mac-1` and `mac-2` run; `mac-2` has a skill with the tag `unity` and `[tools] extra = ["unity"]`. `nh nodes mac-2` shows its device, harnesses, profiles, tools, skills and projects. A fake `claude` on `mac-1` calls `find_nodes {tags: ["unity"]}` and `get_node_card`, and its result names `mac-2` and its tools.
- `crates/nh-server/src/tests.rs`: a pushed card, the 403 for a card of another node, the 401 for a bad token, the tag filter, and the errors of `registry.card`.
- `crates/nh-node/src/tests.rs`: the public and the extended card have the same version; only the extended card has projects, tools, device and profiles.
- Unit tests for the parsers of `/proc/cpuinfo`, `/proc/meminfo` and `system_profiler`, and for the node page of `nh tui`.

## How to run the demo on the devices

1. Give each `node.toml` a good `description`, its `[[skills]]` with tags, and `[tools] extra` for tools such as `unity`. On `win`, for example, a skill `unity-build` with the tags `unity`, `gpu` and `windows`.
2. Restart the nodes. `nh nodes win` shows the card with the tools, the CPU, the memory and the GPU. `nh tui`: Tab to the nodes, a node, Enter.
3. `nh task new --node mac-1 --project neohar --profile read-only "Which of my machines can build the Unity game, and with which tools?"`. The agent calls `find_nodes` and `get_node_card` and answers from the cards.

## Where the code differs from the plan or the architecture

| What | Why |
|---|---|
| `version` is a hash only, not the time of the change and a hash. | The time would change the hash at each start. The hash alone changes only when the card changes. |
| `find_nodes` filters on the tags of the skills only, not on tools. | The protocol names the tags of skills. An agent that wants a tool reads the cards. |
| The device extension adds `cpus`. | The number of logical CPUs helps to choose a node for a build. |

## Known limits

- The GPU on Linux comes only from `nvidia-smi`; a Pi or a PC without an NVIDIA card shows no GPU.
- A tool that the node does not know and that is not in `[tools] extra` is not on the card.
