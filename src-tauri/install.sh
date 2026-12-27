#!/bin/sh
# Installs SKDrive's window, building it if needed, and adds it to the app menu, for this user only.
# `install.sh --remove` undoes it. The background program has its own install.sh.
set -eu
bin="$HOME/.local/bin/skdrive"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
icons="$data/icons/hicolor"
menu="$data/applications/skdrive.desktop"
name=io.github.shinkukira21.SKDrive

# A cache left by another program would hide the change.
refresh() {
    if [ -f "$icons/icon-theme.cache" ]; then gtk-update-icon-cache -qtf "$icons" || true; fi
}

if [ "${1:-}" = --remove ]; then
    # It refuses to close while a download, rename or delete would be cut off.
    if busctl --user status "$name" >/dev/null 2>&1 &&
        ! busctl --user call "$name" /io/github/shinkukira21/SKDrive "$name" Quit >/dev/null 2>&1; then
        echo "Nothing was removed. Wait for SKDrive to finish, close its window, then run this again." >&2
        exit 1
    fi
    rm -f "$bin" "$menu" "$icons/scalable/apps/skdrive.svg"
    for n in 16 22 24 32; do rm -f "$icons/${n}x$n/apps/skdrive.png"; done
    refresh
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
# Replaced in one step, so an update works while the old one is running.
install -Dm 755 "$built/skdrive" "$bin.new"
mv "$bin.new" "$bin"
install -Dm 644 icons/icon.svg "$icons/scalable/apps/skdrive.svg"
for n in 16 22 24 32; do install -Dm 644 "icons/small-$n.png" "$icons/${n}x$n/apps/skdrive.png"; done
mkdir -p "$(dirname "$menu")"
# The menu may not look in ~/.local/bin, so it is given the whole path.
while IFS= read -r line; do
    case $line in Exec=*) line="Exec=\"$bin\"" ;; esac
    printf '%s\n' "$line"
done < skdrive.desktop > "$menu"
refresh
echo "SKDrive is in the app menu."
