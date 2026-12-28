# nw

A small note writer for a bare Linux console. Notes are plain Markdown files in
`~/notes/<class>/`, so any other app can open them.

## Install

It's made for Arch Linux on a 64-bit PC, and hasn't been tried on anything else.

1. Build it with `./make-dist.sh`. This needs Rust and its `x86_64-unknown-linux-musl` target:
   `sudo pacman -S rust rust-musl`, or `rustup target add x86_64-unknown-linux-musl`.
2. That puts everything in a folder called `dist`. If it's for another computer, copy the
   folder there.
3. In that folder, run `bash install.sh`. It copies `nw` to `~/.local/bin` and tells you
   about any missing tools. It doesn't need root.
4. Type `nw` at a console prompt (Ctrl+Alt+F3 gets you to one from a desktop).

## Using it

`nw` starts at a home screen. Pick something with the up and down arrows and press Enter.

- **Everything else is in the menus along the top.** Esc opens them, the arrows move around,
  and Enter chooses. Esc also closes any box or menu.
- **New note** asks for the class, then a title. It shows where the file will be saved
  before you press Enter. Leave the title empty to use just today's date.
- **Format** has headings, bold, lists, checkboxes, superscript and subscript.
- **Sidebar:** Ctrl+B goes to the list of notes on the left, and the keys you can use there
  are shown under it.

### Subscripts and superscripts

Type `_` for subscript and `^` for superscript, and it changes as you write:

| Type | Get |
| --- | --- |
| `H_2O` | H₂O |
| `Cr_2O_7^{2+}` | Cr₂O₇²⁺ |
| `10^-3` | 10⁻³ |
| `x_n` then a space | xₙ |
| `v_{max}` | vₘₐₓ |

Use `{ }` for more than a number or one letter. Names like `my_file_2`, links and code are
left alone. If it changes something you didn't want changed, Ctrl+Z puts back what you typed.

Some characters have no small version, such as subscript capitals, so those stay as typed.
Format > Subscript and Superscript do the same job without the symbols.

### Calculator

Type a sum and then `=`, and the answer shows on the bottom line. Tab puts it in the note. If you
don't want it, just keep typing. All of these work:

| What | Such as |
|---|---|
| Sums | `sqrt(69420) =`, `3^2 =`, `4**3 =`, `20% of 50 =` |
| Units | `5 kg * 9.8 m/s^2 =`, `5 cm x 3 cm =` |
| Conversions | `5 km in miles =`, `68 F in C =`, `185 cm in feet and inches =` |
| Fractions | `1.5 as a fraction =`, and `0.1111111 as a fraction =` is 1/9 |
| Constants | `pi =`, `Avogadro's number / 2 =`, `speed of light in km/s =` |
| Chemistry | `molar mass of Ca(OH)₂ =`, `36 g / molar mass of H₂O =` |
| What a unit is made of | `1 ohm =` is 1 V/A |
| Equations | Write `x + 3 = 5` on one line, then `x =` on the next |

For bigger things, open Edit > Calculator (Ctrl+K). It takes the same sums, and whole equations
such as `x^2 = 4`. Enter works it out, and Enter again puts it in the note.

It uses `qalc`, from the `libqalculate` package, and shows how `qalc` read the sum so you can spot
a mistake. Three things to know:

- `log(100)` is 2, as on a school calculator. `qalc` alone gives the natural log, which is `ln`.
- Angles are in radians unless you say degrees: `sin(30 deg)`.
- `1/2x` means 1/(2x), and `8/2(2+2)` is 1. Add brackets if you mean something else.

It knows about 50 constants by name, mostly from physics and chemistry: the gas, Planck,
Stefan-Boltzmann and Rydberg constants, the electron, proton and muon mass, the Bohr radius, the
speed of sound and so on. They're listed in `src/known.rs`.

### Other things

To copy some text, choose Edit > Start selecting text, move with the arrows, and press Enter.
Edit > Paste puts it somewhere else.

You don't need to learn any shortcuts. The menus show them next to each item, for example
Ctrl+N for a new note and Ctrl+D for subscript.

On battery, the bottom line shows the charge left and how many watts the whole laptop is
using, updated once a minute. A `+` means it is plugged in.

Notes save two seconds after you stop typing. To keep them in another folder, set `NW_DIR`
to it before starting `nw`. Deleted notes go to `.trash` inside the notes folder.

## GitHub

Do this once, with Wi-Fi on:

1. Install the GitHub tool: `sudo pacman -S github-cli`.
2. Run `gh auth login`. Choose GitHub.com, HTTPS, and yes to signing in to Git. It shows a
   code to type in on your phone or another computer.
3. In `nw`, choose Backup > Sync with GitHub (F8), which saves a first version on the laptop.
4. Run `gh repo create notes --private --source ~/notes --remote origin`.

From then on F8 uploads your changes and brings in any from elsewhere. Without Wi-Fi it
saves a version on the laptop, and the next F8 with Wi-Fi uploads it.

## USB

Backup > Copy notes to a USB stick (F9) copies your notes to a `notes` folder on the stick.
It never deletes anything there. If you edited a note on the stick, that version is kept as
"(from USB)".

## Starting straight into notes (optional)

`boot/setup.sh` adds a mode that starts `nw` and little else. Your normal boot stays as it is.

    sudo bash boot/setup.sh

To try it once, restart, press `e` on your usual entry in the boot menu, and add
`systemd.unit=nw.target` to the end of the line of options. It is gone on the next restart.

**This mode opens your notes without asking for a login password.** Anyone who can start
the laptop could read them, unless its disk is encrypted. Quitting `nw` gives a normal login.

To remove it: `sudo bash boot/setup.sh --remove`

## Licence

`nw` is under the MIT License (`LICENSE`).

The fonts in `assets/fonts` are based on Terminus, with added subscripts and superscripts,
and are under the SIL Open Font License (`assets/fonts/OFL.txt`).
