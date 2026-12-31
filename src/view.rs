//! Word wrap, scrolling, and moving by screen rows. Only the lines near the
//! screen are ever laid out, so long notes cost no more than short ones.

use std::cell::RefCell;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::editor::{Editor, hanging_indent};
use crate::md::{self, Tag};
use crate::script::{self, Kept};

const TAB: usize = 4;

/// Columns a grapheme takes up on screen.
pub fn cells(g: &str) -> usize {
    match g {
        "\t" => TAB,
        g if g.chars().all(char::is_control) => 1,
        g => g.width(),
    }
}

/// The parts of a line that aren't drawn as they're typed: `F_{g}` is an F and a small g.
#[derive(Default)]
pub struct Small {
    kept: Vec<Kept>,
    own_font: bool,
}

impl Small {
    fn at(&self, i: usize) -> Option<&Kept> {
        let n = self.kept.partition_point(|k| k.range.end <= i);
        self.kept.get(n).filter(|k| k.range.contains(&i))
    }

    /// Columns that the grapheme `g`, at `i` in the line, takes up on screen.
    pub fn cells(&self, i: usize, g: &str) -> usize {
        match self.at(i) {
            Some(k) => usize::from(k.letters.contains(&i)),
            None => cells(g),
        }
    }

    /// What to draw for the grapheme `g` at `i`, if that's something small.
    pub fn draw(&self, i: usize, g: &str) -> Option<char> {
        self.at(i)?.script.draw(g.chars().next()?, self.own_font)
    }

    /// Whether `i` is part way through something small, where the cursor would open it up.
    fn inside(&self, i: usize) -> bool {
        self.at(i).is_some_and(|k| k.range.start < i)
    }

    fn width(&self, line: &str, from: usize, to: usize) -> usize {
        line[from..to].grapheme_indices(true).map(|(i, g)| self.cells(from + i, g)).sum()
    }
}

/// One screen row of a line: byte offsets within the line, and the columns to
/// leave blank before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub start: usize,
    pub end: usize,
    pub indent: usize,
}

pub fn wrap(line: &str, small: &Small, width: usize) -> Vec<Row> {
    let hang = match hanging_indent(line) {
        h if h <= width / 2 => h,
        _ => 0,
    };
    let mut rows = Vec::new();
    let mut row = Row { start: 0, end: 0, indent: 0 };
    let mut col = 0;
    // Start of the last word, and the column it starts at.
    let mut word = (0, 0);
    for (i, g) in line.grapheme_indices(true) {
        let w = small.cells(i, g);
        if g.chars().all(char::is_whitespace) {
            // Spaces at the end of a row hang past the edge instead of wrapping.
            col += w;
            word = (i + g.len(), col);
            continue;
        }
        while col + w > width && i > row.start {
            // Break before this word, or inside it if it fills a whole row by itself.
            let whole_word = word.0 > row.start && !(row.start == 0 && word.0 <= hang);
            let (at, at_col) = if whole_word { word } else { (i, col) };
            rows.push(Row { end: at, ..row });
            row = Row { start: at, end: 0, indent: hang };
            col = hang + col - at_col;
            word = (at, hang);
        }
        col += w;
    }
    row.end = line.len();
    rows.push(row);
    rows
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Top {
    line: usize,
    row: usize,
}

#[derive(Default)]
pub struct View {
    pub width: usize,
    pub height: usize,
    /// Whether the screen uses nw's own font, which has every letter small.
    pub own_font: bool,
    top: Top,
    /// The column that up and down try to stay in.
    goal: Option<usize>,
    /// Where the lines that start and end code blocks are, at some revision of the text.
    fences: RefCell<Option<(u64, Vec<usize>)>>,
}

/// Where a text position appears.
struct Spot {
    line: usize,
    rows: Vec<Row>,
    row: usize,
    col: usize,
}

impl View {
    pub fn new(own_font: bool) -> View {
        View { own_font, ..View::default() }
    }

    /// Go back to the top, for a different note.
    pub fn restart(&mut self) {
        *self = View { width: self.width, height: self.height, own_font: self.own_font, ..View::default() };
    }

    /// What's drawn small in the line that starts at `line`. Whatever the cursor is inside
    /// is left as it's typed, so that it can be changed.
    pub fn small(&self, ed: &Editor, line: usize) -> Small {
        let text = &ed.text()[line..ed.line_end(line)];
        let mut kept = script::kept(text);
        let cursor = ed.cursor();
        kept.retain(|k| {
            // A letter on its own might be the start of a longer word.
            let end = k.range.end + usize::from(!k.braces());
            let inside = line + k.range.start < cursor && cursor < line + end;
            !inside && text[k.letters.clone()].chars().all(|c| k.script.draw(c, self.own_font).is_some())
        });
        if !kept.is_empty() {
            let tags = md::tags(text, self.in_code(ed, line));
            kept.retain(|k| !matches!(tags[k.range.start], Tag::Code | Tag::Mark | Tag::Link | Tag::Rule));
        }
        Small { kept, own_font: self.own_font }
    }

    /// The same as `md::in_code`, but quicker when asked about many lines.
    fn in_code(&self, ed: &Editor, line: usize) -> bool {
        let mut known = self.fences.borrow_mut();
        let (revision, fences) = known.get_or_insert_with(|| (ed.revision(), md::fences(ed.text())));
        if *revision != ed.revision() {
            (*revision, *fences) = (ed.revision(), md::fences(ed.text()));
        }
        fences.partition_point(|f| *f < line) % 2 == 1
    }

    /// What's drawn small right before `at`, or right after it.
    pub fn small_beside(&self, ed: &Editor, at: usize, before: bool) -> Option<Kept> {
        let line = ed.line_start(at);
        let edge = |k: &Kept| line + if before { k.range.end } else { k.range.start };
        let kept = self.small(ed, line).kept.into_iter().find(|k| edge(k) == at)?;
        Some(kept.moved(line))
    }

    fn rows(&self, ed: &Editor, line: usize) -> Vec<Row> {
        wrap(&ed.text()[line..ed.line_end(line)], &self.small(ed, line), self.width)
    }

    fn locate(&self, ed: &Editor, at: usize) -> Spot {
        let line = ed.line_start(at);
        let text = &ed.text()[line..ed.line_end(at)];
        let small = self.small(ed, line);
        let rows = wrap(text, &small, self.width);
        let row = rows.iter().rposition(|r| r.start <= at - line).unwrap_or(0);
        let r = &rows[row];
        let col = r.indent + small.width(text, r.start, at - line);
        Spot { line, row, col: col.min(self.width), rows }
    }

    fn line_rows(&self, ed: &Editor, line: usize) -> usize {
        self.rows(ed, line).len()
    }

    fn up(&self, ed: &Editor, p: Top) -> Option<Top> {
        if p.row > 0 {
            return Some(Top { row: p.row - 1, ..p });
        }
        let line = ed.line_start(p.line.checked_sub(1)?);
        Some(Top { line, row: self.line_rows(ed, line) - 1 })
    }

    fn down(&self, ed: &Editor, p: Top) -> Option<Top> {
        if p.row + 1 < self.line_rows(ed, p.line) {
            return Some(Top { row: p.row + 1, ..p });
        }
        let end = ed.line_end(p.line);
        (end < ed.text().len()).then_some(Top { line: end + 1, row: 0 })
    }

    /// The position in a screen row nearest to column `col`.
    fn at_column(&self, ed: &Editor, p: Top, col: usize) -> usize {
        let text = &ed.text()[p.line..ed.line_end(p.line)];
        let small = self.small(ed, p.line);
        let rows = wrap(text, &small, self.width);
        let r = &rows[p.row.min(rows.len() - 1)];
        let mut x = r.indent;
        let mut last = r.start;
        for (i, g) in text[r.start..r.end].grapheme_indices(true) {
            let i = r.start + i;
            if !small.inside(i) {
                if x >= col {
                    return p.line + i;
                }
                last = i;
            }
            x += small.cells(i, g);
        }
        // The end of a wrapped row belongs to the next one, so stop just before it.
        let is_last = r.end == text.len();
        p.line + if is_last { r.end } else { last }
    }

    /// Where the cursor lands after moving `by` rows.
    pub fn move_rows(&mut self, ed: &Editor, by: isize) -> usize {
        let spot = self.locate(ed, ed.cursor());
        let goal = *self.goal.get_or_insert(spot.col);
        let mut p = Top { line: spot.line, row: spot.row };
        for _ in 0..by.unsigned_abs() {
            let next = if by < 0 { self.up(ed, p) } else { self.down(ed, p) };
            match next {
                Some(n) => p = n,
                None if by < 0 => return 0,
                None => return ed.text().len(),
            }
        }
        self.at_column(ed, p, goal)
    }

    /// Call after any movement that isn't up or down.
    pub fn forget_column(&mut self) {
        self.goal = None;
    }

    pub fn row_start(&self, ed: &Editor) -> usize {
        let s = self.locate(ed, ed.cursor());
        s.line + s.rows[s.row].start
    }

    pub fn row_end(&self, ed: &Editor) -> usize {
        let s = self.locate(ed, ed.cursor());
        self.at_column(ed, Top { line: s.line, row: s.row }, usize::MAX)
    }

    /// Scroll just enough to keep the cursor, and a few rows around it, on screen.
    pub fn follow(&mut self, ed: &Editor) {
        let top = self.top.line.min(ed.text().len());
        let top = (top..=ed.text().len()).find(|&i| ed.text().is_char_boundary(i)).unwrap_or(0);
        self.top.line = ed.line_start(top);
        self.top.row = self.top.row.min(self.line_rows(ed, self.top.line) - 1);

        let margin = (self.height / 5).min(4);
        let s = self.locate(ed, ed.cursor());
        let cursor = Top { line: s.line, row: s.row };
        let back = |rows: usize| {
            (0..rows).try_fold(cursor, |p, _| self.up(ed, p).ok_or(())).unwrap_or_default()
        };
        let highest = back(margin);
        let lowest = back(self.height.saturating_sub(1 + margin));
        let key = |t: Top| (t.line, t.row);
        if key(self.top) > key(highest) {
            self.top = highest;
        } else if key(self.top) < key(lowest) {
            self.top = lowest;
        }
    }

    /// Put the cursor's row a third of the way down, for jumping to a match.
    pub fn center(&mut self, ed: &Editor) {
        let s = self.locate(ed, ed.cursor());
        let mut p = Top { line: s.line, row: s.row };
        for _ in 0..self.height / 3 {
            match self.up(ed, p) {
                Some(n) => p = n,
                None => break,
            }
        }
        self.top = p;
    }

    /// The rows on screen, as the start of their line and their place in it.
    pub fn visible(&self, ed: &Editor) -> Vec<(usize, Row)> {
        let mut out = Vec::with_capacity(self.height);
        let mut line = self.top.line;
        let mut skip = self.top.row;
        while out.len() < self.height {
            let end = ed.line_end(line);
            out.extend(self.rows(ed, line).into_iter().skip(skip).map(|r| (line, r)));
            skip = 0;
            if end == ed.text().len() {
                break;
            }
            line = end + 1;
        }
        out.truncate(self.height);
        out
    }

    /// Screen row and column of the cursor.
    pub fn cursor_cell(&self, ed: &Editor) -> Option<(usize, usize)> {
        let s = self.locate(ed, ed.cursor());
        let start = s.rows[s.row].start;
        let row = self
            .visible(ed)
            .iter()
            .position(|(line, r)| *line == s.line && r.start == start)?;
        Some((row, s.col))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrapped(line: &str, width: usize) -> Vec<String> {
        wrap(line, &Small::default(), width)
            .iter()
            .map(|r| format!("{}{}", " ".repeat(r.indent), &line[r.start..r.end]))
            .collect()
    }

    fn view(width: usize, height: usize) -> View {
        View { width, height, ..View::default() }
    }

    #[test]
    fn wraps_at_words() {
        assert_eq!(wrapped("the quick brown fox", 10), ["the quick ", "brown fox"]);
        assert_eq!(wrapped("", 10), [""]);
        assert_eq!(wrapped("abcdefghijkl mn", 5), ["abcde", "fghij", "kl mn"]);
        assert_eq!(wrapped("abcde     fg", 5), ["abcde     ", "fg"]);
    }

    #[test]
    fn list_text_lines_up() {
        assert_eq!(wrapped("- one two three", 10), ["- one two ", "  three"]);
        assert_eq!(wrapped("- [ ] ab cd ef", 12), ["- [ ] ab cd ", "      ef"]);
        assert_eq!(wrapped("- abcdefghij", 8), ["- abcdef", "  ghij"]);
    }

    #[test]
    fn no_row_is_too_wide_and_no_text_is_lost() {
        let line = "- Mitochondria 🇳🇿 make ATP; e\u{301}ach\tcell has manymanymanymanymany 漢字漢字漢字.";
        for width in 4..60 {
            let rows = wrap(line, &Small::default(), width);
            assert_eq!(rows[0].start, 0);
            assert_eq!(rows.last().unwrap().end, line.len());
            for pair in rows.windows(2) {
                assert_eq!(pair[0].end, pair[1].start);
                assert!(pair[0].start < pair[0].end);
            }
            for r in &rows {
                let text = line[r.start..r.end].trim_end();
                let w: usize = text.graphemes(true).map(cells).sum();
                assert!(r.indent + w <= width.max(TAB), "{width}: {text:?}");
            }
        }
    }

    #[test]
    fn up_and_down_keep_the_column() {
        let mut ed = Editor::new("abcdef\nab\nabcdef".into());
        let mut v = view(20, 10);
        ed.move_to(5, false);
        let p = v.move_rows(&ed, 1);
        assert_eq!(p, 9);
        ed.move_to(p, false);
        assert_eq!(v.move_rows(&ed, 1), 15);
        assert_eq!(v.move_rows(&ed, -5), 0);
        assert_eq!(v.move_rows(&ed, 5), 16);
    }

    #[test]
    fn home_and_end_use_screen_rows() {
        let mut ed = Editor::new("the quick brown fox".into());
        let v = view(10, 10);
        ed.move_to(2, false);
        assert_eq!((v.row_start(&ed), v.row_end(&ed)), (0, 9));
        ed.move_to(12, false);
        assert_eq!((v.row_start(&ed), v.row_end(&ed)), (10, 19));
    }

    #[test]
    fn cursor_always_stays_on_screen() {
        let text = "word ".repeat(40) + "\n" + &"line\n".repeat(200) + &"x".repeat(300);
        let mut ed = Editor::new(text.clone());
        for height in [1, 2, 5, 24] {
            let mut v = view(30, height);
            for at in (0..=text.len()).step_by(7).chain((0..=text.len()).rev().step_by(31)) {
                ed.move_to(at, false);
                v.follow(&ed);
                assert!(v.cursor_cell(&ed).is_some(), "height {height}, at {at}");
            }
        }
    }

    #[test]
    fn follow_survives_text_shrinking() {
        let mut ed = Editor::new("é\n".repeat(100));
        let mut v = view(30, 5);
        ed.move_to(ed.text().len(), false);
        v.follow(&ed);
        ed.select_all();
        ed.insert_str("é");
        v.follow(&ed);
        assert_eq!(v.cursor_cell(&ed), Some((0, 1)));
    }

    /// What's on screen, one line per row.
    fn drawn(v: &View, ed: &Editor) -> String {
        let row = |(line, r): &(usize, Row)| {
            let small = v.small(ed, *line);
            let text = &ed.text()[line + r.start..line + r.end];
            let shown = text.grapheme_indices(true).filter_map(|(i, g)| {
                let i = r.start + i;
                let wanted = if small.draw(i, g).is_some() { format!("<{g}>") } else { g.to_owned() };
                (small.cells(i, g) > 0).then_some(wanted)
            });
            " ".repeat(r.indent) + &shown.collect::<String>()
        };
        v.visible(ed).iter().map(row).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn small_letters_open_up_around_the_cursor() {
        let text = "F_{g} and K_{eq}, v_f\n`a_b` x_n\n```\nK_{c}\n```\n[K_{c}](a_b)";
        let mut ed = Editor::new(text.into());
        let mut v = View { own_font: true, ..view(40, 10) };
        assert_eq!(drawn(&v, &ed), "F<g> and K<e><q>, v<f>\n`a_b` x_n\n```\nK_{c}\n```\n[K_{c}](a_b)");
        for (at, wanted) in [(1, "F<g>"), (2, "F_{g}"), (4, "F_{g}"), (5, "F<g>")] {
            ed.move_to(at, false);
            assert!(drawn(&v, &ed).starts_with(&format!("{wanted} and")), "{at}");
        }
        // One letter only gets small once the cursor has left it.
        ed.move_to(21, false);
        assert!(drawn(&v, &ed).contains("v_f\n"));
        ed.move_to(22, false);
        assert!(drawn(&v, &ed).contains("v<f>\n"));
        v.own_font = false;
        ed.move_to(0, false);
        assert_eq!(drawn(&v, &ed), text);
    }

    #[test]
    fn small_letters_wrap_and_move_as_they_look() {
        let mut ed = Editor::new("abcdefgh\naF_{gcdb} b\nabcdefgh".into());
        let mut v = View { own_font: true, ..view(8, 10) };
        assert_eq!(drawn(&v, &ed), "abcdefgh\naF<g><c><d><b> b\nabcdefgh");
        // Up and down never stop part way through one, and remember the column.
        for (from, over, down) in [(1, 10, 22), (2, 11, 23), (4, 18, 25), (6, 18, 27), (7, 19, 28)] {
            ed.move_to(from, false);
            v.forget_column();
            for wanted in [over, down] {
                let to = v.move_rows(&ed, 1);
                assert_eq!(to, wanted, "from {from}");
                ed.move_to(to, false);
            }
        }
        ed.move_to(18, false);
        assert_eq!(v.cursor_cell(&ed), Some((1, 6)));
        // Going in shows all of it, which takes more room.
        ed.move_to(17, false);
        assert_eq!(drawn(&v, &ed), "abcdefgh\naF_{gcdb\n} b\nabcdefgh");
    }
}
