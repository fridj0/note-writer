//! A shell inside nw: a small terminal that whatever runs in it can draw on.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use alacritty_terminal::event::{Event as Told, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode, point_to_viewport};
use alacritty_terminal::tty::{self, Options};
use alacritty_terminal::vte::ansi::{Color as Asked, CursorShape, NamedColor, Rgb};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::app::Event;
use crate::console;
use crate::theme::{Slot, Theme, contrast};

/// How many lines that have gone off the top to keep.
const HISTORY: usize = 5000;

/// A program to run instead of the user's shell, and what to give it.
pub type Program = (String, Vec<String>);

/// Passes on what happens in the shell to the rest of nw.
#[derive(Clone)]
struct Listener(Sender<Event>);

impl EventListener for Listener {
    fn send_event(&self, told: Told) {
        // Nothing in nw follows these.
        if !matches!(told, Told::MouseCursorDirty | Told::CursorBlinkingChange | Told::Bell) {
            let _ = self.0.send(Event::Shell(told));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Size {
    columns: u16,
    rows: u16,
}

impl Size {
    /// Anything smaller can't hold a wide character.
    fn new(columns: u16, rows: u16) -> Size {
        Size { columns: columns.max(2), rows: rows.max(1) }
    }

    fn window(self) -> WindowSize {
        WindowSize { num_lines: self.rows, num_cols: self.columns, cell_width: 1, cell_height: 2 }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows.into()
    }

    fn screen_lines(&self) -> usize {
        self.rows.into()
    }

    fn columns(&self) -> usize {
        self.columns.into()
    }
}

pub struct Shell {
    term: Arc<FairMutex<Term<Listener>>>,
    input: Notifier,
    size: Size,
    pid: u32,
    /// nw's end of the shell's terminal.
    terminal: File,
}

impl Shell {
    /// Start one in `folder`. It says what happens to it through `events`.
    pub fn start(
        program: Option<Program>, folder: PathBuf, columns: u16, rows: u16, events: Sender<Event>,
    ) -> io::Result<Shell> {
        let size = Size::new(columns, rows);
        // Every program knows this kind of terminal, and this one understands all of it.
        let env = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor"), ("TERM_PROGRAM", "nw")];
        let options = Options {
            shell: program.map(|(name, args)| tty::Shell::new(name, args)),
            working_directory: Some(folder),
            drain_on_exit: true,
            env: env.into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect::<HashMap<_, _>>(),
        };
        let pty = tty::new(&options, size.window(), 0)?;
        // Nothing else that nw runs should be able to get at it.
        // SAFETY: this only changes a flag on a file that `pty` keeps open.
        unsafe { libc::fcntl(pty.file().as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        let (pid, terminal) = (pty.child().id(), pty.file().try_clone()?);
        let config = Config { scrolling_history: HISTORY, ..Config::default() };
        let listener = Listener(events);
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let reader = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let input = Notifier(reader.channel());
        // It sleeps until the shell prints something, and ends when the shell does.
        reader.spawn();
        Ok(Shell { term, input, size, pid, terminal })
    }

    pub fn resize(&mut self, columns: u16, rows: u16) {
        let size = Size::new(columns, rows);
        if size != self.size {
            self.size = size;
            self.term.lock().resize(size);
            self.input.on_resize(size.window());
        }
    }

    /// The program that would be stopped by closing the shell, if it isn't just waiting for a command.
    pub fn busy(&self) -> Option<String> {
        // SAFETY: this only asks about a terminal that `self.terminal` keeps open.
        let front = unsafe { libc::tcgetpgrp(self.terminal.as_raw_fd()) };
        if front <= 0 || front as u32 == self.pid {
            return None;
        }
        let name = fs::read_to_string(format!("/proc/{front}/comm")).ok()?;
        Some(name.trim().to_owned())
    }

    fn send(&self, bytes: impl Into<Vec<u8>>) {
        self.input.notify(bytes.into());
    }

    pub fn key(&self, key: KeyEvent) {
        let mut term = self.term.lock();
        let mode = *term.mode();
        let scroll = match key.code {
            // Programs that fill the screen do their own scrolling.
            _ if mode.contains(TermMode::ALT_SCREEN) || key.modifiers.is_empty() => None,
            KeyCode::PageUp => Some(Scroll::PageUp),
            KeyCode::PageDown => Some(Scroll::PageDown),
            _ => None,
        };
        if let Some(scroll) = scroll {
            term.scroll_display(scroll);
        } else if let Some(bytes) = bytes(key, mode.contains(TermMode::APP_CURSOR)) {
            term.scroll_display(Scroll::Bottom);
            drop(term);
            self.send(bytes);
        }
    }

    pub fn paste(&self, text: &str) {
        // Whatever is pasted can't pretend that the pasting is over.
        let text = text.replace('\x1b', "").replace("\r\n", "\r").replace('\n', "\r");
        let mut term = self.term.lock();
        term.scroll_display(Scroll::Bottom);
        let marked = term.mode().contains(TermMode::BRACKETED_PASTE);
        drop(term);
        self.send(if marked { format!("\x1b[200~{text}\x1b[201~") } else { text });
    }

    /// Answer a question a program asked its terminal.
    pub fn answer(&self, told: Told, theme: Theme) {
        match told {
            Told::PtyWrite(text) => self.send(text),
            Told::TextAreaSizeRequest(answer) => self.send(answer(self.size.window())),
            Told::ColorRequest(which, answer) => {
                let (r, g, b) = match which {
                    0..=15 => theme.rgb(LETTERS[which]),
                    16..=255 => numbered(which as u8),
                    n if n == NamedColor::Background as usize => theme.rgb(Slot::Back),
                    n if n == NamedColor::Cursor as usize => theme.rgb(Slot::Amber),
                    _ => theme.rgb(Slot::Text),
                };
                self.send(answer(Rgb { r, g, b }));
            }
            _ => {}
        }
    }

    /// Go through what's on its screen as columns, rows, symbols and styles. `focused` shows
    /// the cursor. Returns how many lines up it's scrolled.
    pub fn draw(&self, theme: Theme, focused: bool, mut put: impl FnMut(u16, u16, &str, Style)) -> usize {
        let term = self.term.lock();
        let content = term.renderable_content();
        let mut symbol = String::new();
        for cell in content.display_iter {
            let Some(at) = point_to_viewport(content.display_offset, cell.point) else { continue };
            // A wide character covers the cell after it.
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            symbol.clear();
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let hidden = cell.flags.contains(Flags::HIDDEN) || cell.c.is_control();
            match if hidden { ' ' } else { cell.c } {
                c if theme.console => {
                    symbol.push(console::drawable(c));
                    // What's drawn instead is only half as wide.
                    if wide {
                        put(at.column.0 as u16 + 1, at.line as u16, " ", style(&cell, theme));
                    }
                }
                c => {
                    symbol.push(c);
                    symbol.extend(cell.zerowidth().unwrap_or_default());
                    // Marks that would make it wider push the rest of the line along.
                    if symbol.width() != 1 + usize::from(wide) {
                        symbol.truncate(c.len_utf8());
                    }
                }
            }
            put(at.column.0 as u16, at.line as u16, &symbol, style(&cell, theme));
        }
        let cursor = point_to_viewport(content.display_offset, content.cursor.point);
        if focused
            && content.cursor.shape != CursorShape::Hidden
            && let Some(at) = cursor.filter(|at| at.line < usize::from(self.size.rows))
        {
            put(at.column.0 as u16, at.line as u16, "", theme.style(Slot::Back, Slot::Amber));
        }
        content.display_offset
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        // This hangs up on the shell, as closing a terminal window does.
        let _ = self.input.0.send(Msg::Shutdown);
    }
}

// --- keys ---

/// What a terminal sends for a key. `app_arrows` is another way to send arrows that some
/// programs ask for.
fn bytes(key: KeyEvent, app_arrows: bool) -> Option<Vec<u8>> {
    let held = |m| key.modifiers.contains(m);
    let (shift, alt, ctrl) = (held(KeyModifiers::SHIFT), held(KeyModifiers::ALT), held(KeyModifiers::CONTROL));
    let mods = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let letter = |c: char| match mods {
        1 if app_arrows => format!("\x1bO{c}"),
        1 => format!("\x1b[{c}"),
        _ => format!("\x1b[1;{mods}{c}"),
    };
    let number = |n: u8| if mods == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{mods}~") };
    let sent = match key.code {
        KeyCode::Up => letter('A'),
        KeyCode::Down => letter('B'),
        KeyCode::Right => letter('C'),
        KeyCode::Left => letter('D'),
        KeyCode::Home => letter('H'),
        KeyCode::End => letter('F'),
        KeyCode::Insert => number(2),
        KeyCode::Delete => number(3),
        KeyCode::PageUp => number(5),
        KeyCode::PageDown => number(6),
        KeyCode::F(n @ 1..=4) if mods == 1 => format!("\x1bO{}", char::from(b'O' + n)),
        KeyCode::F(n @ 1..=4) => format!("\x1b[1;{mods}{}", char::from(b'O' + n)),
        KeyCode::F(n @ 5..=12) => number([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        KeyCode::BackTab => "\x1b[Z".to_owned(),
        // The console sends Shift+Tab as Alt+Tab.
        KeyCode::Tab if shift || alt => "\x1b[Z".to_owned(),
        // The rest send one thing, after an escape if Alt is held.
        code => {
            let one = match code {
                KeyCode::Tab => '\t',
                KeyCode::Enter => '\r',
                KeyCode::Esc => '\x1b',
                KeyCode::Backspace if ctrl => '\x08',
                KeyCode::Backspace => '\x7f',
                KeyCode::Char(c) if ctrl => control(c)?,
                KeyCode::Char(c) => c,
                _ => return None,
            };
            if alt { format!("\x1b{one}") } else { one.to_string() }
        }
    };
    Some(sent.into_bytes())
}

/// What holding Ctrl makes of a character.
fn control(c: char) -> Option<char> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => char::from(c as u8 - b'a' + 1),
        ' ' | '@' | '2' => '\0',
        '[' | '3' => '\x1b',
        '\\' | '4' => '\x1c',
        ']' | '5' => '\x1d',
        '^' | '6' => '\x1e',
        '_' | '/' | '7' => '\x1f',
        '?' | '8' => '\x7f',
        _ => return None,
    })
}

// --- colours ---

/// The theme's version of the 16 usual colours, for writing in.
const LETTERS: [Slot; 16] = [
    Slot::Back, Slot::Red, Slot::Green, Slot::Amber, Slot::Blue, Slot::Lilac, Slot::Teal, Slot::Text,
    Slot::Dim, Slot::BrightRed, Slot::BrightGreen, Slot::BrightAmber, Slot::Blue, Slot::Lilac, Slot::BrightTeal, Slot::Bright,
];

/// The same for behind the writing, where the console only has the first eight slots.
const BEHIND: [Slot; 16] = [
    Slot::Back, Slot::Red, Slot::Green, Slot::Amber, Slot::Select, Slot::Select, Slot::Teal, Slot::Text,
    Slot::Panel, Slot::Red, Slot::Green, Slot::Amber, Slot::Select, Slot::Select, Slot::Teal, Slot::Text,
];

/// The colours from 16 up: a cube of 216, then 24 greys.
fn numbered(n: u8) -> (u8, u8, u8) {
    if n >= 232 {
        let grey = 8 + 10 * (n - 232);
        return (grey, grey, grey);
    }
    let n = n.saturating_sub(16);
    let part = |i: u8| if i == 0 { 0 } else { 55 + 40 * i };
    (part(n / 36), part(n / 6 % 6), part(n % 6))
}

/// A colour to draw with, and what it looks like.
type Paint = (Color, (u8, u8, u8));

fn paint(asked: Asked, behind: bool, theme: Theme) -> Paint {
    let slot = |slot: Slot| (theme.color(slot), theme.rgb(slot));
    let exact = |(r, g, b): (u8, u8, u8)| match theme.console {
        true => slot(theme.nearest((r, g, b), behind)),
        false => (Color::Rgb(r, g, b), (r, g, b)),
    };
    let usual = |n: usize| slot(if behind { BEHIND[n] } else { LETTERS[n] });
    match asked {
        Asked::Named(NamedColor::Background) => slot(Slot::Back),
        Asked::Named(NamedColor::BrightForeground) => slot(if behind { Slot::Text } else { Slot::Bright }),
        Asked::Named(n) if (n as usize) < 16 => usual(n as usize),
        Asked::Named(_) => slot(Slot::Text),
        Asked::Indexed(n) if n < 16 => usual(n.into()),
        Asked::Indexed(n) => exact(numbered(n)),
        Asked::Spec(Rgb { r, g, b }) => exact((r, g, b)),
    }
}

fn style(cell: &Cell, theme: Theme) -> Style {
    let plain = cell.fg == Asked::Named(NamedColor::Foreground);
    let has = |flag| cell.flags.intersects(flag);
    let (mut fg, bg) = match has(Flags::INVERSE) {
        true => (paint(cell.bg, false, theme), paint(cell.fg, true, theme)),
        false if plain && has(Flags::DIM) => (slot(Slot::Dim, theme), paint(cell.bg, true, theme)),
        // On the console, bold is only ever a brighter colour.
        false if plain && has(Flags::BOLD) => (slot(Slot::Bright, theme), paint(cell.bg, true, theme)),
        false => (paint(cell.fg, false, theme), paint(cell.bg, true, theme)),
    };
    // A program can't know which colours it will really get, so keep its writing readable.
    // Blocks and lines are drawings, though, and are often meant to blend in.
    let drawing = matches!(cell.c, ' ' | '\u{2500}'..='\u{259f}');
    if !drawing && contrast(fg.1, bg.1) < 2.5 {
        let others = [Slot::Dim, Slot::Text, Slot::Back, Slot::Bright].map(|s| slot(s, theme));
        let better = others.into_iter().find(|c| contrast(c.1, bg.1) >= 3.5);
        fg = better.unwrap_or(fg);
    }
    let mut style = Style::new().fg(fg.0).bg(bg.0);
    if !theme.console {
        for (flag, modifier) in [
            (Flags::BOLD, Modifier::BOLD),
            (Flags::ITALIC, Modifier::ITALIC),
            (Flags::ALL_UNDERLINES, Modifier::UNDERLINED),
            (Flags::STRIKEOUT, Modifier::CROSSED_OUT),
        ] {
            if has(flag) {
                style = style.add_modifier(modifier);
            }
        }
    }
    style
}

fn slot(slot: Slot, theme: Theme) -> Paint {
    (theme.color(slot), theme.rgb(slot))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::THEMES;
    use std::thread;

    #[test]
    fn sends_keys_as_terminals_do() {
        use KeyCode::*;
        let sent = |code, mods: &str| {
            let mut key = KeyEvent::from(code);
            for m in mods.chars() {
                key.modifiers |= match m {
                    's' => KeyModifiers::SHIFT,
                    'a' => KeyModifiers::ALT,
                    _ => KeyModifiers::CONTROL,
                };
            }
            bytes(key, false).map(|b| String::from_utf8(b).unwrap())
        };
        for (code, mods, expected) in [
            (Char('a'), "", "a"), (Char('é'), "", "é"), (Char('A'), "s", "A"), (Char('c'), "c", "\x03"),
            (Char('C'), "cs", "\x03"), (Char('b'), "a", "\x1bb"), (Char(' '), "c", "\0"), (Char('['), "c", "\x1b"),
            (Char('4'), "c", "\x1c"), (Char('7'), "c", "\x1f"), (Enter, "", "\r"), (Tab, "", "\t"), (Tab, "a", "\x1b[Z"),
            (BackTab, "s", "\x1b[Z"), (Esc, "", "\x1b"), (Backspace, "", "\x7f"), (Backspace, "a", "\x1b\x7f"),
            (Up, "", "\x1b[A"), (Left, "c", "\x1b[1;5D"), (End, "", "\x1b[F"), (Right, "sac", "\x1b[1;8C"),
            (Delete, "", "\x1b[3~"), (PageUp, "s", "\x1b[5;2~"), (F(1), "", "\x1bOP"), (F(4), "s", "\x1b[1;2S"),
            (F(5), "", "\x1b[15~"), (F(10), "", "\x1b[21~"), (F(12), "c", "\x1b[24;5~"),
        ] {
            assert_eq!(sent(code, mods).as_deref(), Some(expected), "{code:?} {mods}");
        }
        assert_eq!(sent(Char('é'), "c"), None);
        assert_eq!(bytes(KeyEvent::from(Up), true).unwrap(), b"\x1bOA");
        assert_eq!(bytes(KeyEvent::new(Up, KeyModifiers::CONTROL), true).unwrap(), b"\x1b[1;5A");
    }

    #[test]
    fn numbers_colours() {
        assert_eq!([16, 21, 196, 231, 232, 255].map(numbered), [
            (0, 0, 0), (0, 0, 255), (255, 0, 0), (255, 255, 255), (8, 8, 8), (238, 238, 238),
        ]);
    }

    /// Whatever colours a program asks for, its writing can be read, and the console can draw them.
    #[test]
    fn every_colour_can_be_read() {
        let named = [NamedColor::Foreground, NamedColor::Background, NamedColor::BrightForeground].map(Asked::Named);
        let colors: Vec<Asked> = (0..=255).map(Asked::Indexed).chain(named).collect();
        let check = |at: usize, name: &str| {
            let theme = Theme { console: true, at };
            let color = |slot: Slot| (theme.color(slot), theme.rgb(slot));
            let slots: Vec<Paint> = LETTERS.into_iter().chain([Slot::Select, Slot::Panel]).map(color).collect();
            let looks = |c: Color| slots.iter().find(|s| s.0 == c).unwrap().1;
            for fg in &colors {
                for bg in &colors {
                    for flags in [Flags::empty(), Flags::INVERSE, Flags::DIM, Flags::BOLD] {
                        let cell = Cell { c: 'x', fg: *fg, bg: *bg, flags, ..Cell::default() };
                        let style = style(&cell, theme);
                        let (f, b) = (style.fg.unwrap(), style.bg.unwrap());
                        let got = contrast(looks(f), looks(b));
                        assert!(got >= 2.5, "{}: {fg:?} on {bg:?} {flags:?} is only {got:.1}", name);
                        // The console has eight slots to put behind writing.
                        assert!((0..8).any(|i| theme.color(BEHIND_SLOTS[i]) == b), "{b:?}");
                    }
                }
            }
        };
        thread::scope(|s| {
            for (at, named) in THEMES.iter().enumerate() {
                s.spawn(move || check(at, named.name));
            }
        });
    }

    const BEHIND_SLOTS: [Slot; 8] = [
        Slot::Back, Slot::Red, Slot::Green, Slot::Amber, Slot::Select, Slot::Panel, Slot::Teal, Slot::Text,
    ];

    #[test]
    fn terminals_get_the_exact_colours() {
        let theme = Theme { console: false, at: 0 };
        let cell = |c, fg, bg, flags| style(&Cell { c, fg, bg, flags, ..Cell::default() }, theme);
        let rgb = |r, g, b| Asked::Spec(Rgb { r, g, b });
        let got = cell('x', rgb(250, 200, 10), rgb(1, 2, 3), Flags::BOLD | Flags::UNDERLINE);
        assert_eq!((got.fg, got.bg), (Some(Color::Rgb(250, 200, 10)), Some(Color::Rgb(1, 2, 3))));
        assert_eq!(got.add_modifier, Modifier::BOLD | Modifier::UNDERLINED);
        // Drawings may blend in, but not writing.
        let faint = (rgb(20, 20, 20), rgb(22, 22, 22));
        assert_eq!(cell('█', faint.0, faint.1, Flags::empty()).fg, Some(Color::Rgb(20, 20, 20)));
        assert_ne!(cell('x', faint.0, faint.1, Flags::empty()).fg, Some(Color::Rgb(20, 20, 20)));
    }
}
