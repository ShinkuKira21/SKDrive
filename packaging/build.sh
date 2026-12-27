#!/bin/sh
# Builds the packages. deploy.sh runs it inside packaging/Dockerfile, with the source in /src and the results in /out.
set -eu
version=$1 commit=$2
cd /src
cargo build --release --locked -p skdrive -p skdrive-background --target-dir /cache/target
built=/cache/target/release
work=$(mktemp -d)

# The licences of everything built in have to travel with the programs.
notices="$work/THIRD-PARTY.txt"
{
    echo "SKDrive includes the software below. The interface's icons are Phosphor Icons."
    echo; cat ui/icons/LICENSE
    cargo tree --locked -e normal --prefix none --target x86_64-unknown-linux-gnu --format '{p}|{l}' | grep -v ' (/src' | sed 's/ (\*)//' | sort -u |
        while IFS='|' read -r crate licence; do
            name=${crate%% *} v=${crate#* v}; v=${v%% *}
            printf '\n==== %s %s (%s)\n' "$name" "$v" "$licence"
            find "$CARGO_HOME"/registry/src/*/"$name-$v" -maxdepth 1 -type f \( -iname 'licen[sc]e*' -o -iname 'copying*' -o -iname 'notice*' \) -exec cat {} + 2>/dev/null || true
        done
} > "$notices"

# The README's own steps, with links that work outside the repository.
guide="$work/SETUP.md"
{
    cat packaging/SETUP.md
    sed -n '/^### 2\. /,/^### Build it yourself/p' README.md | sed '$d' |
        sed 's|](docs/|](https://github.com/ShinkuKira21/SKDrive/blob/master/docs/|g'
} > "$guide"
grep -q 'ExecStart=/usr/bin/rclone mount' "$guide"

# The archives: the same install scripts as in the repository, with programs that are already built.
name="SKDrive-$version-linux-x86_64"
a="$work/$name"
mkdir -p "$a/bin" "$a/background" "$a/window/icons"
cp "$built/skdrive" "$built/skdrive-background" "$built/skdrive-menu" "$a/bin/"
cp background/install.sh background/skdrive-background.service background/skdrive-background.desktop "$a/background/"
cp src-tauri/install.sh src-tauri/skdrive.desktop "$a/window/"
cp src-tauri/icons/icon.svg src-tauri/icons/small-*.png "$a/window/icons/"
cp packaging/install.sh "$guide" "$notices" LICENSE "$a/"
echo "$version $commit" > "$a/VERSION"
chmod -R u=rwX,go=rX "$a"
chmod 755 "$a/install.sh" "$a"/*/install.sh "$a"/bin/*
tar -C "$work" --owner=0 --group=0 --sort=name -czf "/out/$name.tar.gz" "$name"
(cd "$work" && zip -qr "/out/$name.zip" "$name")

# The .deb.
d="$work/deb"
put() { install -Dm "$1" "$2" "$d/$3"; }
for p in skdrive skdrive-background skdrive-menu; do put 755 "$built/$p" "usr/bin/$p"; done
sed 's|%h/.local/bin/|/usr/bin/|' background/skdrive-background.service > "$work/unit"
put 644 "$work/unit" usr/lib/systemd/user/skdrive-background.service
put 755 packaging/deb/sign-in usr/lib/skdrive/sign-in
put 644 packaging/deb/skdrive-background.desktop etc/xdg/autostart/skdrive-background.desktop
put 644 src-tauri/skdrive.desktop usr/share/applications/skdrive.desktop
put 644 src-tauri/icons/icon.svg usr/share/icons/hicolor/scalable/apps/skdrive.svg
for n in 16 22 24 32; do put 644 "src-tauri/icons/small-$n.png" "usr/share/icons/hicolor/${n}x$n/apps/skdrive.png"; done
put 644 "$guide" usr/share/doc/skdrive/SETUP.md
put 644 "$notices" usr/share/doc/skdrive/THIRD-PARTY.txt
printf 'SKDrive %s, built from %s\nhttps://github.com/ShinkuKira21/SKDrive\n\nLicensed under the Apache License 2.0, in /usr/share/common-licenses/Apache-2.0.\nWhat it includes is listed in THIRD-PARTY.txt.\n' "$version" "$commit" > "$work/copyright"
put 644 "$work/copyright" usr/share/doc/skdrive/copyright
put 755 packaging/deb/postinst DEBIAN/postinst
put 755 packaging/deb/prerm DEBIAN/prerm
echo /etc/xdg/autostart/skdrive-background.desktop > "$d/DEBIAN/conffiles"
# Debian's own tool says which libraries the programs use. It wants a debian/control beside it.
mkdir -p "$work/shlibs/debian"; echo 'Source: skdrive' > "$work/shlibs/debian/control"
libraries=$(cd "$work/shlibs" && dpkg-shlibdeps -O "$d"/usr/bin/* | sed -n 's/^shlibs:Depends=//p')
[ -n "$libraries" ]
cat > "$d/DEBIAN/control" <<EOF
Package: skdrive
Version: $version
Architecture: amd64
Maintainer: ShinkuKira21 <54278802+ShinkuKira21@users.noreply.github.com>
Installed-Size: $(du -sk --exclude=DEBIAN "$d" | cut -f1)
Depends: $libraries, fuse3
Recommends: rclone
Suggests: gnome-shell-extension-status-icons
Section: utils
Priority: optional
Homepage: https://github.com/ShinkuKira21/SKDrive
Description: See what is really on Google Drive
 SKDrive shows when files copied into a Google Drive folder have really been
 uploaded, so originals aren't deleted too early. It works with drives that
 rclone mounts.
EOF
dpkg-deb --build --root-owner-group -Zxz "$d" "/out/skdrive_${version}_amd64.deb" >/dev/null
cd /out && sha256sum -- *.deb *.tar.gz *.zip > SHA256SUMS
