//! Sets up the Linux text console: colours, font, cursor and screen blanking.
//! In any other terminal this does nothing.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::theme::PALETTE;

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

pub struct Console {
    dir: PathBuf,
    size: usize,
    font_changed: bool,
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
    /// `size` is the font height chosen last time, if any.
    pub fn start(size: Option<u32>) -> Console {
        let chosen = size.and_then(|s| FONTS.iter().position(|(h, _)| *h == s));
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(format!("nw-{}", std::process::id()));
        let mut console = Console {
            dir,
            size: chosen.unwrap_or_else(|| best_size(screen_height().unwrap_or(1080))),
            font_changed: false,
        };
        let mut setup = String::new();
        for (i, rgb) in PALETTE.iter().enumerate() {
            setup += &format!("\x1b]P{i:X}{rgb:06x}");
        }
        // A software cursor of no size: nw draws its own, and this stops the kernel
        // waking up several times a second to blink one.
        setup += "\x1b[?17;0;0c";
        setup += &format!("\x1b[9;{BLANK_AFTER_MINUTES}]");
        print(&setup);

        let _ = fs::create_dir_all(&console.dir);
        // Only change the font if the old one was saved to put back afterwards.
        if setfont(&["-O".into(), console.dir.join("before.psf")]) {
            console.load_font();
        }
        console
    }

    fn load_font(&mut self) {
        let file = self.dir.join("font.psf");
        if fs::write(&file, FONTS[self.size].1).is_ok() && setfont(&[file]) {
            self.font_changed = true;
        }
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
        // Default colours, cursor and blanking, then a clear screen.
        print("\x1b]R\x1b[?0c\x1b[?25h\x1b[9;0]\x1b[0m\x1b[2J\x1b[H");
    }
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
    fn fonts_have_every_character_nw_draws() {
        for (size, font) in FONTS {
            let word = |i: usize| u32::from_le_bytes(font[i * 4..i * 4 + 4].try_into().unwrap());
            assert_eq!((word(0), word(4), word(6)), (0x864a_b572, 512, *size));
            let table = &font[(word(2) + word(4) * word(5)) as usize..];
            let chars: String = table
                .split(|b| *b == 0xff)
                .map(|s| std::str::from_utf8(s).unwrap())
                .collect();
            let ui = crate::ui::SYMBOLS.chars();
            for c in crate::script::all().chain(ui).chain(crate::known::GARBLE.chars()).chain(' '..='~') {
                assert!(chars.contains(c), "{size} has no {c}");
            }
        }
    }
}
