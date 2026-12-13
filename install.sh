#!/usr/bin/env bash
# Install this configuration for the current user:
#   1. download zjstatus (pinned version, checksum verified) into Zellij's plugin folder
#   2. link this folder as ~/.config/zellij (an existing one is moved aside, not deleted)
set -euo pipefail

ZJSTATUS_VERSION="v0.25.0"
ZJSTATUS_SHA256="282ceab219e56e1908c9fac33907241fe6c3e1ef7d85faab3e5f438cef87b8fe"

here="$(cd "$(dirname "$0")" && pwd)"
plugins="$HOME/.local/share/zellij/plugins"
target="$HOME/.config/zellij"

mkdir -p "$plugins" "$(dirname "$target")"
tmp="$(mktemp)"
curl -fsSL -o "$tmp" "https://github.com/dj95/zjstatus/releases/download/$ZJSTATUS_VERSION/zjstatus.wasm"
echo "$ZJSTATUS_SHA256  $tmp" | sha256sum -c --quiet -
chmod 644 "$tmp"
mv "$tmp" "$plugins/zjstatus.wasm"
echo "zjstatus $ZJSTATUS_VERSION -> $plugins/zjstatus.wasm"

if [ -L "$target" ] && [ "$(readlink -f "$target")" = "$here" ]; then
  echo "$target already points here"
else
  if [ -e "$target" ] || [ -L "$target" ]; then
    backup="$target.backup-$(date +%Y%m%d-%H%M%S)"
    mv "$target" "$backup"
    echo "moved the existing $target to $backup"
  fi
  ln -s "$here" "$target"
  echo "$target -> $here"
fi

echo "Done. Start Zellij with: zellij"
echo "The first start asks permission for zjstatus to read Zellij's state and run the stats script: press y."
