#!/usr/bin/env bash
# Full local verification: formatting, clippy, tests and the frontend syntax.
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

echo "==> cargo fmt"
cargo fmt --all -- --check

echo "==> cargo clippy"
cargo clippy --workspace --all-targets -- -D warnings

echo "==> cargo test"
cargo test --workspace

if command -v node >/dev/null 2>&1; then
  echo "==> node --check ui/app.js"
  node --check ui/app.js
else
  echo "==> node не найден, пропускаю проверку ui/app.js"
fi

echo "==> OK"
