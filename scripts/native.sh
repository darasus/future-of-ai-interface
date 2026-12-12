#!/usr/bin/env bash
# Build the matching service worker even if the Electron dev server is off.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo_cmd=(cargo)
if command -v rustup >/dev/null; then
  export PATH="$(dirname "$(rustup which --toolchain stable rustc)"):$PATH"
  cargo_cmd=(rustup run stable cargo)
fi
pnpm build
exec "${cargo_cmd[@]}" run --release --locked --manifest-path native/Cargo.toml
