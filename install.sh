#!/usr/bin/env bash
# Install nw for the current user. Doesn't need root.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

if [ ! -f "$here/nw" ]; then
    echo "There's no nw program in this folder. Run ./make-dist.sh, then dist/install.sh." >&2
    exit 1
fi
bin="$HOME/.local/bin"
mkdir -p "$bin"
# Replacing the file, rather than writing over it, is safe while nw is running.
install -m 755 "$here/nw" "$bin/.nw-new"
mv -f "$bin/.nw-new" "$bin/nw"
echo "Installed $bin/nw"

case ":$PATH:" in
    *":$bin:"*) ;;
    *) printf '\n%s is not on your PATH, so typing "nw" will not find it yet.\n' "$bin"
       echo "In fish:  fish_add_path $bin"
       echo "In bash:  echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.bashrc" ;;
esac

missing=()
check() {
    command -v "$1" >/dev/null && return
    echo "Missing $1, needed for $3."
    missing+=("$2")
}
echo
check setfont kbd "the nw font, with subscripts and superscripts"
check git git "syncing with GitHub"
check gh github-cli "signing in to GitHub"
check nmcli networkmanager "the Wi-Fi key"
check udisksctl udisks2 "copying to USB sticks"
check busctl systemd "the brightness keys"
check qalc libqalculate "the calculator"
if [ ${#missing[@]} -gt 0 ]; then
    echo "To add what's missing:  sudo pacman -S --needed ${missing[*]}"
fi
echo "Done. Type nw to start."
