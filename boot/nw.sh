# Opens nw after signing in, when the laptop was started for notes only.
# Added by nw's boot/setup.sh, and taken away by its --remove.
if [ -n "${NW_START:-}" ]; then
    unset NW_START
    if [ -x "@NW@" ]; then
        "@NW@"
    fi
fi
