#!/bin/sh
# Installs the packages in /out on a clean system. deploy.sh runs it in containers that are thrown away.
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends /out/skdrive_*_amd64.deb >/tmp/apt.log 2>&1 || { tail -20 /tmp/apt.log; exit 1; }
found() {
    for p in "$@"; do
        if ldd "$p" | grep 'not found'; then echo "$p can't start here"; exit 1; fi
    done
}
found /usr/bin/skdrive /usr/bin/skdrive-background /usr/bin/skdrive-menu
# Past the loader: without a home folder it stops with its own message.
said=$(HOME='' /usr/bin/skdrive-background 2>&1 || true)
[ "$said" = "HOME is not set" ] || { echo "the background program said: $said"; exit 1; }
grep -qx 'ExecStart=/usr/bin/skdrive-background' /usr/lib/systemd/user/skdrive-background.service
apt-get remove -y -qq skdrive >/dev/null 2>&1
[ ! -e /usr/bin/skdrive ] && [ ! -e /usr/lib/skdrive ]

# The archive, as an ordinary person, with a stand-in for systemd.
apt-get install -y -qq --no-install-recommends unzip >/dev/null 2>&1
printf '#!/bin/sh\n[ "$2" = is-enabled ] && exit 1\nexit 0\n' > /usr/local/bin/systemctl; chmod 755 /usr/local/bin/systemctl
useradd -m person
for a in /out/*.tar.gz /out/*.zip; do
    at=$(mktemp -d); chmod 755 "$at"
    case $a in *.zip) unzip -q "$a" -d "$at" ;; *) tar -xzf "$a" -C "$at" ;; esac
    su person -c "sh $at/SKDrive-*/install.sh" >/tmp/install.log 2>&1 || { cat /tmp/install.log; exit 1; }
    for p in skdrive skdrive-background skdrive-menu; do cmp "$at"/SKDrive-*/bin/$p "/home/person/.local/bin/$p"; done
    su person -c "sh $at/SKDrive-*/install.sh --remove" >/dev/null
    left=$(find /home/person -type f -iname '*skdrive*')
    [ -z "$left" ] || { echo "left behind: $left"; exit 1; }
done
. /etc/os-release
echo "Works on $PRETTY_NAME"
