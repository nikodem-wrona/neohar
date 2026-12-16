# Devices - the machines in the swarm

One home for the list of machines. Fields marked `?` are not confirmed yet: ask Nikodem, then fill them in.

| Name (slug) | Hardware | OS | Roles | Always on | Notes |
|---|---|---|---|---|---|
| `pi` | Raspberry Pi (model ?) | Linux arm64 (distro ?) | server and node ([D02](../decisions/D02-server-host.md)) | yes | store the database on an SSD, not the SD card |
| `mac-1` | MacBook (model ?) | macOS | node; desktop app | no (sleeps) | Nikodem's main machine ? |
| `mac-2` | MacBook (model ?) | macOS | node | no ? | |
| `win` | Windows PC | Windows (version ?) | node | ? | native Windows, not WSL ([D03](../decisions/D03-tech-stack.md)) |
| `phone` | iPhone (model ?) | iOS | `nh tui` over ssh at first ([D11](../decisions/D11-terminal-ui-first.md)); native SwiftUI app later; no node | no | push through APNs comes with the app ([D10](../decisions/D10-native-apps.md)) |

Each node must have `claude`, `codex` and `agy` installed and signed in with Nikodem's subscriptions. A harness that is missing on a device is left out of that node's Agent Card. A node that sleeps (a MacBook with the lid closed) is offline: the server holds messages for it in its outbox and shows it as offline ([D09](../decisions/D09-sync-and-recovery.md)).
