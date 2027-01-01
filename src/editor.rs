//! The text being edited: contents, cursor, selection, undo and clipboard.
//! Positions are byte offsets that always sit on a grapheme boundary.

use std::ops::Range;

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use crate::md;
use crate::script::{self, Kept, Script, Typed};

/// Kinds of line that can be switched on and off.
#[derive(Clone, Copy)]
pub enum LineKind {
    Heading,
    Bullet,
    Number,
    Quote,
}

struct Edit {
    at: usize,
    removed: String,
    inserted: String,
}

impl Edit {
    /// Allow for something `len` long that was slipped in at `at`, from just after this edit was
    /// made, or from just before it if `back` is false. Moves `at` to where that is on the other
    /// side of this edit. If it's in the middle of what this changed, this only covers what's in
    /// front of it from now on, and the rest becomes another edit.
    fn make_room(&mut self, at: &mut usize, len: usize, back: bool) -> Option<Edit> {
        let (near, far) = match back {
            true => (&mut self.inserted, self.removed.len()),
            false => (&mut self.removed, self.inserted.len()),
        };
        if *at <= self.at {
            self.at += len;
            return None;
        }
        if *at >= self.at + near.len() {
            *at = *at - near.len() + far;
            return None;
        }
        let rest = near.split_off(*at - self.at);
        *at = self.at + far;
        let (removed, inserted) = if back { (String::new(), rest) } else { (rest, String::new()) };
        Some(Edit { at: self.at + self.inserted.len() + len, removed, inserted })
    }
}

struct Group {
    edits: Vec<Edit>,
    before: usize,
    after: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Type,
    Delete,
    Other,
}

#[derive(Default)]
pub struct Editor {
    text: String,
    cursor: usize,
    anchor: Option<usize>,
    /// True while selecting was started with the mark key, so plain movement extends it.
    marking: bool,
    undo: Vec<Group>,
    redo: Vec<Group>,
    /// The kind of the last edit, if the next one may join its undo group.
    open: Option<Kind>,
    revision: u64,
    /// Set after typing something like `x^1`: the revision and cursor at which another
    /// digit would carry on in the same small form.
    small: Option<(u64, usize, Script)>,
    /// The revision and cursor just after a point typed on the end of a small number.
    point: Option<(u64, usize)>,
    pub clipboard: String,
}

impl Editor {
    pub fn new(text: String) -> Self {
        Editor { text, ..Editor::default() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Changes whenever the text changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn marking(&self) -> bool {
        self.marking
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        (a != self.cursor).then(|| a.min(self.cursor)..a.max(self.cursor))
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|r| &self.text[r])
    }

    // --- boundaries ---

    pub fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    pub fn line_end(&self, at: usize) -> usize {
        self.text[at..].find('\n').map_or(self.text.len(), |i| at + i)
    }

    pub fn prev(&self, at: usize) -> usize {
        GraphemeCursor::new(at, self.text.len(), true)
            .prev_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    pub fn next(&self, at: usize) -> usize {
        GraphemeCursor::new(at, self.text.len(), true)
            .next_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(self.text.len())
    }

    pub fn word_left(&self, at: usize) -> usize {
        let start_before =
            |at: usize| self.text[..at].unicode_word_indices().next_back().map_or(0, |(i, _)| i);
        let mut start = start_before(at);
        // Unicode splits H₂O into three words. Keep going until it's all covered.
        let mut kept = self.kept(start);
        while self.joined_at(start, &kept) {
            start = match kept.iter().find(|k| k.range.start < start && start <= k.range.end) {
                Some(k) => k.range.start,
                None if self.text[..start].ends_with(is_small) => self.prev(start),
                None => start_before(start),
            };
            kept = self.kept(start);
        }
        start
    }

    pub fn word_right(&self, at: usize) -> usize {
        let end_after = |at: usize| {
            let word = self.text[at..].unicode_word_indices().next();
            word.map_or(self.text.len(), |(i, w)| at + i + w.len())
        };
        let mut end = end_after(at);
        let mut kept = self.kept(end);
        while self.joined_at(end, &kept) {
            end = match kept.iter().find(|k| k.range.start <= end && end < k.range.end) {
                Some(k) => k.range.end,
                None if self.text[end..].starts_with(is_small) => self.next(end),
                None => end_after(end),
            };
            kept = self.kept(end);
        }
        end
    }

    /// The start of the block of lines `at` is in, or of the one before if it's there already.
    pub fn block_up(&self, at: usize) -> usize {
        let mut start = self.line_start(at);
        let mut found = None;
        if start < at && !self.is_blank(start) {
            found = Some(start);
        }
        while start > 0 {
            start = self.line_start(start - 1);
            match (self.is_blank(start), found) {
                (true, Some(found)) => return found,
                (true, None) => {}
                (false, _) => found = Some(start),
            }
        }
        found.unwrap_or(0)
    }

    /// The start of the next block of lines, or the end of the text if this is the last.
    pub fn block_down(&self, at: usize) -> usize {
        let mut start = self.line_start(at);
        let mut blank = self.is_blank(start);
        loop {
            let end = self.line_end(start);
            if end == self.text.len() {
                return end;
            }
            start = end + 1;
            if blank && !self.is_blank(start) {
                return start;
            }
            blank = self.is_blank(start);
        }
    }

    fn is_blank(&self, line: usize) -> bool {
        self.text[line..self.line_end(line)].trim().is_empty()
    }

    /// What's drawn small in the line that `at` is in.
    fn kept(&self, at: usize) -> Vec<Kept> {
        let start = self.line_start(at);
        script::kept(&self.text[start..self.line_end(at)]).into_iter().map(|k| k.moved(start)).collect()
    }

    /// Whether a subscript or superscript joins what's either side of `at`.
    fn joined_at(&self, at: usize, kept: &[Kept]) -> bool {
        let (before, after) = (self.text[..at].chars().next_back(), self.text[at..].chars().next());
        let small = |c: Option<char>, mut kept: std::slice::Iter<Kept>, edge: fn(&Kept) -> usize| {
            let small = c.is_some_and(is_small) || kept.any(|k| edge(k) == at);
            (small, small || c.is_some_and(char::is_alphanumeric))
        };
        let (left, right) = (small(before, kept.iter(), |k| k.range.end), small(after, kept.iter(), |k| k.range.start));
        let within = kept.iter().any(|k| k.range.start < at && at < k.range.end);
        within || (left.0 || right.0) && left.1 && right.1
    }

    /// Where the subscript or superscript that ends at `at` starts.
    fn small_before(&self, at: usize, script: Script) -> usize {
        let kept = self.kept(at);
        let mut start = at;
        loop {
            start = match kept.iter().find(|k| k.range.end == start && k.script == script) {
                Some(k) => k.range.start,
                None if self.text[..start].ends_with(|c| script::kind(c) == Some(script)) => self.prev(start),
                None => return start,
            };
        }
    }

    /// The nearest valid cursor position at or before `at`.
    fn snap(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        let mut c = GraphemeCursor::new(at, self.text.len(), true);
        match c.is_boundary(&self.text, 0) {
            Ok(true) => at,
            _ => self.prev(at),
        }
    }

    // --- movement and selection ---

    /// Move the cursor. `select` extends the selection, as does an active mark.
    pub fn move_to(&mut self, at: usize, select: bool) {
        if select || self.marking {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = self.snap(at);
        self.open = None;
    }

    pub fn toggle_mark(&mut self) {
        self.marking = !self.marking;
        self.anchor = self.marking.then_some(self.cursor);
    }

    pub fn clear_selection(&mut self) {
        self.marking = false;
        self.anchor = None;
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.marking = false;
        self.anchor = Some(self.snap(range.start));
        self.cursor = self.snap(range.end);
        self.open = None;
    }

    pub fn select_all(&mut self) {
        self.select(0..self.text.len());
    }

    // --- editing ---

    fn apply(&mut self, range: Range<usize>, with: &str, kind: Kind) {
        if range.is_empty() && with.is_empty() {
            return;
        }
        let before = self.cursor;
        let edit = Edit {
            at: range.start,
            removed: self.text[range.clone()].to_owned(),
            inserted: with.to_owned(),
        };
        self.text.replace_range(range.clone(), with);
        self.cursor = range.start + with.len();
        self.revision += 1;
        self.redo.clear();

        let joins = kind != Kind::Other && self.open == Some(kind);
        match self.undo.last_mut() {
            Some(group) if joins => {
                group.edits.push(edit);
                group.after = self.cursor;
            }
            _ => self.undo.push(Group {
                edits: vec![edit],
                before,
                after: self.cursor,
            }),
        }
        // A finished word closes the group, so undo steps back a word at a time.
        let word_done = kind == Kind::Type && with.ends_with(char::is_whitespace);
        self.open = (kind != Kind::Other && !word_done).then_some(kind);
        self.clear_selection();
    }

    /// Replace `range`, leaving the cursor on the same text it was on.
    fn apply_keeping_cursor(&mut self, range: Range<usize>, with: &str) {
        let c = self.cursor;
        let kept = if c >= range.end {
            c + with.len() - range.len()
        } else {
            c.min(range.start + with.len())
        };
        self.apply(range, with, Kind::Other);
        self.cursor = self.snap(kept);
        if let Some(group) = self.undo.last_mut() {
            group.after = self.cursor;
        }
    }

    /// Put in something that wasn't typed here. The cursor and the selection stay on the same
    /// text, and undo and redo work as if it had been there all along.
    pub fn slip_in(&mut self, at: usize, with: &str) {
        let len = with.len();
        self.text.insert_str(at, with);
        let after = |place: usize, at: usize| if place >= at { place + len } else { place };
        let old = self.revision;
        self.revision += 1;
        if let Some((revision, place, _)) = &mut self.small
            && *revision == old
        {
            (*revision, *place) = (self.revision, after(*place, at));
        }
        if let Some((revision, place)) = &mut self.point
            && *revision == old
        {
            (*revision, *place) = (self.revision, after(*place, at));
        }
        self.cursor = after(self.cursor, at);
        self.anchor = self.anchor.map(|a| after(a, at));

        let mut then = at;
        for group in self.undo.iter_mut().rev() {
            group.after = after(group.after, then);
            for i in (0..group.edits.len()).rev() {
                if let Some(rest) = group.edits[i].make_room(&mut then, len, true) {
                    group.edits.insert(i + 1, rest);
                }
            }
            group.before = after(group.before, then);
        }
        let mut then = at;
        for group in self.redo.iter_mut().rev() {
            group.before = after(group.before, then);
            let mut i = 0;
            while i < group.edits.len() {
                if let Some(rest) = group.edits[i].make_room(&mut then, len, false) {
                    i += 1;
                    group.edits.insert(i, rest);
                }
                i += 1;
            }
            group.after = after(group.after, then);
        }
    }

    pub fn insert_char(&mut self, c: char) {
        let range = self.selection().unwrap_or(self.cursor..self.cursor);
        let kind = if range.is_empty() { Kind::Type } else { Kind::Other };
        self.apply(range, c.encode_utf8(&mut [0; 4]), kind);
        if kind == Kind::Other {
            self.open = Some(Kind::Type);
        }
    }

    /// Insert a typed character, and turn a finished `x^2` or `H_2` into `x²` or `H₂`.
    /// The change is an undo step of its own, so undo brings back what was typed.
    /// Returns the character that stopped it, if one has no small form.
    pub fn type_char(&mut self, c: char) -> Option<(Script, char)> {
        let here = Some((self.revision, self.cursor));
        if self.point.take() == here && c.is_ascii_digit() && self.selection().is_none() {
            self.insert_char(c);
            self.undo_small(self.cursor - 2);
            return None;
        }
        let after_small = self.small.is_some_and(|(r, at, s)| Some((r, at)) == here && s == Script::Super);
        if let Some((revision, cursor, script)) = self.small.take()
            && (revision, cursor) == (self.revision, self.cursor)
            && self.selection().is_none()
            && let Some(digit) = script.convert(c).filter(|_| c.is_ascii_digit())
        {
            self.insert_char(digit);
            self.small = Some((self.revision, self.cursor, script));
            return None;
        }
        self.insert_char(c);
        if c == '^' && after_small {
            self.undo_small(self.cursor - 1);
            return None;
        }
        self.point = (c == '.' && after_small).then_some((self.revision, self.cursor));
        let start = self.line_start(self.cursor);
        let line = &self.text[start..self.cursor];
        let typed = script::typed(line)?;
        if md::is_fence(line) || md::in_code(&self.text, start) {
            return None;
        }
        match typed {
            Typed::Missing(script, c) => Some((script, c)),
            Typed::Small { range, text, script, more } => {
                self.apply_keeping_cursor(start + range.start..start + range.end, &text);
                self.small = more.then_some((self.revision, self.cursor, script));
                None
            }
        }
    }

    /// There is no small point and no small power of a power, so 2⁰.5 goes back to 2^0.5 and
    /// 5²^ to 5^2^. The small number ends at `end`.
    fn undo_small(&mut self, end: usize) {
        let head = self.text[..end].trim_end_matches(|c| script::kind(c) == Some(Script::Super));
        let start = head.len();
        let plain: String = self.text[start..end].chars().map(script::plain).collect();
        self.apply_keeping_cursor(start..end, &format!("^{plain}"));
    }

    /// Type `c` as a subscript or superscript, joining one that's just before it. This says no
    /// if there's no small form, or if `c` looks like the next element, as the O in H₂O does.
    pub fn type_small(&mut self, c: char, script: Script, first: bool) -> bool {
        if script.draw(c, true).is_none() {
            return false;
        }
        let selection = self.selection();
        let range = selection.clone().unwrap_or_else(|| self.small_before(self.cursor, script)..self.cursor);
        let mut letters = if selection.is_some() { String::new() } else { script.read(&self.text[range.clone()]).0 };
        let capitals = letters.starts_with(char::is_uppercase) && letters.chars().all(char::is_uppercase);
        if c.is_uppercase() && !first && !capitals {
            return false;
        }
        letters.push(c);
        let text = script.write(&letters);
        match script.convert(c).filter(|_| script::kept(&text).is_empty()) {
            Some(small) => self.insert_char(small),
            None => self.apply(range, &text, if selection.is_some() { Kind::Other } else { Kind::Type }),
        }
        true
    }

    /// Erase the last letter of something that's drawn small, or the first one. The cursor is
    /// at that end of it.
    pub fn erase_small(&mut self, small: Kept, last: bool) {
        let mut letters: Vec<char> = self.text[small.letters].chars().collect();
        letters.remove(if last { letters.len() - 1 } else { 0 });
        let rest = small.script.write(&letters.into_iter().collect::<String>());
        let start = small.range.start;
        self.apply(small.range, &rest, Kind::Delete);
        if !last {
            self.cursor = start;
            if let Some(group) = self.undo.last_mut() {
                group.after = start;
            }
        }
    }

    pub fn insert_str(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        let range = self.selection().unwrap_or(self.cursor..self.cursor);
        self.apply(range, &s, Kind::Other);
    }

    pub fn backspace(&mut self) {
        match self.selection() {
            Some(r) => self.apply(r, "", Kind::Other),
            None => self.apply(self.prev(self.cursor)..self.cursor, "", Kind::Delete),
        }
    }

    pub fn delete(&mut self) {
        match self.selection() {
            Some(r) => self.apply(r, "", Kind::Other),
            None => self.apply(self.cursor..self.next(self.cursor), "", Kind::Delete),
        }
    }

    pub fn delete_word_left(&mut self) {
        match self.selection() {
            Some(r) => self.apply(r, "", Kind::Other),
            None => {
                // Stop at the start of the line first, rather than eating the line above.
                let start = self.line_start(self.cursor);
                let to = if self.cursor == start {
                    self.prev(self.cursor)
                } else {
                    self.word_left(self.cursor).max(start)
                };
                self.apply(to..self.cursor, "", Kind::Other);
            }
        }
    }

    pub fn delete_word_right(&mut self) {
        match self.selection() {
            Some(r) => self.apply(r, "", Kind::Other),
            None => {
                // Stop at the end of the line first, as `delete_word_left` does at the start.
                let end = self.line_end(self.cursor);
                let to = if self.cursor == end { self.next(end) } else { self.word_right(self.cursor).min(end) };
                self.apply(self.cursor..to, "", Kind::Other);
            }
        }
    }

    /// Repeat the cursor's line below it, and go to the end of that.
    pub fn repeat_line(&mut self) {
        let line = self.line_start(self.cursor)..self.line_end(self.cursor);
        let again = format!("\n{}", &self.text[line.clone()]);
        self.apply(line.end..line.end, &again, Kind::Other);
    }

    /// Lower a letter as in `x_n` that was waiting for its word to end.
    fn finish_letter(&mut self) {
        let start = self.line_start(self.cursor);
        let line = format!("{}\n", &self.text[start..self.cursor]);
        if let Some(Typed::Small { range, text, .. }) = script::typed(&line)
            && !md::is_fence(&line)
            && !md::in_code(&self.text, start)
        {
            self.apply(start + range.start..start + range.end, &text, Kind::Other);
        }
    }

    /// New line. Inside a list it starts the next item; on an empty item it ends the list.
    pub fn enter(&mut self) {
        if self.selection().is_some() {
            self.insert_str("\n");
            return;
        }
        self.finish_letter();
        let start = self.line_start(self.cursor);
        let item = Item::parse(&self.text[start..self.cursor]);
        let rest_empty = self.text[self.cursor..self.line_end(self.cursor)].trim().is_empty();
        let typed_empty = self.text[start + item.len..self.cursor].trim().is_empty();
        if item.has_marker() && typed_empty && rest_empty {
            self.apply(start..self.line_end(self.cursor), "", Kind::Other);
        } else {
            let next = format!("\n{}", item.next_prefix());
            self.apply(self.cursor..self.cursor, &next, Kind::Other);
        }
    }

    /// Start offsets of the lines the selection (or cursor) touches.
    fn touched_lines(&self) -> Vec<usize> {
        let r = self.selection().unwrap_or(self.cursor..self.cursor);
        let mut lines = vec![self.line_start(r.start)];
        lines.extend(
            self.text[r.clone()]
                .match_indices('\n')
                .map(|(i, _)| r.start + i + 1)
                .filter(|&s| s < r.end),
        );
        lines
    }

    /// Rewrite each touched line as one undo step, keeping the selection over them.
    fn rewrite_lines(&mut self, f: impl FnMut(&str) -> String) {
        let lines = self.touched_lines();
        let range = lines[0]..self.line_end(*lines.last().unwrap());
        let had_selection = self.selection().is_some();
        let new = self.text[range.clone()]
            .split('\n')
            .map(f)
            .collect::<Vec<_>>()
            .join("\n");
        if new == self.text[range.clone()] {
            return;
        }
        if had_selection {
            self.apply(range.clone(), &new, Kind::Other);
            self.select(range.start..range.start + new.len());
        } else {
            // Keep the cursor the same distance from the end of its line.
            let from_end = range.end - self.cursor;
            let end = range.start + new.len();
            self.apply(range.clone(), &new, Kind::Other);
            self.cursor = self.snap(end.saturating_sub(from_end).max(range.start));
            if let Some(group) = self.undo.last_mut() {
                group.after = self.cursor;
            }
        }
    }

    pub fn indent(&mut self) {
        let on_item = Item::parse(&self.text[self.line_start(self.cursor)..self.line_end(self.cursor)])
            .has_marker();
        if self.selection().is_none() && !on_item {
            self.insert_str("  ");
            return;
        }
        self.rewrite_lines(|l| {
            if l.is_empty() {
                return String::new();
            }
            format!("{}{l}", " ".repeat(Item::parse(l).nest_width()))
        });
    }

    pub fn outdent(&mut self) {
        self.rewrite_lines(|l| {
            let spaces = l.len() - l.trim_start_matches(' ').len();
            match l.strip_prefix('\t') {
                Some(rest) => rest.to_owned(),
                None => l[spaces.min(Item::parse(l).nest_width())..].to_owned(),
            }
        });
    }

    /// Tick or untick a checkbox, or turn the line into one.
    pub fn toggle_checkbox(&mut self) {
        self.rewrite_lines(|l| {
            let item = Item::parse(l);
            let body = &l[item.len..];
            match item.checked {
                Some(done) => {
                    let head = &l[..item.len];
                    let (from, to) = if done { ("[x]", "[ ]") } else { ("[ ]", "[x]") };
                    format!("{}{body}", head.replace("[X]", "[x]").replace(from, to))
                }
                None if item.has_marker() => format!("{}[ ] {body}", &l[..item.len]),
                None => format!("{}- [ ] {body}", item.indent),
            }
        });
    }

    /// Turn the touched lines into this kind, or back into plain text.
    pub fn toggle_line(&mut self, kind: LineKind) {
        let several = self.touched_lines().len() > 1;
        let mut number = 0;
        self.rewrite_lines(|l| {
            if several && l.trim().is_empty() {
                return l.to_owned();
            }
            let level = l.bytes().take_while(|b| *b == b'#').count();
            let level = if l[level..].starts_with(' ') { level } else { 0 };
            let item = Item::parse(l);
            let body = if level > 0 { &l[level + 1..] } else { &l[item.len..] };
            let is_number = item.marker.starts_with(|c: char| c.is_ascii_digit());
            let is_quote = item.marker.starts_with('>');
            let is_bullet = item.has_marker() && !is_number && !is_quote && item.checked.is_none();
            let marker = match kind {
                // Each press makes a smaller heading, and then none.
                LineKind::Heading if level < 3 => return format!("{} {body}", "#".repeat(level + 1)),
                LineKind::Heading => return body.to_owned(),
                LineKind::Bullet if !is_bullet => "- ".to_owned(),
                LineKind::Quote if !is_quote => "> ".to_owned(),
                LineKind::Number if !is_number => {
                    number += 1;
                    format!("{number}. ")
                }
                _ => String::new(),
            };
            format!("{}{marker}{body}", item.indent)
        });
    }

    /// Put `mark` around the selection, or take it away. With nothing selected, it goes
    /// around the cursor, ready for typing, and a second press steps past it.
    pub fn toggle_around(&mut self, mark: &str) {
        let Some(range) = self.selection() else {
            if self.text[self.cursor..].starts_with(mark) {
                self.move_to(self.cursor + mark.len(), false);
            } else {
                self.insert_str(&mark.repeat(2));
                self.cursor -= mark.len();
            }
            return;
        };
        let text = &self.text[range.clone()];
        // "**bold**" also starts with the mark for italics, but isn't italic.
        let other = mark == "*" && text.starts_with("**") && !text.starts_with("***");
        let inside = text.strip_prefix(mark).and_then(|t| t.strip_suffix(mark));
        let new = match inside {
            Some(inside) if !other => inside.to_owned(),
            _ => format!("{mark}{text}{mark}"),
        };
        self.apply(range.clone(), &new, Kind::Other);
        self.select(range.start..range.start + new.len());
    }

    /// Raise or lower the selected text.
    pub fn script_selection(&mut self, script: Script) -> bool {
        let Some(mut range) = self.selection() else {
            return false;
        };
        // What's drawn small changes all together, even if only part of it is selected.
        for k in self.kept(range.start).into_iter().chain(self.kept(range.end)) {
            if k.range.start < range.end && range.start < k.range.end {
                range = range.start.min(k.range.start)..range.end.max(k.range.end);
            }
        }
        if !script.read(&self.text[range.clone()]).1 {
            range.start = self.small_before(range.start, script);
        }
        let new = script.toggle(&self.text[range.clone()]);
        if new != self.text[range.clone()] {
            self.apply(range.clone(), &new, Kind::Other);
            self.select(range.start..range.start + new.len());
        }
        true
    }

    // --- clipboard ---

    fn current_line(&self) -> Range<usize> {
        let end = self.line_end(self.cursor);
        self.line_start(self.cursor)..(end + 1).min(self.text.len())
    }

    /// Copy the selection, or the whole line when nothing is selected.
    pub fn copy(&mut self) {
        let range = self.selection().unwrap_or_else(|| self.current_line());
        if !range.is_empty() {
            self.clipboard = self.text[range].to_owned();
        }
        self.clear_selection();
    }

    pub fn cut(&mut self) {
        let range = self.selection().unwrap_or_else(|| self.current_line());
        if !range.is_empty() {
            self.clipboard = self.text[range.clone()].to_owned();
            self.apply(range, "", Kind::Other);
        }
    }

    pub fn paste(&mut self) {
        let text = self.clipboard.clone();
        self.insert_str(&text);
    }

    // --- undo ---

    pub fn undo(&mut self) -> bool {
        let Some(group) = self.undo.pop() else {
            return false;
        };
        for e in group.edits.iter().rev() {
            self.text.replace_range(e.at..e.at + e.inserted.len(), &e.removed);
        }
        self.cursor = group.before;
        self.redo.push(group);
        self.after_history();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(group) = self.redo.pop() else {
            return false;
        };
        for e in &group.edits {
            self.text.replace_range(e.at..e.at + e.removed.len(), &e.inserted);
        }
        self.cursor = group.after;
        self.undo.push(group);
        self.after_history();
        true
    }

    fn after_history(&mut self) {
        self.clear_selection();
        self.open = None;
        self.revision += 1;
    }

    /// Replace everything (the file changed on disk), as one undoable step.
    pub fn replace_all(&mut self, text: &str) {
        let range = 0..self.text.len();
        self.apply_keeping_cursor(range, text);
    }
}

/// The list marker at the start of a line.
struct Item<'a> {
    indent: &'a str,
    marker: &'a str,
    checked: Option<bool>,
    /// Length of the indent, marker and checkbox together.
    len: usize,
}

impl<'a> Item<'a> {
    fn parse(line: &'a str) -> Item<'a> {
        let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
        let (indent, rest) = line.split_at(indent_len);
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let marker_len = match rest.as_bytes() {
            [b'-' | b'*' | b'+' | b'>', b' ', ..] => 2,
            b if (1..=9).contains(&digits)
                && matches!(b.get(digits), Some(b'.' | b')'))
                && b.get(digits + 1) == Some(&b' ') =>
            {
                digits + 2
            }
            _ => 0,
        };
        let marker = &rest[..marker_len];
        let after = &rest[marker_len..];
        let checked = if marker_len == 0 || marker.starts_with('>') {
            None
        } else if after.starts_with("[ ] ") {
            Some(false)
        } else if after.starts_with("[x] ") || after.starts_with("[X] ") {
            Some(true)
        } else {
            None
        };
        let len = indent_len + marker_len + if checked.is_some() { 4 } else { 0 };
        Item { indent, marker, checked, len }
    }

    fn has_marker(&self) -> bool {
        !self.marker.is_empty()
    }

    /// How far to indent so that Markdown treats the line as nested.
    fn nest_width(&self) -> usize {
        self.marker.len().max(2)
    }

    fn next_prefix(&self) -> String {
        let number = self.marker.trim_end_matches([' ', '.', ')']).parse::<u32>();
        let marker = match number {
            Ok(n) => format!("{}{}", n + 1, &self.marker[self.marker.len() - 2..]),
            Err(_) => self.marker.to_owned(),
        };
        let check = if self.checked.is_some() { "[ ] " } else { "" };
        format!("{}{marker}{check}", self.indent)
    }
}

/// Length of the indent and list marker, used to line up wrapped text under an item.
pub fn hanging_indent(line: &str) -> usize {
    let item = Item::parse(line);
    if item.has_marker() { item.len } else { 0 }
}

/// What's drawn small and has one of its marks at `at`.
fn kept_at(text: &str, at: usize) -> Option<Kept> {
    if !text[at..].starts_with(['^', '_', '}']) {
        return None;
    }
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = text[start..].split('\n').next()?;
    script::kept(line).into_iter().map(|k| k.moved(start)).find(|k| k.range.start == at || k.letters.end == at)
}

/// Find `needle` ignoring case and treating raised or lowered characters as normal
/// ones, so searching for "h2o" finds "H₂O".
pub fn find_in(text: &str, needle: &str, from: usize) -> Option<Range<usize>> {
    let fold = |c: char| script::plain(c).to_lowercase();
    let needle: Vec<char> = needle.chars().flat_map(fold).collect();
    let first = *needle.first()?;
    for (i, c) in text[from..].char_indices() {
        if fold(c).next() != Some(first) {
            continue;
        }
        let start = from + i;
        let mut want = needle.iter().peekable();
        let mut at = start;
        while let Some(next) = want.peek()
            && let Some(c) = text[at..].chars().next()
        {
            // K_{c} looks like Kc.
            if "^_}".contains(c) && **next != c && let Some(k) = kept_at(text, at) {
                at = if at == k.range.start { k.letters.start } else { k.range.end };
                continue;
            }
            if !fold(c).all(|f| want.next() == Some(&f)) {
                break;
            }
            at += c.len_utf8();
            if want.peek().is_none() {
                let whole = kept_at(text, at).filter(|k| start <= k.range.start && k.letters.end == at);
                return Some(start..whole.map_or(at, |k| k.range.end));
            }
        }
    }
    None
}

pub fn find_all(text: &str, needle: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(r) = find_in(text, needle, from) {
        from = r.end;
        found.push(r);
    }
    found
}

/// Whether this is a subscript or superscript.
fn is_small(c: char) -> bool {
    script::plain(c) != c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_end(text: &str) -> Editor {
        let mut e = Editor::new(text.to_owned());
        e.move_to(text.len(), false);
        e
    }

    fn typed(e: &mut Editor, s: &str) {
        for c in s.chars() {
            e.insert_char(c);
        }
    }

    #[test]
    fn typing_and_undo_by_word() {
        let mut e = Editor::default();
        typed(&mut e, "one two");
        assert_eq!(e.text(), "one two");
        e.undo();
        assert_eq!(e.text(), "one ");
        e.undo();
        assert_eq!(e.text(), "");
        assert!(!e.undo());
        e.redo();
        e.redo();
        assert_eq!((e.text(), e.cursor()), ("one two", 7));
        assert!(!e.redo());
    }

    #[test]
    fn new_edit_discards_redo() {
        let mut e = at_end("a");
        typed(&mut e, "b");
        e.undo();
        typed(&mut e, "c");
        assert!(!e.redo());
        assert_eq!(e.text(), "ac");
    }

    #[test]
    fn moves_and_deletes_whole_characters() {
        // e + combining accent, and a flag made of two code points.
        let mut e = at_end("e\u{301}🇳🇿");
        e.backspace();
        assert_eq!(e.text(), "e\u{301}");
        e.backspace();
        assert_eq!(e.text(), "");
    }

    #[test]
    fn typing_replaces_selection_in_one_undo() {
        let mut e = Editor::new("hello world".into());
        e.select(0..5);
        typed(&mut e, "bye");
        assert_eq!(e.text(), "bye world");
        e.undo();
        assert_eq!(e.text(), "hello world");
    }

    #[test]
    fn marking_extends_with_movement() {
        let mut e = Editor::new("abc".into());
        e.toggle_mark();
        e.move_to(2, false);
        assert_eq!(e.selected_text(), Some("ab"));
        e.cut();
        assert_eq!((e.text(), e.clipboard.as_str()), ("c", "ab"));
        e.paste();
        assert_eq!(e.text(), "abc");
    }

    #[test]
    fn cut_without_selection_takes_the_line() {
        let mut e = Editor::new("a\nb\nc".into());
        e.move_to(2, false);
        e.cut();
        assert_eq!((e.text(), e.clipboard.as_str()), ("a\nc", "b\n"));
    }

    #[test]
    fn lists_continue_and_end() {
        for (line, next) in [
            ("- milk", "- milk\n- "),
            ("  * sub", "  * sub\n  * "),
            ("9. nine", "9. nine\n10. "),
            ("- [x] done", "- [x] done\n- [ ] "),
            ("> quote", "> quote\n> "),
            ("plain", "plain\n"),
            ("-not a list", "-not a list\n"),
        ] {
            let mut e = at_end(line);
            e.enter();
            assert_eq!(e.text(), next);
        }
        let mut e = at_end("- a\n- ");
        e.enter();
        assert_eq!(e.text(), "- a\n");
    }

    #[test]
    fn enter_before_a_marker_does_not_duplicate_it() {
        let mut e = Editor::new("- a".into());
        e.enter();
        assert_eq!(e.text(), "\n- a");
    }

    #[test]
    fn checkbox_cycle_keeps_cursor_in_place() {
        let mut e = at_end("task");
        e.toggle_checkbox();
        assert_eq!((e.text(), e.cursor()), ("- [ ] task", 10));
        e.toggle_checkbox();
        assert_eq!(e.text(), "- [x] task");
        e.toggle_checkbox();
        assert_eq!(e.text(), "- [ ] task");
        e.undo();
        e.undo();
        e.undo();
        assert_eq!((e.text(), e.cursor()), ("task", 4));
    }

    #[test]
    fn switches_kinds_of_line() {
        let mut e = at_end("title");
        for expected in ["# title", "## title", "### title", "title"] {
            e.toggle_line(LineKind::Heading);
            assert_eq!((e.text(), e.cursor()), (expected, expected.len()));
        }
        let mut e = at_end("a\n\n  - [ ] b\n> c\n## d");
        e.select_all();
        e.toggle_line(LineKind::Number);
        assert_eq!(e.text(), "1. a\n\n  2. b\n3. c\n4. d");
        e.toggle_line(LineKind::Bullet);
        assert_eq!(e.text(), "- a\n\n  - b\n- c\n- d");
        e.toggle_line(LineKind::Bullet);
        assert_eq!(e.text(), "a\n\n  b\nc\nd");
        let mut e = at_end("");
        e.toggle_line(LineKind::Quote);
        assert_eq!((e.text(), e.cursor()), ("> ", 2));
    }

    #[test]
    fn bold_and_italic() {
        let mut e = at_end("so ");
        e.toggle_around("**");
        typed(&mut e, "big");
        e.toggle_around("**");
        typed(&mut e, "!");
        assert_eq!(e.text(), "so **big**!");
        e.select(3..10);
        e.toggle_around("*");
        assert_eq!(e.text(), "so ***big***!");
        e.toggle_around("*");
        e.toggle_around("**");
        assert_eq!(e.text(), "so big!");
        let mut e = at_end("*");
        e.select_all();
        e.toggle_around("*");
        assert_eq!(e.text(), "***");
    }

    #[test]
    fn indent_and_outdent() {
        let mut e = at_end("1. a");
        e.indent();
        assert_eq!(e.text(), "   1. a");
        e.outdent();
        assert_eq!(e.text(), "1. a");
        let mut e = Editor::new("- a\n\n- b\nc".into());
        e.select(0..8);
        e.indent();
        assert_eq!(e.text(), "  - a\n\n  - b\nc");
        e.outdent();
        assert_eq!(e.text(), "- a\n\n- b\nc");
    }

    #[test]
    fn formulas_are_one_word() {
        for formula in ["H₂O", "Na₂SO₄", "SO₄²⁻", "x²", "eˣ⁺¹", "¹⁴C", "F_{g}", "v_f", "K_{eq}²", "A^{T}x"] {
            let mut e = Editor::new(format!("use {formula} now"));
            let (start, end) = (4, 4 + formula.len());
            assert_eq!((e.word_right(start), e.word_left(end)), (end, start), "{formula}");
            e.move_to(end, false);
            e.delete_word_left();
            assert_eq!(e.text(), "use  now");
        }
        let e = Editor::new("a-b c".into());
        assert_eq!((e.word_right(0), e.word_left(3)), (1, 2));
    }

    #[test]
    fn delete_word_stops_at_line_start() {
        let mut e = at_end("one\n  two");
        e.delete_word_left();
        assert_eq!(e.text(), "one\n  ");
        e.delete_word_left();
        assert_eq!(e.text(), "one\n");
        e.delete_word_left();
        assert_eq!(e.text(), "one");
    }

    #[test]
    fn script_applies_to_selection() {
        let mut e = Editor::new("H2O".into());
        e.select(1..2);
        assert!(e.script_selection(Script::Sub));
        assert_eq!(e.text(), "H₂O");
        assert!(e.script_selection(Script::Sub));
        assert_eq!(e.text(), "H2O");
        // Letters that Unicode has no small form of.
        for (text, range, small, back) in [
            ("Keq = 2", 1..3, "K_{eq} = 2", "Keq = 2"),
            ("x₂C", 4..5, "x_{2C}", "x2C"),
            ("x_{2}C", 5..6, "x_{2}_{C}", "x_{2}C"),
        ] {
            let mut e = Editor::new(text.into());
            e.select(range);
            e.script_selection(Script::Sub);
            assert_eq!(e.text(), small);
            // Part of it being selected is enough.
            e.select(small.find('C').unwrap_or(3)..small.find('C').unwrap_or(3) + 1);
            e.script_selection(Script::Sub);
            assert_eq!(e.text(), back);
        }
    }

    #[test]
    fn small_letters_type_and_erase_one_at_a_time() {
        let mut e = at_end("K");
        for (c, first, wanted) in [('e', true, "Kₑ"), ('q', false, "K_{eq}"), ('2', false, "K_{eq2}")] {
            assert!(e.type_small(c, Script::Sub, first));
            assert_eq!((e.text(), e.cursor()), (wanted, wanted.len()));
        }
        // A capital is the next element, unless it's in with others.
        assert!(!e.type_small('O', Script::Sub, false) && !e.type_small('!', Script::Sub, true));
        for (at_the_end, wanted) in [(true, "K_{eq}"), (false, "K_{q}"), (true, "K")] {
            let kept = e.kept(0).remove(0);
            e.move_to(if at_the_end { kept.range.end } else { kept.range.start }, false);
            e.erase_small(kept, at_the_end);
            assert_eq!((e.text(), e.cursor()), (wanted, if at_the_end { wanted.len() } else { 1 }));
        }
        while e.undo() {}
        assert_eq!(e.text(), "K");
        for (c, wanted) in [('T', "K^{T}"), ('S', "K^{TS}")] {
            assert!(e.type_small(c, Script::Super, c == 'T'));
            assert_eq!(e.text(), wanted);
        }
        e.select_all();
        assert!(e.type_small('T', Script::Super, true));
        assert_eq!(e.text(), "^{T}");
    }

    #[test]
    fn typing_carets_and_underscores() {
        let after = |s: &str| {
            let mut e = Editor::default();
            s.chars().for_each(|c| _ = e.type_char(c));
            assert_eq!(e.cursor(), e.text().len());
            e.text().to_owned()
        };
        for (typed, wanted) in [
            ("Cr_2O_7^{2+}", "Cr₂O₇²⁺"),
            ("SO_4^{2-} and (NH_4)_2SO_4", "SO₄²⁻ and (NH₄)₂SO₄"),
            ("C_6H_12O_6, C_{12}H_{22}O_{11}", "C₆H₁₂O₆, C₁₂H₂₂O₁₁"),
            ("Na^+ Cl^- 10^-3 10^23", "Na⁺ Cl⁻ 10⁻³ 10²³"),
            ("x^2+1 x_1^2 e^x m/s^2 log_2 8", "x²+1 x₁² eˣ m/s² log₂ 8"),
            ("x_i^2 + a_n = v_x.", "xᵢ² + aₙ = vₓ."),
            ("^{14}C x^{n + 1} v_{max}", "¹⁴C xⁿ⁺¹ vₘₐₓ"),
            // There's no small point, and no small power of a power.
            ("2^0.5 e^-12.75 x^2.", "2^0.5 e^-12.75 x²."),
            ("5^2^3 x^{2}^{3} x^2.a", "5^2^3 x²^{3} x².a"),
            ("2^-10^2+1 5^2 a^3 tons^{TM}", "2^-10^2+1 5² a³ tons™"),
        ] {
            assert_eq!(after(typed), wanted);
        }
        for same in [
            "my_file_2 week_2 is_a thing x_name FILE_NAME_2",
            "_word_ __bold__ [^1] ^2 x\\^2 x\\_{2}",
            "`x_2 a^2` `a_n b`",
            "```\nx^2 y_{2}\n",
            "https://a.nz/x_2^2 www.a.nz/b_2",
            "T_{C} x^{} x^(2) A_B ",
        ] {
            assert_eq!(after(same), same);
        }
        assert_eq!(after("`a` x^2\n```\n```\ny_2"), "`a` x²\n```\n```\ny₂");
    }

    #[test]
    fn undo_brings_back_what_was_typed() {
        let mut e = Editor::default();
        "H_2".chars().for_each(|c| _ = e.type_char(c));
        assert_eq!(e.text(), "H₂");
        e.undo();
        assert_eq!((e.text(), e.cursor()), ("H_2", 3));
        e.type_char('0');
        assert_eq!(e.text(), "H_20");
        // A digit only carries on right where the last one was typed.
        let mut e = Editor::default();
        "a\nx^1".chars().for_each(|c| _ = e.type_char(c));
        e.move_to(1, false);
        e.type_char('2');
        assert_eq!(e.text(), "a2\nx¹");
        assert_eq!("T_{C}".chars().filter_map(|c| e.type_char(c)).collect::<Vec<_>>(), [(Script::Sub, 'C')]);
    }

    #[test]
    fn find_ignores_case_and_script() {
        assert_eq!(find_in("Water is H₂O.", "h2o", 0), Some(9..14));
        assert_eq!(find_in("aab", "ab", 0), Some(1..3));
        assert_eq!(find_in("abc", "", 0), None);
        assert_eq!(find_in("ab", "abc", 0), None);
        assert_eq!(find_all("x² x2 X²", "x2").len(), 3);
        // What's drawn small is found by how it looks, or by how it's written.
        let text = "one\nK_{eq}² Kc K_c K_{c}, my_file";
        assert_eq!(find_all(text, "kc").len(), 3);
        for (needle, wanted) in [("keq2", "K_{eq}²"), ("keq", "K_{eq}"), ("Ke", "K_{e"), ("K_{E", "K_{e"), ("eq", "eq"), ("q2", "q}²"), ("kc, m", "K_{c}, m")] {
            assert_eq!(find_in(text, needle, 0).map(|r| &text[r]), Some(wanted));
        }
        assert_eq!(find_in(text, "myfile", 0), None);
    }

    #[test]
    fn random_edits_undo_back_to_the_start() {
        let start = "# Título\n\n- [ ] één\n1. two ₂\n\ttab 🇳🇿 end\n";
        let mut e = Editor::new(start.into());
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        // Undo leaves alone anything that wasn't typed, which is what these letters are.
        let typed = |text: &str| text.replace('Ω', "");
        let mut slipped = 0;
        for _ in 0..20_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let n = (seed >> 8) as usize;
            match seed % 31 {
                28.. => {
                    let at = [n % (e.text().len() + 1), e.line_start(e.text().len()), e.cursor()][n % 3];
                    let at = (0..=at).rev().find(|&at| e.text().is_char_boundary(at)).unwrap();
                    let (before, selected) = (typed(&e.text()[..e.cursor()]), e.selected_text().map(typed));
                    e.slip_in(at, ["Ω", "ΩΩΩ"][n % 2]);
                    slipped += [1, 3][n % 2];
                    assert_eq!((typed(&e.text()[..e.cursor()]), e.selected_text().map(typed)), (before, selected));
                }
                24.. => _ = e.type_small(['q', 'C', '2', 'a'][n % 4], [Script::Super, Script::Sub][n / 4 % 2], n.is_multiple_of(3)),
                23 if !e.kept(e.cursor()).is_empty() => {
                    let kept = e.kept(e.cursor()).remove(0);
                    let last = n.is_multiple_of(2);
                    e.move_to(if last { kept.range.end } else { kept.range.start }, false);
                    e.erase_small(kept, last);
                }
                21..=23 => _ = e.type_char(['^', '_', '{', '}', '2', 'n', '-', ' '][n % 8]),
                18 => e.toggle_around(["*", "**"][n % 2]),
                19 => e.toggle_line([LineKind::Heading, LineKind::Bullet][n % 2]),
                20 => e.toggle_line([LineKind::Number, LineKind::Quote][n % 2]),
                0..=3 => e.insert_char(['a', ' ', '-', 'é', '²'][n % 5]),
                4 => e.enter(),
                5 => e.backspace(),
                6 => e.delete(),
                7 => e.delete_word_left(),
                8 => e.move_to(n % (e.text().len() + 1), n.is_multiple_of(3)),
                9 => e.toggle_mark(),
                10 => e.cut(),
                11 => e.paste(),
                12 => e.indent(),
                13 => e.outdent(),
                14 => e.toggle_checkbox(),
                15 => drop(e.undo()),
                16 => drop(e.redo()),
                _ => drop(e.script_selection(Script::Super)),
            }
            if e.text().len() > 4000 {
                e.select_all();
                e.backspace();
            }
            assert!(e.text().is_char_boundary(e.cursor()));
        }
        while e.redo() {}
        let end = e.text().to_owned();
        while e.undo() {}
        assert_eq!(typed(e.text()), start);
        assert_eq!(e.text().matches('Ω').count(), slipped);
        while e.redo() {}
        assert_eq!(e.text(), end);
    }

    #[test]
    fn what_was_not_typed_stays_out_of_undo() {
        let mut e = Editor::new("one\n".into());
        e.move_to(4, false);
        for c in "two x^1".chars() {
            e.type_char(c);
        }
        e.slip_in(4, "> heard\n\n");
        // Typing carries on as if nothing had happened, even in the middle of a power.
        e.type_char('2');
        assert_eq!((e.text(), e.cursor()), ("one\n> heard\n\ntwo x¹²", e.text().len()));
        while e.undo() {}
        assert_eq!((e.text(), e.cursor()), ("one\n> heard\n\n", e.text().len()));
        e.slip_in(11, " more");
        while e.redo() {}
        assert_eq!((e.text(), e.cursor()), ("one\n> heard more\n\ntwo x¹²", e.text().len()));
    }
}
