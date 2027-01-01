//! Draws the screen.

use std::ops::Range;

use chrono::Local;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Ask, Item, MENUS, Menu, Picker, Popup, SideRow, place};
use crate::library::split_date;
use crate::md::{self, Tag};
use crate::script::Script;
use crate::system::Battery;
use crate::theme::{Slot, Theme};
use crate::view::Small;

/// The widest a line of text gets, which keeps it comfortable to read.
const COLUMN: u16 = 72;
const SIDEBAR: u16 = 30;
/// The smallest screen that has room for boxes around things.
const BOXES_FROM: (u16, u16) = (70, 16);
/// The smallest space that a note and the shell can share. In less, they take turns.
const SHARED_FROM: (u16, u16) = (56, 18);
/// Characters drawn by nw itself, which the console fonts must have.
#[cfg(test)]
pub const SYMBOLS: &str = "•│✓─►▼…“”╭╮╰╯├┤█▀▄■□·←→↑↓";

/// Where everything goes.
struct Layout {
    boxed: bool,
    menus: bool,
    bar: Option<Rect>,
    side: Option<Rect>,
    /// The note or the home screen.
    main: Option<Rect>,
    shell: Option<Rect>,
}

/// Work out where everything goes, or nothing if the screen is too small for any of it.
fn layout(area: Rect, app: &App) -> Option<Layout> {
    if area.width < 20 || area.height < 4 {
        return None;
    }
    let mut body = area;
    let boxed = !app.text_only && area.width >= BOXES_FROM.0 && area.height >= BOXES_FROM.1;
    // Messages still need somewhere to appear when the bars are hidden.
    let bar_needed = if boxed {
        bar_has_news(app)
    } else {
        !app.text_only
            || app.message.is_some()
            || app.script.is_some()
            || app.ed.marking()
            || app.asked()
            || app.listening().is_some()
            || matches!(app.popup, Some(Popup::Find(_) | Popup::Menu(_)))
    };
    // With boxes it covers their bottom edge for a while, so the text never moves.
    if bar_needed && !boxed {
        body.height -= 1;
    }
    let bar = bar_needed.then_some(Rect { y: area.bottom() - 1, height: 1, ..area });
    let menus = !app.text_only && area.height >= 8;
    if menus {
        body.y += 1;
        body.height -= 1;
    }

    let mut main = body;
    let mut side = None;
    let roomy = area.width >= SIDEBAR + 50;
    if !app.home && app.sidebar && !app.text_only && (roomy || app.side_focus) {
        // The edges of its box take up two columns.
        let width = if boxed { SIDEBAR + 2 } else { SIDEBAR };
        let side = side.insert(Rect { width: width.min(area.width / 2), ..body });
        main.x += side.width;
        main.width -= side.width;
    }
    let mut shell = None;
    if app.shell_shown && !app.text_only {
        if boxed && !app.shell_whole && main.width >= SHARED_FROM.0 && main.height >= SHARED_FROM.1 {
            let height = main.height * 2 / 5;
            main.height -= height;
            shell = Some(Rect { y: main.bottom(), height, ..main });
        } else if app.shell_focus {
            return Some(Layout { boxed, menus, bar, side: None, main: None, shell: Some(body) });
        }
    }
    Some(Layout { boxed, menus, bar, side, main: Some(main), shell })
}

/// How many columns and rows the shell has.
pub fn shell_size(app: &App) -> (u16, u16) {
    match layout(app.screen, app) {
        Some(Layout { shell: Some(r), boxed: true, .. }) => (r.width - 2, r.height - 2),
        Some(Layout { shell: Some(r), .. }) => (r.width, r.height),
        _ => (80, 24),
    }
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let buf = frame.buffer_mut();
    let theme = app.theme;
    fill(buf, area, theme.style(Slot::Text, Slot::Back));
    app.screen = area;
    let Some(Layout { boxed, menus: menus_shown, bar, side, main, shell }) = layout(area, app) else { return };

    if let Some(side) = side {
        sidebar(buf, side, app, boxed);
    }
    match main {
        Some(main) if app.home => {
            let inner = if boxed { home_box(buf, main, app) } else { main };
            home(buf, inner, app);
        }
        Some(main) if boxed => {
            let inner = note_box(buf, main, app);
            let shown = text(buf, inner, app, 0);
            let edge = Rect { x: inner.right(), width: 1, ..inner };
            scrollbar(buf, edge, shown, app.ed.text().len(), theme);
        }
        Some(main) => {
            text(buf, main, app, u16::from(main.height > 10));
        }
        None => {}
    }
    if let Some(area) = shell {
        shell_box(buf, area, app, boxed);
    }
    if let Some(bar) = bar {
        status(buf, bar, app, boxed, menus_shown);
    }
    if menus_shown || matches!(app.popup, Some(Popup::Menu(_))) {
        menus(buf, area, app, boxed);
    }
    match &app.popup {
        Some(Popup::Pick(p)) => picker(buf, area, p, theme),
        Some(Popup::Ask(ask)) => question(buf, area, ask, app),
        _ => {}
    }
}

fn fill(buf: &mut Buffer, area: Rect, style: Style) {
    for pos in area.positions() {
        buf[pos].set_symbol(" ").set_style(style);
    }
}

/// Write `s` within `width` columns, ending in "…" if it doesn't fit. Returns the end column.
fn put(buf: &mut Buffer, x: u16, y: u16, width: u16, s: &str, style: Style) -> u16 {
    let width = width as usize;
    let fits = s.width() <= width;
    let room = if fits { width } else { width.saturating_sub(1) };
    let mut used = 0;
    let mut put_one = |g: &str, used: &mut usize| {
        buf[(x + *used as u16, y)].set_symbol(g).set_style(style);
        *used += g.width();
    };
    for g in s.graphemes(true).filter(|g| g.width() > 0 && !g.contains(char::is_control)) {
        if used + g.width() > room {
            break;
        }
        put_one(g, &mut used);
    }
    if !fits && width > 0 {
        put_one("…", &mut used);
    }
    x + used as u16
}

/// As much of the end of `s` as fits in `width` columns.
fn keep_end(s: &str, width: usize) -> &str {
    let mut kept = s;
    while kept.width() > width {
        let first = kept.graphemes(true).next().map_or(1, str::len);
        kept = &kept[first..];
    }
    kept
}

fn put_right(buf: &mut Buffer, right: u16, y: u16, s: &str, style: Style) -> u16 {
    let x = right.saturating_sub(s.width() as u16);
    put(buf, x, y, right - x, s, style);
    x
}

/// Show keys and what they do, as many as fit. Returns the end column.
fn keys(buf: &mut Buffer, x: u16, y: u16, right: u16, keys: &[(&str, &str)], back: Slot, theme: Theme) -> u16 {
    let mut x = x;
    for (key, does) in keys {
        if x + keys_width(&[(key, does)]) > right {
            break;
        }
        x = put(buf, x, y, right - x, &format!(" {key} "), theme.style(Slot::Bright, Slot::Select));
        x = put(buf, x + 1, y, right - x, does, theme.style(Slot::Text, back)) + 2;
    }
    x
}

fn keys_width(keys: &[(&str, &str)]) -> u16 {
    let one = |(key, does): &(&str, &str)| key.width() + does.width() + 3;
    (keys.iter().map(one).sum::<usize>() + 2 * keys.len().saturating_sub(1)) as u16
}

/// Highlight a chosen line, and return the background to write on it with.
fn highlight(buf: &mut Buffer, line: Rect, chosen: bool, back: Slot, theme: Theme) -> Slot {
    if chosen {
        fill(buf, line, theme.style(Slot::Bright, Slot::Select));
        return Slot::Select;
    }
    back
}

// --- boxes ---

/// How the edge of a box looks. The one in use stands out, and the rest are only just there.
fn edge(in_use: bool, theme: Theme) -> Style {
    theme.style(if in_use { Slot::Blue } else { Slot::Select }, Slot::Back)
}

/// Draw the edge of a box, and return the space inside it.
fn border(buf: &mut Buffer, r: Rect, style: Style) -> Rect {
    let (right, bottom) = (r.right() - 1, r.bottom() - 1);
    for x in r.x..=right {
        buf[(x, r.y)].set_symbol("─").set_style(style);
        buf[(x, bottom)].set_symbol("─").set_style(style);
    }
    for y in r.y..=bottom {
        buf[(r.x, y)].set_symbol("│").set_style(style);
        buf[(right, y)].set_symbol("│").set_style(style);
    }
    for (x, y, s) in [(r.x, r.y, "╭"), (right, r.y, "╮"), (r.x, bottom, "╰"), (right, bottom, "╯")] {
        buf[(x, y)].set_symbol(s).set_style(style);
    }
    Rect { x: r.x + 1, y: r.y + 1, width: r.width.saturating_sub(2), height: r.height.saturating_sub(2) }
}

/// Write in the edge of a box after one more piece of line, as in "─┤ Notes ├", without
/// going past `right`. Returns the end column.
#[allow(clippy::too_many_arguments)]
fn label(
    buf: &mut Buffer, x: u16, y: u16, right: u16, parts: &[(&str, Slot)], back: Slot, edge: Style, theme: Theme,
) -> u16 {
    // The ends and the spaces inside them, and at least one letter.
    if x + 6 > right {
        return x;
    }
    let space = theme.style(Slot::Text, back);
    let mut at = put(buf, x + 1, y, 1, "┤", edge);
    at = put(buf, at, y, 1, " ", space);
    for (text, slot) in parts {
        at = put(buf, at, y, (right - 2).saturating_sub(at), text, theme.style(*slot, back));
    }
    at = put(buf, at, y, 1, " ", space);
    put(buf, at, y, 1, "├", edge)
}

/// The same, but ending just before one more piece of line at `right`. Returns the start column.
fn label_right(
    buf: &mut Buffer, right: u16, y: u16, parts: &[(&str, Slot)], back: Slot, edge: Style, theme: Theme,
) -> u16 {
    let width = parts.iter().map(|(text, _)| text.width()).sum::<usize>() as u16 + 4;
    let x = right.saturating_sub(width);
    label(buf, x.saturating_sub(1), y, right, parts, back, edge, theme);
    x
}

// --- the menus ---

fn menus(buf: &mut Buffer, area: Rect, app: &App, boxed: bool) {
    let theme = app.theme;
    let back = if boxed { Slot::Back } else { Slot::Panel };
    let on = |slot| theme.style(slot, back);
    let (y, mut right) = (area.y, area.right() - 1);
    fill(buf, Rect { height: 1, ..area }, on(Slot::Text));
    let open = match &app.popup {
        Some(Popup::Menu(menu)) => Some(menu),
        _ => None,
    };
    let mut x = area.x + 1;
    let mut under = x;
    for (i, (name, _)) in MENUS.iter().enumerate() {
        let chosen = open.is_some_and(|m| m.menu == i);
        if chosen {
            under = x;
        }
        let style = if chosen { theme.style(Slot::Bright, Slot::Select) } else { on(Slot::Text) };
        x = put(buf, x, y, right.saturating_sub(x), &format!(" {name} "), style);
    }
    if boxed && let Some(b) = app.battery() {
        right = battery(buf, right, y, b, area.width >= 90, back, theme).saturating_sub(3);
    }
    right = listening(buf, right, y, app, back);
    if let Some(menu) = open {
        dropdown(buf, area, under, menu, theme);
    } else if app.popup.is_none() {
        let hint = [match () {
            _ if app.shell_focus && app.home => ("F12", "Back"),
            _ if app.shell_focus => ("F12", "Back to writing"),
            _ if app.side_focus && !app.home => ("Esc", "Back to writing"),
            _ => ("Esc", "Menus"),
        }];
        let start = right.saturating_sub(keys_width(&hint));
        if start > x {
            keys(buf, start, y, right, &hint, back, theme);
        }
    }
}

/// Show the battery so that it ends at `right`, perhaps with a meter. Returns the start column.
fn battery(buf: &mut Buffer, right: u16, y: u16, b: &Battery, meter: bool, back: Slot, theme: Theme) -> u16 {
    const CELLS: u16 = 10;
    let on = |slot| theme.style(slot, back);
    let low = b.percent <= 15 && !b.charging;
    let mut right = right;
    if let Some(watts) = b.watts {
        right = put_right(buf, right, y, &format!("{watts:.1} W"), on(Slot::Dim)).saturating_sub(1);
    }
    if meter {
        let full = match b.percent {
            _ if low => Slot::Red,
            0..=40 if !b.charging => Slot::Amber,
            _ => Slot::Green,
        };
        // Never quite empty while the laptop is still running.
        let filled = (u16::from(b.percent) * CELLS + 50).div_euclid(100).clamp(1, CELLS);
        let start = right.saturating_sub(CELLS);
        for i in 0..CELLS {
            let (symbol, slot) = if i < filled { ("■", full) } else { ("□", Slot::Dim) };
            put(buf, start + i, y, 1, symbol, on(slot));
        }
        right = start.saturating_sub(1);
    }
    if let Some(time) = b.time_left() {
        right = put_right(buf, right, y, &time, on(Slot::Dim)).saturating_sub(1);
    }
    let sign = if b.charging { "+" } else { "" };
    put_right(buf, right, y, &format!("{sign}{}%", b.percent), on(if low { Slot::Red } else { Slot::Text }))
}

fn dropdown(buf: &mut Buffer, area: Rect, x: u16, menu: &Menu, theme: Theme) {
    let items = MENUS[menu.menu].1;
    let widest = items.iter().map(|(_, name, key)| name.width() + key.width() + 3).max().unwrap_or(0);
    let width = (widest as u16 + 4).min(area.width);
    let height = (items.len() as u16 + 2).min(area.height - 2);
    let frame = Rect { x: x.min(area.right() - width), y: area.y + 1, width, height };
    let on = |slot| theme.style(slot, Slot::Panel);
    fill(buf, frame, on(Slot::Text));
    border(buf, frame, on(Slot::Blue));
    let rows = height.saturating_sub(2) as usize;
    let first = (menu.item + 1).saturating_sub(rows);
    for (i, (_, name, key)) in items.iter().enumerate().skip(first).take(rows) {
        let y = frame.y + 1 + (i - first) as u16;
        let line = Rect { x: frame.x + 1, y, width: width - 2, height: 1 };
        let back = highlight(buf, line, i == menu.item, Slot::Panel, theme);
        let slot = if i == menu.item { Slot::Bright } else { Slot::Text };
        let faint = if i == menu.item { Slot::Text } else { Slot::Dim };
        let end = put_right(buf, frame.right() - 2, y, key, theme.style(faint, back));
        put(buf, frame.x + 2, y, end.saturating_sub(frame.x + 2), name, theme.style(slot, back));
    }
}

// --- the home screen ---

/// Draw the box around the home screen, and return the space inside it.
fn home_box(buf: &mut Buffer, area: Rect, app: &App) -> Rect {
    let theme = app.theme;
    let edge = edge(app.popup.is_none() && !app.shell_focus, theme);
    let inner = border(buf, area, edge);
    let (left, right, bottom) = (area.x + 1, area.right() - 2, area.bottom() - 1);
    label(buf, left, area.y, right, &[("Home", Slot::BrightAmber)], Slot::Back, edge, theme);
    let keys = [("↑↓", Slot::Bright), (" Choose  ", Slot::Dim), ("Enter", Slot::Bright), (" Open", Slot::Dim)];
    label(buf, left, bottom, right, &keys, Slot::Back, edge, theme);
    label_right(buf, right, bottom, &[(&clock(), Slot::Text)], Slot::Back, edge, theme);
    inner
}

fn home(buf: &mut Buffer, area: Rect, app: &App) {
    let theme = app.theme;
    let on = |slot| theme.style(slot, Slot::Back);
    let width = 56.min(area.width - 4);
    let left = area.x + (area.width - width) / 2;
    let items = app.home_items();
    let at = app.home_at.min(items.len() - 1);

    enum Line<'a> {
        Text(String, Slot),
        Item(usize, &'a Item),
    }
    let mut lines = vec![
        Line::Text(Local::now().format("%A %-d %B").to_string(), Slot::BrightAmber),
        Line::Text(format!("Your notes are kept in {}", place(&app.library.root)), Slot::Dim),
        Line::Text(String::new(), Slot::Dim),
    ];
    let mut under = "";
    let mut chosen_line = 0;
    for (i, (heading, item)) in items.iter().enumerate() {
        if *heading != under {
            under = heading;
            lines.push(Line::Text(String::new(), Slot::Dim));
            if !heading.is_empty() {
                lines.push(Line::Text((*heading).to_owned(), Slot::Blue));
            }
        }
        if i == at {
            chosen_line = lines.len();
        }
        lines.push(Line::Item(i, item));
    }

    let height = area.height as usize;
    let top = area.y + (height.saturating_sub(lines.len()) / 3) as u16;
    let first = (chosen_line + 1).saturating_sub(height);
    for (y, line) in (top..area.bottom()).zip(lines.iter().skip(first)) {
        match line {
            Line::Text(text, slot) => {
                put(buf, left + 3, y, width - 4, text, on(*slot));
            }
            Line::Item(i, item) => {
                let chosen = *i == at;
                let back = highlight(buf, Rect { x: left, y, width, height: 1 }, chosen, Slot::Back, theme);
                if chosen {
                    put(buf, left + 1, y, 1, "►", theme.style(Slot::Amber, back));
                }
                let slot = if chosen { Slot::Bright } else { Slot::Text };
                let name = left + 3;
                let end = put(buf, name, y, width - 4, &item.label, theme.style(slot, back));
                let room = (left + width - 1).saturating_sub(end + 2);
                let start = left + width - 1 - room.min(item.detail.width() as u16);
                let detail = if chosen { Slot::Text } else { Slot::Dim };
                put(buf, start, y, room, &item.detail, theme.style(detail, back));
            }
        }
    }
}

// --- the note ---

/// Draw the box around the note, with what's worth knowing about it in the edges.
/// Returns the space inside it.
fn note_box(buf: &mut Buffer, area: Rect, app: &mut App) -> Rect {
    let theme = app.theme;
    let edge = edge(app.popup.is_none() && app.writing(), theme);
    let inner = border(buf, area, edge);
    let (left, right, bottom) = (area.x + 1, area.right() - 2, area.bottom() - 1);

    let start = label_right(buf, right, area.y, &[state(app)], Slot::Back, edge, theme);
    let (class, title) = app.library.name_of(&app.doc.path);
    let name = [(class.as_str(), Slot::Blue), (" / ", Slot::Dim), (title.as_str(), Slot::Bright)];
    let name = if class.is_empty() { &name[2..] } else { &name[..] };
    label(buf, left, area.y, start.saturating_sub(2), name, Slot::Back, edge, theme);

    let start = label_right(buf, right, bottom, &[(&clock(), Slot::Text)], Slot::Back, edge, theme);
    let counts = counts(app, true);
    label(buf, left, bottom, start.saturating_sub(2), &[(&counts, Slot::Dim)], Slot::Back, edge, theme);
    inner
}

/// Show in a box's right edge which part of a note is on screen, to half a row.
/// `whole` is the length of the note.
fn scrollbar(buf: &mut Buffer, edge: Rect, shown: Range<usize>, whole: usize, theme: Theme) {
    let hidden = whole.saturating_sub(shown.len());
    if hidden == 0 || edge.height == 0 {
        return;
    }
    let halves = edge.height as usize * 2;
    let size = (halves * shown.len() / whole).clamp(2, halves - 1);
    let start = (halves - size) * shown.start.min(hidden) / hidden;
    let covers = |half: usize| (start..start + size).contains(&half);
    for (i, y) in (edge.y..edge.bottom()).enumerate() {
        let symbol = match (covers(2 * i), covers(2 * i + 1)) {
            (true, true) => "█",
            (true, false) => "▀",
            (false, true) => "▄",
            (false, false) => continue,
        };
        buf[(edge.x, y)].set_symbol(symbol).set_style(theme.style(Slot::Dim, Slot::Back));
    }
}

/// Draw the note below `top` empty rows. Returns which part of it is on screen.
fn text(buf: &mut Buffer, area: Rect, app: &mut App, top: u16) -> Range<usize> {
    // One spare column on the right, for the cursor at the end of a full row.
    let width = COLUMN.min(area.width.saturating_sub(5));
    let inner = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + top,
        width,
        height: area.height - top,
    };
    app.view.width = width as usize;
    app.view.height = inner.height as usize;
    app.page = inner.height.saturating_sub(3).max(1) as usize;
    if std::mem::take(&mut app.center) {
        app.view.center(&app.ed);
    }
    app.view.follow(&app.ed);

    let theme = app.theme;
    let source = app.ed.text();
    let rows = app.view.visible(&app.ed);
    let shown = match (rows.first(), rows.last()) {
        (Some((first, a)), Some((last, b))) => first + a.start..last + b.end,
        _ => 0..source.len(),
    };
    let cursor = app.ed.cursor();
    let selection = app.ed.selection().unwrap_or(0..0);
    let (hits, current): (&[Range<usize>], usize) = match &app.popup {
        Some(Popup::Find(f)) => (&f.hits, f.at),
        _ => (&[], 0),
    };

    let mut in_code = rows.first().is_some_and(|(line, _)| md::in_code(source, *line));
    let mut tags = Vec::new();
    let mut small = Small::default();
    let mut tagged = None;
    for (y, (line_at, row)) in rows.iter().enumerate() {
        let y = inner.y + y as u16;
        let line = &source[*line_at..app.ed.line_end(*line_at)];
        if tagged != Some(*line_at) {
            tags = md::tags(line, in_code);
            small = app.view.small(&app.ed, *line_at);
            in_code ^= md::is_fence(line);
            tagged = Some(*line_at);
        }
        let on_cursor_line = (*line_at..=line_at + line.len()).contains(&cursor);
        if tags.first() == Some(&Tag::Rule) && !on_cursor_line {
            let style = theme.style(Slot::Dim, Slot::Back);
            for x in inner.x..inner.right() {
                buf[(x, y)].set_symbol("─").set_style(style);
            }
            continue;
        }
        let mut x = row.indent;
        for (i, g) in line[row.start..row.end].grapheme_indices(true) {
            let i = row.start + i;
            let w = small.cells(i, g);
            // Spaces that hang off the end of a row aren't drawn.
            if w == 0 || x + w > inner.width as usize {
                x += w;
                continue;
            }
            let at = line_at + i;
            let tag = tags[i];
            let mut style = tag_style(theme, tag);
            if selection.contains(&at) {
                style = theme.style(Slot::Bright, Slot::Select);
            } else if let Some(n) = hit_at(hits, at) {
                style = if n == current {
                    theme.style(Slot::Back, Slot::Amber)
                } else {
                    theme.style(Slot::Bright, Slot::Select)
                };
            }
            let mut letter = [0; 4];
            let g = small.draw(i, g).map_or(g, |c| c.encode_utf8(&mut letter));
            let symbol = match (tag, g) {
                (Tag::Bullet, "-" | "*" | "+") => "•",
                (Tag::Quote, ">") if i < 8 => "│",
                (Tag::Ticked, "x" | "X") => "✓",
                (_, "\t") => " ",
                (_, g) if g.contains(char::is_control) => "·",
                (_, g) => g,
            };
            let cell_x = inner.x + x as u16;
            for extra in 1..w {
                buf[(cell_x + extra as u16, y)].set_symbol(" ").set_style(style);
            }
            buf[(cell_x, y)].set_symbol(symbol).set_style(style);
            x += w;
        }
    }

    if source.is_empty() {
        let hint = "Start typing. Press Esc to open the menus.";
        put(buf, inner.x + 2, inner.y, inner.width.saturating_sub(2), hint, theme.style(Slot::Dim, Slot::Back));
    }
    if app.writing()
        && app.popup.is_none()
        && let Some((row, col)) = app.view.cursor_cell(&app.ed)
    {
        let (x, y) = (inner.x + col as u16, inner.y + row as u16);
        if let Some(grey) = app.grey() {
            // The margin is free too.
            put(buf, x, y, area.right().saturating_sub(x + 1), &grey.replace('\n', " "), theme.style(Slot::Dim, Slot::Back));
        }
        let cell = &mut buf[(x, y)];
        cell.set_style(theme.style(Slot::Back, Slot::Amber));
    }
    shown
}

/// Which match covers position `at`. They are in order and don't overlap.
fn hit_at(hits: &[Range<usize>], at: usize) -> Option<usize> {
    let n = hits.partition_point(|h| h.end <= at);
    hits.get(n)?.contains(&at).then_some(n)
}

fn tag_style(theme: Theme, tag: Tag) -> Style {
    let plain = |slot| theme.style(slot, Slot::Back);
    match tag {
        Tag::Text => plain(Slot::Text),
        Tag::Mark | Tag::Done | Tag::Rule => plain(Slot::Dim),
        Tag::Heading(1) => theme.bold(Slot::BrightAmber, Slot::Back),
        Tag::Heading(2) => theme.bold(Slot::Blue, Slot::Back),
        Tag::Heading(_) => theme.bold(Slot::BrightTeal, Slot::Back),
        Tag::Strong => theme.bold(Slot::Bright, Slot::Back),
        Tag::Emph => plain(Slot::Lilac),
        Tag::Code => plain(Slot::Green),
        Tag::Quote => plain(Slot::Teal),
        Tag::Bullet => plain(Slot::Amber),
        Tag::Unticked => plain(Slot::Amber),
        Tag::Ticked => plain(Slot::Green),
        Tag::Link => plain(Slot::Blue),
    }
}

// --- the shell ---

/// Draw the shell, with a box around it unless the screen is too small.
fn shell_box(buf: &mut Buffer, area: Rect, app: &mut App, boxed: bool) {
    let theme = app.theme;
    let focused = app.shell_focus && app.popup.is_none();
    let edge = edge(focused, theme);
    let inner = if boxed { border(buf, area, edge) } else { area };
    let Some(shell) = &mut app.shell else { return };
    shell.resize(inner.width, inner.height);
    let above = shell.draw(theme, focused, |x, y, symbol, style| {
        if x < inner.width && y < inner.height {
            let cell = &mut buf[(inner.x + x, inner.y + y)];
            if !symbol.is_empty() {
                cell.set_symbol(symbol);
            }
            cell.set_style(style);
        }
    });
    if !boxed {
        return;
    }

    let (left, right, bottom) = (area.x + 1, area.right() - 2, area.bottom() - 1);
    let name = [("Shell", Slot::BrightAmber), (" / ", Slot::Dim), (app.shell_title.as_str(), Slot::Text)];
    let name = if app.shell_title.is_empty() { &name[..1] } else { &name[..] };
    label(buf, left, area.y, right, name, Slot::Back, edge, theme);
    let mut end = right;
    if above > 0 {
        let above = format!("↑ {above} lines back");
        end = label_right(buf, right, bottom, &[(&above, Slot::Amber)], Slot::Back, edge, theme);
    }
    let size = if app.shell_whole { " Smaller  " } else { " Whole screen  " };
    let keys = [
        ("F12", Slot::Bright), (" Back  ", Slot::Dim), ("F11", Slot::Bright), (size, Slot::Dim),
        ("Ctrl+PgUp", Slot::Bright), (" Scroll", Slot::Dim),
    ];
    let elsewhere = [("F12", Slot::Bright), (" Go to the shell", Slot::Dim)];
    let keys = if app.shell_focus { &keys[..] } else { &elsewhere[..] };
    label(buf, left, bottom, end.saturating_sub(2), keys, Slot::Back, edge, theme);
}

// --- the sidebar ---

fn sidebar(buf: &mut Buffer, area: Rect, app: &App, boxed: bool) {
    let theme = app.theme;
    let ground = if boxed { Slot::Back } else { Slot::Panel };
    // Without a box, a blank row does the job of its top edge.
    let (area, top) = if boxed {
        let edge = edge(app.side_focus && app.popup.is_none(), theme);
        let (left, right) = (area.x + 1, area.right() - 2);
        let inner = border(buf, area, edge);
        label(buf, left, area.y, right, &[("Notes", Slot::BrightAmber)], ground, edge, theme);
        if !app.side_focus {
            let keys = [("Ctrl+B", Slot::Bright), (" Choose here", Slot::Dim)];
            label(buf, left, area.bottom() - 1, right, &keys, ground, edge, theme);
        }
        (inner, 0)
    } else {
        fill(buf, area, theme.style(Slot::Text, ground));
        (area, 1)
    };
    let rows = app.side_rows();
    let hints: &[&[(&str, &str)]] = match app.side_focus {
        _ if area.height < 10 => &[],
        true => &[
            &[("Enter", "Open"), ("Esc", "Back")],
            &[("r", "Rename"), ("m", "Move")],
            &[("d", "Trash"), ("c", "New class")],
        ],
        false if boxed => &[],
        false => &[&[("Ctrl+B", "Choose here")]],
    };
    let gap = usize::from(!boxed || !hints.is_empty());
    let list_height = (area.height as usize).saturating_sub(top as usize + gap + hints.len());
    let first = (app.side_at + 1).saturating_sub(list_height);
    for (i, row) in rows.iter().enumerate().skip(first).take(list_height) {
        let y = area.y + top + (i - first) as u16;
        let selected = app.side_focus && i == app.side_at;
        let back = highlight(buf, Rect { y, height: 1, ..area }, selected, ground, theme);
        let faint = theme.style(if selected { Slot::Text } else { Slot::Dim }, back);
        match row {
            SideRow::New => {
                put(buf, area.x + 1, y, area.width - 2, "+ New note", theme.style(Slot::Green, back));
            }
            SideRow::Class(class) => {
                let arrow = if app.open_classes.contains(class) { "▼" } else { "►" };
                put(buf, area.x + 1, y, 1, arrow, faint);
                let count = app.library.in_class(class).count().to_string();
                let x = put_right(buf, area.right() - 1, y, &count, faint);
                let name = if class.is_empty() { "No class" } else { class };
                let width = x.saturating_sub(area.x + 4);
                put(buf, area.x + 3, y, width, name, theme.bold(Slot::Blue, back));
            }
            SideRow::Note(n) => {
                let note = &app.library.notes[*n];
                let open = note.path == app.doc.path;
                let slot = if open || selected { Slot::Bright } else { Slot::Text };
                if open {
                    put(buf, area.x + 3, y, 1, "•", theme.style(Slot::Amber, back));
                }
                let (name, date) = split_date(&note.title);
                let end = put_right(buf, area.right() - 1, y, &date, faint);
                let end = if date.is_empty() { end } else { end - 1 };
                let x = area.x + 5;
                put(buf, x, y, end.saturating_sub(x), &name, theme.style(slot, back));
            }
        }
    }
    for (i, hint) in hints.iter().rev().enumerate() {
        keys(buf, area.x + 1, area.bottom() - 1 - i as u16, area.right(), hint, ground, theme);
    }
}

// --- the bottom line ---

/// Whether the bottom line has something to say that isn't in the edges of the boxes.
fn bar_has_news(app: &App) -> bool {
    match &app.popup {
        Some(Popup::Find(_) | Popup::Menu(_)) => return true,
        // A question shows its own errors.
        Some(Popup::Ask(_)) => return app.message.as_ref().is_some_and(|m| !m.error),
        Some(Popup::Pick(_)) => return app.message.is_some(),
        None => {}
    }
    app.message.is_some() || !app.home && !app.shell_focus && (app.sum().is_some() || app.script.is_some() || app.ed.marking())
}

fn clock() -> String {
    Local::now().format("%H:%M").to_string()
}

/// How long the note is, such as "214 words · 1.2 kB".
fn counts(app: &mut App, with_size: bool) -> String {
    let words = match app.words() {
        1 => "1 word".to_owned(),
        n => format!("{n} words"),
    };
    if with_size { format!("{words} · {}", size(app.size())) } else { words }
}

/// Whether the note is saved.
fn state(app: &App) -> (&'static str, Slot) {
    match app.dirty() {
        true => ("editing", Slot::Amber),
        false if app.ed.text().is_empty() => ("new", Slot::Green),
        false => ("saved", Slot::Green),
    }
}

/// Show whether it's listening, so that it ends at `right`. Returns the start column.
fn listening(buf: &mut Buffer, right: u16, y: u16, app: &App, back: Slot) -> u16 {
    let Some((text, ready)) = app.listening() else { return right };
    put_right(buf, right, y, text, app.theme.style(if ready { Slot::Red } else { Slot::Amber }, back)).saturating_sub(3)
}

fn status(buf: &mut Buffer, area: Rect, app: &mut App, boxed: bool, menus: bool) {
    let theme = app.theme;
    let on = |slot| theme.style(slot, Slot::Panel);
    fill(buf, area, on(Slot::Text));
    let (x, y) = (area.x + 1, area.y);
    let mut right = area.right() - 1;
    // It's in the corner at the top if there's anything up there.
    if !menus {
        right = listening(buf, right, y, app, Slot::Panel);
    }

    if let Some(Popup::Find(find)) = &app.popup {
        let end = put(buf, x, y, right - x, "Find:", on(Slot::BrightAmber)) + 1;
        let end = input(buf, end, y, right, &find.query, "type a word", theme) + 1;
        let found = match find.hits.len() {
            _ if find.query.is_empty() => String::new(),
            0 => "Not found".to_owned(),
            n => format!("{} of {n}", find.at + 1),
        };
        let end = put(buf, end, y, right.saturating_sub(end), &found, on(Slot::Text)) + 2;
        let does = [("Enter", "Next"), ("↑", "Previous"), ("Esc", "Close")];
        keys(buf, end, y, right, &does, Slot::Panel, theme);
        return;
    }
    // A question shows its own errors.
    let asking = matches!(app.popup, Some(Popup::Ask(_)));
    if let Some(m) = app.message.as_ref().filter(|m| !(m.error && asking)) {
        let slot = if m.error { Slot::Red } else { Slot::Bright };
        put(buf, x, y, right - x, &m.text, on(slot));
        return;
    }

    if let Some(a) = app.sum().filter(|_| app.popup.is_none()) {
        let does = [("Tab", "Add to note")];
        let whole = a.line().replace('\n', " ");
        let fits = whole.width() as u16 + 2 + keys_width(&does) <= right - x;
        let shown = if fits { whole } else { a.shown().replace('\n', " ") };
        // The key matters more than the end of a long answer.
        let room = (right - x).saturating_sub(keys_width(&does) + 2);
        let end = put(buf, x, y, room, &shown, on(Slot::Bright)) + 2;
        let end = keys(buf, end, y, right, &does, Slot::Panel, theme);
        let note = a.note.as_deref().unwrap_or_default();
        if note.width() as u16 <= right.saturating_sub(end) {
            put(buf, end, y, right.saturating_sub(end), note, on(Slot::Amber));
        }
        return;
    }

    // Right to left, so the note's name gets whatever room is left.
    if !boxed && let Some(b) = app.battery() {
        right = battery(buf, right, y, b, false, Slot::Panel, theme).saturating_sub(3);
    }
    right = put_right(buf, right, y, &clock(), on(Slot::Text));
    let help: Option<(&str, &[(&str, &str)])> = match &app.popup {
        Some(Popup::Menu(_)) => {
            Some(("", &[("←→", "Menu"), ("↑↓", "Choose"), ("Enter", "Do it"), ("Esc", "Close")]))
        }
        // The box that is open shows its own keys.
        Some(_) if app.home => Some(("", &[])),
        None if app.shell_focus => Some(("Shell", &[("F12", "Back"), ("F11", "Whole screen or not")])),
        _ if app.home => Some(("", &[("↑↓", "Choose"), ("Enter", "Open")])),
        _ if app.script == Some(Script::Super) => Some(("Typing superscript", &[("Space", "End it")])),
        _ if app.script == Some(Script::Sub) => Some(("Typing subscript", &[("Space", "End it")])),
        _ if app.ed.marking() => {
            Some(("Use the arrows to select", &[("Enter", "Copy"), ("Ctrl+X", "Cut"), ("Esc", "Cancel")]))
        }
        _ => None,
    };
    if let Some((mode, does)) = help {
        let end = put(buf, x, y, right.saturating_sub(x + 2), mode, on(Slot::BrightAmber));
        let start = if mode.is_empty() { x } else { end + 2 };
        keys(buf, start, y, right.saturating_sub(2), does, Slot::Panel, theme);
        return;
    }
    let counts = counts(app, area.width >= 70);
    right = put_right(buf, right.saturating_sub(3), y, &counts, on(Slot::Dim));

    let room = |x: u16| right.saturating_sub(x + 2);
    let (class, title) = app.library.name_of(&app.doc.path);
    let mut x = x;
    if !class.is_empty() {
        x = put(buf, x, y, room(x), &class, on(Slot::Blue));
        x = put(buf, x, y, room(x), " / ", on(Slot::Dim));
    }
    x = put(buf, x, y, room(x), &title, on(Slot::Bright));
    let (state, slot) = state(app);
    put(buf, x + 2, y, room(x + 2), state, on(slot));
}

/// Draw a text field with its cursor, keeping the end in view, or `hint` while it is empty.
/// Returns the end column.
fn input(buf: &mut Buffer, x: u16, y: u16, right: u16, value: &str, hint: &str, theme: Theme) -> u16 {
    let room = (right.saturating_sub(x + 1) as usize).min(48);
    let shown = keep_end(value, room);
    let back = Slot::Panel;
    let end = put(buf, x, y, room as u16, shown, theme.style(Slot::Bright, back));
    if end < right {
        buf[(end, y)].set_symbol(" ").set_style(theme.style(Slot::Back, Slot::Amber));
    }
    if value.is_empty() {
        let hint_at = end + 2;
        return put(buf, hint_at, y, right.saturating_sub(hint_at), hint, theme.style(Slot::Dim, back));
    }
    end + 1
}

// --- questions ---

fn question(buf: &mut Buffer, area: Rect, ask: &Ask, app: &App) {
    enum Line {
        Blank,
        Field,
        Text(String, Slot),
        Keys,
    }
    let width = 64.min(area.width - 4);
    let mut lines = vec![Line::Blank];
    if ask.typed() {
        lines.push(Line::Field);
    } else {
        lines.push(Line::Text(ask.text.clone(), Slot::Bright));
    }
    if let Some(m) = app.message.as_ref().filter(|m| m.error) {
        lines.extend([Line::Blank, Line::Text(m.text.clone(), Slot::Red)]);
    } else if let Some(answer) = ask.calculator() {
        let (first, second) = match answer {
            Some(a) => {
                let read = Line::Text(format!("Read as {}", a.reading), Slot::Dim);
                (Line::Text(a.shown(), Slot::Green), read)
            }
            None => (
                Line::Text("Such as sqrt(69420), sin(30 deg), 5 km in miles or x^2 = 4".into(), Slot::Dim),
                Line::Text("Tip: typing a sum and then = in a note works it out too".into(), Slot::Dim),
            ),
        };
        lines.extend([Line::Blank, first, second]);
        lines.extend(answer.and_then(|a| a.note.clone()).map(|n| Line::Text(n, Slot::Amber)));
    } else if let Some(path) = app.saves_as(ask) {
        let label = Line::Text("It will be saved as".into(), Slot::Dim);
        // If it's too long, the end says more than the start.
        let path = match keep_end(&path, width as usize - 4) {
            all if all.len() == path.len() => path,
            _ => format!("…{}", keep_end(&path, width as usize - 5)),
        };
        lines.extend([Line::Blank, label, Line::Text(path, Slot::Text)]);
    }
    lines.extend([Line::Blank, Line::Keys]);
    let room = area.height as usize - 2;
    if lines.len() > room {
        lines.retain(|l| !matches!(l, Line::Blank));
        lines.truncate(room);
    }

    let theme = app.theme;
    let on = |slot| theme.style(slot, Slot::Panel);
    let height = lines.len() as u16 + 2;
    let frame = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 3,
        width,
        height,
    };
    fill(buf, frame, on(Slot::Text));
    let edge = on(Slot::Blue);
    border(buf, frame, edge);
    let title = [(ask.title.as_str(), Slot::BrightAmber)];
    label(buf, frame.x + 1, frame.y, frame.right() - 2, &title, Slot::Panel, edge, theme);
    let (left, right) = (frame.x + 2, frame.right() - 2);
    for (y, line) in (frame.y + 1..).zip(&lines) {
        match line {
            Line::Blank => {}
            Line::Field => {
                let end = put(buf, left, y, right - left, &format!("{}:", ask.text), on(Slot::Blue)) + 1;
                let hint = if ask.may_be_empty() { "or leave this empty" } else { "" };
                input(buf, end, y, right, &ask.input, hint, theme);
            }
            Line::Text(text, slot) => {
                put(buf, left, y, right - left, text, on(*slot));
            }
            Line::Keys => {
                keys(buf, left, y, right, &[("Enter", ask.action), ("Esc", "Cancel")], Slot::Panel, theme);
            }
        }
    }
}

// --- lists ---

fn picker(buf: &mut Buffer, area: Rect, p: &Picker, theme: Theme) {
    let contents = App::searching_contents(p);
    let width = if contents { 100 } else { 60 }.min(area.width - 4);
    let height = if App::choosing_class(p) { 16 } else { 22 }.min(area.height - 2);
    let frame = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 3,
        width,
        height,
    };
    let on = |slot| theme.style(slot, Slot::Panel);
    fill(buf, frame, on(Slot::Text));
    let edge = on(Slot::Blue);
    border(buf, frame, edge);
    let title = [(p.title, Slot::BrightAmber)];
    label(buf, frame.x + 1, frame.y, frame.right() - 2, &title, Slot::Panel, edge, theme);

    let (left, right) = (frame.x + 2, frame.right() - 2);
    let hint = match contents {
        true => "type something to look for",
        false if App::choosing_class(p) => "pick one below, or type a new one",
        false => "pick one below, or type part of its name",
    };
    input(buf, left, frame.y + 1, right, &p.query, hint, theme);

    let footer = height >= 10;
    if footer {
        let does = [("↑↓", "Choose"), ("Enter", "Select"), ("Esc", "Cancel")];
        keys(buf, left, frame.bottom() - 2, right, &does, Slot::Panel, theme);
    }
    let rows = (height as usize).saturating_sub(if footer { 6 } else { 4 });
    if p.items.is_empty() {
        let typed = p.query.trim().chars().count();
        let text = if contents && typed < 2 { "Type at least two letters" } else { "Nothing found" };
        put(buf, left, frame.y + 3, right - left, text, on(Slot::Dim));
    }
    let first = (p.selected + 1).saturating_sub(rows);
    for (i, item) in p.items.iter().enumerate().skip(first).take(rows) {
        let y = frame.y + 3 + (i - first) as u16;
        let selected = i == p.selected;
        let line = Rect { x: frame.x + 1, y, width: width - 2, height: 1 };
        let back = highlight(buf, line, selected, Slot::Panel, theme);
        let name = theme.style(if selected { Slot::Bright } else { Slot::Text }, back);
        let dim = theme.style(if selected { Slot::Text } else { Slot::Dim }, back);
        if contents {
            let split = (width / 3).min(32);
            let label = match item.label.split_once('/') {
                Some((class, title)) => format!("{class}/{}", split_date(title).0),
                None => split_date(&item.label).0,
            };
            put(buf, left, y, split - 2, &label, theme.style(Slot::Blue, back));
            snippet(buf, left + split, y, right - left - split, item, name, theme.style(Slot::BrightAmber, back));
        } else {
            let detail = put_right(buf, right, y, &item.detail, dim);
            put(buf, left, y, detail.saturating_sub(left + 1), &item.label, name);
        }
    }
}

/// Show the part of a line around what was found.
fn snippet(buf: &mut Buffer, x: u16, y: u16, width: u16, item: &Item, plain: Style, found: Style) {
    let (before, rest) = item.detail.split_at(item.mark.start);
    let (hit, after) = rest.split_at(item.mark.len());
    let lead = (width / 3) as usize;
    let mut from = 0;
    if before.width() > lead {
        let mut kept = 0;
        for (i, g) in before.grapheme_indices(true).rev() {
            kept += g.width();
            if kept >= lead {
                break;
            }
            from = i;
        }
    }
    let end = x + width;
    let mut x = x;
    if from > 0 {
        x = put(buf, x, y, 1, "…", plain);
    }
    x = put(buf, x, y, end - x, &before[from..], plain);
    x = put(buf, x, y, end - x, hit, found);
    put(buf, x, y, end - x, after, plain);
}

/// A file size, such as "812 bytes" or "1.2 kB".
fn size(bytes: usize) -> String {
    match bytes {
        1 => "1 byte".to_owned(),
        0..1000 => format!("{bytes} bytes"),
        1000..999_950 => format!("{:.1} kB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}
