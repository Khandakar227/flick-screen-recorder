#!/bin/sh
# Build Flick and install it for the current user (development install).
set -eu
cd "$(dirname "$0")/.."

cargo build --release

BIN="$HOME/.local/bin/flick"
APP_ID="io.github.flick.Flick"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.config/autostart"

# Replace the binary atomically so a running instance keeps its old file.
install -m 755 target/release/flick "$BIN.new"
mv "$BIN.new" "$BIN"

sed "s|@BIN@|$BIN|" data/$APP_ID.desktop.in > "$HOME/.local/share/applications/$APP_ID.desktop"

sed "s|@BIN@|$BIN --background|" data/$APP_ID.desktop.in > "$HOME/.config/autostart/$APP_ID.desktop"
echo "X-GNOME-Autostart-enabled=true" >> "$HOME/.config/autostart/$APP_ID.desktop"

echo "Installed $BIN"
