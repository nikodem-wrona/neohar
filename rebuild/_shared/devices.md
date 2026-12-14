# Devices - the machines in the swarm

One home for the list of machines. Fields marked `?` are not confirmed yet: ask Nikodem, then fill them in.

| Name (slug) | Hardware | OS | Roles | Always on | Notes |
|---|---|---|---|---|---|
| `pi` | Raspberry Pi (model ?) | Linux arm64 (distro ?) | node; server candidate ([D02](../decisions/D02-server-host.md)) | yes ? | store the database on an SSD, not the SD card |
| `mac-1` | MacBook (model ?) | macOS | node; desktop app | no (sleeps) | Nikodem's main machine ? |
| `mac-2` | MacBook (model ?) | macOS | node | no ? | |
| `win` | Windows PC | Windows (version ?) | node | ? | native Windows or WSL for the agents ? ([D03](../decisions/D03-tech-stack.md)) |
| `phone` | phone (iOS or Android ?) | ? | mobile app only, no node | no | needs push notifications for questions |

Each node must have `claude` and `codex` installed and signed in. A node that sleeps (a MacBook with the lid closed) is offline: the server keeps its queued tasks and shows it as offline ([D01](../decisions/D01-networking.md)).
