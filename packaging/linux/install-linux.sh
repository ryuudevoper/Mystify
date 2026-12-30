#!/usr/bin/env bash
set -euo pipefail

# Portable Linux installer for Mystify.
# Installs the release binary, desktop launcher, and icon into standard XDG user directories.
#
# Usage:
#   ./packaging/linux/install-linux.sh             # Install to app menu & ~/.local/bin
#   ./packaging/linux/install-linux.sh --desktop   # Also add a Desktop shortcut
#   ./packaging/linux/install-linux.sh --uninstall # Remove installed files

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN_SRC="$REPO_ROOT/target/release/Mystify"
DESKTOP_SRC="$REPO_ROOT/packaging/linux/mystify.desktop"
ICON_SRC="$REPO_ROOT/assets/logo-256.png"

BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
APP_DIR="$DATA_DIR/applications"
ICON_DIR="$DATA_DIR/icons/hicolor/256x256/apps"
DESKTOP_DIR="$(xdg-user-dir DESKTOP 2>/dev/null || echo "$HOME/Desktop")"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$BIN_DIR/Mystify" "$APP_DIR/mystify.desktop" "$ICON_DIR/mystify.png" "$DESKTOP_DIR/Mystify.desktop"
  echo "Removed Mystify from $BIN_DIR, $APP_DIR, and $ICON_DIR."
  exit 0
fi

if [ ! -x "$BIN_SRC" ]; then
  echo "Building Mystify in release mode..."
  (cd "$REPO_ROOT" && cargo build --locked --release -p mystify)
fi

install -Dm755 "$BIN_SRC" "$BIN_DIR/Mystify"
install -Dm644 "$DESKTOP_SRC" "$APP_DIR/mystify.desktop"
if [ -f "$ICON_SRC" ]; then
  install -Dm644 "$ICON_SRC" "$ICON_DIR/mystify.png"
fi

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" 2>/dev/null || true
fi

echo "Installed binary:   $BIN_DIR/Mystify"
echo "Installed launcher: $APP_DIR/mystify.desktop"
echo "Installed icon:     $ICON_DIR/mystify.png"

if [ "${1:-}" = "--desktop" ] && [ -d "$DESKTOP_DIR" ]; then
  install -Dm755 "$APP_DIR/mystify.desktop" "$DESKTOP_DIR/Mystify.desktop"
  if command -v gio >/dev/null 2>&1; then
    gio set "$DESKTOP_DIR/Mystify.desktop" metadata::trusted true 2>/dev/null || true
  fi
  echo "Added Desktop shortcut: $DESKTOP_DIR/Mystify.desktop"
fi
