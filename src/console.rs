//! Sets up the Linux text console: colours, font, cursor and screen blanking.
//! In any other terminal this does nothing.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use ratatui::crossterm::event::{Event, KeyCode, KeyModifiers};

use crate::theme::THEMES;

const FONTS: &[(u32, &[u8])] = &[
    (16, include_bytes!("../assets/fonts/nw-16.psf")),
    (18, include_bytes!("../assets/fonts/nw-18.psf")),
    (20, include_bytes!("../assets/fonts/nw-20.psf")),
    (22, include_bytes!("../assets/fonts/nw-22.psf")),
    (24, include_bytes!("../assets/fonts/nw-24.psf")),
    (28, include_bytes!("../assets/fonts/nw-28.psf")),
    (32, include_bytes!("../assets/fonts/nw-32.psf")),
];

/// Rows of text to aim for when choosing a font size.
const ROWS: u32 = 42;
const BLANK_AFTER_MINUTES: u32 = 10;
/// How long until the screen goes off, in seconds, with 0 for never.
const BLANK_NOW: &str = "/sys/module/kernel/parameters/consoleblank";

pub struct Console {
    dir: PathBuf,
    size: usize,
    font_changed: bool,
    /// Minutes until the screen went off before nw started, with 0 for never.
    blank_before: u32,
}

/// How long until the screen goes off while nw is open: a shorter time that was already set is kept.
fn blank_minutes(before: u32) -> u32 {
    if before == 0 { BLANK_AFTER_MINUTES } else { before.min(BLANK_AFTER_MINUTES) }
}

/// Whether we are running directly on a Linux text console.
pub fn detect() -> bool {
    let on_vt = fs::read_link("/proc/self/fd/0").is_ok_and(|p| {
        let p = p.to_string_lossy();
        p.strip_prefix("/dev/tty").is_some_and(|n| n.parse::<u32>().is_ok())
    });
    on_vt && std::env::var("TERM").is_ok_and(|t| t == "linux")
}

fn best_size(screen_height: u32) -> usize {
    FONTS
        .iter()
        .rposition(|(size, _)| size * ROWS <= screen_height)
        .unwrap_or(0)
}

fn screen_height() -> Option<u32> {
    let size = fs::read_to_string("/sys/class/graphics/fb0/virtual_size").ok()?;
    size.trim().split_once(',')?.1.parse().ok()
}

impl Console {
    /// `size` is the font height chosen last time, if any, and `theme` is one of the `THEMES`.
    pub fn start(size: Option<u32>, theme: usize) -> Console {
        let chosen = size.and_then(|s| FONTS.iter().position(|(h, _)| *h == s));
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(format!("nw-{}", std::process::id()));
        let mut console = Console {
            dir,
            size: chosen.unwrap_or_else(|| best_size(screen_height().unwrap_or(1080))),
            font_changed: false,
            blank_before: fs::read_to_string(BLANK_NOW).ok().and_then(|s| s.trim().parse::<u32>().ok()).map_or(0, |s| s.div_ceil(60)),
        };
        let mut setup = colors(theme);
        // A software cursor of no size: nw draws its own, and this stops the kernel
        // waking up several times a second to blink one.
        setup += "\x1b[?17;0;0c";
        setup += &format!("\x1b[9;{}]", blank_minutes(console.blank_before));
        print(&setup);

        let _ = fs::create_dir_all(&console.dir);
        // Only change the font if the old one was saved to put back afterwards.
        if setfont(&["-O".into(), console.dir.join("before.psf")]) {
            console.load_font();
        }
        console
    }

    /// Use another of the `THEMES`. What's on the screen has to be drawn again after this.
    pub fn use_theme(&self, theme: usize) {
        print(&colors(theme));
    }

    fn load_font(&mut self) {
        let file = self.dir.join("font.psf");
        if fs::write(&file, FONTS[self.size].1).is_ok() && setfont(&[file]) {
            self.font_changed = true;
        }
    }

    /// Whether nw's own font is in use, rather than the one from before.
    pub fn own_font(&self) -> bool {
        self.font_changed
    }

    /// Make the text bigger or smaller, returning the new height.
    pub fn resize_font(&mut self, bigger: bool) -> u32 {
        let next = if bigger { self.size + 1 } else { self.size.saturating_sub(1) };
        self.size = next.min(FONTS.len() - 1);
        self.load_font();
        FONTS[self.size].0
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        if self.font_changed {
            setfont(&[self.dir.join("before.psf")]);
        }
        let _ = fs::remove_dir_all(&self.dir);
        // Default colours and cursor, blanking as it was, then a clear screen.
        print(&format!("\x1b]R\x1b[?0c\x1b[?25h\x1b[9;{}]\x1b[0m\x1b[2J\x1b[H", self.blank_before));
    }
}

/// What tells the console to use a theme's colours.
fn colors(theme: usize) -> String {
    THEMES[theme].colors.iter().enumerate().map(|(i, rgb)| format!("\x1b]P{i:X}{rgb:06x}")).collect()
}

/// The console sends the same thing for Ctrl+Up as for Up, so this asks it what's held down.
/// Only for `detect`ed consoles.
pub fn with_held_keys(mut event: Event) -> Event {
    if let Event::Key(key) = &mut event
        && matches!(
            key.code,
            KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End
                | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Insert | KeyCode::Delete | KeyCode::Backspace
        )
    {
        key.modifiers |= held(shift_state());
    }
    event
}

/// The kernel's "shift state": a bit each for Shift, AltGr, Ctrl and Alt.
fn held(state: u8) -> KeyModifiers {
    let keys = [(1, KeyModifiers::SHIFT), (4, KeyModifiers::CONTROL), (8, KeyModifiers::ALT)];
    keys.into_iter().filter(|(bit, _)| state & bit != 0).map(|(_, key)| key).collect()
}

fn shift_state() -> u8 {
    const GET_SHIFT_STATE: u8 = 6;
    let mut state = GET_SHIFT_STATE;
    // SAFETY: TIOCLINUX reads one byte from `state`, and for this question writes one byte back.
    let result = unsafe { libc::ioctl(0, libc::TIOCLINUX, &raw mut state) };
    if result == 0 { state } else { 0 }
}

/// Something in nw's fonts that looks like `c`, which may well not be. Used for what other
/// programs draw. Private characters are left out, because nw has its own uses for those.
pub fn drawable(c: char) -> char {
    static HAS: LazyLock<HashSet<char>> = LazyLock::new(|| characters(FONTS[0].1).collect());
    if c.is_ascii() || HAS.contains(&c) && !('\u{e000}'..='\u{f8ff}').contains(&c) {
        return c;
    }
    match c {
        '\u{a0}' | '\u{2000}'..='\u{200f}' | '\u{202f}' | '\u{205f}' | '\u{2800}' | '\u{3000}' => ' ',
        '‐' | '‑' | '‒' | '―' => '-',
        '━' | '═' | '╌' | '╍' | '┄' | '┅' | '┈' | '┉' | '╴' | '╶' | '╸' | '╺' | '╼' | '╾' => '─',
        '┃' | '║' | '╎' | '╏' | '┆' | '┇' | '┊' | '┋' | '╵' | '╷' | '╹' | '╻' | '╽' | '╿' | '⎸' | '⎹' => '│',
        '┍'..='┏' | '╒'..='╔' => '┌',
        '┑'..='┓' | '╕'..='╗' => '┐',
        '┕'..='┗' | '╘'..='╚' | '⎿' => '└',
        '┙'..='┛' | '╛'..='╝' => '┘',
        '┝'..='┣' | '╞'..='╠' => '├',
        '┥'..='┫' | '╡'..='╣' => '┤',
        '┭'..='┳' | '╤'..='╦' => '┬',
        '┵'..='┻' | '╧'..='╩' => '┴',
        '┽'..='╋' | '╪'..='╬' => '┼',
        '▁'..='▃' | '▖' | '▗' => '▄',
        '▅'..='▇' | '▉' | '▊' | '▙' | '▛' | '▜' | '▟' | '▚' | '▞' => '█',
        '▋' | '▍'..='▏' => '▌',
        '▔' | '▘' | '▝' | '🬂' => '▀',
        '▕' => '▐',
        '●' | '⏺' | '◉' | '◆' | '◈' | '⬢' | '⬤' | '⚫' | '∙' => '•',
        '○' | '◦' | '◯' | '◌' | '◇' => 'o',
        '▪' | '◼' | '▣' | '▮' | '⏹' | '⬛' => '■',
        '▫' | '◻' | '▢' | '▯' | '☐' => '□',
        '☑' | '✔' | '✅' => '✓',
        '✕' | '✖' | '✘' | '❌' => '✗',
        '▶' | '▸' | '▹' | '⏵' | '❯' | '›' | '➤' => '►',
        '▾' | '▿' | '⏷' => '▼',
        '◀' | '◂' | '◄' | '❮' | '‹' => '<',
        '▲' | '▴' | '△' | '⌃' => '^',
        '➜' | '➔' | '⟶' | '⇢' => '→',
        '⇡' => '↑',
        '⇣' => '↓',
        '↵' | '⏎' => '←',
        '★' | '☆' | '✦' | '✧' | '✱' | '✲' | '✳' | '✶' | '✷' | '✸' | '✻' | '✽' | '✢' | '∗' => '*',
        '⋯' => '…',
        '⬝' | '⋅' | '･' => '·',
        '⚠' => '!',
        // Braille is mostly used for things that spin.
        '\u{2801}'..='\u{28ff}' => '•',
        _ => '�',
    }
}

/// Every character a font has.
fn characters(font: &'static [u8]) -> impl Iterator<Item = char> {
    let word = |i: usize| u32::from_le_bytes(font[i * 4..i * 4 + 4].try_into().unwrap()) as usize;
    let table = &font[word(2) + word(4) * word(5)..];
    table.split(|b| *b == 0xff).flat_map(|s| std::str::from_utf8(s).unwrap_or_default().chars())
}

fn print(s: &str) {
    let mut out = io::stdout();
    let _ = out.write_all(s.as_bytes()).and_then(|_| out.flush());
}

fn setfont(args: &[PathBuf]) -> bool {
    Command::new("setfont")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_readable_size() {
        let size = |h| FONTS[best_size(h)].0;
        assert_eq!(size(768), 18);
        assert_eq!(size(1080), 24);
        assert_eq!(size(1200), 28);
        assert_eq!(size(2160), 32);
        assert_eq!(size(480), 16);
    }

    #[test]
    fn keeps_a_shorter_time_until_the_screen_goes_off() {
        assert_eq!([0, 5, 10, 30].map(blank_minutes), [10, 5, 10, 10]);
    }

    #[test]
    fn knows_what_is_held_down() {
        assert_eq!(held(0), KeyModifiers::NONE);
        assert_eq!(held(1 | 4), KeyModifiers::SHIFT | KeyModifiers::CONTROL);
        assert_eq!(held(2), KeyModifiers::NONE);
        assert_eq!(held(8), KeyModifiers::ALT);
    }

    #[test]
    fn sends_a_theme_to_the_console() {
        let sent = colors(0);
        assert!(sent.starts_with("\x1b]P014171c\x1b]P1d9776c") && sent.ends_with("\x1b]PFf5f7f9"), "{sent:?}");
        assert_eq!(sent.len(), 16 * 10);
    }

    #[test]
    fn draws_something_for_everything() {
        let has: HashSet<char> = characters(FONTS[0].1).collect();
        for (_, font) in FONTS {
            assert!(has == characters(font).collect());
        }
        for c in ('\u{20}'..'\u{7f}').chain('\u{a0}'..='\u{ffff}').chain('\u{1f300}'..='\u{1faff}') {
            let drawn = drawable(c);
            assert!(has.contains(&drawn) && !('\u{e000}'..='\u{f8ff}').contains(&drawn), "{c} is drawn as {drawn}");
        }
        // Swapping any of these for something else would be a loss.
        for c in "aé│─╭█▄░•✓→″²₂µπ".chars() {
            assert_eq!(drawable(c), c);
        }
        let drawn: String = "┃━╔╗╹⠋❯▶●▣✔日\u{e0b0}".chars().map(drawable).collect();
        assert_eq!(drawn, "│─┌┐│•►►•■✓��");
    }

    #[test]
    fn fonts_have_every_character_nw_draws() {
        for (size, font) in FONTS {
            let word = |i: usize| u32::from_le_bytes(font[i * 4..i * 4 + 4].try_into().unwrap());
            assert_eq!((word(0), word(4), word(6)), (0x864a_b572, 512, *size));
            let chars: String = characters(font).collect();
            let ui = crate::ui::SYMBOLS.chars();
            // In answers, or easy to paste into a note.
            let more = "€£°±×÷½¼¾√∞≈≠≤≥πθλμσρωφΔΩ–—é".chars();
            for c in crate::script::all().chain(ui).chain(crate::known::GARBLE.chars()).chain(more).chain(' '..='~') {
                assert!(chars.contains(c), "{size} has no {c}");
            }
        }
    }
}
