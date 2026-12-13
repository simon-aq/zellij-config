#!/usr/bin/env bash
# Build the sidebar for WebAssembly and install it where the layouts load it from.
# Uses the repo's Nix dev shell when Nix is there; otherwise a local Rust toolchain with the
# wasm32-wasip1 target (rustup target add wasm32-wasip1).
set -euo pipefail
cd "$(dirname "$0")"
build=(cargo build --release -p agents-sidebar --target wasm32-wasip1)
if command -v nix >/dev/null; then
  nix develop ../.. --command "${build[@]}"
else
  "${build[@]}"
fi
dest="$HOME/.local/share/zellij/plugins"
mkdir -p "$dest"
cp target/wasm32-wasip1/release/agents-sidebar.wasm "$dest/"
echo "installed $dest/agents-sidebar.wasm"
