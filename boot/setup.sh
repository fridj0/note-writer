#!/usr/bin/env bash
# Add (or --remove) a boot mode that starts nw and little else, and a boot menu entry for it.
# The normal way of starting isn't changed.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
units=/etc/systemd/system
profile=/etc/profile.d/zz-nw.sh
bluetooth=$units/bluetooth.service.d
grub=/boot/grub
begin='### nw: added by boot/setup.sh'
end='### nw: end'
# The screen goes off after this many seconds without a key.
extra='systemd.unit=nw.target consoleblank=300'

stop() {
    echo "$*" >&2
    exit 1
}

# What's in custom.cfg apart from our entry.
others() {
    if [ -f "$grub/custom.cfg" ]; then
        awk -v b="$begin" -v e="$end" '$0 == b { ours = 1 } !ours { print } $0 == e { ours = 0 }' "$grub/custom.cfg"
    fi
}

[ "$(id -u)" -eq 0 ] || stop "Run this with sudo."

password=yes
case "${1:-}" in
    "") ;;
    --no-password) password=no ;;
    --remove)
        rm -f "$units/nw.target" "$units/nw-session.service" "$profile" "$bluetooth/nw.conf"
        rmdir --ignore-fail-on-non-empty "$bluetooth" 2> /dev/null || true
        if [ -f "$grub/custom.cfg" ]; then
            rest=$(others)
            if [ -n "$rest" ]; then
                printf '%s\n' "$rest" > "$grub/custom.cfg"
            else
                rm "$grub/custom.cfg"
            fi
        fi
        systemctl daemon-reload
        echo "Removed."
        exit
        ;;
    *) stop "Use it on its own, or with --no-password or --remove." ;;
esac

user=${SUDO_USER:-}
if [ -z "$user" ] || [ "$user" = root ]; then
    stop "Run this with sudo from your own account, so it knows whose notes to open."
fi
IFS=: read -r _ _ _ _ _ home shell < <(getent passwd "$user")
nw="$home/.local/bin/nw"
[ -x "$nw" ] || stop "Couldn't find $nw. Run install.sh first."

if [ "$password" = yes ]; then
    login="--skip-login --login-options '-p -- $user'"
else
    login="--autologin $user --login-options '-p -f -- \\\\\\\\u'"
fi
install -m 644 "$here/nw.target" "$units/nw.target"
sed -e "s|@LOGIN@|$login|" "$here/nw-session.service" > "$units/nw-session.service"
sed -e "s|@NW@|$nw|" "$here/nw.sh" > "$profile"
chmod 644 "$units/nw-session.service" "$profile"
install -D -m 644 "$here/bluetooth.conf" "$bluetooth/nw.conf"
systemctl daemon-reload

case "${shell##*/}" in
    bash | zsh | sh | dash | ksh) ;;
    *) echo "Your login shell, $shell, may not read $profile. If nw doesn't open, type nw." ;;
esac

by_hand() {
    echo "$1"
    echo "To start it once: restart, press e on your usual boot entry, and add this to the line of options:"
    echo "    $extra"
    exit
}
[ -f "$grub/grub.cfg" ] || by_hand "Added, but without a menu entry: $grub/grub.cfg isn't there."
grep -q 'custom\.cfg' "$grub/grub.cfg" || by_hand "Added, but without a menu entry: your boot menu doesn't read custom.cfg."
entry=$(awk -v extra="$extra" -f "$here/menu.awk" "$grub/grub.cfg")
root=$(grep -o 'root=[^ ]*' /proc/cmdline | head -n 1)
if [ -z "$entry" ] || [ -z "$root" ] || ! grep -qF -- "$root" <<< "$entry"; then
    by_hand "Added, but without a menu entry: couldn't tell which one starts this system."
fi
new=$(mktemp)
trap 'rm -f "$new"' EXIT
{
    others
    printf '%s\n%s\n%s\n' "$begin" "$entry" "$end"
} > "$new"
if command -v grub-script-check > /dev/null; then
    grub-script-check "$new" || stop "The menu entry didn't check out, so the boot menu wasn't changed."
fi
install -m 600 "$new" "$grub/custom.cfg"

echo "Added. Restart, and choose Notes at the end of the boot menu, or press n."
if [ "$password" = no ]; then
    echo "It won't ask for your password, so anyone who starts the laptop can use your account."
fi
