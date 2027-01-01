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
for program in nw nw-listen nw-get-speech; do
    [ -f "$here/$program" ] || continue
    # Replacing the file, rather than writing over it, is safe while nw is running.
    install -m 755 "$here/$program" "$bin/.nw-new"
    mv -f "$bin/.nw-new" "$bin/$program"
    echo "Installed $bin/$program"
done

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
if [ -f "$bin/nw-listen" ] && ldd "$bin/nw-listen" 2>&1 | grep -q "libasound.*not found"; then
    echo "Missing alsa-lib, needed for listening."
    missing+=(alsa-lib)
fi
if [ ${#missing[@]} -gt 0 ]; then
    echo "To add what's missing:  sudo pacman -S --needed ${missing[*]}"
fi
if [ -f "$bin/nw-listen" ] && [ ! -d "${XDG_DATA_HOME:-$HOME/.local/share}/nw/speech" ]; then
    echo "To write down what's said (Ctrl+L), run nw-get-speech once. It downloads 460 MB."
fi
echo "Done. Type nw to start."
