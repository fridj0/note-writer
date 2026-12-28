//! Subscript and superscript characters.

use std::ops::Range;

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

    /// Convert every character that has this form. If the text is already
    /// entirely in this form, turn it back into normal characters.
    pub fn toggle(self, text: &str) -> String {
        let is_mine = |c: char| self.table().iter().any(|(_, s)| *s == c);
        if text.chars().any(is_mine) && text.chars().all(|c| is_mine(c) || c.is_whitespace()) {
            return text.chars().map(plain).collect();
        }
        text.chars()
            .map(|c| self.convert(plain(c)).unwrap_or(c))
            .collect()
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
    /// The braces hold a character that has no small form.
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
        if head.ends_with('\\') || stacked(head, script) || inside.contains('}') || inside.trim().is_empty() {
            return None;
        }
        if script == Script::Super && inside == "TM" {
            return Some(Typed::Small { range: head.len()..line.len(), text: "™".into(), script, more: false });
        }
        let mut text = String::new();
        for c in inside.chars().filter(|c| !c.is_whitespace()) {
            match script.convert(c) {
                Some(small) => text.push(small),
                None => return Some(Typed::Missing(script, c)),
            }
        }
        return Some(Typed::Small { range: head.len()..line.len(), text, script, more: false });
    }

    let small = |head: &str, script: Script, c: char, end: usize, more: bool| {
        let text = script.convert(c)?.to_string();
        attaches(head, script, c).then_some(Typed::Small { range: head.len()..end, text, script, more })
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
    SUPERSCRIPT.iter().chain(SUBSCRIPT).map(|(_, s)| *s)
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
}
