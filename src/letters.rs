//! Letters in sums: ones given a value further up the note, the usual symbols of constants, and
//! algebra with the rest. It rewrites a sum so that qalc can only read it one way.

use crate::calc::{FUNCTIONS, PARTICLES, is_unit, number_len, plain_digit};
use crate::known;
use crate::script::{self, Script};
use crate::words;

/// Unknown letters are swapped for these while a sum is put together, so that nothing else
/// takes them for units or words. qalc gets their names in quotes.
const STAND_IN: u32 = 0xE000;
/// Several letters that are one name, unlike the "ma" in F = ma.
const NAMES: &[&str] = &[
    "KE", "PE", "GPE", "EPE", "SPE", "ME", "TE", "pH", "pOH", "pKa", "pKb",
    "avg", "sum", "min", "max", "net", "tot", "vol", "len", "tax", "tip", "pay", "age", "day",
];
/// Short words that aren't letters multiplied, unless they're right after a number, as in 2as.
const LITTLE_WORDS: &[&str] = &[
    "of", "the", "is", "and", "or", "to", "in", "for", "by", "so", "if", "as", "no", "we", "my", "he", "do", "go", "us", "up",
    "on", "its", "are", "was", "has", "not", "but", "you", "all", "per", "than", "off", "out", "one", "two", "how", "why", "who",
];
/// What can come before the name in something like "let x = 4".
const BEFORE_NAME: &[&str] = &[
    "let", "given", "so", "then", "if", "where", "when", "with", "and", "say", "take", "now", "thus", "hence", "but",
    "solve", "find", "simplify", "expand",
];
/// Words that split a line into parts, each with an equation of its own.
const BETWEEN: &[&str] = &[" and ", " where ", " when ", " if ", " with ", " given ", " so ", " then "];
/// Give up on sums that lead to more steps than anyone would write.
const MOST_STEPS: usize = 3000;

/// What the lines above say about letters.
#[derive(Default)]
pub struct Letters {
    given: Vec<Given>,
    /// Everything with an equals sign in it, from the top down.
    pub equations: Vec<String>,
}

struct Given {
    key: String,
    /// For f(x), the x.
    of: Option<String>,
    /// None if it isn't a single value, as in "x = 2 or -2".
    value: Option<String>,
    equation: usize,
}

/// How to read a sum.
#[derive(Clone, Default)]
pub struct How {
    /// The letter being solved for, which is left unknown.
    pub target: Option<String>,
    /// An equation that can't be used, because it's the one being solved.
    pub without: Option<usize>,
    /// Take "ma" as m times a, even if neither is known.
    pub loose: bool,
    /// Take letters such as c for the constants they usually stand for.
    pub constants: bool,
    /// The letter that all of this is the value of, if there is one.
    pub value_of: Option<String>,
    /// See `Calc::pemdas`.
    pub pemdas: bool,
}

/// A sum, ready for qalc.
#[derive(Debug, Default)]
pub struct Read {
    pub sum: String,
    /// The names of the letters without a value.
    pub unknown: Vec<String>,
    /// Whether any letter was swapped for its value.
    pub given: bool,
    /// Whether any symbol was taken for a constant that people might not have meant.
    pub constants: bool,
    /// Whether qalc would have read it differently without this.
    pub special: bool,
    pub note: Option<String>,
}

/// `sum` with the names of its unknown letters put back, in quotes for qalc.
pub fn quoted(sum: &str, names: &[String]) -> String {
    let mut out = String::new();
    for c in sum.chars() {
        match (c as u32).checked_sub(STAND_IN).and_then(|i| names.get(i as usize)) {
            Some(name) => out.extend(["\"", name, "\""]),
            None => out.push(c),
        }
    }
    out
}

impl Read {
    /// What stands in for the letter `name` in the sum.
    pub fn stand_in(&self, name: &str) -> Option<char> {
        let at = self.unknown.iter().position(|n| key(n) == key(name))?;
        char::from_u32(STAND_IN + at as u32)
    }
}

/// A letter or word at the start of some text, perhaps with something small after it: v₀.
struct Name<'t> {
    word: &'t str,
    small: String,
    len: usize,
}

fn name(text: &str) -> Option<Name<'_>> {
    let end = text.find(|c: char| !c.is_alphabetic() || script::kind(c).is_some()).unwrap_or(text.len());
    let (word, rest) = text.split_at(end);
    if word.is_empty() {
        return None;
    }
    let until = |stop: fn(char) -> bool| rest.find(stop).unwrap_or(rest.len());
    let small_len = until(|c| script::kind(c) != Some(Script::Sub));
    let (small, len) = if small_len > 0 {
        (rest[..small_len].chars().map(script::plain).collect(), small_len)
    } else if let Some(inside) = rest.strip_prefix("_{") {
        inside.find('}').map_or((String::new(), 0), |end| (inside[..end].to_owned(), end + 3))
    } else if let Some(after) = rest.strip_prefix('_') {
        let mut len = after.find(|c: char| !c.is_alphanumeric() || script::kind(c).is_some()).unwrap_or(after.len());
        // The V of "C_1V_1" is the next name.
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            len = digits;
        }
        (after[..len].to_owned(), if len > 0 { len + 1 } else { 0 })
    } else {
        let len = until(|c| !c.is_ascii_digit());
        (rest[..len].to_owned(), len)
    };
    Some(Name { word, small, len: end + len })
}

/// "v₀", "v_0" and "v0" are the same, and so are "Mass" and "mass". But M isn't m.
fn key(text: &str) -> String {
    let Some(name) = name(text) else { return text.to_owned() };
    let long = name.word.chars().count() > 1;
    (if long { name.word.to_lowercase() } else { name.word.to_owned() }) + &name.small
}

/// The key of `text`, if it's nothing but a name.
pub fn only_name(text: &str) -> Option<String> {
    let text = text.trim();
    name(text).filter(|n| n.len == text.len() && !n.word.is_empty()).map(|_| key(text))
}

/// `line` without what marks it as an item in a list.
pub fn strip_marks(line: &str) -> &str {
    let mut line = line.trim();
    loop {
        let before = line;
        for mark in ["- [ ] ", "- [x] ", "- ", "* ", "+ ", "> ", "# "] {
            line = line.strip_prefix(mark).unwrap_or(line).trim_start();
        }
        // "1." and "a)".
        let item = line.trim_start_matches('(');
        let len = item.chars().take_while(|c| c.is_ascii_alphanumeric()).count();
        let digits = item[..len].bytes().all(|b| b.is_ascii_digit());
        if (1..=2).contains(&len)
            && let Some(rest) = item[len..].strip_prefix(')').or_else(|| item[len..].strip_prefix('.').filter(|_| digits))
            && rest.starts_with(' ')
            && rest.trim_start().starts_with(|c: char| c.is_alphanumeric() || "(-√".contains(c))
        {
            line = rest.trim_start();
        }
        if line == before {
            return line;
        }
    }
}

/// `line` without any marks, a label, or words like "let".
pub fn strip_label(line: &str) -> &str {
    let mut line = line;
    loop {
        let before = line;
        line = strip_marks(line);
        if let Some((word, rest)) = line.split_once(' ')
            && BEFORE_NAME.contains(&word.to_lowercase().trim_end_matches([',', ':']))
        {
            line = rest.trim_start();
        }
        if let Some(at) = line.rfind(": ") {
            line = line[at + 2..].trim_start();
        }
        if line == before {
            return line;
        }
    }
}

/// The parts of a line that could each be an equation, as in "m = 5 kg, a = 2 m/s²".
pub fn parts(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut from, mut depth) = (0, 0i32);
    let mut i = 0;
    while let Some(c) = line[i..].chars().next() {
        let mut skip = c.len_utf8();
        let between = BETWEEN.iter().find(|w| line[i..].starts_with(**w)).filter(|_| depth <= 0);
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth <= 0 && !thousands(line, i) => {
                parts.push(&line[from..i]);
                from = i + 1;
            }
            ';' => {
                parts.push(&line[from..i]);
                from = i + 1;
            }
            ' ' if let Some(word) = between => {
                parts.push(&line[from..i]);
                // The space at the end might start the next one of these.
                skip = word.len() - 1;
                from = i + skip;
            }
            _ => {}
        }
        i += skip;
    }
    parts.push(&line[from..]);
    parts
}

/// Whether the comma at `at` is inside a number like 1,000.
fn thousands(line: &str, at: usize) -> bool {
    let digits = line[at + 1..].bytes().take_while(u8::is_ascii_digit).count();
    digits == 3 && line[..at].ends_with(|c: char| c.is_ascii_digit())
}

/// Where the first equals sign in `text` is, and how long it is.
fn equals(text: &str) -> Option<(usize, usize)> {
    let (at, sign) = text.match_indices(['=', '≈']).next()?;
    let after = &text[at + sign.len()..];
    let comparing = text[..at].ends_with(['<', '>', '!', ':', '=']) || after.starts_with(['=', '>']);
    (!comparing).then_some((at, sign.len()))
}

impl Letters {
    pub fn above(text: &str) -> Letters {
        let mut letters = Letters::default();
        for line in text.lines().filter(|l| l.contains(['=', '≈'])) {
            for part in parts(line) {
                letters.add(part);
            }
        }
        letters
    }

    /// Take in one equation, if that's what `part` is.
    pub fn add(&mut self, part: &str) {
        let mut part = words::usual(&part.replace('`', ""), true);
        // Bold, rather than 2**3.
        if !part.contains(|c: char| c.is_ascii_digit()) || part.trim_start().starts_with("**") || part.contains("= **") {
            part = part.replace("**", "");
        }
        let part = strip_label(&part).trim_end_matches(['.', ' ', '?']);
        let Some((at, len)) = equals(part) else { return };
        let (left, value) = (part[..at].trim(), part[at + len..].trim());
        if left.is_empty() || value.is_empty() {
            return;
        }
        let equation = self.equations.len();
        self.equations.push(part.to_owned());
        if let Some(inside) = left.strip_suffix(')')
            && let Some((function, of)) = inside.split_once('(')
            && let (Some(function), Some(of)) = (only_name(last_word(function)), only_name(of))
            && !FUNCTIONS.contains(&function.as_str())
        {
            let value = value.split(['=', '≈']).next().unwrap_or(value).trim().to_owned();
            self.given.push(Given { key: function, of: Some(of), value: Some(value), equation });
            return;
        }
        // "the mass m = 5 kg" is about m, but "2 m = 5 kg" isn't.
        let name = last_word(left);
        let words = left[..left.len() - name.len()].split_whitespace().all(|w| {
            w.chars().all(|c| c.is_alphabetic() || "'’-,".contains(c)) && (w.chars().count() > 1 || ["a", "A", "I"].contains(&w))
        });
        let Some(key) = only_name(name).filter(|_| words) else { return };
        // The m of mgh = ½mv² shows that those are three letters.
        let short = (2..4).contains(&name.chars().count()) && name.chars().all(char::is_lowercase) && !NAMES.contains(&name);
        if short && !is_number(value) && name.chars().any(|c| plain_words(value).iter().any(|w| w.len() < 4 && w.contains(c))) {
            return;
        }
        let value = (!value.contains(" or ")).then(|| best_value(value, &key));
        // "x = x + 1" is an equation, or code, but doesn't say what x is.
        let itself = |v: &String| {
            let how = How { target: Some(key.clone()), loose: true, ..How::default() };
            Letters::default().read(v, how).is_some_and(|r| r.stand_in(&key).is_some())
        };
        if value.as_ref().is_some_and(|v| v.contains(&name[..first_len(name)]) && !is_number(v) && itself(v)) {
            return;
        }
        self.given.push(Given { key, of: None, value, equation });
    }

    /// Whether `key` has been given a value.
    pub fn has(&self, key: &str) -> bool {
        self.given.iter().any(|g| g.key == key && g.of.is_none())
    }

    /// Only what was given as a number, without anything like y = 2x.
    pub fn numeric(&self) -> Letters {
        let given = self.given.iter().filter(|g| g.of.is_none() && g.value.as_deref().is_some_and(is_number));
        let given = given.map(|g| Given { key: g.key.clone(), of: None, value: g.value.clone(), equation: g.equation });
        Letters { given: given.collect(), equations: Vec::new() }
    }

    /// What `key` could be, if that was last given as something like "2 or 3".
    pub fn either(&self, key: &str) -> Option<Vec<&str>> {
        let given = self.given.iter().rfind(|g| g.key == key && g.of.is_none()).filter(|g| g.value.is_none())?;
        // "x = 2 or x = 3" too.
        let options = self.equations[given.equation].split(" or ").map(|part| part.rsplit(['=', '≈']).next().unwrap_or(part).trim());
        Some(options.collect())
    }

    fn has_function(&self, key: &str) -> bool {
        self.given.iter().any(|g| g.key == key && g.of.is_some())
    }

    /// Read `text`, which can be an equation. None if some of it isn't part of a sum.
    pub fn read(&self, text: &str, how: How) -> Option<Read> {
        let mut reader = Reader { letters: self, how, before: Vec::new(), bound: Vec::new(), out: Read::default(), steps: 0, deep: 0, defining: None, in_power: false };
        let mut sum = String::new();
        let sides: Vec<&str> = text.split(['=', '≈']).collect();
        if sides.len() > 2 {
            return None;
        }
        for (i, side) in sides.iter().enumerate() {
            let whole = side.trim();
            reader.defining = sides.get(1 - i).and_then(|other| only_name(other)).or(reader.how.value_of.clone());
            let lone = only_name(whole).filter(|key| {
                sides.len() > 1 && (!reader.knows(key) || reader.how.target.as_ref() == Some(key)) && reader.one_name(whole, i > 0, text)
            });
            if i > 0 {
                sum.push('=');
            }
            sum += &match lone {
                Some(_) => reader.unknown(whole),
                None => reader.whole(side, true)?,
            };
        }
        let mut read = reader.out;
        read.sum = sum;
        // Something like F/F can leave names that aren't in the sum any more.
        Some(read)
    }

    /// The equations that say something about `key`, nearest first. For each: where it is,
    /// and its two sides. The second is what `key` was said to be, if it's as simple as that.
    pub fn about(&self, key: &str) -> Vec<(usize, String, bool)> {
        let mut found = Vec::new();
        let nothing = Letters::default();
        let mut indirect = Vec::new();
        for (i, equation) in self.equations.iter().enumerate().rev() {
            let how = How { target: Some(key.to_owned()), without: Some(i), loose: true, ..How::default() };
            // f(x) = 2x + 1 says nothing about x.
            if self.given.iter().any(|g| g.equation == i && g.of.as_deref() == Some(key)) {
                continue;
            }
            let sides: Vec<&str> = equation.split(['=', '≈']).map(str::trim).collect();
            if let Some(given) = self.given.iter().find(|g| g.equation == i && g.key == key && g.of.is_none()) {
                if let Some(value) = &given.value {
                    found.push((i, value.clone(), true));
                }
                continue;
            }
            let mentions = |letters: &Letters, side: &str| letters.read(side, how.clone()).is_some_and(|r| r.stand_in(key).is_some());
            let direct = sides.iter().any(|side| mentions(&nothing, side));
            let Some(side) = sides.iter().find(|side| mentions(self, side)) else { continue };
            // In "KE = ½mv² = 36 J", the number says the most.
            let other = sides.iter().rfind(|s| **s != *side && is_number(s)).or_else(|| sides.iter().find(|s| **s != *side));
            if let Some(other) = other {
                let mut sides = [*side, *other];
                sides.sort_by_key(|s| s.as_ptr());
                // What F = ma says about a is worth more than what F = 10 N does.
                let list = if direct { &mut found } else { &mut indirect };
                list.push((i, sides.join(" = "), false));
            }
        }
        found.append(&mut indirect);
        found
    }
}

/// Whether `text` starts with a digit and has no letters that aren't units.
fn is_number(text: &str) -> bool {
    let read = Letters::default().read(text, How::default());
    read.is_some_and(|r| r.unknown.is_empty() && !r.constants)
}

/// The words in `text`, without any small letters.
pub fn plain_words(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphabetic() || script::kind(c).is_some()).filter(|w| !w.is_empty()).collect()
}

fn first_len(text: &str) -> usize {
    text.chars().next().map_or(0, char::len_utf8)
}

fn last_word(text: &str) -> &str {
    text.trim().rsplit(char::is_whitespace).next().unwrap_or_default()
}

/// The part of "½mv² = 36 J" that says the most.
fn best_value(value: &str, name: &str) -> String {
    let parts: Vec<&str> = value.split(['=', '≈']).map(str::trim).filter(|p| !p.is_empty()).collect();
    let best = parts.iter().rfind(|p| is_number(p)).or(parts.first()).copied().unwrap_or_default();
    // "5 kg (the mass of the box)"
    let best = match best.rfind(" (") {
        Some(at) if best.ends_with(')') && best[at..].split(|c: char| !c.is_alphabetic()).any(|w| w.len() > 2 && !is_unit(w)) => &best[..at],
        _ => best,
    };
    // A temperature in "C" isn't an electric charge.
    if name.starts_with(['T', 't'])
        && let Some(number) = best.strip_suffix(['C', 'F']).map(str::trim_end)
        && number_len(number.trim_start_matches(['-', '−'])) == number.trim_start_matches(['-', '−']).len()
        && !number.is_empty()
    {
        return format!("{number} °{}", &best[best.len() - 1..]);
    }
    best.to_owned()
}

/// A place in a sum, and what's worth knowing about all of it.
struct Text<'t> {
    text: &'t str,
    at: usize,
    /// Inside something like max(1, 2), where a comma doesn't belong to a number.
    listing: bool,
    /// Inside |x|.
    bars: bool,
    /// It's just a number and a letter, like "2m".
    lone: bool,
    /// Letters with a value that can't be units.
    letters: bool,
    /// Units that can't be letters.
    units: bool,
    /// It's just a number and its units, like "6.7e-11 N m^2/kg^2".
    quantity: bool,
}

impl<'t> Text<'t> {
    fn rest(&self) -> &'t str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn space(&mut self) -> bool {
        let before = self.at;
        self.at += self.rest().len() - self.rest().trim_start().len();
        self.at > before
    }

    fn take(&mut self, what: &str) -> bool {
        let found = self.rest().starts_with(what);
        if found {
            self.at += what.len();
        }
        found
    }
}

/// Whether there are no letters or units in part of a sum, only numbers and maybe functions.
fn only_numbers(text: &str) -> bool {
    let words = text.split(|c: char| !c.is_alphabetic() || script::kind(c).is_some());
    words.filter(|w| !w.is_empty()).all(|w| FUNCTIONS.contains(&w) && w != "sec")
}

struct Product {
    text: String,
    /// It's a plain number, with no unit.
    number: bool,
    /// Its parts, if there are several.
    split: Option<Split>,
}

struct Split {
    first: String,
    /// The first part is a plain number.
    number: bool,
    /// Where the first part ends in the text.
    end: usize,
    /// The other parts multiplied, and how many there are.
    after: String,
    things: usize,
}

struct Factor {
    text: String,
    number: bool,
}

struct Reader<'l> {
    letters: &'l Letters,
    how: How,
    /// Letters being looked up, and how many of the given values came before each.
    before: Vec<(String, usize)>,
    /// What the x of f(x) is right now.
    bound: Vec<(String, String)>,
    out: Read,
    steps: usize,
    deep: usize,
    /// The letter that the text being read is the value of.
    defining: Option<String>,
    /// Whether what's being read comes straight after "^".
    in_power: bool,
}

impl Reader<'_> {
    /// Whether `key` has a value here, or is what's being looked for.
    fn knows(&self, key: &str) -> bool {
        self.how.target.as_deref() == Some(key) || self.bound.iter().any(|(k, _)| k == key) || self.letters.has(key)
    }

    /// Whether `word` has to be a few letters multiplied, because they're known or looked for.
    fn is_product(&self, word: &str) -> bool {
        let letters: Vec<String> = word.chars().map(String::from).collect();
        let target = letters.iter().any(|l| self.how.target.as_ref() == Some(l));
        (2..4).contains(&letters.len()) && !NAMES.contains(&word) && (target || letters.iter().all(|l| self.knows(l)))
    }

    /// Whether one side of an equation is a name, like the KE of KE = ½mv², and not the ma of
    /// ma = F.
    fn one_name(&self, side: &str, right: bool, equation: &str) -> bool {
        let Some(name) = name(side) else { return false };
        let letters: Vec<String> = name.word.chars().map(String::from).collect();
        if NAMES.contains(&name.word) || !name.small.is_empty() || letters.len() < 2 {
            return true;
        }
        let small = |l: &String| l.chars().all(char::is_lowercase);
        if self.is_product(name.word) {
            return false;
        }
        if right {
            return letters.len() > 3 && letters.iter().all(small);
        }
        if !small(&letters[0]) {
            return letters.len() > 2 || small(&letters[1]);
        }
        // The m of mgh = ½mv² shows that those are three letters.
        let elsewhere = equation.replacen(side, "", 1);
        letters.iter().all(small) && !letters.iter().any(|l| self.knows(l) || elsewhere.contains(l.as_str()))
    }

    fn unknown(&mut self, name: &str) -> String {
        let at = self.out.unknown.iter().position(|n| key(n) == key(name)).unwrap_or_else(|| {
            self.out.unknown.push(tidy_name(name));
            self.out.unknown.len() - 1
        });
        char::from_u32(STAND_IN + at as u32).unwrap_or('?').into()
    }

    /// The value of the letter called `name`, or what stands in for it.
    fn letter(&mut self, name: &str) -> Option<String> {
        let key = key(name);
        if let Some((_, value)) = self.bound.iter().rev().find(|(k, _)| *k == key) {
            return Some(value.clone());
        }
        self.steps += 1;
        if self.steps > MOST_STEPS || self.deep > 30 {
            return None;
        }
        if self.how.target.as_ref() == Some(&key) {
            return Some(self.unknown(name));
        }
        let limit = self.before.iter().rev().find(|(k, _)| *k == key).map_or(usize::MAX, |(_, n)| *n);
        let letters = self.letters;
        for (i, given) in letters.given.iter().enumerate().rev() {
            if i >= limit || given.key != key || given.of.is_some() || Some(given.equation) == self.how.without {
                continue;
            }
            let Some(value) = &given.value else { break };
            let unknown = self.out.unknown.len();
            let bound = std::mem::take(&mut self.bound);
            let defining = self.defining.replace(key.clone());
            self.before.push((key.clone(), i));
            self.deep += 1;
            let read = self.whole(value, false);
            self.deep -= 1;
            self.before.pop();
            (self.bound, self.defining) = (bound, defining);
            if let Some(read) = read {
                self.out.given = true;
                return Some(in_brackets(read));
            }
            self.out.unknown.truncate(unknown);
        }
        Some(self.unknown(name))
    }

    /// Read all of `text`. The outermost sum can end with a unit to give the answer in.
    fn whole(&mut self, text: &str, outermost: bool) -> Option<String> {
        let mut t = Text { text, at: 0, listing: false, bars: false, lone: false, letters: false, units: false, quantity: false };
        self.look_over(&mut t);
        let mut sum = self.sum(&mut t)?;
        t.space();
        let left = t.rest();
        if left.is_empty() {
            return Some(sum);
        }
        let to = ["in ", "to ", "as ", "into "].iter().find_map(|w| left.strip_prefix(w)).filter(|_| outermost)?;
        let units = to.split(|c: char| !c.is_alphabetic() || script::kind(c).is_some()).filter(|w| !w.is_empty());
        let others = ["a", "of", "base", "units", "percent", "percentage", "fraction", "scientific", "and", "square", "cubic", "per"];
        if to.trim().is_empty() || !units.clone().all(|w| is_unit(w) || others.contains(&w) || PARTICLES.contains(&w)) {
            return None;
        }
        // Just one pair of brackets isn't needed, and would hide a temperature.
        if let Some(inside) = sum.strip_prefix('(').and_then(|s| s.strip_suffix(')')).filter(|s| !s.contains(['(', ')'])) {
            sum = inside.to_owned();
        }
        Some(format!("{sum} in {to}"))
    }

    /// Look through `t` for what decides whether a letter after a number is a unit.
    fn look_over(&self, t: &mut Text) {
        let text = t.text.trim();
        let number = number_len(text);
        let rest = text[number..].trim_start();
        t.lone = number > 0 && name(rest).is_some_and(|n| rest[n.len..].chars().all(|c| script::kind(c) == Some(Script::Super)));
        let words: Vec<&str> = rest.split(|c: char| !c.is_alphabetic() || script::kind(c).is_some()).filter(|w| !w.is_empty()).collect();
        let others = |c: char| c.is_alphabetic() || c.is_ascii_digit() || " */^·⋅-()".contains(c) || script::kind(c).is_some();
        t.quantity = number > 0 && words.len() > 1 && words.iter().all(|w| is_unit(w)) && rest.contains('/') && rest.chars().all(others) && !rest.contains(" * ");
        let (mut at, mut after_number, mut in_unit) = (0, false, false);
        while let Some(c) = text[at..].chars().next() {
            let len = number_len(&text[at..]);
            if len > 0 {
                (after_number, in_unit) = (true, false);
                at += len;
            } else if let Some(n) = name(&text[at..]) {
                let known = self.knows(&key(&text[at..at + n.len]));
                let unit = (after_number || in_unit) && is_unit(n.word);
                if unit && !known {
                    t.units = true;
                } else if !unit {
                    t.letters |= known || n.word.chars().any(|c| self.knows(&c.to_string())) || known::symbol(&text[at..at + n.len]).is_some();
                }
                (after_number, in_unit) = (false, unit);
                at += n.len;
            } else {
                in_unit &= "/*·^".contains(c) || script::kind(c).is_some();
                after_number &= c == ' ';
                at += c.len_utf8();
            }
        }
    }

    fn sum(&mut self, t: &mut Text) -> Option<String> {
        let mut out = String::new();
        loop {
            t.space();
            let mut signs = 0;
            while let Some(sign) = t.peek().filter(|c| "+-−–".contains(*c)) {
                out.push(if sign == '+' { '+' } else { '-' });
                t.at += sign.len_utf8();
                t.space();
                signs += 1;
            }
            if signs > 2 {
                return None;
            }
            out += &self.term(t)?;
            let end = t.at;
            t.space();
            if !t.peek().is_some_and(|c| "+-−–".contains(c)) {
                t.at = end;
                return Some(out);
            }
        }
    }

    fn term(&mut self, t: &mut Text) -> Option<String> {
        t.space();
        let start = t.at;
        let first = self.product(t)?;
        let (mut out, mut number) = (first.text, first.number);
        loop {
            let end = t.at;
            let spaced = t.space();
            let rest = t.rest();
            let times = spaced && self.times(t);
            let divide = rest.starts_with(['/', '÷']);
            if rest.starts_with("//") {
                t.at += 2;
                out = format!("{out}//{}", self.product(t)?.text);
                number = false;
            } else if times || rest.starts_with(['*', '×', '·', '⋅']) {
                t.at += rest.chars().next().map_or(0, char::len_utf8);
                let right = self.product(t)?;
                out = format!("{out}*{}", right.text);
                number = right.number;
            } else if spaced && rest.starts_with("mod ") {
                t.at += 4;
                out = format!("({out}) mod {}", self.product(t)?.text);
                number = false;
            } else if divide {
                let top = t.text[start..end].trim();
                t.at += rest.chars().next().map_or(0, char::len_utf8);
                t.space();
                let from = t.at;
                let right = self.product(t)?;
                let bottom = &t.text[from..t.at];
                // Dividing and multiplying go from left to right, with a sign or without: 8/2(2+2) is 16,
                // and ½mv² is written as 1/2mv². But v²/2g, with letters in both, has the g at the bottom.
                let in_order = |s: &Split| {
                    number && s.number || only_numbers(&t.text[from..s.end]) && (only_numbers(top) || only_numbers(bottom))
                };
                let split = right.split.filter(in_order);
                // With PEMDAS as well, 1/2mv² and 4/3πr³ start with a fraction.
                let together = self.how.pemdas && only_numbers(bottom);
                if let Some(split) = &split
                    && split.things == 1
                    && self.deep == 0
                    && !top.contains(['/', '÷'])
                {
                    let (first, after) = (t.text[from..split.end].trim(), t.text[split.end..t.at].trim());
                    let sum = after.starts_with('(') && only_numbers(after);
                    self.out.note = Some(if together {
                        format!("Read as {top}/({first} × {after})")
                    } else if sum {
                        format!("Read as ({top}/{first}) × {after}")
                    } else {
                        "Read as (1/2)x, not 1/(2x)".to_owned()
                    });
                }
                match split.filter(|_| !together) {
                    Some(split) => {
                        out = format!("{out}/{}*{}", split.first, split.after);
                        self.out.special = true;
                    }
                    None => out = format!("{out}/{}", right.text),
                }
                number = false;
            } else {
                t.at = end;
                return Some(out);
            }
        }
    }

    /// Whether what comes next is the x of "5 x 3".
    fn times(&self, t: &Text) -> bool {
        let Some(after) = t.rest().strip_prefix("x ").map(str::trim_start) else { return false };
        // Or of "A x B".
        let letter = name(after).is_some_and(|n| self.letters.has(&key(&after[..n.len])));
        let number = letter || after.starts_with(|c: char| c.is_ascii_digit() || c == '(');
        !self.knows("x") && (number || known::named(t.text, t.text.len() - after.len(), true).is_some())
    }

    /// Things written next to each other, to be multiplied.
    fn product(&mut self, t: &mut Text) -> Option<Product> {
        t.space();
        let mut factors: Vec<Factor> = Vec::new();
        if let Some(sign) = t.peek().filter(|c| "-−–+".contains(*c)) {
            t.at += sign.len_utf8();
            let after = self.product(t)?;
            let sign = if sign == '+' { "" } else { "-" };
            let split = after.split.map(|s| Split { first: format!("({sign}{})", s.first), ..s });
            return Some(Product { text: format!("{sign}{}", after.text), number: after.number, split });
        }
        let mut first_end = None;
        loop {
            let end = t.at;
            let spaced = t.space();
            let Some(c) = t.peek() else {
                t.at = end;
                break;
            };
            let starts = match c {
                '(' | '√' | '∞' => true,
                '$' | '€' | '£' => factors.is_empty(),
                '|' => factors.is_empty() && !t.bars,
                c if c.is_ascii_digit() || c == '.' || fraction(c).is_some() => {
                    // "5 5" and "x 5" aren't sums.
                    if !factors.is_empty() {
                        return None;
                    }
                    true
                }
                c if c.is_alphabetic() && script::kind(c).is_none() => {
                    let word = name(t.rest())?.word;
                    let joins = ["in", "to", "as", "into", "mod"].contains(&word) || self.times(t);
                    factors.is_empty() || !(spaced && joins)
                }
                _ => false,
            };
            if !starts {
                t.at = end;
                break;
            }
            self.factor(t, &mut factors)?;
            first_end.get_or_insert((t.at, factors.len()));
        }
        let first = factors.first()?;
        let join = |f: &[Factor]| f.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join("*");
        if factors.len() == 1 {
            return Some(Product { text: first.text.clone(), number: first.number, split: None });
        }
        self.out.special = true;
        // Something like "xy" is several parts from one word.
        let split = first_end.filter(|(_, parts)| *parts == 1).map(|(end, _)| Split {
            first: first.text.clone(),
            number: first.number,
            end,
            after: join(&factors[1..]),
            things: factors.len() - 1,
        });
        Some(Product { text: format!("({})", join(&factors)), number: false, split })
    }

    /// Read one thing and any powers after it. A word can turn out to be several letters.
    fn factor(&mut self, t: &mut Text, factors: &mut Vec<Factor>) -> Option<()> {
        self.steps += 1;
        if self.steps > MOST_STEPS {
            return None;
        }
        let c = t.peek()?;
        let mut last = match c {
            c if let Some((top, bottom)) = fraction(c) => {
                t.at += c.len_utf8();
                Factor { text: format!("({top}/{bottom})"), number: true }
            }
            '0'..='9' | '.' => {
                let rest = t.rest();
                let rest = if t.listing { rest.split(',').next()? } else { rest };
                let len = number_len(rest);
                if len == 0 {
                    return None;
                }
                let number = rest[..len].replace(',', "");
                t.at += len;
                let half = t.peek().and_then(|c| Some((c, fraction(c)?)));
                if let Some((c, (top, bottom))) = half {
                    t.at += c.len_utf8();
                    let number = format!("({number}+{top}/{bottom})");
                    let units = self.units(t).map(|units| format!("({number}*(1 {units}))"));
                    factors.push(Factor { number: units.is_none(), text: units.unwrap_or(number) });
                    return Some(());
                }
                // The m of 10^8 m isn't part of the power.
                let units = if self.in_power { None } else { self.units(t) };
                match units {
                    Some(units) => {
                        // qalc takes M for a million, and J/g·K for something else.
                        self.out.special |= units.contains("molar") || units.contains("/(") || units.matches('/').count() > 1;
                        Factor { text: format!("({number} {units})"), number: false }
                    }
                    None => Factor { text: number, number: true },
                }
            }
            '(' => Factor { text: format!("({})", self.inside(t, "(", ")")?), number: false },
            '∞' => {
                t.at += c.len_utf8();
                Factor { text: "∞".to_owned(), number: false }
            }
            '$' | '€' | '£' => {
                t.at += c.len_utf8();
                let len = number_len(t.rest());
                let number = t.rest()[..len].replace(',', "");
                t.at += len;
                (len > 0).then(|| Factor { text: format!("({c}{number})"), number: false })?
            }
            '|' => {
                t.at += 1;
                let bars = std::mem::replace(&mut t.bars, true);
                let inside = self.sum(t)?;
                t.space();
                if !t.take("|") {
                    return None;
                }
                t.bars = bars;
                self.out.special = true;
                Factor { text: format!("abs({inside})"), number: false }
            }
            '√' => {
                t.at += c.len_utf8();
                t.space();
                let mut under = Vec::new();
                self.factor(t, &mut under)?;
                let root = format!("sqrt({})", under.remove(0).text);
                factors.push(Factor { text: root, number: false });
                factors.extend(under);
                return Some(());
            }
            _ => {
                self.word(t, factors)?;
                factors.pop()?
            }
        };
        let (number, start) = (last.number, t.at);
        loop {
            let rest = t.rest();
            let c = rest.chars().next();
            if let Some(len) = c.filter(|c| script::kind(*c) == Some(Script::Super)).map(|_| rest.find(|c| script::kind(c) != Some(Script::Super)).unwrap_or(rest.len())) {
                let power: String = rest[..len].chars().map(script::plain).collect();
                t.at += len;
                let mut inner = Text { text: &power, ..*t };
                (inner.at, inner.letters) = (0, true);
                let power = self.sum(&mut inner).filter(|_| inner.rest().is_empty())?;
                last = Factor { text: format!("{}^({power})", last.text), number: false };
            } else if rest.starts_with('^') || rest.starts_with("**") {
                t.at += if rest.starts_with('^') { 1 } else { 2 };
                let mut sign = "";
                if t.take("-") || t.take("−") {
                    sign = "-";
                }
                let mut power = Vec::new();
                if t.peek() == Some('{') {
                    power.push(Factor { text: self.inside(t, "{", "}")?, number: false });
                } else {
                    let before = std::mem::replace(&mut self.in_power, true);
                    let read = self.factor(t, &mut power);
                    self.in_power = before;
                    read?;
                }
                last = Factor { text: format!("{}^({sign}{})", last.text, power.remove(0).text), number: false };
                if !power.is_empty() {
                    factors.push(last);
                    factors.append(&mut power);
                    return Some(());
                }
            } else if rest.starts_with('!') && !rest.starts_with("!=") {
                t.at += 1;
                last = Factor { text: format!("({}!)", last.text), number: false };
            } else if let Some(c) = c.filter(|c| "%°".contains(*c)) {
                t.at += c.len_utf8();
                last = Factor { text: format!("({}{c})", last.text), number: false };
            } else {
                // 10^8 m/s
                if number && t.at > start && !self.in_power && !t.text[start..t.at].contains(['%', '°', '!'])
                    && let Some(units) = self.units(t)
                {
                    self.out.special = true;
                    last = Factor { text: format!("({}*(1 {units}))", last.text), number: false };
                }
                factors.push(last);
                return Some(());
            }
        }
    }

    /// What's in brackets. If the last one was left open, the end of the sum closes it.
    fn inside(&mut self, t: &mut Text, open: &str, close: &str) -> Option<String> {
        if !t.take(open) {
            return None;
        }
        let (listing, bars) = (std::mem::take(&mut t.listing), std::mem::take(&mut t.bars));
        let in_power = std::mem::take(&mut self.in_power);
        let inside = self.sum(t);
        self.in_power = in_power;
        let inside = inside?;
        t.space();
        if !t.take(close) {
            if !t.rest().is_empty() {
                return None;
            }
            self.out.special = true;
        }
        (t.listing, t.bars) = (listing, bars);
        Some(inside)
    }

    /// The unit after a number, as far as it goes, if that's what the letters there are.
    fn units(&self, t: &mut Text) -> Option<String> {
        let start = t.at;
        let spaced = t.space();
        let rest = t.rest();
        if let Some(degrees) = ["°C", "° C", "°F", "° F", "°c", "°f"].iter().find(|d| rest.starts_with(**d)) {
            let after = rest[degrees.len()..].chars().next();
            if !after.is_some_and(char::is_alphanumeric) {
                t.at += degrees.len();
                return Some(format!("°{}", degrees[degrees.len() - 1..].to_uppercase()));
            }
        }
        let is_letter = |t: &Text, n: &Name| {
            // "V = 12 V" isn't about itself, and "h = 2 m" is a height even if m is a mass.
            let this = key(&t.rest()[..n.len]);
            if let Some(name) = self.defining.as_ref().filter(|_| t.lone) {
                return !spaced && *name != this && self.knows(&this) && (self.how.target.as_ref() == Some(&this) || self.unitless(&this));
            }
            let known = |text: &str| name(text).is_some_and(|n| self.knows(&key(&text[..n.len])) || n.word.chars().all(|c| self.knows(&c.to_string())));
            if !self.knows(&key(&t.rest()[..n.len])) || t.quantity && self.defining.is_some() {
                return false;
            }
            let target = self.how.target.as_deref() == Some(&key(&t.rest()[..n.len]));
            let after = &t.rest()[n.len..];
            let more = after.trim_start_matches(|c| c == ' ' || script::kind(c) == Some(Script::Super));
            t.lone || known(more) && !after.starts_with('/') || !spaced && (target || t.letters || !t.units && self.unitless(&key(&t.rest()[..n.len])))
        };
        let mut out = String::new();
        loop {
            let rest = t.rest();
            let unit = known::unit(t.text, t.at).or_else(|| {
                let n = name(rest)?;
                let whole = &rest[..n.len];
                // The M of "0.1 M HCl".
                if out.is_empty() && spaced && ["M", "mM"].contains(&whole) && !self.knows(&key("M")) {
                    return Some((n.len, format!("{}olar", if whole == "M" { "m" } else { "millim" })));
                }
                // The "in" of "45 in radians" isn't inches.
                if whole == "in" && name(rest[n.len..].trim_start()).is_some_and(|n| n.word != "in" && rest.starts_with("in ")) {
                    return None;
                }
                (is_unit(whole) && !known::secant(t.text, t.at) && (!out.is_empty() || !is_letter(t, &n))).then(|| (n.len, whole.to_owned()))
            });
            let Some((len, unit)) = unit else {
                if out.is_empty() {
                    t.at = start;
                    return None;
                }
                return Some(words::repeated(&out));
            };
            t.at += len;
            out += &unit;
            // Its power.
            let rest = t.rest();
            let small = rest.find(|c| script::kind(c) != Some(Script::Super)).unwrap_or(rest.len());
            let power = if small > 0 {
                small
            } else if let Some(after) = rest.strip_prefix('^') {
                let sign = usize::from(after.starts_with('-'));
                let digits = after[sign..].bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 { 1 + sign + digits } else { 0 }
            } else {
                0
            };
            out += &rest[..power];
            t.at += power;
            // Another unit straight after it. J/g·K and J/g°C mean J/(g·K).
            let rest = t.rest();
            let c = rest.chars().next();
            let below = out.contains('/');
            if below && let Some(degrees) = ["·°C", "⋅°C", "*°C", " °C", "°C"].iter().find(|d| rest.starts_with(**d)) {
                t.at += degrees.len();
                out += "/°C";
                continue;
            }
            if let Some(c) = c.filter(|c| "/*·⋅".contains(*c)) {
                let after = &rest[c.len_utf8()..];
                if let Some(inside) = after.strip_prefix('(').and_then(|r| r.split_once(')')).map(|(inside, _)| inside)
                    && inside.split(|c: char| !c.is_alphabetic() || script::kind(c).is_some()).filter(|w| !w.is_empty()).all(is_unit)
                    && inside.contains(char::is_alphabetic)
                    && !inside.contains('+')
                    && !(inside.contains(' ') && (inside.contains('/') || inside.split(' ').any(|w| ["in", "as", "to"].contains(&w))))
                {
                    t.at += c.len_utf8() + inside.len() + 2;
                    // J/(g K)
                    let inside = inside.split([' ', '*', '·', '⋅']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("*");
                    out.push_str(&format!("{}({inside})", if c == '/' { '/' } else { '*' }));
                    return Some(words::repeated(&out));
                }
                if name(after).is_some_and(|n| is_unit(&after[..n.len])) {
                    t.at += c.len_utf8();
                    out.push(if c == '/' || below && "·⋅".contains(c) { '/' } else { '*' });
                    continue;
                }
            } else if let Some(after) = rest.strip_prefix(' ')
                && let Some(n) = name(after)
                && is_unit(&after[..n.len])
                && (!self.knows(&key(&after[..n.len])) || t.quantity && self.defining.is_some())
                && !["in", "as"].contains(&n.word)
            {
                t.at += 1;
                out.push('*');
                continue;
            }
            return Some(words::repeated(&out));
        }
    }

    /// Whether the value of `key` is a number without a unit.
    fn unitless(&self, key: &str) -> bool {
        let given = self.letters.given.iter().rfind(|g| g.key == key && g.of.is_none());
        given.and_then(|g| g.value.as_ref()).is_some_and(|v| !v.contains(char::is_alphabetic))
    }

    fn word(&mut self, t: &mut Text, factors: &mut Vec<Factor>) -> Option<()> {
        let plain = |text: String| Factor { text, number: false };
        let rest = t.rest();
        let n = name(rest)?;
        let whole = &rest[..n.len];
        let key = key(whole);
        // Nothing beats a letter's own value, except being part of a longer name.
        if let Some(named) = known::named(t.text, t.at, true).filter(|named| named.len > n.len || !self.knows(&key)) {
            t.at += named.len;
            self.out.note = named.note.map(str::to_owned).or(self.out.note.take());
            factors.push(plain(format!("({})", named.qalc.split(" to ").next()?)));
            return Some(());
        }
        let after = rest[n.len..].trim_start().chars().next();
        if self.letters.has_function(&key) && rest[n.len..].starts_with('(') {
            t.at += n.len;
            factors.push(plain(self.own_function(t, &key)?));
            return Some(());
        }
        if self.knows(&key) && !(self.is_product(n.word) && n.small.is_empty() && self.how.target.as_ref() != Some(&key)) {
            t.at += n.len;
            factors.push(plain(self.letter(whole)?));
            return Some(());
        }
        // sin(x), sin x, sin²x and log₂(8).
        let function = FUNCTIONS.contains(&n.word) && (n.word != "sec" || known::secant(t.text, t.at));
        if function && (n.small.is_empty() || n.word == "log") && after.is_some() {
            t.at += n.word.len();
            factors.push(plain(self.function(t, n.word)?));
            return Some(());
        }
        // The k of kQ/r², or the one of kT.
        let k = (whole == "k" && self.how.constants).then(|| known::either_k(t.text)).flatten();
        if let Some((qalc, about, sure)) = k.or(known::symbol(whole)).filter(|(.., sure)| *sure || self.how.constants) {
            t.at += n.len;
            self.out.constants |= !sure;
            self.out.special = true;
            if !about.is_empty() && self.deep == 0 {
                let note = self.out.note.take().filter(|n| !n.starts_with("Read"));
                self.out.note = Some(note.map_or(about.to_owned(), |n| format!("{n}, {about}")));
            }
            factors.push(plain(format!("({qalc})")));
            return Some(());
        }
        let mut chars = n.word.chars();
        let first = chars.next()?;
        let long = chars.next().is_some();
        if !long {
            if ["e", "i", "π"].contains(&whole) {
                t.at += n.len;
                factors.push(plain(if first == 'π' { "pi".into() } else { whole.to_owned() }));
                return Some(());
            }
            t.at += n.len;
            factors.push(plain(self.letter(whole)?));
            return Some(());
        }
        if n.word == "pi" && n.small.is_empty() {
            t.at += n.len;
            factors.push(plain("pi".to_owned()));
            return Some(());
        }
        self.split(t, n.word, factors)
    }

    /// Read a word that's several letters multiplied, like "mgh" or "2πr".
    fn split(&mut self, t: &mut Text, word: &str, factors: &mut Vec<Factor>) -> Option<()> {
        let plain = |text: String| Factor { text, number: false };
        let end = t.at + word.len();
        if LITTLE_WORDS.contains(&word) && t.text[..t.at].chars().next_back().is_none_or(char::is_whitespace) {
            return None;
        }
        // "force" is a word, however it came to be in an equation, unlike the "mgsin" of mgsin(θ).
        let long = word.chars().count() > 3 && word.chars().skip(1).all(|c| c.is_ascii_lowercase());
        let function = |f: &&str| word.ends_with(f) || word != "cost" && word.strip_suffix(['x', 't']).is_some_and(|w| w.ends_with(f));
        let known = |c: char| self.knows(&c.to_string());
        if long && !["sin", "cos", "tan", "ln", "log", "sqrt"].iter().any(function) && !word.chars().all(known) {
            if !self.how.loose {
                return None;
            }
            let whole = &t.text[t.at..t.at + name(t.rest())?.len];
            t.at += whole.len();
            factors.push(plain(self.unknown(whole)));
            return Some(());
        }
        // All of these have to be letters that mean something.
        let mut found = Vec::new();
        while t.at < end {
            let rest = &t.text[t.at..end];
            let first = rest.chars().next()?;
            let longest = rest.char_indices().map(|(i, c)| i + c.len_utf8()).rev().find_map(|len| {
                let with_small = if t.at + len == end { name(&t.text[t.at..]).map_or(len, |n| n.len) } else { len };
                // All of "ma" could have been given a value itself.
                let all = |len: usize| t.at + len == end && len == word.len() && word.chars().count() > 1;
                [with_small, len].into_iter().find(|len| !all(*len) && self.knows(&key(&t.text[t.at..t.at + len])))
            });
            if let Some(len) = longest {
                let name = &t.text[t.at..t.at + len];
                found.push(plain(self.letter(name)?));
                t.at += len;
                continue;
            }
            if let Some(function) = ["sin", "cos", "tan", "ln", "log", "sqrt"].iter().find(|f| rest.starts_with(**f)) {
                t.at += function.len();
                found.push(plain(self.function(t, function)?));
                factors.append(&mut found);
                return Some(());
            }
            // Δx is one letter, as far as sums go.
            let mut len = first.len_utf8();
            if "Δ∆δ".contains(first) {
                len += rest[len..].chars().next().map_or(0, char::len_utf8);
            }
            if t.at + len == end {
                len = name(&t.text[t.at..])?.len;
            }
            let name = &t.text[t.at..t.at + len];
            t.at += len;
            let k = (name == "k" && self.how.constants).then(|| known::either_k(t.text)).flatten();
            let constant = k.or(known::symbol(name)).filter(|(_, _, sure)| *sure || self.how.constants && name != "h" || self.how.constants && t.text[..t.at - len].chars().next_back().is_none_or(|c| !c.is_alphabetic()));
            found.push(plain(if first == 'π' {
                "pi".to_owned()
            } else if name == "e" && t.rest().chars().next().is_some_and(|c| c == '^' || script::kind(c) == Some(Script::Super)) {
                "e".to_owned()
            } else if let Some((qalc, about, _)) = constant {
                self.out.constants = true;
                if self.deep == 0 {
                    self.out.note = Some(about.to_owned());
                }
                format!("({qalc})")
            } else if self.how.loose || self.alone(t.text, name) {
                self.letter(name)?
            } else {
                return None;
            }));
        }
        self.out.special = true;
        factors.append(&mut found);
        Some(())
    }

    /// Whether `letter` is somewhere in `text` by itself.
    fn alone(&self, text: &str, letter: &str) -> bool {
        let mut at = 0;
        while let Some(c) = text[at..].chars().next() {
            match name(&text[at..]) {
                Some(n) if text[at..at + n.len] == *letter => return true,
                Some(n) => at += n.len,
                None => at += c.len_utf8(),
            }
        }
        false
    }

    /// Read f(3), where the note says what f(x) is.
    fn own_function(&mut self, t: &mut Text, key: &str) -> Option<String> {
        let inside = self.inside(t, "(", ")")?;
        let letters = self.letters;
        let limit = self.before.iter().rev().find(|(k, _)| k == key).map_or(usize::MAX, |(_, n)| *n);
        let (i, given) = letters.given.iter().enumerate().rfind(|(i, g)| *i < limit && g.key == key && g.of.is_some())?;
        if self.deep > 30 {
            return None;
        }
        let bound = std::mem::replace(&mut self.bound, vec![(given.of.clone()?, format!("({inside})"))]);
        self.before.push((key.to_owned(), i));
        self.deep += 1;
        let value = self.whole(given.value.as_ref()?, false);
        self.deep -= 1;
        self.before.pop();
        self.bound = bound;
        self.out.given = true;
        self.out.special = true;
        Some(format!("({})", value?))
    }

    /// The rest of sin(x), after its name.
    fn function(&mut self, t: &mut Text, function: &str) -> Option<String> {
        let mut base = String::new();
        if function == "log" {
            t.take("_");
            while let Some((c, digit)) = t.peek().and_then(|c| Some((c, plain_digit(c)?))) {
                base.push(digit);
                t.at += c.len_utf8();
            }
            if base.is_empty() && t.text[..t.at].ends_with('_') {
                return None;
            }
        }
        // sin²(x) is the square of sin(x), but sin⁻¹(x) is arcsin(x).
        let mut power = String::new();
        let rest = t.rest();
        let small = rest.find(|c| script::kind(c) != Some(Script::Super)).unwrap_or(rest.len());
        if small > 0 {
            power = rest[..small].chars().map(script::plain).collect();
            t.at += small;
        } else if let Some(after) = rest.strip_prefix('^') {
            let len = after.find(|c: char| !c.is_ascii_digit() && c != '-').unwrap_or(after.len());
            power = after[..len].to_owned();
            t.at += 1 + len;
        }
        let trig = ["sin", "cos", "tan", "sinh", "cosh", "tanh", "sec", "csc", "cot"].contains(&function);
        let mut call = function.to_owned();
        if power == "-1" && trig {
            call = format!("arc{function}");
            power.clear();
            self.out.special = true;
        }
        self.out.special |= !power.is_empty();
        t.space();
        let in_power = std::mem::take(&mut self.in_power);
        let inside = if t.peek() == Some('(') {
            t.at += 1;
            let lists = !base.is_empty() || ["max", "min", "mean", "median", "gcd", "lcm", "log", "round", "root", "perm", "binomial"].contains(&function);
            let (listing, bars) = (std::mem::replace(&mut t.listing, lists), std::mem::take(&mut t.bars));
            let mut inside = self.sum(t)?;
            t.space();
            while t.take(",") {
                inside = format!("{inside},{}", self.sum(t)?);
                t.space();
            }
            if !t.take(")") && !t.rest().is_empty() {
                return None;
            }
            (t.listing, t.bars) = (listing, bars);
            inside
        } else {
            self.out.special = true;
            let mut factors = Vec::new();
            self.factor(t, &mut factors)?;
            while t.peek().is_some_and(|c| c.is_alphabetic() && script::kind(c).is_none()) {
                self.factor(t, &mut factors)?;
            }
            factors.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join("*")
        };
        self.in_power = in_power;
        let base = if base.is_empty() { String::new() } else { format!(", {base}") };
        let power = if power.is_empty() { String::new() } else { format!("^({power})") };
        let inside = inside.trim();
        (!inside.is_empty()).then(|| format!("{call}({inside}{base}){power}"))
    }
}

/// The top and bottom of "½".
pub fn fraction(c: char) -> Option<(u8, u8)> {
    Some(match c {
        '½' => (1, 2),
        '⅓' => (1, 3),
        '⅔' => (2, 3),
        '¼' => (1, 4),
        '¾' => (3, 4),
        '⅕' => (1, 5),
        '⅙' => (1, 6),
        '⅛' => (1, 8),
        _ => return None,
    })
}

/// "v_0" is shown as "v₀".
fn tidy_name(text: &str) -> String {
    let Some(name) = name(text) else { return text.to_owned() };
    let small: Option<String> = name.small.chars().map(|c| Script::Sub.convert(c)).collect();
    match small {
        Some(small) => format!("{}{small}", name.word),
        None => format!("{}_{}", name.word, name.small),
    }
}

/// `sum` as one thing that can be multiplied.
fn in_brackets(sum: String) -> String {
    let mut depth = 0;
    let whole = sum.starts_with('(')
        && sum.char_indices().all(|(i, c)| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth > 0 || i + c.len_utf8() == sum.len()
        });
    if whole { sum } else { format!("({sum})") }
}
