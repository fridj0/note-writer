//! Colours. The Linux console has 16 slots, which nw fills with the chosen theme's;
//! other terminals are sent the same colours directly.

use ratatui::style::{Color, Modifier, Style};

pub struct Palette {
    pub name: &'static str,
    /// In the order of the console's slots. Only the first eight can be backgrounds there.
    pub colors: [u32; 16],
}

const fn palette(name: &'static str, first: [u32; 8], bright: [u32; 8]) -> Palette {
    let mut colors = [0; 16];
    let mut i = 0;
    while i < 8 {
        (colors[i], colors[i + 8]) = (first[i], bright[i]);
        i += 1;
    }
    Palette { name, colors }
}

/// The first is what nw starts with.
/// Each has: back, red, green, amber, selected, panel, teal, text, and then
/// dim, bright red, bright green, bright amber, blue, lilac, bright teal, bright text.
pub const THEMES: &[Palette] = &[
    palette(
        "Slate",
        [0x14171c, 0xd9776c, 0x8fbf7f, 0xdba65c, 0x2c3e57, 0x1f242c, 0x6fb3b8, 0xc9cdd3],
        [0x7c8493, 0xee9a8e, 0xa9d39a, 0xf2ca8a, 0x8db6e8, 0xc9a5e0, 0x97d0d4, 0xf5f7f9],
    ),
    palette(
        "Black",
        [0x000000, 0xe57f74, 0x8fc97d, 0xe0a855, 0x24384f, 0x14161a, 0x6fbabf, 0xc4c8ce],
        [0x757d8a, 0xf0a094, 0xaad99b, 0xf4cc8c, 0x8bb8ee, 0xcba6e4, 0x98d5d9, 0xffffff],
    ),
    palette(
        "Gruvbox",
        [0x282828, 0xfb6a58, 0xb8bb26, 0xfabd2f, 0x504945, 0x32302f, 0x8ec07c, 0xebdbb2],
        [0xa89984, 0xfe8f7e, 0xd0d35a, 0xfad07a, 0x98bbae, 0xdf9fb0, 0xa9d398, 0xfbf1c7],
    ),
    palette(
        "Nord",
        [0x2e3440, 0xe39aa1, 0xa3be8c, 0xebcb8b, 0x434c5e, 0x363d4b, 0x8fbcbb, 0xd8dee9],
        [0x98a3b8, 0xeab0b6, 0xb9d0a4, 0xf2dba9, 0x9fc3e0, 0xcdafc8, 0xa9d0cf, 0xf4f6f9],
    ),
    palette(
        "Dracula",
        [0x282a36, 0xff7b7b, 0x50fa7b, 0xffb86c, 0x44475a, 0x313341, 0x8be9fd, 0xf0f0ec],
        [0x97a3cc, 0xff9c9c, 0x84fba1, 0xf1fa8c, 0xbfa0fa, 0xff8fce, 0xa9effe, 0xffffff],
    ),
    palette(
        "Catppuccin",
        [0x1e1e2e, 0xf38ba8, 0xa6e3a1, 0xfab387, 0x3b3d52, 0x282839, 0x94e2d5, 0xcdd6f4],
        [0x9097b3, 0xf6a8bd, 0xbdebb9, 0xf9e2af, 0x89b4fa, 0xcba6f7, 0x89dceb, 0xffffff],
    ),
    palette(
        "Solarized",
        [0x002b36, 0xf08379, 0xa3b51c, 0xd9a520, 0x0f4a59, 0x073642, 0x45b8ae, 0xb3bfbf],
        [0x8499a0, 0xf5a199, 0xbac94f, 0xe8c04e, 0x6cb4ea, 0xa9abe8, 0x72cdc4, 0xfdf6e3],
    ),
    palette(
        "Rose",
        [0x1f1a24, 0xf08a94, 0x9ccfa8, 0xf0b27c, 0x45355a, 0x2a2331, 0x8ccad0, 0xe0d6e6],
        [0x988ba3, 0xf5a6ae, 0xb5debe, 0xf6cda3, 0xa7b9f2, 0xe6a3d3, 0xa9dbe0, 0xfcf7ff],
    ),
    palette(
        "Paper",
        [0xf7f4ec, 0xa93226, 0x2f6b2a, 0x8a4b00, 0xc0d3ec, 0xe9e4d8, 0x1d666b, 0x2e3138],
        [0x636772, 0x8f1f14, 0x1f5a1b, 0x7a3e00, 0x1f4f91, 0x733a91, 0x14565b, 0x000000],
    ),
    palette(
        "Green screen",
        [0x050c06, 0xe0b04a, 0x4fd66a, 0x6ee787, 0x14401f, 0x0b1a0e, 0x3fc060, 0x46c960],
        [0x2f9147, 0xf0c66a, 0x7df096, 0xa2f7b4, 0x6fe58a, 0x8df0a3, 0x86eea0, 0xd2ffdc],
    ),
    palette(
        "Amber screen",
        [0x0f0a03, 0xff8a5c, 0xe8b04a, 0xffc04d, 0x47310c, 0x1c1408, 0xd99a2e, 0xe5a033],
        [0xa87424, 0xffa680, 0xf4c878, 0xffd68a, 0xf7bf5f, 0xffcb75, 0xf0c070, 0xfff0d0],
    ),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slot {
    Back = 0,
    Red = 1,
    Green = 2,
    Amber = 3,
    Select = 4,
    Panel = 5,
    Teal = 6,
    Text = 7,
    Dim = 8,
    BrightRed = 9,
    BrightGreen = 10,
    BrightAmber = 11,
    Blue = 12,
    Lilac = 13,
    BrightTeal = 14,
    Bright = 15,
}

const SLOTS: [Slot; 16] = [
    Slot::Back, Slot::Red, Slot::Green, Slot::Amber, Slot::Select, Slot::Panel, Slot::Teal, Slot::Text,
    Slot::Dim, Slot::BrightRed, Slot::BrightGreen, Slot::BrightAmber, Slot::Blue, Slot::Lilac, Slot::BrightTeal, Slot::Bright,
];

fn parts(color: u32) -> (u8, u8, u8) {
    let [_, r, g, b] = color.to_be_bytes();
    (r, g, b)
}

/// How easy it is to tell two colours apart, from 1 to 21. Text needs 4.5.
pub fn contrast(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let brightness = |(r, g, b): (u8, u8, u8)| {
        let part = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
    };
    let (a, b) = (brightness(a), brightness(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub console: bool,
    /// Which of the `THEMES`.
    pub at: usize,
}

impl Theme {
    /// What a slot looks like.
    pub fn rgb(self, slot: Slot) -> (u8, u8, u8) {
        parts(THEMES[self.at].colors[slot as usize])
    }

    /// The slot that looks most like a colour. Not every slot can go `behind` writing.
    pub fn nearest(self, (r, g, b): (u8, u8, u8), behind: bool) -> Slot {
        let far = |slot: &Slot| {
            let (r2, g2, b2) = self.rgb(*slot);
            let gap = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
            // Eyes notice red and blue more or less depending on how much red there is.
            let red = (i32::from(r) + i32::from(r2)) / 2;
            (512 + red) * gap(r, r2) + 1024 * gap(g, g2) + (767 - red) * gap(b, b2)
        };
        let slots = if behind { &SLOTS[..8] } else { &SLOTS };
        *slots.iter().min_by_key(|s| far(s)).unwrap()
    }

    pub fn color(self, slot: Slot) -> Color {
        if self.console {
            Color::Indexed(slot as u8)
        } else {
            Color::from_u32(THEMES[self.at].colors[slot as usize])
        }
    }

    /// Both colours are always set: "default" colours look wrong on the console.
    pub fn style(self, fg: Slot, bg: Slot) -> Style {
        Style::new().fg(self.color(fg)).bg(self.color(bg))
    }

    /// Bold, where the terminal has it. On the console bold only changes the colour.
    pub fn bold(self, fg: Slot, bg: Slot) -> Style {
        let style = self.style(fg, bg);
        if self.console { style } else { style.add_modifier(Modifier::BOLD) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_nearest_colour() {
        for (at, Palette { name, .. }) in THEMES.iter().enumerate() {
            let theme = Theme { console: true, at };
            for (i, slot) in SLOTS.into_iter().enumerate() {
                assert_eq!(slot as usize, i);
                let near = theme.nearest(theme.rgb(slot), false);
                assert_eq!(theme.rgb(near), theme.rgb(slot), "{name}");
                assert!((theme.nearest(theme.rgb(slot), true) as usize) < 8);
            }
        }
        let slate = Theme { console: true, at: 0 };
        assert_eq!(slate.nearest((0, 0, 0), true), Slot::Back);
        assert_eq!(slate.nearest((255, 255, 255), false), Slot::Bright);
        assert_eq!(slate.nearest((128, 128, 128), false), Slot::Dim);
        assert_eq!(slate.nearest((250, 178, 131), false), Slot::BrightAmber);
        assert_eq!(slate.nearest((255, 0, 0), true), Slot::Red);
    }

    #[test]
    fn every_theme_can_be_read() {
        use Slot::*;
        let mut bad = Vec::new();
        for theme in THEMES {
            let mut check = |fg: Slot, bg: Slot, least: f64| {
                let got = contrast(parts(theme.colors[fg as usize]), parts(theme.colors[bg as usize]));
                if got < least {
                    bad.push(format!("{}: {fg:?} on {bg:?} is {got:.2}, not {least}", theme.name));
                }
            };
            check(Text, Back, 7.0);
            check(Bright, Back, 10.0);
            for bg in [Back, Panel] {
                for fg in [Red, Green, Amber, Teal, Text, BrightAmber, Blue, Lilac, BrightTeal, Bright] {
                    check(fg, bg, 4.5);
                }
            }
            check(Dim, Back, 4.5);
            check(Dim, Panel, 4.0);
            // The highlighted line, and the cursor.
            for fg in [Text, Bright, Blue, BrightAmber, Amber] {
                check(fg, Select, 4.0);
            }
            check(Back, Amber, 4.5);
            // What's highlighted has to stand out too.
            check(Select, Back, 1.35);
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
        let names: std::collections::HashSet<_> = THEMES.iter().map(|t| t.name).collect();
        assert_eq!(names.len(), THEMES.len());
    }
}
