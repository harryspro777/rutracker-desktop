#!/usr/bin/env bash
# Run the desktop client in development mode with useful logs.
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

export RUST_LOG="${RUST_LOG:-info,rutracker_desktop_lib=debug,rutracker_client=debug,rutracker_theme=debug}"
exec cargo run -p rutracker-desktop "$@"
