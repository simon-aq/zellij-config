#!/usr/bin/env bash
# Install this configuration for the current user:
#   1. download the two plugins the layouts load, the agents sidebar and the top bar (pinned
#      release, checksums verified), into Zellij's plugin folder; to build them from source
#      instead: plugins/build.sh
#   2. link this folder as ~/.config/zellij (an existing one is moved aside, not deleted)
set -euo pipefail

PLUGINS_TAG="plugins-v0.2.0"
declare -A PLUGIN_SHA256=(
  [agents-sidebar]="13afe494fa920ca9c283583df8f8d06e0beddee4c0310b8674bc794b8b5c4ef6"
  [top-bar]="0091c0b0990719c6d2b789d929565608057ca376b8c8cef8f01231c185c38f8c"
)

here="$(cd "$(dirname "$0")" && pwd)"
plugins="$HOME/.local/share/zellij/plugins"
target="$HOME/.config/zellij"

mkdir -p "$plugins" "$(dirname "$target")"
for plugin in agents-sidebar top-bar; do
  tmp="$(mktemp)"
  curl -fsSL -o "$tmp" "https://github.com/simon-aq/zellij-config/releases/download/$PLUGINS_TAG/$plugin.wasm"
  echo "${PLUGIN_SHA256[$plugin]}  $tmp" | sha256sum -c --quiet -
  chmod 644 "$tmp"
  mv "$tmp" "$plugins/$plugin.wasm"
  echo "$plugin $PLUGINS_TAG -> $plugins/$plugin.wasm"
done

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

echo "Done. Start Zellij with: zellij (or $here/layouts/zj.sh, to start its server in a systemd scope of its own)"
echo "On the first start Zellij asks whether the plugins may read its state, switch panes and run commands: press y."
