#!/bin/sh
# Installs SKDrive from this folder, for this user only. Running it again updates it.
# `install.sh --remove` undoes it. Your drives, kept files and SKDrive's records stay.
set -eu
cd "$(dirname "$0")"
if [ "$(id -u)" = 0 ]; then
    echo "Run this as yourself, without sudo. It installs into your home folder." >&2
    exit 1
fi
if [ "${1:-}" = --remove ]; then
    # First, because it refuses while the window is busy with a file.
    sh window/install.sh --remove
    sh background/install.sh --remove
    exit
fi
if [ -e /usr/lib/skdrive/sign-in ]; then
    echo "SKDrive is already installed from its .deb package. Update or remove that one instead." >&2
    exit 1
fi
if missing=$(ldd bin/* 2>/dev/null | grep 'not found' | sort -u) && [ -n "$missing" ]; then
    echo "This system is missing something SKDrive needs. Nothing was installed." >&2
    echo "$missing" >&2
    echo "Fedora: sudo dnf install webkit2gtk4.1. Arch: sudo pacman -S webkit2gtk-4.1. Debian 12 and later: sudo apt install libwebkit2gtk-4.1-0" >&2
    exit 1
fi
sh background/install.sh
sh window/install.sh
command -v rclone >/dev/null || echo "rclone isn't installed yet. SKDrive needs it to reach Google Drive."
echo "Next, connect Google Drive: see SETUP.md."
