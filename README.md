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

Unicode has no small version of some letters, such as the g in `F_{g}` or any subscript capital.
nw's own font does, so on the text console `F_{g}`, `K_{eq}` and `v_f` look small too. The file
keeps them exactly as you typed them, and so does a terminal window. Move the cursor into one to
change it. Apart from `+ - = ( )`, symbols have no small version and stay as typed.

Format > Subscript and Superscript do the same job without the symbols.

### Calculator

Type a sum, pause, and the answer appears in grey after it. Tab puts it in the note. If you don't
want it, just keep typing. Nothing grey is ever saved.

Typing `=` asks for the answer yourself. It then shows on the bottom line with how the sum was read,
and it also works for things that aren't clearly sums, such as a single letter. All of these work:

| What | Such as |
|---|---|
| Sums | `sqrt(69420) =`, `3^2 =`, `4**3 =`, `20% of 50 =` |
| Units | `5 kg * 9.8 m/s^2 =`, `5 cm x 3 cm =` |
| Conversions | `5 km in miles =`, `68 F in C =`, `185 cm in feet and inches =`, `1 foot in lightnanoseconds =` |
| Roots | `5th root of 100 =`, `cbrt(27) =` |
| Trig | `sin(30°) =`, `sec(60°) =`, and `1 + tan²(x) =` is sec²(x) |
| True or false | `1 + tan²(x) = sec²(x) =` is true |
| Fractions | `1.5 as a fraction =`, and `0.1111111 as a fraction =` is 1/9 |
| Constants | `pi =`, `Avogadro's number / 2 =`, `speed of light in km/s =` |
| Chemistry | `molar mass of Ca(OH)₂ =`, `36 g / molar mass of H₂O =`, `2 mol in atoms =`, `4.1 pH to hydronium concentration =` |
| What a unit is made of | `1 ohm =` is 1 V/A |
| In words | `three meters per second squared =`, `the square root of 144 =`, `average of 4, 8 and 15 =` |
| Money | `$5 * 3 =` is $15 |
| Rounding | `1/7 to 20 digits =`, `2/3 to 3 decimal places =`, `1/7 to the 20th decimal place =` |
| Huge factorials | `1000000000! =` is 9.904626579 × 10⁸⁵⁶⁵⁷⁰⁵⁵²² |
| Algebra | `(x+1)² =`, `factor x² - 4 =`, `derivative of x³ =`, `integral of x^2 from 0 to 3 =` |

It also remembers what you wrote higher up in the same note:

| Lines above | Then | Get |
|---|---|---|
| `x + 3 = 5` | `x =` | 2 |
| `m = 5 kg` and `a = 3 m/s²` | `F = ma =` | 15 N |
| `F = ma` | `a =` | F/m |
| `F = ma`, `F = 10 N` and `m = 2 kg` | `a in ft/s² =` | 16.40419948 ft/s² |
| `v = u + at`, `u = 5 m/s`, `a = 2 m/s²` and `v = 11 m/s` | `t =` | 3 s |
| `f(x) = x² + 1` | `f(3) =` | 10 |

For bigger things, open Edit > Calculator (Ctrl+K). It takes the same sums, and whole equations
such as `x^2 = 4`. Enter works it out, and Enter again puts it in the note.

Edit > Digits in answers sets how long answers are, Edit > Order of operations switches between
BEDMAS and PEMDAS, and Edit > Grey answers turns the grey ones on or off.

It uses `qalc`, from the `libqalculate` package. Three things to know:

- `log(100)` is 2, as on a school calculator. `qalc` alone gives the natural log, which is `ln`.
- Angles are in radians unless you say degrees: `sin(30 deg)`.
- Sums follow BEDMAS, with dividing and multiplying done from left to right: `8/2(2+2)` is 16, and
  `1/2x` is half of x. Write `1/(2x)` if you mean that instead. Only with letters above and below,
  as in `v²/2g`, does the bottom stay together. With PEMDAS chosen, numbers multiplied without
  a sign go first, so `8/2(2+2)` is 1. Sums with every sign written (`8/2*4`) and formulas with
  letters (`1/2mv²`) come out the same either way.

It knows about 50 constants by name, mostly from physics and chemistry: the gas, Planck,
Stefan-Boltzmann and Rydberg constants, the electron, proton and muon mass, the Bohr radius, the
speed of sound and so on. They're listed in `src/known.rs`.

### Shell

F12 opens a shell under your note, starting in your notes folder, and F12 again goes back to
writing. It keeps running in the meantime. F11 gives it the whole screen, and `exit` closes it.

- Every other key goes to the shell, even ones that `nw` uses, such as Ctrl+N.
- Ctrl+PgUp and Ctrl+PgDn scroll through what was printed.
- Shift+Insert pastes what you last copied in `nw`. You can't select what the shell printed yet.
- If a program changes the note you have open, the new version shows up by itself.
- Quitting `nw` closes the shell too, but it asks first if something is still running there.

Full-screen programs work, such as `vim`, `htop` and [opencode](https://opencode.ai). On a screen
that's too small for both, the shell and the note take turns.

### Other things

To copy some text, choose Edit > Start selecting text, move with the arrows, and press Enter.
Edit > Paste puts it somewhere else.

You don't need to learn any shortcuts. The menus show them next to each item, for example
Ctrl+N for a new note and Ctrl+D for subscript. A few are only for moving and deleting:
Ctrl+Left and Ctrl+Right go a word at a time, Ctrl+Up and Ctrl+Down a paragraph at a time, and
Ctrl+Backspace and Ctrl+Delete delete a word.

View > Colours has 11 sets of colours, including a light one and green and amber screens.

On battery, the top line shows the charge left, about how long that will last, and how many watts
the whole laptop is using, updated once a minute. The time is based on the last few minutes, so it
changes with what you do. A `+` means it is plugged in.

F7 and F8 make the screen dimmer and brighter, and F5 turns Wi-Fi on or off.

The box you are in has a brighter edge. Its edges say which note is open, whether it is
saved, how long it is, and the time. Screens smaller than 70 by 16 characters leave the boxes out.

Notes save two seconds after you stop typing. To keep them in another folder, choose
Note > Change the notes folder. Notes you already have stay where they are. Deleted notes go to
`.trash` inside the notes folder.

Your choices are kept in `~/.config/nw/settings`. If `NW_DIR` is set, that folder is used instead of
the one chosen in `nw`.

## GitHub

Do this once, with Wi-Fi on:

1. Install the GitHub tool: `sudo pacman -S github-cli`.
2. Run `gh auth login`. Choose GitHub.com, HTTPS, and yes to signing in to Git. It shows a
   code to type in on your phone or another computer.
3. In `nw`, choose Backup > Sync with GitHub (F6), which saves a first version on the laptop.
4. Run `gh repo create notes --private --source ~/notes --remote origin`, with your own folder in
   place of `~/notes` if you changed it.

From then on F6 uploads your changes and brings in any from elsewhere. Without Wi-Fi it
saves a version on the laptop, and the next F6 with Wi-Fi uploads it.

## USB

Backup > Copy notes to a USB stick (F9) copies your notes to a `notes` folder on the stick.
It never deletes anything there. If you edited a note on the stick, that version is kept as
"(from USB)".

## Starting straight into notes (optional)

`boot/setup.sh` adds **Notes** to the boot menu. It starts `nw` and little else, to save power
and time. Your normal way of starting stays as it is.

    sudo bash boot/setup.sh

Restart, and press `n` in the boot menu or choose Notes at the end of it. Then type your login
password, and `nw` opens. Quitting `nw` gives a normal shell, and `exit` signs out.

- **What runs:** Wi-Fi, TLP if you have it, and signing in. Bluetooth, printing, SSH and the
  rest don't start. To use one anyway: `sudo systemctl start bluetooth`.
- **The screen goes off after 5 minutes without a key.** Press Shift to bring it back. To change
  that, edit `consoleblank=300` (in seconds) in `/boot/grub/custom.cfg`. `nw` won't wait longer
  than 10 minutes.
- **Without a password:** add `--no-password`. Then anyone who starts the laptop can read your
  notes and use your account.
- **To remove it:** `sudo bash boot/setup.sh --remove`

The menu entry is for GRUB. With anything else, the script tells you what to add to the line of
options when starting.

## A fastfetch page (optional)

`extras/fastfetch` has the `nw` logo and a page for [fastfetch](https://github.com/fastfetch-cli/fastfetch)
with your notes, classes, words and battery. If you don't have your own fastfetch settings:

    mkdir -p ~/.config/fastfetch && cp extras/fastfetch/* ~/.config/fastfetch/

Then run `fastfetch`. It looks for notes in `~/Notes`, which you can change in `config.jsonc`.

## Licence

`nw` is under the MIT License (`LICENSE`).

The fonts in `assets/fonts` are based on Terminus, with added subscripts and superscripts,
and are under the SIL Open Font License (`assets/fonts/OFL.txt`).
