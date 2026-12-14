# Devices - the machines in the swarm

One home for the list of machines. Fields marked `?` are not confirmed yet: ask Nikodem, then fill them in.

| Name (slug) | Hardware | OS | Roles | Always on | Notes |
|---|---|---|---|---|---|
| `pi` | Raspberry Pi (model ?) | Linux arm64 (distro ?) | node; server candidate ([D02](../decisions/D02-server-host.md)) | yes ? | store the database on an SSD, not the SD card |
| `mac-1` | MacBook (model ?) | macOS | node; desktop app | no (sleeps) | Nikodem's main machine ? |
| `mac-2` | MacBook (model ?) | macOS | node | no ? | |
| `win` | Windows PC | Windows (version ?) | node | ? | native Windows, not WSL ([D03](../decisions/D03-tech-stack.md)) |
| `phone` | phone (iPhone or Android ?) | ? | native mobile app only, no node | no | the answer picks the app framework ([D10](../decisions/D10-native-apps.md)) |

Each node must have `claude` and `codex` installed and signed in. A node that sleeps (a MacBook with the lid closed) is offline: the server holds messages for it in its outbox and shows it as offline ([D09](../decisions/D09-sync-and-recovery.md)).
