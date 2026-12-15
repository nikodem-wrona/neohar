#!/usr/bin/env bash
# Runs a command with NEOHAR_CONFIG_DIR and NEOHAR_DATA_DIR in a new temporary directory, so a
# test never reads or writes the real ~/.config/neohar or the data folder. CLAUDE_CONFIG_DIR goes
# there too, so no test touches the real ~/.claude. HOME stays: the caches of cargo and bun are
# under it.
# Usage: scripts/with-test-env.sh <command> [args...]
set -euo pipefail

root="$(mktemp -d /tmp/nh-test.XXXXXX)"
trap 'rm -rf "$root"' EXIT

export NEOHAR_CONFIG_DIR="$root/config"
export NEOHAR_DATA_DIR="$root/data"
export CLAUDE_CONFIG_DIR="$root/claude"
mkdir -p "$NEOHAR_CONFIG_DIR" "$NEOHAR_DATA_DIR" "$CLAUDE_CONFIG_DIR"

"$@"
