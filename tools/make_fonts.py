#!/usr/bin/env python3
"""Build nw's console fonts from the Terminus source.

    tools/make_fonts.py <folder with ter-u*.bdf> assets/fonts

A console font holds at most 512 glyphs, so this picks the characters that notes
need, and adds the superscript and subscript letters that Terminus doesn't have.
Get the source from https://terminus-font.sourceforge.net (version 4.49.1).
"""
import string
import struct
import sys
from pathlib import Path

SIZES = [16, 18, 20, 22, 24, 28, 32]
# Normal letters of this size match the small letters of the size on the left.
# The two largest have thick strokes, so theirs come from the bold letters.
LETTERS_FROM = {18: "12n", 20: "12n", 22: "16n", 24: "16n", 28: "18b", 32: "22b"}

SUPER = dict(zip("abcdefghijklmnoprstuvwxyz", "ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻ"))
SUPER |= dict(zip("ABDEGHIJKLMNOPRTUVW", "ᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂ"))
SUB = dict(zip("aehijklmnoprstuvx", "ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ"))
# The letters that Unicode has no small form of get private characters, which nw only
# ever draws and never saves. src/script.rs has the same numbers.
for letter in string.ascii_letters:
    SUPER.setdefault(letter, chr(0xE000 + ord(letter)))
    SUB.setdefault(letter, chr(0xE100 + ord(letter)))

ASCII = [chr(c) for c in range(0x20, 0x7F)]
# Most needed first: whatever doesn't fit in 512 is dropped from the end.
WANTED = (
    "�"
    "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎"
    + "".join(SUPER.values())
    + "".join(SUB.values())
    + "─│┌┐└┘├┤┬┴┼╭╮╰╯█▌▐▀▄░▒▓■□"
    + "►▼•–—‘’“”„…′″€™†‡‰✓✗"
    + "←↑→↓↔⇒⇔⇌≤≥≠≈≡−√∞∈∉∅∪∩⊂⊆∀∃∧∨∑"
    + "".join(chr(c) for c in range(0xA0, 0x100))
    + "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩαβγδεζηθικλμνξοπρςστυφχψω"
    + "ĀāĒēĪīŌōŪū"
    + "ĂăĄąĆćČčĎďĐđĘęĚěĞğĢģİıĶķĹĺĻļĽľŁłŃńŅņŇňŐőŒœŔŕŘřŚśŞşŠšŢţŤťŮůŰűŲųŹźŻżŽž"
    + "ĖėĮįŸŴŵŶŷ"
)
# Characters Terminus lacks but has an identical shape for.
SAME_AS = {"∑": "Σ", "�": "?"}

# 16 pixel small letters, five rows high plus ascenders and descenders, and seven for capitals:
# name: (rows above the x-height line, rows)
TINY = {
    "a": (0, ".##. ...# .### #..# .###"),
    "b": (2, "#... #... ###. #..# #..# #..# ###."),
    "c": (0, ".### #... #... #... .###"),
    "d": (2, "...# ...# .### #..# #..# #..# .###"),
    "e": (0, ".##. #..# #### #... .###"),
    "f": (2, "..## .#.. ###. .#.. .#.. .#.. .#.."),
    "g": (0, ".### #..# #..# #..# .### ...# .##."),
    "h": (2, "#... #... ###. #..# #..# #..# #..#"),
    "i": (2, ".#.. .... ##.. .#.. .#.. .#.. ###."),
    "j": (2, "..#. .... .##. ..#. ..#. ..#. ..#. ..#. ##.."),
    "k": (2, "#... #... #..# #.#. ##.. #.#. #..#"),
    "l": (2, "##.. .#.. .#.. .#.. .#.. .#.. ###."),
    "m": (0, "##.## #.#.# #.#.# #.#.# #.#.#"),
    "n": (0, "###. #..# #..# #..# #..#"),
    "o": (0, ".##. #..# #..# #..# .##."),
    "p": (0, "###. #..# #..# #..# ###. #... #..."),
    "q": (0, ".### #..# #..# #..# .### ...# ...#"),
    "r": (0, "#.## ##.. #... #... #..."),
    "s": (0, ".### #... .##. ...# ###."),
    "t": (2, ".#.. .#.. ###. .#.. .#.. .#.. ..##"),
    "u": (0, "#..# #..# #..# #..# .###"),
    "v": (0, "#..# #..# #..# .##. .##."),
    "w": (0, "#.#.# #.#.# #.#.# #.#.# .#.#."),
    "x": (0, "#..# #..# .##. #..# #..#"),
    "y": (0, "#..# #..# #..# #..# .### ...# .##."),
    "z": (0, "#### ...# .##. #... ####"),
    "A": (2, ".##. #..# #..# #### #..# #..# #..#"),
    "B": (2, "###. #..# #..# ###. #..# #..# ###."),
    "C": (2, ".##. #..# #... #... #... #..# .##."),
    "D": (2, "###. #..# #..# #..# #..# #..# ###."),
    "E": (2, "#### #... #... ###. #... #... ####"),
    "F": (2, "#### #... #... ###. #... #... #..."),
    "G": (2, ".##. #..# #... #.## #..# #..# .##."),
    "H": (2, "#..# #..# #..# #### #..# #..# #..#"),
    "I": (2, "###. .#.. .#.. .#.. .#.. .#.. ###."),
    "J": (2, "..## ...# ...# ...# ...# #..# .##."),
    "K": (2, "#..# #..# #.#. ##.. #.#. #..# #..#"),
    "L": (2, "#... #... #... #... #... #... ####"),
    "M": (2, "#...# ##.## #.#.# #.#.# #...# #...# #...#"),
    "N": (2, "#..# ##.# ##.# #.## #.## #..# #..#"),
    "O": (2, ".##. #..# #..# #..# #..# #..# .##."),
    "P": (2, "###. #..# #..# ###. #... #... #..."),
    "Q": (2, ".##. #..# #..# #..# #..# #..# .##. ...#"),
    "R": (2, "###. #..# #..# ###. #.#. #..# #..#"),
    "S": (2, ".### #... #... .##. ...# ...# ###."),
    "T": (2, "##### ..#.. ..#.. ..#.. ..#.. ..#.. ..#.."),
    "U": (2, "#..# #..# #..# #..# #..# #..# .##."),
    "V": (2, "#...# #...# #...# .#.#. .#.#. ..#.. ..#.."),
    "W": (2, "#...# #...# #...# #.#.# #.#.# ##.## #...#"),
    "X": (2, "#...# #...# .#.#. ..#.. .#.#. #...# #...#"),
    "Y": (2, "#...# #...# .#.#. ..#.. ..#.. ..#.. ..#.."),
    "Z": (2, "#### ...# ...# ..#. .#.. #... ####"),
}


def read_bdf(path):
    """Return width, height and {character: rows of 0/1}."""
    glyphs = {}
    lines = iter(path.read_text("latin-1").splitlines())
    for line in lines:
        word, *rest = line.split() or [""]
        if word == "FONTBOUNDINGBOX":
            width, height = int(rest[0]), int(rest[1])
        elif word == "ENCODING":
            char = chr(int(rest[0]))
        elif word == "BITMAP":
            rows = []
            for line in lines:
                if line.startswith("ENDCHAR"):
                    break
                bits = bin(int("1" + line.strip(), 16))[3:]
                rows.append([int(b) for b in bits[:width]])
            glyphs[char] = rows
    return width, height, glyphs


def box(rows):
    """First and last inked row and column."""
    ys = [y for y, r in enumerate(rows) if any(r)]
    xs = [x for r in rows for x, v in enumerate(r) if v]
    return ys[0], ys[-1], min(xs), max(xs)


def place(letter, width, height, baseline, letter_baseline, fit):
    """Draw a small letter centred in a cell, standing on `baseline`.

    With `fit`, it moves up or down if part of it would be cut off."""
    top, bottom, left, right = box(letter)
    dx = (width - (right - left + 1)) // 2 - left
    dy = baseline - letter_baseline
    if fit:
        dy = min(max(dy, -top), height - 1 - bottom)
    out = [[0] * width for _ in range(height)]
    for y, row in enumerate(letter):
        for x, v in enumerate(row):
            if v and 0 <= y + dy < height and 0 <= x + dx < width:
                out[y + dy][x + dx] = 1
    return out


def add_small_letters(size, source, width, height, glyphs):
    if size in LETTERS_FROM:
        _, _, small = read_bdf(source / f"ter-u{LETTERS_FROM[size]}.bdf")
        small_baseline = box(small["x"])[1]
        letter = lambda c: (small[c], small_baseline)
    else:

        def letter(c):
            above, rows = TINY[c]
            return [[int(p == "#") for p in r] for r in rows.split()], above + 4

    for table, like in ((SUPER, "ⁿ"), (SUB, "ₒ")):
        baseline = box(glyphs[like])[1]
        for normal, raised in table.items():
            if raised not in glyphs:
                rows, own_baseline = letter(normal)
                # The letters Unicode has lose a dot of a stem at most, but a T would lose its bar.
                fit = normal.isupper() or "\ue000" <= raised <= "\uf8ff"
                glyphs[raised] = place(rows, width, height, baseline, own_baseline, fit)


def hollow(rows, stroke):
    """Only the outline of a filled square."""
    top, bottom, left, right = box(rows)
    inside = lambda y, x: top + stroke <= y <= bottom - stroke and left + stroke <= x <= right - stroke
    return [[0 if inside(y, x) else v for x, v in enumerate(r)] for y, r in enumerate(rows)]


def middle(rows, like):
    """Move a shape up or down to be level with the middle of another."""
    top, bottom, _, _ = box(rows)
    like_top, like_bottom, _, _ = box(like)
    # Rounds down the screen, which is nearer the middle of the small letters.
    down = -((top + bottom - like_top - like_bottom) // 2)
    blank = [[0] * len(rows[0])]
    return blank * down + rows[:len(rows) - down]


def write_psf(path, width, height, glyphs):
    """PSF version 2, with ASCII at its own positions as the kernel expects."""
    slots = [None] * 512
    where = {}

    def add(char, slot=None):
        rows = glyphs[char]
        key = tuple(map(tuple, rows))
        if slot is None and key in where:
            slots[where[key]][1].append(char)
            return True
        if slot is None:
            if None not in slots:
                return False
            slot = slots.index(None)
        slots[slot] = (rows, [char])
        where.setdefault(key, slot)
        return True

    for char in ASCII:
        add(char, ord(char))
    dropped = [c for c in dict.fromkeys(WANTED) if not add(c)]

    stride = (width + 7) // 8
    blank = [[0] * width for _ in range(height)]
    bitmaps, table = b"", b""
    for slot in slots:
        rows, chars = slot or (blank, [])
        for row in rows:
            bits = "".join(map(str, row)).ljust(stride * 8, "0")
            bitmaps += int(bits, 2).to_bytes(stride, "big")
        table += "".join(chars).encode() + b"\xff"
    header = struct.pack(
        "<8I", 0x864AB572, 0, 32, 1, 512, stride * height, height, width
    )
    path.write_bytes(header + bitmaps + table)
    print(f"{path}: {width}x{height}, {512 - slots.count(None)} glyphs, dropped {''.join(dropped) or 'none'}")


def main():
    source, out = Path(sys.argv[1]), Path(sys.argv[2])
    for size in SIZES:
        width, height, glyphs = read_bdf(source / f"ter-u{size}n.bdf")
        add_small_letters(size, source, width, height, glyphs)
        # Terminus has a filled square but no empty one to go with it.
        top, bottom, _, _ = box(glyphs["─"])
        glyphs.setdefault("□", hollow(glyphs["■"], bottom - top + 1))
        # Terminus has it up where an accent goes, which looks odd in ~/Notes.
        glyphs["~"] = middle(glyphs["~"], glyphs["-"])
        for char, like in SAME_AS.items():
            glyphs.setdefault(char, glyphs[like])
        missing = [c for c in WANTED if c not in glyphs]
        if missing:
            sys.exit(f"{size}: Terminus has no {''.join(missing)}")
        write_psf(out / f"nw-{size}.psf", width, height, glyphs)


main()
