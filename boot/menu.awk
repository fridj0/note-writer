# Reads grub.cfg and writes a copy of its first Linux entry that starts nw instead.
# Copying it keeps the right disk, kernel and options.
/^menuentry / && !done {
    inside = 1; linux = 0; body = ""
    classes = ""
    for (i = 1; i < NF; i++) if ($i == "--class") classes = classes " --class " $(i + 1)
    next
}
inside && /^}/ {
    inside = 0
    if (linux) {
        printf "menuentry 'Notes' --hotkey=n%s --id nw {\n%s}\n", classes, body
        done = 1
    }
    next
}
inside {
    # Choosing this once shouldn't make it the usual choice.
    if ($1 == "savedefault") next
    if ($1 ~ /^linux(efi|16)?$/ && / root=/) { linux = 1; $0 = $0 " " extra }
    body = body $0 "\n"
}
