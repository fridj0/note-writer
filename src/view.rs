//! Word wrap, scrolling, and moving by screen rows. Only the lines near the
//! screen are ever laid out, so long notes cost no more than short ones.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::editor::{Editor, hanging_indent};

const TAB: usize = 4;

/// Columns a grapheme takes up on screen.
pub fn cells(g: &str) -> usize {
    match g {
        "\t" => TAB,
        g if g.chars().all(char::is_control) => 1,
        g => g.width(),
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

pub fn wrap(line: &str, width: usize) -> Vec<Row> {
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
        let w = cells(g);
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
    top: Top,
    /// The column that up and down try to stay in.
    goal: Option<usize>,
}

/// Where a text position appears.
struct Spot {
    line: usize,
    rows: Vec<Row>,
    row: usize,
    col: usize,
}

impl View {
    /// Go back to the top, for a different note.
    pub fn restart(&mut self) {
        *self = View { width: self.width, height: self.height, ..View::default() };
    }

    fn locate(&self, ed: &Editor, at: usize) -> Spot {
        let line = ed.line_start(at);
        let text = &ed.text()[line..ed.line_end(at)];
        let rows = wrap(text, self.width);
        let row = rows.iter().rposition(|r| r.start <= at - line).unwrap_or(0);
        let r = &rows[row];
        let col = r.indent + text[r.start..at - line].graphemes(true).map(cells).sum::<usize>();
        Spot { line, row, col: col.min(self.width), rows }
    }

    fn line_rows(&self, ed: &Editor, line: usize) -> usize {
        wrap(&ed.text()[line..ed.line_end(line)], self.width).len()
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
        let rows = wrap(text, self.width);
        let r = &rows[p.row.min(rows.len() - 1)];
        let mut x = r.indent;
        let mut last = r.start;
        for (i, g) in text[r.start..r.end].grapheme_indices(true) {
            if x >= col {
                return p.line + r.start + i;
            }
            x += cells(g);
            last = r.start + i;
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
            let rows = wrap(&ed.text()[line..end], self.width);
            out.extend(rows.into_iter().skip(skip).map(|r| (line, r)));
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
        wrap(line, width)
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
            let rows = wrap(line, width);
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
}
