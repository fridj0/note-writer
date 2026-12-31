//! Subscript and superscript characters.
//!
//! Most are saved as the small characters Unicode has. It has none for some letters, such
//! as the g of `F_{g}`, so those are kept as they're typed and only drawn small.

use std::ops::Range;

use unicode_width::UnicodeWidthChar;

const SUPERSCRIPT: &[(char, char)] = &[
    ('0', '⁰'), ('1', '¹'), ('2', '²'), ('3', '³'), ('4', '⁴'),
    ('5', '⁵'), ('6', '⁶'), ('7', '⁷'), ('8', '⁸'), ('9', '⁹'),
    ('+', '⁺'), ('-', '⁻'), ('=', '⁼'), ('(', '⁽'), (')', '⁾'),
    ('a', 'ᵃ'), ('b', 'ᵇ'), ('c', 'ᶜ'), ('d', 'ᵈ'), ('e', 'ᵉ'),
    ('f', 'ᶠ'), ('g', 'ᵍ'), ('h', 'ʰ'), ('i', 'ⁱ'), ('j', 'ʲ'),
    ('k', 'ᵏ'), ('l', 'ˡ'), ('m', 'ᵐ'), ('n', 'ⁿ'), ('o', 'ᵒ'),
    ('p', 'ᵖ'), ('r', 'ʳ'), ('s', 'ˢ'), ('t', 'ᵗ'), ('u', 'ᵘ'),
    ('v', 'ᵛ'), ('w', 'ʷ'), ('x', 'ˣ'), ('y', 'ʸ'), ('z', 'ᶻ'),
];

const SUBSCRIPT: &[(char, char)] = &[
    ('0', '₀'), ('1', '₁'), ('2', '₂'), ('3', '₃'), ('4', '₄'),
    ('5', '₅'), ('6', '₆'), ('7', '₇'), ('8', '₈'), ('9', '₉'),
    ('+', '₊'), ('-', '₋'), ('=', '₌'), ('(', '₍'), (')', '₎'),
    ('a', 'ₐ'), ('e', 'ₑ'), ('h', 'ₕ'), ('i', 'ᵢ'), ('j', 'ⱼ'),
    ('k', 'ₖ'), ('l', 'ₗ'), ('m', 'ₘ'), ('n', 'ₙ'), ('o', 'ₒ'),
    ('p', 'ₚ'), ('r', 'ᵣ'), ('s', 'ₛ'), ('t', 'ₜ'), ('u', 'ᵤ'),
    ('v', 'ᵥ'), ('x', 'ₓ'),
];

/// Raised capitals that Unicode does have, and most terminals can show. They aren't saved,
/// because the rest of the capitals couldn't be.
const RAISED_CAPITALS: &[(char, char)] = &[
    ('A', 'ᴬ'), ('B', 'ᴮ'), ('D', 'ᴰ'), ('E', 'ᴱ'), ('G', 'ᴳ'),
    ('H', 'ᴴ'), ('I', 'ᴵ'), ('J', 'ᴶ'), ('K', 'ᴷ'), ('L', 'ᴸ'),
    ('M', 'ᴹ'), ('N', 'ᴺ'), ('O', 'ᴼ'), ('P', 'ᴾ'), ('R', 'ᴿ'),
    ('T', 'ᵀ'), ('U', 'ᵁ'), ('V', 'ⱽ'), ('W', 'ᵂ'),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Super,
    Sub,
}

impl Script {
    pub fn name(self) -> &'static str {
        match self {
            Script::Super => "superscript",
            Script::Sub => "subscript",
        }
    }

    fn table(self) -> &'static [(char, char)] {
        match self {
            Script::Super => SUPERSCRIPT,
            Script::Sub => SUBSCRIPT,
        }
    }

    /// The raised or lowered form of `c`, if Unicode has one.
    pub fn convert(self, c: char) -> Option<char> {
        self.table().iter().find(|(p, _)| *p == c).map(|(_, s)| *s)
    }

    /// The character to draw for a small `c`, if there is one. The console fonts have every
    /// letter, with those that Unicode lacks at private numbers that mean nothing elsewhere.
    pub fn draw(self, c: char, own_font: bool) -> Option<char> {
        let raised = || RAISED_CAPITALS.iter().find(|(p, _)| self == Script::Super && *p == c).map(|(_, s)| *s);
        // tools/make_fonts.py has the same numbers.
        let from = if self == Script::Super { 0xE000 } else { 0xE100 };
        let own = || char::from_u32(from + c as u32).filter(|_| own_font && c.is_ascii_alphabetic());
        self.convert(c).or_else(raised).or_else(own)
    }

    /// How small `letters` are written in a note: with small characters if there are enough,
    /// or else like `_{eq}`. Every one of them must have a small form.
    pub fn write(self, letters: &str) -> String {
        let small: Option<String> = letters.chars().map(|c| self.convert(c)).collect();
        let mark = if self == Script::Super { '^' } else { '_' };
        small.unwrap_or_else(|| format!("{mark}{{{letters}}}"))
    }

    /// The text in normal characters, and whether all of it was in this form.
    pub fn read(self, text: &str) -> (String, bool) {
        let mut normal = String::new();
        let (mut mine, mut others) = (false, false);
        let mut add = |c: char, script: Option<Script>| {
            mine |= script == Some(self);
            others |= script != Some(self) && !c.is_whitespace();
            normal.push(plain(c));
        };
        let mut at = 0;
        for k in kept(text) {
            text[at..k.range.start].chars().for_each(|c| add(c, kind(c)));
            text[k.letters].chars().for_each(|c| add(c, Some(k.script)));
            at = k.range.end;
        }
        text[at..].chars().for_each(|c| add(c, kind(c)));
        (normal, mine && !others)
    }

    /// Convert every character that has this form. If the text is already
    /// entirely in this form, turn it back into normal characters.
    pub fn toggle(self, text: &str) -> String {
        let (normal, all_small) = self.read(text);
        if all_small {
            return normal;
        }
        let mut out = String::new();
        let mut small = String::new();
        for c in normal.chars() {
            if self.draw(c, true).is_some() {
                small.push(c);
            } else {
                out += &self.write(&std::mem::take(&mut small));
                out.push(c);
            }
        }
        out + &self.write(&small)
    }
}

/// The normal form of a raised or lowered character; other characters are unchanged.
pub fn plain(c: char) -> char {
    if c.is_ascii() {
        return c;
    }
    SUPERSCRIPT
        .iter()
        .chain(SUBSCRIPT)
        .find(|(_, s)| *s == c)
        .map_or(c, |(p, _)| *p)
}

/// What typing something like `x^2` or `Cr_2O_7^{2+}` just completed.
#[derive(Debug, PartialEq, Eq)]
pub enum Typed {
    /// Put `text` in place of `range`. With `more`, digits typed next belong to it too.
    Small { range: Range<usize>, text: String, script: Script, more: bool },
    /// The braces hold a character that has no small form, or only one in nw's own font.
    Missing(Script, char),
}

/// Look for a finished `^` or `_` at the end of `line`, the line up to the last typed character.
///
/// Braces always count. Without them, it has to look like maths or chemistry, so that names
/// such as `my_file_2` stay as they are.
pub fn typed(line: &str) -> Option<Typed> {
    let last = line.chars().next_back()?;
    let before = &line[..line.len() - last.len_utf8()];
    if before.matches('`').count() % 2 == 1 {
        return None;
    }
    if last == '}' {
        let (start, inside) = before.rsplit_once('{')?;
        let (head, script) = split_mark(start)?;
        if head.ends_with('\\') || stacked(&settled(head), script) || inside.contains('}') || inside.trim().is_empty() {
            return None;
        }
        if script == Script::Super && inside == "TM" {
            return Some(Typed::Small { range: head.len()..line.len(), text: "™".into(), script, more: false });
        }
        let letters: String = inside.chars().filter(|c| !c.is_whitespace()).collect();
        if let Some(c) = letters.chars().find(|c| script.draw(*c, true).is_none()) {
            return Some(Typed::Missing(script, c));
        }
        let text = script.write(&letters);
        if text == line[head.len()..] {
            let c = letters.chars().find(|c| script.draw(*c, false).is_none())?;
            return Some(Typed::Missing(script, c));
        }
        return Some(Typed::Small { range: head.len()..line.len(), text, script, more: false });
    }

    let small = |head: &str, script: Script, c: char, end: usize, more: bool| {
        let text = script.convert(c)?.to_string();
        attaches(&settled(head), script, c).then_some(Typed::Small { range: head.len()..end, text, script, more })
    };
    if let Some((head, script)) = split_mark(before) {
        let number = last.is_ascii_digit() || (script == Script::Super && "+-".contains(last));
        let letter = script == Script::Super && last.is_ascii_lowercase();
        return if number || letter { small(head, script, last, line.len(), number) } else { None };
    }
    // A letter after "_" might be the start of a longer name, so it waits for the word to end.
    if last.is_alphanumeric() || last == '_' {
        return None;
    }
    let letter = before.chars().next_back().filter(char::is_ascii_lowercase)?;
    match split_mark(&before[..before.len() - 1])? {
        (head, Script::Sub) => small(head, Script::Sub, letter, before.len(), false),
        _ => None,
    }
}

fn split_mark(text: &str) -> Option<(&str, Script)> {
    let sub = || Some((text.strip_suffix('_')?, Script::Sub));
    text.strip_suffix('^').map(|head| (head, Script::Super)).or_else(sub)
}

/// Something small that's kept as it's typed, because of a letter that Unicode has no small
/// form of: `K_{eq}`, or `v_f` if it's only one letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// All of it, from the `^` or `_`.
    pub range: Range<usize>,
    pub letters: Range<usize>,
    pub script: Script,
}

impl Kept {
    pub fn braces(&self) -> bool {
        self.letters.end < self.range.end
    }

    /// The same thing in a text that has `by` more bytes before it.
    pub fn moved(self, by: usize) -> Kept {
        let add = |r: Range<usize>| r.start + by..r.end + by;
        Kept { range: add(self.range), letters: add(self.letters), ..self }
    }
}

/// `line` with one small character in place of each thing that's drawn small.
fn settled(line: &str) -> String {
    let mut out = line.to_owned();
    for k in kept(line).into_iter().rev() {
        out.replace_range(k.range, if k.script == Script::Super { "¹" } else { "₁" });
    }
    out
}

/// Everything in `line` that's kept as it's typed and drawn small.
pub fn kept(line: &str) -> Vec<Kept> {
    let mut found = Vec::new();
    // The line so far, with one small character in place of each thing found.
    let mut head = String::new();
    let mut at = 0;
    while let Some(step) = line[at..].find(['^', '_']) {
        head += &line[at..at + step];
        at += step;
        let mark = &line[at..at + 1];
        let script = if mark == "^" { Script::Super } else { Script::Sub };
        let len = kept_len(&head, script, &line[at + 1..]);
        if let Some(len) = len {
            let end = at + 1 + len;
            let letters = if len > 1 { at + 2..end - 1 } else { at + 1..end };
            found.push(Kept { range: at..end, letters, script });
            head.push(if script == Script::Super { '¹' } else { '₁' });
            at = end;
        } else {
            head += mark;
            at += 1;
        }
    }
    found
}

/// The length of what's kept and drawn small in `rest`, which comes after a `^` or `_`.
fn kept_len(head: &str, script: Script, rest: &str) -> Option<usize> {
    let braces = rest.strip_prefix('{').and_then(|r| r.split_once('}'));
    let letters = braces.map_or(rest.get(..1)?, |(inside, _)| inside);
    let small = letters.chars().all(|c| script.draw(c, true).is_some());
    if !small || letters.chars().all(|c| script.convert(c).is_some()) {
        return None;
    }
    let len = if braces.is_some() { letters.len() + 2 } else { 1 };
    let next = rest[len..].chars().next();
    // An accent would go on the brace or the letter, so that's something else.
    if next.is_some_and(|c| !c.is_ascii() && c.width() == Some(0)) {
        return None;
    }
    if braces.is_some() {
        return (!head.ends_with('\\') && !stacked(head, script)).then_some(len);
    }
    let c = letters.chars().next()?;
    // Not the start of a longer word, or of a name like a_b_c.
    let ends = next.is_none_or(|n| !(n.is_alphanumeric() && plain(n) == n || n == if script == Script::Super { '^' } else { '_' }));
    // T_C, but not FILE_C.
    let initials = head.bytes().rev().take_while(u8::is_ascii_alphabetic).count();
    let fits = script == Script::Super || c.is_ascii_lowercase() || initials <= 1;
    (ends && fits && attaches(head, script, c)).then_some(len)
}

/// Whether `c` after a `^` or `_` belongs to the end of `head`, rather than being
/// part of a name, a link or Markdown.
fn attaches(head: &str, script: Script, c: char) -> bool {
    let joins = |b: char| b.is_alphanumeric() || b == ')' || b == ']' || plain(b) != b;
    let word = head.rsplit(char::is_whitespace).next().unwrap_or_default();
    if !head.ends_with(joins) || stacked(head, script) || word.contains("://") || word.starts_with("www.") {
        return false;
    }
    let name = &word[word.trim_end_matches(|b: char| b.is_ascii_lowercase()).len()..];
    let longest = if c.is_ascii_digit() { 2 } else { 1 };
    script == Script::Super || (!word.contains('_') && (name.len() <= longest || name == "log"))
}

/// Whether `head` already ends in this small form, or in one still written like ^2.
/// Turning x²^3 into x²³ would change what it means.
fn stacked(head: &str, script: Script) -> bool {
    let power = head.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    head.chars().next_back().is_some_and(|c| kind(c) == Some(script))
        || (script == Script::Super && power.len() < head.len() && power.trim_end_matches('-').ends_with('^'))
}

/// Whether `c` is raised or lowered.
pub fn kind(c: char) -> Option<Script> {
    [Script::Super, Script::Sub].into_iter().find(|s| s.table().iter().any(|(_, small)| *small == c))
}

/// Every raised or lowered character, for checking the console font covers them.
#[cfg(test)]
pub fn all() -> impl Iterator<Item = char> {
    let letters = ('A'..='z').filter(char::is_ascii_alphabetic);
    let drawn = letters.flat_map(|c| [Script::Super, Script::Sub].map(|s| s.draw(c, true).unwrap()));
    SUPERSCRIPT.iter().chain(SUBSCRIPT).map(|(_, s)| *s).chain(drawn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_and_reverses() {
        assert_eq!(Script::Sub.toggle("2"), "₂");
        assert_eq!(Script::Super.toggle("-3"), "⁻³");
        assert_eq!(Script::Super.toggle("⁻³"), "-3");
        assert_eq!(Script::Super.toggle("₂"), "²");
        assert_eq!(Script::Sub.convert('O'), None);
    }

    #[test]
    fn every_character_maps_back() {
        for (p, s) in SUPERSCRIPT.iter().chain(SUBSCRIPT) {
            assert_eq!(plain(*s), *p);
        }
    }

    /// The line with what's drawn small in brackets.
    fn show(line: &str) -> String {
        let mut out = line.to_owned();
        for k in kept(line).into_iter().rev() {
            out.replace_range(k.range, &format!("[{}]", &line[k.letters]));
        }
        out
    }

    #[test]
    fn letters_without_a_small_form_are_kept() {
        for (line, wanted) in [
            ("F_{g} = mg, v_f and K_{eq}", "F[g] = mg, v[f] and K[eq]"),
            ("K_c, K_b K_w (T_C) pK_b log_b", "K[c], K[b] K[w] (T[C]) pK[b] log[b]"),
            ("F_g+F_d=v_f², v_f^2 x_b^T", "F[g]+F[d]=v[f]², v[f]^2 x[b][T]"),
            ("A^T A^{T} e^q (AB)^{-T}", "A[T] A[T] e[q] (AB)[-T]"),
            ("C_{max}^{TS} _{C}", "C_{max}[TS] [C]"),
            ("x^{C}^{D}", "x[C]^{D}"),
        ] {
            assert_eq!(show(line), wanted);
        }
        for same in [
            // These have small characters of their own.
            "x_{2} x^{2} v_{max} x_n x^n",
            "my_file_b is_b FILE_C a_b_c _b_ x_by MAX_WIDTH",
            "x\\_{C} x_{C D} x_{C.} x_{} x_{C ^C ^_^ x_{é}",
            "x₂_{C} x_{C}\u{301} https://a.nz/x_b",
        ] {
            assert_eq!(show(same), same);
        }
    }

    #[test]
    fn writes_and_toggles_kept_letters() {
        assert_eq!((Script::Sub.write("max"), Script::Sub.write("eq")), ("ₘₐₓ".into(), "_{eq}".into()));
        for (script, normal, small) in [
            (Script::Sub, "eq", "_{eq}"),
            (Script::Super, "T", "^{T}"),
            (Script::Sub, "max eq 2C", "ₘₐₓ _{eq} _{2C}"),
        ] {
            assert_eq!(script.toggle(normal), small);
            assert_eq!(script.toggle(small), normal);
        }
        assert_eq!(Script::Super.toggle("_{C}"), "^{C}");
        assert_eq!(Script::Sub.toggle("2.C!"), "₂._{C}!");
    }

    #[test]
    fn draws_every_letter() {
        let drawn: std::collections::HashSet<char> = all().collect();
        assert_eq!(drawn.len(), 2 * (52 + 15));
        assert_eq!((Script::Super.draw('T', false), Script::Sub.draw('T', false)), (Some('ᵀ'), None));
        assert_eq!((Script::Super.draw('C', true), Script::Sub.draw('b', true)), (Some('\u{E043}'), Some('\u{E162}')));
        assert_eq!(Script::Sub.draw('!', true), None);
    }
}
