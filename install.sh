#!/usr/bin/env bash
# Install this configuration for the current user: link this folder as ~/.config/zellij.
# An existing ~/.config/zellij is moved aside, not deleted.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
target="$HOME/.config/zellij"

mkdir -p "$(dirname "$target")"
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
