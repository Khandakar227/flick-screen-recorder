#!/bin/sh
# Build Flick and install it for the current user (development install).
set -eu
cd "$(dirname "$0")/.."

cargo build --release

BIN="$HOME/.local/bin/flick"
APP_ID="io.github.khandakar227.Flick"
ICONS="$HOME/.local/share/icons/hicolor/scalable/apps"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.config/autostart" "$ICONS"

# Flick's app ID used to be io.github.flick.Flick; remove what that installed
# so there's one app-grid entry and one autostart entry.
OLD_ID="io.github.flick.Flick"
rm -f "$HOME/.local/share/applications/$OLD_ID.desktop" \
      "$HOME/.config/autostart/$OLD_ID.desktop" \
      "$ICONS/$OLD_ID.svg"

# Replace the binary atomically so a running instance keeps its old file.
install -m 755 target/release/flick "$BIN.new"
mv "$BIN.new" "$BIN"

install -m 644 data/icons/$APP_ID.svg "$ICONS/$APP_ID.svg"

sed "s|@BIN@|$BIN|" data/$APP_ID.desktop.in > "$HOME/.local/share/applications/$APP_ID.desktop"

sed "s|@BIN@|$BIN --background|" data/$APP_ID.desktop.in > "$HOME/.config/autostart/$APP_ID.desktop"
echo "X-GNOME-Autostart-enabled=true" >> "$HOME/.config/autostart/$APP_ID.desktop"

echo "Installed $BIN"
