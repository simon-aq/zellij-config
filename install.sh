#!/usr/bin/env bash
# Install this configuration for the current user:
#   1. download the agents sidebar plugin (pinned release, checksum verified) into Zellij's
#      plugin folder; to build it from source instead: plugins/agents-sidebar/build.sh
#   2. link this folder as ~/.config/zellij (an existing one is moved aside, not deleted)
set -euo pipefail

SIDEBAR_TAG="agents-sidebar-v0.1.0"
SIDEBAR_SHA256="3e7c746b8ed3366096db5b07bbca0ad53444676fe8d216ce91c1a39c4d84b486"

here="$(cd "$(dirname "$0")" && pwd)"
plugins="$HOME/.local/share/zellij/plugins"
target="$HOME/.config/zellij"

mkdir -p "$plugins" "$(dirname "$target")"
tmp="$(mktemp)"
curl -fsSL -o "$tmp" "https://github.com/simon-aq/zellij-config/releases/download/$SIDEBAR_TAG/agents-sidebar.wasm"
echo "$SIDEBAR_SHA256  $tmp" | sha256sum -c --quiet -
chmod 644 "$tmp"
mv "$tmp" "$plugins/agents-sidebar.wasm"
echo "agents sidebar $SIDEBAR_TAG -> $plugins/agents-sidebar.wasm"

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
echo "On the first start Zellij asks whether the sidebar may read its state and switch panes: press y."
