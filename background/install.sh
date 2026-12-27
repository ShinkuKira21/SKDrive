#!/bin/sh
# Installs SKDrive's background program, building it if needed, and starts it now and at every sign-in, for this user only.
# `install.sh --remove` undoes it. The record of earlier uploads is kept.
set -eu
unit=skdrive-background.service
bin="$HOME/.local/bin/skdrive-background"
menu="$HOME/.local/bin/skdrive-menu"
units="$HOME/.config/systemd/user"
signin="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/skdrive-background.desktop"

if [ "${1:-}" = --remove ]; then
    systemctl --user disable --now "$unit"
    rm -f "$bin" "$menu" "$units/$unit" "$signin"
    systemctl --user daemon-reload
    echo "Removed."
    exit
fi

cd "$(dirname "$0")"
# A release has the programs already built.
built=../bin
if [ ! -d "$built" ]; then
    cargo build --release --locked --target-dir ../target
    built=../target/release
fi
mkdir -p "$(dirname "$bin")" "$units"
# Installed before and turned off: an update must not turn it back on.
off=no
if [ "$(systemctl --user is-enabled "$unit" 2>/dev/null || true)" = disabled ]; then off=yes; fi
# Replaced in one step, so an update works while the old one is running.
install -m 755 "$built/skdrive-background" "$bin.new"
mv "$bin.new" "$bin"
install -m 755 "$built/skdrive-menu" "$menu.new"
mv "$menu.new" "$menu"
install -m 644 "$unit" "$units/$unit"
# Xfce and some others never start the unit by themselves. This does nothing if it was turned off.
install -Dm 644 skdrive-background.desktop "$signin"
systemctl --user daemon-reload
if [ "$off" = yes ]; then
    echo "SKDrive is updated. It stays off, because it was turned off in Settings."
    exit
fi
systemctl --user enable "$unit"
systemctl --user restart "$unit"
echo "SKDrive is running. It will start by itself when you sign in."
