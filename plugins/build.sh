#!/usr/bin/env bash
# Build the plugins for WebAssembly and install them where the layouts load them from.
# Uses the repo's Nix dev shell when Nix is there; otherwise a local Rust toolchain with the
# wasm32-wasip1 target (rustup target add wasm32-wasip1).
set -euo pipefail
cd "$(dirname "$0")"
build=(cargo build --release -p agents-sidebar -p top-bar --target wasm32-wasip1)
if command -v nix >/dev/null; then
  nix develop .. --command "${build[@]}"
else
  "${build[@]}"
fi
dest="$HOME/.local/share/zellij/plugins"
mkdir -p "$dest"
for plugin in agents-sidebar top-bar; do
  cp "target/wasm32-wasip1/release/$plugin.wasm" "$dest/"
  echo "installed $dest/$plugin.wasm"
done
