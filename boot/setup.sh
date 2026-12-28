#!/usr/bin/env bash
# Add (or --remove) a boot mode that starts nw and little else.
# This doesn't change the boot menu or the normal way of starting.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
units=/etc/systemd/system

if [ "$(id -u)" -ne 0 ]; then
    echo "Run this with sudo." >&2
    exit 1
fi
if [ "${1:-}" = "--remove" ]; then
    rm -f "$units/nw.target" "$units/nw-session.service"
    systemctl daemon-reload
    echo "Removed. If you added a boot menu entry for it, remove that too."
    exit
fi

user=${SUDO_USER:-}
if [ -z "$user" ] || [ "$user" = root ]; then
    echo "Run this with sudo from your own account, so it knows whose notes to open." >&2
    exit 1
fi
nw="$(getent passwd "$user" | cut -d: -f6)/.local/bin/nw"
if [ ! -x "$nw" ]; then
    echo "Couldn't find $nw. Run install.sh first." >&2
    exit 1
fi
install -m 644 "$here/nw.target" "$units/nw.target"
sed -e "s|@USER@|$user|" -e "s|@NW@|$nw|" "$here/nw-session.service" > "$units/nw-session.service"
chmod 644 "$units/nw-session.service"
systemctl daemon-reload
cat <<'END'
Added. To try it once: restart, press e on your usual boot entry, and add
    systemd.unit=nw.target
to the end of the options line.

It opens your notes without asking for a login password.
END
