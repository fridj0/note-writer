//! Colours. The Linux console has 16 slots, which nw fills with its own palette;
//! other terminals are sent the same colours directly.

use ratatui::style::{Color, Modifier, Style};

/// Only the first eight can be used as backgrounds on the console.
pub const PALETTE: [u32; 16] = [
    0x14171c, 0xd9776c, 0x8fbf7f, 0xdba65c, 0x2c3e57, 0x1f242c, 0x6fb3b8, 0xc9cdd3,
    0x6d7583, 0xee9a8e, 0xa9d39a, 0xf2ca8a, 0x8db6e8, 0xc9a5e0, 0x97d0d4, 0xf5f7f9,
];

#[derive(Clone, Copy, PartialEq)]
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
    BrightAmber = 11,
    Blue = 12,
    Lilac = 13,
    BrightTeal = 14,
    Bright = 15,
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub console: bool,
}

impl Theme {
    fn color(self, slot: Slot) -> Color {
        if self.console {
            Color::Indexed(slot as u8)
        } else {
            Color::from_u32(PALETTE[slot as usize])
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
