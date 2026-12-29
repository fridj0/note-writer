//! Finds sums in what was typed, and has qalc (from libqalculate) work them out.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::known;
use crate::letters::{self, plain_words};
use crate::script::{self, Script};
use crate::store::write_atomic;

pub type Worked = Result<Answer, String>;

pub const FUNCTIONS: &[&str] = &[
    "sqrt", "cbrt", "abs", "exp", "ln", "log", "sin", "cos", "tan", "asin", "acos", "atan", "arcsin", "arccos",
    "arctan", "sinh", "cosh", "tanh", "round", "floor", "ceil", "mean", "median", "min", "max", "gcd", "lcm",
    "binomial", "perm", "root", "sec", "csc", "cot", "arcsec", "arccsc", "arccot",
];
/// What a mole or a charge can be counted in.
pub const PARTICLES: &[&str] = &["atoms", "molecules", "particles", "ions", "electrons", "protons"];
const CONSTANTS: &[&str] = &["pi", "π", "e"];
/// Units recognised inside a note. The calculator box takes any that qalc knows.
const UNITS: &[&str] = &[
    "m", "km", "cm", "mm", "nm", "in", "ft", "mi", "g", "kg", "mg", "s", "ms", "min", "h", "hr", "L", "mL", "mol",
    "mmol", "K", "N", "kN", "J", "kJ", "MJ", "W", "kW", "kWh", "V", "mV", "A", "mA", "C", "Pa", "kPa", "atm", "Hz",
    "kHz", "MHz", "GHz", "eV", "cal", "kcal", "deg", "rad", "mph", "lb", "feet", "foot", "inches", "inch",
    "um", "µm", "pm", "fm", "dm", "µs", "ns", "ps", "µg", "yd", "oz", "gal", "T", "F", "H", "B", "kB", "MB", "GB", "TB",
    "KiB", "MiB", "GiB", "TiB", "kbit", "Mbit", "Gbit", "kb", "Mb", "Gb", "kbps", "Mbps", "Gbps", "MBps", "lm", "lx", "cd",
    "Bq", "Gy", "Sv", "Wb", "Ω", "kΩ", "MΩ", "µF", "nF", "pF", "bar", "mbar", "psi", "torr", "mmHg", "hPa", "MPa", "GPa",
    "MW", "GW", "mW", "µA", "µV", "kV", "MV", "keV", "MeV", "GeV", "TeV", "kmol", "µmol", "ha", "ly", "AU", "pc", "rpm",
    "kph", "Wh", "MWh", "mAh", "cc", "cL", "dL", "µL", "GJ", "mJ", "MN", "mN", "mT", "d", "yr", "lbs", "mK", "Å", "hrs",
    "mins", "secs", "sec", "hertz", "siemens", "lux", "celsius",
    "THz", "nC", "µC", "mC", "pC", "ng", "nmol", "pmol", "nA", "pA", "kA", "mH", "µH", "µW", "TW", "TJ", "PB", "µT", "nT",
    "mSv", "µSv", "mGy", "kBq", "MBq", "GBq", "mF", "mΩ", "GΩ", "uF", "uC", "uA", "uV", "uL", "ug", "umol",
];
/// Units written out, which may have an "s" on the end or "kilo" and so on in front.
const LONG_UNITS: &[&str] = &[
    "meter", "metre", "yard", "mile", "gram", "tonne", "second", "minute", "hour", "day", "week", "year", "liter",
    "litre", "mole", "newton", "joule", "watt", "volt", "amp", "ampere", "ohm", "hertz", "pascal", "kelvin",
    "celsius", "fahrenheit", "degree", "radian", "pound", "ounce", "gallon", "calorie",
    "acre", "hectare", "ton", "pint", "byte", "bit", "atmosphere", "barn", "month", "decade", "century", "centurie",
    "rankine", "rankin", "coulomb", "farad", "tesla", "siemen", "weber", "lumen", "horsepower", "knot",
    "rod", "furlong", "fathom", "chain", "stone", "grain", "parsec", "angstrom", "micron", "henry", "becquerel", "gray",
    "sievert", "candela", "electronvolt", "fortnight", "dram", "peck", "bushel", "barrel", "cup", "tablespoon", "teaspoon",
    "slug", "dyne", "erg", "poise", "gauss", "arcminute", "arcsecond", "gradian", "league", "span", "cubit", "quart",
    "lightyear", "millennium",
];
const PREFIXES: &[(&str, &str)] =
    &[("kilo", "k"), ("centi", "c"), ("milli", "m"), ("micro", "µ"), ("nano", "n"), ("mega", "M"), ("giga", "G"), ("tera", "T"),
      ("pico", "p"), ("femto", "f"), ("atto", "a")];

/// Settings for qalc, kept in a folder of our own because it saves changes to whichever it uses.
const SETTINGS: &str = "[General]
save_config=0
save_mode_on_exit=0
save_definitions_on_exit=0
max_history=0
implicit_question_asked=1
decimal_comma=0
comma_as_separator=0
dot_as_separator=0
simplified_percentage=1
temperature_calculation=0
[Mode]
number_fraction_format=0
limit_implicit_multiplication=1
mixed_units_conversion=0
";

/// How many digits to give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    /// After the decimal point.
    Places(u16),
    /// Altogether.
    Digits(u16),
    /// This many zeros at the end: 2 is the nearest hundred.
    Zeros(u16),
}

/// Works things out, with qalc's help.
#[derive(Clone, Default)]
pub struct Calc {
    /// Where qalc's settings are kept.
    pub folder: PathBuf,
    /// None is as many digits as qalc gives by itself, which is 10.
    pub rounding: Option<Rounding>,
    /// Whether the sum itself says how to round. Then 1/2 to 2 decimal places is 0.50, and 1234
    /// to 2 digits is 1200. Otherwise only the decimals that aren't needed go.
    pub strict: bool,
    /// What the letters in the sum are called, if it has any.
    pub names: Vec<String>,
    /// Whether to multiply numbers without a sign between them before dividing, so that 8/2(2+2) is 1.
    /// Otherwise that's done from left to right, and it's 16. Formulas with letters are read alike.
    pub pemdas: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The sum as qalc understood it, for spotting a mistake.
    pub reading: String,
    pub answer: String,
    /// Whether it solved an equation, so `answer` is like "x = 2".
    pub solved: bool,
    /// Something to watch out for, or worth knowing.
    pub note: Option<String>,
    /// The answer without any rounding, if that's different: 2 × √(2).
    pub exact: Option<String>,
}

impl Answer {
    pub fn new(reading: &str, answer: &str) -> Answer {
        Answer { reading: reading.to_owned(), answer: answer.to_owned(), solved: false, note: None, exact: None }
    }

    pub fn with_note(mut self, note: &str) -> Answer {
        self.note = Some(note.to_owned());
        self
    }

    pub fn shown(&self) -> String {
        if self.solved { self.answer.clone() } else { format!("= {}", self.answer) }
    }

    /// Whether it's just a number, perhaps with a unit, and so worth offering without being asked.
    pub fn plain(&self) -> bool {
        let number = self.answer.strip_prefix('-').unwrap_or(&self.answer);
        let number = number.trim_start_matches(['$', '€', '£']);
        !self.solved
            && (number.starts_with(|c: char| c.is_ascii_digit() || c == 'π') || ["i", "∞"].contains(&number))
            && !self.answer.contains(['[', '^'])
            && (!self.answer.contains(" + ") || self.answer.chars().all(|c| " +-/.i".contains(c) || c.is_ascii_digit()))
    }

    /// The answer to put after the "=" that was typed. For "x =", that leaves out the "x =".
    pub fn alone(&self) -> String {
        match self.answer.split_once([' ', '=', '≈']) {
            Some((letter, value)) if self.solved => {
                let value = value.trim_start_matches([' ', '=', '≈']);
                value.replace(&format!(" or {letter} = "), " or ").replace(&format!(" or {letter} ≈ "), " or ")
            }
            _ => self.answer.clone(),
        }
    }

    /// How the sum was read and the answer, on one line.
    pub fn line(&self) -> String {
        format!("{}{} {}", self.reading, if self.solved { " →" } else { "" }, self.shown())
    }

    /// The sum and its answer, for putting in a note.
    pub fn after(&self, sum: &str) -> String {
        let sum = without_equals(sum);
        format!("{sum}{} {}", if self.solved { " →" } else { "" }, self.shown())
    }
}

/// "5+5 =" is the same sum as "5+5".
pub fn without_equals(sum: &str) -> &str {
    sum.trim().trim_end_matches('=').trim_end()
}

// --- finding a sum ---

#[derive(Clone, Copy, PartialEq)]
enum Last {
    Nothing,
    /// Something complete, that an operator can follow.
    Value,
    Number,
    Unit,
    Operator,
    Sign,
    Open,
}

/// Whether `line` could be a sum at all: a quick look, so that ordinary writing costs nothing.
pub fn may_be_sum(line: &str) -> bool {
    line.contains(|c: char| c.is_numeric() || "=+*/^√∞πτ".contains(c))
        || ["half", "third", "quarter", "percent", " plus ", " minus ", " times ", " over ", "sqrt", "square", "molar", " divided "]
            .iter()
            .any(|word| line.contains(word))
}

/// The sum that `line` ends with, if there is one: "so c is sqrt(9+16)" gives "sqrt(9+16)".
/// Sums that lean on something unknown, such as "x + 5 + 3", don't count.
pub fn find(line: &str) -> Option<&str> {
    let mut start = None;
    let mut last = Last::Nothing;
    let mut depth = 0;
    let (mut works, mut units) = (false, false);
    // Set after something unknown is used in a sum, until the sum is over.
    let mut skip = false;
    let mut after_letter = false;
    // Whether a constant's name comes next, perhaps after "the".
    let names_next = |i: usize| {
        let rest = line[i..].trim_start();
        let rest = rest.strip_prefix("the ").unwrap_or(rest);
        known::named(line, line.len() - rest.len(), true).is_some()
    };
    let mut i = 0;
    while let Some(c) = line[i..].chars().next() {
        let at = i;
        let rest = &line[at..];
        i += c.len_utf8();
        if c.is_whitespace() {
            continue;
        }
        let value = matches!(last, Last::Value | Last::Number | Last::Unit);
        let next = line[i..].chars().next();
        let spaced = next.is_none_or(char::is_whitespace);
        let mut restart = false;

        if "$€£".contains(c) && !skip && next.is_some_and(|n| n.is_ascii_digit()) && !value {
            start.get_or_insert(at);
            last = Last::Sign;
        } else if "$€£".contains(c) && !skip && last == Last::Number {
            last = Last::Unit;
        } else if letters::fraction(c).is_some() && !skip {
            // 2½ is one number.
            let joined = last == Last::Number && line[..at].ends_with(|c: char| c.is_ascii_digit());
            if value && !joined {
                (start, depth, units) = (None, 0, false);
            }
            start.get_or_insert(at);
            works = true;
            last = Last::Number;
        } else if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
            i = at + number_len(rest);
            let mut more = line[i..].chars();
            if more.next() == Some('.') && more.next().is_some_and(|c| c.is_ascii_digit()) {
                // Version 1.0.4, or 192.168.0.1.
                i += line[i..].find(|c: char| c != '.' && !c.is_ascii_digit()).unwrap_or(line.len() - i);
                (restart, after_letter) = (true, false);
            } else if skip {
                continue;
            } else {
                if value {
                    (start, depth, works, units) = (None, 0, false, false);
                }
                start.get_or_insert(at);
                last = Last::Number;
            }
        } else if let Some(name) = (c.is_alphabetic() && !value && !skip).then_some(at).and_then(|at| known::named(line, at, start.is_some())) {
            i = at + name.len;
            start.get_or_insert(at);
            last = Last::Value;
        } else if is_word(c) {
            let word = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
            i = at + word.len();
            let then = line[i..].trim_start().chars().next();
            let base = word.trim_end_matches(|c: char| c == '_' || plain_digit(c).is_some());
            let times = (matches!(word, "x" | "times") && value && line[..at].ends_with(' ') && line[i..].starts_with(' '))
                || (word == "of" && line[..at].trim_end().ends_with('%'));
            if skip && times {
                continue;
            } else if FUNCTIONS.contains(&if base == "log" { base } else { word }) && then == Some('(') && (word != "sec" || known::secant(line, at)) {
                if skip {
                    continue;
                }
                start.get_or_insert(at);
                works = true;
                last = Last::Operator;
            } else if word == "the" && last == Last::Operator && names_next(i) {
                continue;
            } else if times && (then.is_some_and(|c| c.is_ascii_digit() || "($€£".contains(c)) || names_next(i)) {
                works = true;
                last = Last::Operator;
            } else if matches!(word, "squared" | "cubed") && value && !skip {
                works = true;
                last = Last::Value;
            } else if is_unit(word)
                && (matches!(last, Last::Number | Last::Unit) || last == Last::Operator && (units || line[..at].ends_with('/')))
            {
                units = true;
                last = Last::Unit;
            } else if CONSTANTS.contains(&word) && !skip {
                start.get_or_insert(at);
                last = Last::Value;
            } else {
                restart = true;
                after_letter = word.chars().count() == 1;
            }
        } else if script::kind(c) == Some(Script::Super) {
            let len = rest.find(|c| script::kind(c) != Some(Script::Super)).unwrap_or(rest.len());
            i = at + len;
            works = true;
            skip |= !value;
            last = Last::Value;
        } else {
            match c {
                '*' if next == Some('*') && value && line[i + 1..].starts_with(|c: char| c.is_ascii_digit() || c == '(') =>
                {
                    i += 1;
                    works = true;
                    last = Last::Operator;
                }
                '/' if next == Some('/') && value => {
                    i += 1;
                    works = true;
                    last = Last::Operator;
                }
                '*' if next == Some('*') => {
                    // Bold text, rather than part of a sum.
                    i += 1;
                    restart = true;
                    after_letter = false;
                }
                // The start of an item in a list.
                '-' | '*' | '+' if spaced && line[..at].trim().is_empty() => (restart, after_letter) = (true, false),
                _ if skip && "(){},+-*/^×÷·%!°√∞".contains(c) => continue,
                '(' if start.is_none() && line[..at].ends_with(is_word) => skip = true,
                '(' | '{' if c == '(' || line[..at].ends_with('^') => {
                    start.get_or_insert(at);
                    depth += 1;
                    last = Last::Open;
                }
                ')' | '}' if depth > 0 && value => {
                    depth -= 1;
                    last = Last::Value;
                }
                '*' | '/' | '^' | '×' | '÷' | '·' => {
                    skip = !value;
                    works = true;
                    last = Last::Operator;
                }
                '+' | '-' if value => {
                    works = true;
                    last = Last::Operator;
                }
                '+' | '-' => {
                    skip = last == Last::Sign || (start.is_none() && (spaced || after_letter));
                    start.get_or_insert(at);
                    last = Last::Sign;
                }
                '%' | '!' | '°' if value => {
                    works |= c == '!';
                    last = Last::Value;
                }
                '√' => {
                    start.get_or_insert(at);
                    works = true;
                    last = Last::Operator;
                }
                '∞' if !value => {
                    start.get_or_insert(at);
                    last = Last::Value;
                }
                ',' if depth > 0 && value => last = Last::Operator,
                _ => {
                    restart = true;
                    after_letter = false;
                }
            }
        }
        if restart {
            (start, last, depth, works, units, skip) = (None, Last::Nothing, 0, false, false, false);
        }
    }
    let whole = matches!(last, Last::Value | Last::Number | Last::Unit) && depth == 0;
    let start = start.filter(|_| whole && !skip)?;
    // Not the end of "5:30 + 1" or "1,5 + 2".
    let before = line[..start].strip_suffix([',', '.', ':']);
    if before.is_some_and(|b| b.ends_with(|c: char| c.is_ascii_digit())) {
        return None;
    }
    let sum = line[start..].trim_end();
    // "e" is only taken as the number when it's all there is.
    let constant = CONSTANTS.contains(&sum) && (sum != "e" || line.trim() == "e")
        || known::named(line, line.trim_end().len() - sum.len(), false).is_some_and(|name| name.len == sum.len());
    (works || constant).then_some(sum)
}

/// Other things `line` might end with, like "5 km in miles".
/// Words are only guessed at here, so it's up to qalc whether they make sense.
pub fn guesses(line: &str) -> Vec<&str> {
    let line = line.trim_end();
    let starts = |c: fn(char) -> bool| {
        line.char_indices().filter(move |(i, first)| c(*first) && !line[..*i].ends_with(|b: char| b.is_alphanumeric() || b == '.'))
    };
    let from = [": ", "= ", ", ", "; ", ". "].iter().filter_map(|s| line.rfind(s)).max().map_or(0, |i| i + 2);
    let Some(to) = [" in ", " to ", " as ", " into "].iter().filter_map(|s| line.rfind(s)).max() else {
        return Vec::new();
    };
    let target = line[to + 1..].split_once(' ').map_or("", |(_, target)| target);
    if target.split_whitespace().count() > 4 || !target.starts_with(|c: char| c.is_alphabetic() || c == '°') {
        return Vec::new();
    }
    // Not from halfway through something in brackets.
    let whole = |i: usize| {
        line[i..].chars().try_fold(0i32, |depth, c| match c {
            '(' | '{' => Some(depth + 1),
            ')' | '}' => (depth > 0).then_some(depth - 1),
            _ => Some(depth),
        }) == Some(0)
    };
    let starts_with_unit = |i: usize| line[i..].split(|c: char| !c.is_alphabetic()).next().is_some_and(is_unit);
    let first = from + line[from..].len() - line[from..].trim_start().len();
    let pi = |i: usize| line[i..].strip_prefix("π").or(line[i..].strip_prefix("pi")).is_some_and(|r| !r.starts_with(char::is_alphabetic));
    starts(|c| c.is_alphanumeric() || "(-√".contains(c))
        .filter(|(i, c)| (from..to).contains(i) && (!c.is_alphabetic() || pi(*i) || known::named(line, *i, false).is_some() || (*i == first && starts_with_unit(*i))) && whole(*i))
        .take(3)
        .map(|(i, _)| &line[i..])
        .collect()
}

pub fn is_unit(word: &str) -> bool {
    let long = word.strip_suffix('s').filter(|w| LONG_UNITS.contains(w) || w.len() > 5).unwrap_or(word);
    let long = PREFIXES.iter().find_map(|(p, _)| long.strip_prefix(p)).unwrap_or(long);
    UNITS.contains(&word) || LONG_UNITS.contains(&long)
}

fn is_word(c: char) -> bool {
    (c.is_alphanumeric() && letters::fraction(c).is_none() || c == '_') && script::kind(c) != Some(Script::Super)
        || script::kind(c) == Some(Script::Sub)
}

/// The value of a normal or subscript digit.
pub fn plain_digit(c: char) -> Option<char> {
    let small = script::kind(c) == Some(Script::Sub);
    Some(if small { script::plain(c) } else { c }).filter(char::is_ascii_digit)
}

pub fn number_len(text: &str) -> usize {
    let digits = |from: usize| text[from..].bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(0);
    while end > 0 && text[end..].starts_with(',') && digits(end + 1) == 3 {
        end += 4;
    }
    if text[end..].starts_with('.') && digits(end + 1) > 0 {
        end += 1 + digits(end + 1);
    }
    if text[end..].starts_with(['e', 'E']) {
        let sign = usize::from(text[end + 1..].starts_with(['+', '-']));
        let power = digits(end + 1 + sign);
        if power > 0 {
            end += 1 + sign + power;
        }
    }
    end
}

// --- working it out ---

/// Put words the way qalc takes them: "5 cubic feet in liters" becomes "5 feet^3 to liters".
/// Also returns whether the answer should be in mixed units, like feet and inches.
fn reword(sum: &str) -> (String, bool) {
    let mut parts: Vec<String> = Vec::new();
    for c in sum.chars() {
        let kind = |c: char| (c.is_alphabetic() && script::kind(c).is_none(), c.is_whitespace());
        match parts.last_mut() {
            Some(p) if p.chars().next().map(kind) == Some(kind(c)) && kind(c) != (false, false) => p.push(c),
            _ => parts.push(c.into()),
        }
    }
    let is_word = |p: Option<&String>| p.is_some_and(|p| p.starts_with(char::is_alphabetic));
    let mut converted = false;
    let mut mixed = false;
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let part = parts[i].as_str();
        let spaced = parts.get(i + 1).is_some_and(|p| p.trim().is_empty());
        let next = if spaced { parts.get(i + 2) } else { None };
        let before = out.iter().rfind(|p| !p.trim().is_empty()).cloned();
        i += 1;
        match part {
            "cubic" | "square" | "quartic" if is_word(next) => {
                out.extend([parts[i + 1].clone(), match part { "square" => "^2", "cubic" => "^3", _ => "^4" }.into()]);
                i += 2;
            }
            "cubed" | "squared" if before.is_some() => {
                while out.last().is_some_and(|p| p.trim().is_empty()) {
                    out.pop();
                }
                out.push(if part == "cubed" { "^3" } else { "^2" }.into());
            }
            "of" if before.as_deref() == Some("%") => out.push("*".into()),
            "Wh" | "kWh" | "MWh" | "mAh" => out.push(format!("({}*h)", part.trim_end_matches('h'))),
            // Here "in" isn't inches, and "as" isn't attoseconds.
            "in" | "as" | "into" if before.is_some() && (is_word(next) || next.is_some_and(|n| n == "°") || known::has_no_name(parts[i..].concat().trim_start()))
                && !next.is_some_and(|n| ["in", "to", "as", "into", "per", "x"].contains(&n.as_str())) =>
            {
                out.push("to".into());
                converted = true;
                if next.is_some_and(|n| n == "a" || n == "an") {
                    i += 2;
                }
            }
            "to" => {
                converted = true;
                out.push(part.into());
            }
            "base" if converted && next.is_some_and(|n| n == "units") => {
                out.push(part.into());
                i += 2;
            }
            "fractions" if converted => out.push("fraction".into()),
            "percentage" if converted => out.push("percent".into()),
            "and" if converted => {
                // The rest is the smaller unit, which qalc picks by itself.
                mixed = true;
                break;
            }
            _ => out.push(part.into()),
        }
    }
    (out.concat(), mixed)
}

/// Rewrite the symbols that qalc would read differently from how they're written at school.
/// See `Calc::pemdas` for that.
fn tidy(sum: &str, pemdas: bool) -> Result<String, String> {
    let chars: Vec<char> = sum.trim().chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let mut out = String::new();
    // For each open bracket: whether it belongs to a function, and what to add before it closes.
    let mut open: Vec<(bool, String)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let before = i.checked_sub(1).map(|i| chars[i]);
        if chars[i..].starts_with(&['l', 'o', 'g']) && !before.is_some_and(char::is_alphabetic) {
            // qalc takes log(x) as the natural logarithm, and doesn't know log₂.
            let mut end = i + 3 + usize::from(chars.get(i + 3) == Some(&'_'));
            let from = end;
            while chars.get(end).copied().and_then(plain_digit).is_some() {
                end += 1;
            }
            if chars.get(end) == Some(&'(') {
                let base: String = chars[from..end].iter().filter_map(|c| plain_digit(*c)).collect();
                let add = match base.as_str() {
                    "" if has_two_parts(&chars[end + 1..]) => String::new(),
                    "" => ", 10".to_owned(),
                    base => format!(", {base}"),
                };
                out.push_str("log(");
                open.push((true, add));
                i = end + 1;
                continue;
            }
        }
        if script::kind(c) == Some(Script::Super) {
            let run: Vec<char> = chars[i..].iter().copied().take_while(|c| script::kind(*c) == Some(Script::Super)).collect();
            i += run.len();
            // qalc knows small digits, but not letters, and would take 5²^3 as (5²)^3.
            if chars.get(i) == Some(&'^') || run.iter().any(|c| script::plain(*c).is_alphabetic()) {
                out.extend(["^(".to_owned(), run.iter().map(|c| script::plain(*c)).collect(), ")".to_owned()]);
            } else {
                out.extend(run);
            }
            continue;
        }
        match c {
            // A factorial of something that isn't whole.
            '!' if chars.get(i + 1) != Some(&'=') && let Some(at) = part_at_end(&out).filter(|at| out[*at..].contains(['.', '/'])) => {
                out = format!("{}gamma(({})+1)", &out[..at], &out[at..]);
            }
            '{' => {
                open.push((false, String::new()));
                out.push('(');
            }
            '(' => {
                // Without the sign, qalc would take 8/2(2+2) as 8/(2*(2+2)).
                if !pemdas && out.contains(['/', '÷']) && times_bracket(&out, &chars[i + 1..]) {
                    out.push('*');
                }
                open.push((before.is_some_and(char::is_alphanumeric) && !digit(i.wrapping_sub(1)), String::new()));
                out.push(c);
            }
            ')' | '}' => {
                let Some((_, add)) = open.pop() else { return Err(format!("there's a {c} with nothing to close")) };
                out.push_str(&add);
                out.push(')');
            }
            // 1,000 is one number, except between the parts of something like max(1,000).
            ',' if open.last().is_none_or(|o| !o.0)
                && i > 0 && digit(i - 1) && (1..=3).all(|n| digit(i + n)) && !digit(i + 4) => {}
            // "5 x 3", but not "2 x + 3".
            'x' if before == Some(' ') && chars.get(i + 1) == Some(&' ')
                && out.trim_end().ends_with(|c: char| c.is_alphanumeric() || c == ')')
                && chars[i + 1..].iter().find(|c| **c != ' ').is_some_and(|c| c.is_ascii_digit() || *c == '(') =>
            {
                out.push('*');
            }
            _ if script::kind(c) == Some(Script::Sub) => {
                return Err("subscripts don't work in sums".to_owned());
            }
            _ => out.push(c),
        }
        i += 1;
    }
    for (_, add) in open.iter().rev() {
        out.push_str(add);
        out.push(')');
    }
    Ok(out)
}

/// Whether a bracket after `before` multiplies it, and has only numbers in it. `inside` starts after the "(".
fn times_bracket(before: &str, inside: &[char]) -> bool {
    let before = before.trim_end();
    // sqrt(4)(2)
    let Some(at) = part_at_end(before) else { return before.ends_with(')') };
    let (rest, part) = before.split_at(at);
    // Not the 2 of log2(8), or of sin^2(30°).
    let named = |text: &str| text.ends_with(|c: char| c.is_alphabetic() || c == '_' || script::kind(c).is_some());
    let power_of_name = rest.strip_suffix('-').unwrap_or(rest).strip_suffix('^').is_some_and(named);
    let number = part.ends_with(')') || number_len(part) == part.len();
    let mut deep = 1;
    let inside: String = inside.iter().take_while(|c| { deep += i32::from(**c == '(') - i32::from(**c == ')'); deep > 0 }).collect();
    number && !named(rest) && !power_of_name && !plain_words(&inside).iter().any(|w| is_unit(w))
}

/// Where the number or pair of brackets that `sum` ends with starts.
fn part_at_end(sum: &str) -> Option<usize> {
    if !sum.ends_with(')') {
        let at = sum.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |at| at + sum[at..].chars().next().map_or(1, char::len_utf8));
        return (at < sum.len()).then_some(at);
    }
    let mut depth = 0;
    let open = sum.char_indices().rev().find(|(_, c)| {
        depth += i32::from(*c == ')') - i32::from(*c == '(');
        depth == 0
    });
    // Not the brackets of something like sin(0.5).
    open.map(|(at, _)| at).filter(|at| !sum[..*at].ends_with(char::is_alphanumeric))
}

/// Write m/s/s as m/s^2, which qalc makes less of a mess of.
fn repeated_units(sum: &str) -> String {
    let mut out = String::new();
    let mut rest = sum;
    while let Some(at) = rest.find('/') {
        let word = |text: &str| text[1..].find(|c: char| !c.is_alphabetic()).map_or(text.len(), |end| end + 1);
        let unit = &rest[at..at + word(&rest[at..])];
        let mut end = at + unit.len();
        let mut times = 1;
        while unit.len() > 1 && rest[end..].starts_with(unit) && word(&rest[end..]) == unit.len() {
            end += unit.len();
            times += 1;
        }
        out += &rest[..at + unit.len()];
        if times > 1 {
            out += &format!("^{times}");
        }
        rest = &rest[end..];
    }
    out + rest
}

/// Write 2½ as (2+1/2).
fn fractions(sum: &str) -> String {
    let mut out = String::new();
    for c in sum.chars() {
        let Some((top, bottom)) = letters::fraction(c) else {
            out.push(c);
            continue;
        };
        let whole = out.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |at| at + out[at..].chars().next().map_or(1, char::len_utf8));
        if whole < out.len() && !out[..whole].ends_with('.') {
            out.insert(whole, '(');
            out += &format!("+{top}/{bottom})");
        } else {
            out += &format!("({top}/{bottom})");
        }
    }
    out
}

/// With "10 celsius" around, "5 C" is a temperature too, and not an electric charge.
fn degrees(sum: &str) -> String {
    let lower = sum.to_lowercase();
    if !["celsius", "fahrenheit", "°c", "°f", "° c", "° f", "degrees c", "degrees f", "kelvin"].iter().any(|d| lower.contains(d)) {
        return sum.to_owned();
    }
    let mut out = String::new();
    for (at, c) in sum.char_indices() {
        let after = sum[at + c.len_utf8()..].chars().next();
        let number = sum[..at].trim_end().ends_with(|c: char| c.is_ascii_digit());
        if "CF".contains(c) && number && !after.is_some_and(|c| c.is_alphanumeric() || script::kind(c).is_some() || "*/·^".contains(c)) {
            out.push('°');
        }
        out.push(c);
    }
    out
}

/// A difference in temperature, in kelvins: 10 ΔC. Also the scale it's in.
fn difference(sum: &str) -> Option<(f64, &'static str)> {
    let sum = sum.trim();
    let sign = usize::from(sum.starts_with(['-', '+']));
    let len = sign + number_len(&sum[sign..]);
    let number: f64 = sum[..len].replace(',', "").parse().ok()?;
    let scale = sum[len..].trim();
    let scale = ["delta ", "Delta ", "Δ", "∆", "δ"].iter().find_map(|d| scale.strip_prefix(d))?;
    let (scale, size) = match scale_of(scale)? {
        "celsius" => ("°C", 1.0),
        "kelvin" => ("K", 1.0),
        _ => ("°F", 1.8),
    };
    Some((number / size, scale))
}

/// Whether there is a comma before the bracket that is already open closes.
fn has_two_parts(chars: &[char]) -> bool {
    let mut depth = 0;
    for c in chars {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return false,
            ')' => depth -= 1,
            ',' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// So many degrees as a part of π: 30 is π/6.
fn in_pi(degrees: i32) -> Option<String> {
    let common = (1..=180).rev().find(|n| degrees % n == 0 && 180 % n == 0).filter(|_| degrees != 0)?;
    let (top, bottom) = (degrees / common, 180 / common);
    let top = match top {
        1 => "π".to_owned(),
        -1 => "-π".to_owned(),
        n => format!("{n}π"),
    };
    Some(if bottom == 1 { top } else { format!("{top}/{bottom}") })
}

/// "sin(90)" in degrees.
fn in_degrees(sum: &str) -> Option<String> {
    ["sin", "cos", "tan", "sec", "csc", "cot"].iter().find_map(|name| {
        let (_, after) = sum.split_once(name)?;
        let number = after.trim_start_matches(['(', ' ']);
        let len = number_len(number);
        let whole = number[len..].is_empty() || number[len..].starts_with([')', ' ']);
        (len > 0 && whole).then(|| format!("{name}({}°)", &number[..len]))
    })
}

/// Whether `sum` is nothing but the arcsine of something, or the like.
fn is_angle(sum: &str) -> bool {
    let sum = sum.trim();
    let name = ["sin", "cos", "tan", "sec", "csc", "cot"].iter().find_map(|name| {
        ["^-1", "⁻¹", "^(-1)", "^{-1}"].iter().find_map(|power| sum.strip_prefix(&format!("{name}{power}")))
            .or_else(|| sum.strip_prefix("arc").or(sum.strip_prefix('a'))?.strip_prefix(name))
    });
    name.and_then(|rest| rest.trim().strip_prefix('(')?.strip_suffix(')')).is_some_and(|inside| !inside.contains([')', '(']))
}

/// The currency in `sum`, if there's one and only one.
fn only_currency(sum: &str) -> Option<char> {
    let mut found = sum.chars().filter(|c| "$€£".contains(*c));
    let first = found.next()?;
    let other = sum.split(|c: char| !c.is_alphabetic()).any(|w| ["USD", "CAD", "EUR", "GBP", "AUD", "JPY", "dollars", "euros", "pounds"].contains(&w));
    (found.all(|c| c == first) && !other).then_some(first)
}

/// What to say about "5 kg in meters".
pub const MISMATCH: &str = "those measure different things";

/// What to say about "-1 K in C".
pub const TOO_COLD: &str = "nothing is colder than absolute zero";
pub const TOO_BIG: &str = "that's too big to work out";
/// What qalc makes of 2 + 2 = 4, and of 2 + 2 = 5.
pub const ALWAYS: &str = "that's always true";
pub const NEVER: &str = "that's never true";

/// Whether `text` is about how many atoms, or the like, there are in something.
pub fn counts(text: &str) -> bool {
    let Some((from, to)) = [" in ", " to "].iter().find_map(|w| text.rsplit_once(w)) else { return false };
    let last = |text: &str| text.trim().rsplit(' ').next().is_some_and(|w| PARTICLES.contains(&w));
    last(from) || last(to)
}

impl Calc {
    pub fn calculate(&self, sum: &str) -> Result<Answer, String> {
        match only_currency(sum) {
            Some(currency) => self.money(sum, currency),
            None => self.numbers_and_units(sum),
        }
    }

    /// Work out a sum with one currency in it, which doesn't need any exchange rates.
    fn money(&self, sum: &str, currency: char) -> Result<Answer, String> {
        let with = |times: &str| {
            let mut out = String::new();
            let mut rest = sum;
            while let Some(at) = rest.find(currency) {
                let after = &rest[at + currency.len_utf8()..];
                let len = number_len(after);
                if len > 0 {
                    out += &format!("{}({}{times})", &rest[..at], after[..len].replace(',', ""));
                } else {
                    // 5€
                    let before = &rest[..at].trim_end();
                    let from = before.rfind(|c: char| !c.is_ascii_digit() && !".,".contains(c));
                    let from = from.map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
                    out += &format!("{}({}{times})", &before[..from], before[from..].replace(',', ""));
                }
                rest = &after[len..];
            }
            out + rest
        };
        let mut answer = self.numbers_and_units(&with(""))?;
        answer.reading = sum.trim().to_owned();
        // With twice as much of it, there's twice the answer if that's money as well.
        let value = |a: &Answer| a.answer.parse::<f64>().ok();
        let times = |times: &str| self.numbers_and_units(&with(times)).ok().as_ref().and_then(value);
        let is_money = |once: f64| {
            let Some(twice) = times("*2") else { return false };
            let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * once.abs().max(1.0);
            // The 3 in $5 + 3 is money too, but the 4 in $20 / $4 leaves none.
            near(twice, 2.0 * once) || !near(twice, once) && times("*3").is_some_and(|thrice| near(thrice - twice, twice - once))
        };
        if let Some(once) = value(&answer) && is_money(once) {
            let places = if once.fract() == 0.0 { 0 } else { 2 };
            let sign = if once < 0.0 { "-" } else { "" };
            answer.answer = format!("{sign}{currency}{:.places$}", once.abs());
            answer.note = None;
        }
        Ok(answer)
    }

    fn numbers_and_units(&self, sum: &str) -> Result<Answer, String> {
        let sum = &degrees(&fractions(sum));
        let (filled, about, only_a_name) = known::fill_in(sum);
        let (worded, mixed) = reword(&filled);
        let mut ready = repeated_units(&tidy(&worded, self.pemdas)?);
        if mixed {
            let mut answer = understand(&self.qalc(&ready, Some("mixed"))?)?;
            answer.answer = answer.answer.replace(" + ", " ");
            return Ok(answer);
        }
        if let Some(answer) = self.huge_factorial(sum, &ready) {
            return answer;
        }
        let about = about.or(filled.contains(known::JIFFY).then_some("Taking a jiffy as 1/100 s, but it can also be 1/60 s and others"));
        let mut note = about.map(str::to_owned);
        let conversion = ready.split_once(" to ").map(|(from, to)| (from.trim().to_owned(), to.trim().to_owned()));
        if let Some((from, to)) = &conversion {
            if let Some((kelvins, _)) = difference(from)
                && let Some(scale) = scale_of(["delta ", "Δ"].iter().find_map(|d| to.strip_prefix(d)).unwrap_or(to))
            {
                let (size, name) = match scale {
                    "celsius" => (1.0, "°C"),
                    "kelvin" => (1.0, "K"),
                    _ => (1.8, "°F"),
                };
                let mut answer = understand(&self.qalc(&format!("{kelvins} * {size}"), None)?)?;
                (answer.reading, answer.answer) = (sum.trim().to_owned(), format!("{} {name}", self.round(&answer.answer)));
                return Ok(answer.with_note("A difference, not a temperature"));
            }
            if known::has_no_name(to) {
                // qalc has no word for these, so it's asked how many of them there are.
                let mut answer = understand(&self.qalc(&format!("({from}) / ({to})"), Some("plain"))?)?;
                if answer.answer.contains(char::is_alphabetic) {
                    return Err(MISMATCH.to_owned());
                }
                let typed = [" in ", " to ", " as ", " into "].iter().filter_map(|w| Some(sum.rfind(w)? + w.len())).max();
                let typed = typed.map_or(to.as_str(), |at| sum[at..].trim());
                (answer.reading, answer.answer, answer.exact) = (sum.trim().to_owned(), format!("{} {typed}", self.round(&answer.answer)), None);
                answer.note = note.or(answer.note);
                return Ok(answer);
            }
            if let Some(answer) = self.particles(from, to) {
                return answer.map(|answer| Answer { reading: sum.trim().to_owned(), exact: None, ..answer });
            }
            // Angles without a unit: π/6 to degrees, and 30 to radians.
            let bare = !plain_words(from).iter().any(|w| !["pi", "π", "sqrt"].contains(w)) && !from.contains('°');
            let angle = match to.trim_end_matches('s') {
                "deg" | "degree" | "°" if bare => Some(format!("({from}) * (180/pi)")),
                "rad" | "radian" if bare && !from.contains(['π']) && !from.contains("pi") => Some(format!("({from}) * (pi/180)")),
                _ => None,
            };
            if let Some(angle) = angle {
                let mut answer = understand(&self.qalc(&angle, None)?)?;
                answer.answer = self.round(&answer.answer) + if to.starts_with("rad") { " rad" } else { "°" };
                answer.reading = sum.trim().to_owned();
                (answer.note, answer.exact) = (from.parse().ok().and_then(in_pi).filter(|_| to.starts_with("rad")).map(|exact| format!("Exactly {exact}")), None);
                return Ok(answer);
            }
            if to.starts_with("rad") {
                let degrees = ["°", "degrees", "degree", "deg"].iter().find_map(|d| from.strip_suffix(d)).unwrap_or(from).trim();
                note = degrees.parse().ok().and_then(in_pi).map(|exact| format!("Exactly {exact}"));
            }
            if to.starts_with("bin") {
                let mut answer = understand(&self.qalc(&ready, None)?)?;
                let digits = answer.answer.trim_start_matches(['0', ' ']);
                answer.answer = if digits.is_empty() { "0" } else { digits }.to_owned();
                return Ok(answer);
            }
            if let Some((degrees, kelvins)) = temperatures(from, to) {
                if kelvins < 0.0 {
                    return Err(TOO_COLD.to_owned());
                }
                ready = degrees;
            } else if let Some((top, bottom)) = (to == "fraction").then_some(from).and_then(|n| repeating(n)) {
                ready = format!("{top}/{bottom} to fraction");
                note = Some("If the digits go on forever".to_owned());
            }
        }
        let mut answer = understand(&self.qalc(&ready, None)?)?;
        if answer.solved && !answer.answer.starts_with(['x', 'y', 'z']) {
            return self.estimate(&ready, answer.reading);
        }
        if let Some((from, to)) = &conversion
            && !only_a_name
            && doubtful(&answer.answer, to)
            && understand(&self.qalc(&format!("({from}) / ({to})"), Some("plain"))?)
                .is_ok_and(|ratio| ratio.answer.contains(char::is_alphabetic))
        {
            return Err(MISMATCH.to_owned());
        }
        // qalc likes to answer in millimoles or picojoules. Unless that was asked for, don't.
        if !ready.contains(" to ") && !uses_units_of(&filled, &answer.answer) {
            let plain = self.qalc(&ready, Some("plain")).and_then(|out| understand(&out));
            answer = self.in_given_unit(sum, &ready, &answer.answer).or(plain.ok()).unwrap_or(answer);
        }
        let meant = ["rad", "pi", "π"].iter().any(|word| sum.contains(word));
        if answer.reading.contains("radian") && !meant && !answer.solved {
            note = Some(format!("For degrees: {}", in_degrees(sum).unwrap_or_else(|| "sin(30°)".to_owned())));
        }
        let angle = is_angle(sum).then(|| answer.answer.replace(" × 10", "E").parse::<f64>().ok()).flatten();
        if ready.contains("gamma(") && !sum.contains("gamma") {
            answer.reading = sum.trim().to_owned();
            note = note.or(Some("From the gamma function, since that isn't a whole number".to_owned()));
        }
        if only_a_name || note.is_some() && conversion.is_some() {
            answer.reading = sum.trim().to_owned();
        }
        if let Some(exact) = answer.exact.as_deref().and_then(exactly).filter(|e| !typed_as(sum, e)) {
            // There's no neater way to put πi.
            if exact.ends_with("πi") {
                note = note.or(Some(format!("≈ {}", self.round(&answer.answer))));
                answer.answer = exact;
            } else {
                note = note.or(Some(format!("Exactly {exact}")));
            }
        }
        if let Some(angle) = angle {
            let degrees = self.round(&format!("{}", (angle.to_degrees() * 1e6).round() / 1e6));
            note = Some(note.map_or(format!("{degrees}° in degrees"), |n| format!("{n}, or {degrees}°")));
        }
        // The V of PV = nRT in litres, unless there are metres around.
        if let Some((number, _)) = answer.answer.split_once(" m³").filter(|(_, rest)| rest.is_empty())
            && !ready.contains(" to ")
            && !plain_words(&ready).iter().any(|w| ["m", "km", "cm", "mm", "dm"].contains(w) || w.contains("meter") || w.contains("metre"))
        {
            let from = number.rfind(['=', '≈']).map_or(0, |at| at + number[at..].chars().next().map_or(0, char::len_utf8));
            let sum = number[from..].replace(" × 10⁻", "E-");
            if let Ok(size) = sum.trim().parse::<f64>()
                && size.abs() < 10.0
                && let Ok(litres) = self.qalc(&format!("({} m^3) to L", sum.trim()), None).and_then(|out| understand(&out))
            {
                answer.answer = format!("{}{}", &answer.answer[..from], if from > 0 { format!(" {}", litres.answer) } else { litres.answer });
            }
        }
        answer.answer = self.round(&answer.answer);
        answer.note = note.or(answer.note);
        Ok(answer)
    }

    /// Moles and charges as so many atoms or electrons, and the other way around.
    fn particles(&self, from: &str, to: &str) -> Option<Worked> {
        let plain = |sum: String| self.qalc(&sum, Some("plain")).and_then(|out| understand(&out));
        let to = to.strip_prefix("the ").unwrap_or(to);
        let wanted = to.strip_prefix("number of ").unwrap_or(to);
        let charged = |what: &str| ["electrons", "protons"].contains(&what);
        if PARTICLES.contains(&wanted) {
            let is_number = |a: &Answer| !a.answer.contains(char::is_alphabetic);
            let moles = match plain(format!("({from}) * avogadro")) {
                Ok(answer) => Some(answer).filter(is_number),
                Err(e) => return Some(Err(e)),
            };
            let charge = || plain(format!("({from}) / elementary_charge")).ok().filter(is_number);
            let found = moles.or_else(|| charge().filter(|_| charged(wanted)));
            return Some(found.map(|a| Answer { answer: format!("{} {wanted}", self.round(&a.answer)), ..a }).ok_or(MISMATCH.to_owned()));
        }
        let (count, what) = PARTICLES.iter().find_map(|w| Some((from.strip_suffix(w)?.trim_end(), *w)))?;
        if count.is_empty() || count.contains(char::is_alphabetic) && number_len(count) != count.len() {
            return None;
        }
        let moles = ["mol", "mole", "moles"].iter().any(|m| to.ends_with(m));
        let sum = match moles {
            true => format!("({count}) / avogadro to {to}"),
            false if charged(what) => format!("({count}) * elementary_charge to {to}"),
            false => return None,
        };
        // How many times one of what it should be in goes into it is just a number, if they fit.
        let fits = moles || plain(format!("({count}) * elementary_charge / (1 {to})")).is_ok_and(|a| !a.answer.contains(char::is_alphabetic));
        let answer = if fits { plain(sum) } else { Err(MISMATCH.to_owned()) };
        Some(answer.map(|a| Answer { answer: self.round(&a.answer), ..a }))
    }

    /// The first digits of a factorial that could take qalc too long to work out in full.
    ///
    /// This is Stirling's series, which gets better as the number grows: from here on it's right to
    /// more than 60 digits. The power of ten takes up some of the digits it's worked out with.
    fn huge_factorial(&self, sum: &str, ready: &str) -> Option<Result<Answer, String>> {
        const EXACT_UP_TO: f64 = 1e5;
        const TOO_BIG_FROM: f64 = 1e30;
        let mut whole = ready.trim();
        while whole.ends_with(')') && part_at_end(whole) == Some(0) {
            whole = whole[1..whole.len() - 1].trim();
        }
        let of = whole.strip_suffix('!')?.trim_end();
        match of.parse::<f64>() {
            Ok(n) if of.starts_with(|c: char| c.is_ascii_digit()) => {
                if n <= EXACT_UP_TO {
                    return None;
                }
            }
            _ if part_at_end(of) == Some(0) => {}
            _ => return None,
        }
        let n = format!("({of})");
        let log = format!(
            "(({n}*ln({n})-{n}+ln(2*pi*{n})/2+1/(12*{n})-1/(360*{n}^3)+1/(1260*{n}^5)-1/(1680*{n}^7)\
             +1/(1188*{n}^9)-691/(360360*{n}^11)+1/(156*{n}^13))/ln(10))"
        );
        let calc = Calc { rounding: Some(Rounding::Digits(90)), ..self.clone() };
        let out = calc.qalc(&format!("[{n}, floor({log}), 10^({log}-floor({log}))]"), None).ok()?;
        let mut parts = out.trim_end().strip_suffix(']')?.rsplit_once('[')?.1.split_whitespace();
        let (n, power, digits) = (parts.next()?, parts.next()?, parts.next()?);
        let n = n.parse::<f64>().ok().filter(|n| *n > EXACT_UP_TO)?;
        if n >= TOO_BIG_FROM {
            return Some(Err(TOO_BIG.to_owned()));
        }
        let power: String = power.split('.').next()?.chars().map(|c| Script::Super.convert(c)).collect::<Option<_>>()?;
        let digits = match self.rounding {
            Some(rounding @ (Rounding::Places(_) | Rounding::Digits(_))) => rounded(digits, rounding, self.strict),
            _ => rounded(digits, Rounding::Digits(10), false),
        };
        Some(Ok(Answer::new(sum.trim(), &format!("{digits} × 10{power}"))))
    }

    /// The answer in the unit that was typed, so that 5 cm × 3 cm is in cm².
    fn in_given_unit(&self, sum: &str, ready: &str, answer: &str) -> Option<Answer> {
        let unit = answer.rsplit_once(' ')?.1;
        // 10 g / 2 cm³ in g/cm³.
        if ["g/m³", "g/L"].iter().any(|density| unit.ends_with(density)) {
            let words = plain_words(sum);
            let weight = words.iter().find(|w| w.ends_with('g') && is_unit(w))?;
            let size = ["mL", "ml", "L", "cm^3", "cm³", "m^3", "m³"].into_iter().find(|size| {
                let after = sum.split(size.trim_end_matches(['^', '3', '³'])).nth(1);
                words.contains(&size.trim_end_matches(['^', '3', '³'])) && after.is_some() && sum.contains(size)
            })?;
            let converted = understand(&self.qalc(&format!("({ready}) to {weight}/{size}"), None).ok()?).ok()?;
            return (converted.answer.split(' ').count() == 2).then_some(converted);
        }
        let power = if unit.ends_with('²') { "^2" } else if unit.ends_with('³') { "^3" } else { "" };
        if !unit.trim_end_matches(['²', '³']).chars().all(char::is_alphabetic) {
            return None;
        }
        let mut units = plain_words(sum).into_iter().filter(|w| w.len() < 9 && is_unit(w));
        let unit = units.next()?;
        // With only one unit in all of it, that's the one to use for lengths as well.
        if power.is_empty() && units.any(|u| u != unit) {
            return None;
        }
        let converted = understand(&self.qalc(&format!("({ready}) to {unit}{power}"), None).ok()?).ok()?;
        (!converted.reading.contains("_to_") && converted.answer.split(' ').count() == 2 && plain_words(&converted.answer) == [unit]).then_some(converted)
    }

    /// Find one answer to an equation that qalc can't solve exactly.
    fn estimate(&self, sum: &str, reading: String) -> Result<Answer, String> {
        let cant = || Err("qalc can't solve that one".to_owned());
        let letters: Vec<&str> = ["x", "y", "z"]
            .into_iter()
            .filter(|l| sum.split(|c: char| !c.is_alphabetic()).any(|w| w == *l))
            .collect();
        let (Some((left, right)), [letter]) = (sum.split_once('='), letters.as_slice()) else { return cant() };
        let out = self.qalc(&format!("newtonsolve({left} - ({right}), 1, {letter})"), None)?;
        match understand(&out) {
            Ok(a) if a.plain() => Ok(Answer {
                reading,
                answer: format!("{letter} ≈ {}", self.round(&a.answer)),
                solved: true,
                note: Some("There may be other answers too".to_owned()),
                exact: None,
            }),
            _ => cant(),
        }
    }

    /// Run qalc, with its usual settings or one of the variations on them.
    pub fn qalc(&self, sum: &str, variation: Option<&str>) -> Result<String, String> {
        let exact = variation == Some("exact");
        let variation = variation.filter(|_| !exact);
        let folder = &variation.map_or(self.folder.clone(), |v| self.folder.join(v));
        let settings = match variation {
            Some("mixed") => SETTINGS.replace("mixed_units_conversion=0", "mixed_units_conversion=3"),
            Some(_) => format!("{SETTINGS}use_prefixes=0\n"),
            None => SETTINGS.to_owned(),
        };
        let file = folder.join("qalc.cfg");
        if fs::read_to_string(&file).ok().as_deref() != Some(&settings) {
            // All at once, because an answer to show while typing could be on its way too.
            write_atomic(&file, settings.as_bytes()).map_err(|e| format!("can't write qalc's settings: {e}"))?;
        }
        let mut command = Command::new("qalc");
        if exact {
            command.args(["-set", "approximation exact"]);
        }
        if let Some(rounding) = self.rounding {
            // Enough to round from.
            let (Rounding::Places(n) | Rounding::Digits(n) | Rounding::Zeros(n)) = rounding;
            command.args(["-set", &format!("precision {}", 30.max(n + 10))]);
        }
        let out = command
            .args(["-m", "1000", "--", &letters::quoted(sum, &self.names)])
            .env("QALCULATE_USER_DIR", folder)
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::null())
            .output()
            .map_err(|_| "first run: sudo pacman -S libqalculate".to_owned())?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// `answer` with as many digits as were asked for.
    pub fn round(&self, answer: &str) -> String {
        let Some(rounding) = self.rounding.filter(|_| !answer.starts_with("0x")) else { return answer.to_owned() };
        // 9.33 × 10¹⁵⁷ is as near to a hundred as it gets.
        if matches!(rounding, Rounding::Zeros(_)) && answer.contains(" × 10") && !answer.contains(" × 10⁻") {
            return Calc { rounding: Some(Rounding::Digits(10)), strict: false, ..self.clone() }.round(answer);
        }
        let mut out = String::new();
        let mut at = 0;
        while let Some(c) = answer[at..].chars().next() {
            let len = answer[at..].find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(answer.len() - at);
            // Not the 2 in "log2", or the 10 in "× 10²³".
            let power = answer[..at].ends_with("× ") && answer[at..].starts_with("10") && len == 2;
            if len == 0 || power || answer[..at].ends_with(char::is_alphabetic) {
                let len = len.max(c.len_utf8());
                out += &answer[at..at + len];
                at += len;
                continue;
            }
            let number = &answer[at..at + len];
            out += &rounded(number, rounding, self.strict);
            at += len;
        }
        // 9.99 × 10⁵ could become 10 × 10⁵, but that's still right.
        out
    }
}

/// `number` with as many digits as asked for, rounded from the decimals it's written with.
fn rounded(number: &str, rounding: Rounding, strict: bool) -> String {
    let (whole, decimals) = number.split_once('.').unwrap_or((number, ""));
    if let Rounding::Zeros(zeros) = rounding {
        let size = 10u64.pow(u32::from(zeros));
        return whole.parse::<u64>().map_or(number.to_owned(), |n| ((n + size / 2) / size * size).to_string());
    }
    if decimals.is_empty() && !strict {
        return number.to_owned();
    }
    // Too long to write out, so it's the 6.02 of 6.02 × 10²³ that gets the decimals.
    let rounding = match rounding {
        Rounding::Places(n) if strict && whole.len() > 15 => Rounding::Digits(n + 1),
        rounding => rounding,
    };
    let digits: Vec<u8> = whole.bytes().chain(decimals.bytes()).map(|b| b - b'0').collect();
    let first = digits.iter().position(|d| *d > 0).unwrap_or(digits.len());
    // How many of the digits to keep.
    let mut keep = match rounding {
        Rounding::Places(n) => whole.len() + usize::from(n),
        Rounding::Digits(n) => first + usize::from(n),
        Rounding::Zeros(_) => whole.len(),
    };
    if !strict {
        keep = keep.max(whole.len());
        // Nothing should be rounded away to 0.
        if keep <= first {
            keep = first + 2;
        }
    }
    let mut kept: Vec<u8> = digits.iter().copied().chain(std::iter::repeat(0)).take(keep.max(whole.len())).collect();
    let up = digits.get(keep).is_some_and(|d| *d >= 5);
    kept[keep.min(whole.len().max(keep))..].fill(0);
    let mut carry = up;
    for digit in kept[..keep].iter_mut().rev() {
        if carry {
            carry = *digit == 9;
            *digit = if carry { 0 } else { *digit + 1 };
        }
    }
    let text: String = kept.iter().map(|d| char::from(b'0' + d)).collect();
    let (whole, mut decimals) = (&text[..whole.len()], &text[whole.len()..]);
    let grew = carry || kept[..first.min(kept.len())].iter().any(|d| *d > 0);
    if grew && matches!(rounding, Rounding::Digits(_)) && !decimals.is_empty() {
        // 9.99 to 2 digits is 10, and not 10.0. And 0.999 is 1.0, not 1.00.
        decimals = &decimals[..decimals.len() - 1];
    }
    if !strict {
        decimals = decimals.trim_end_matches('0');
    }
    let whole = format!("{}{whole}", if carry { "1" } else { "" });
    // 6.0 × 10²³ rather than all those zeros.
    if strict && whole.len() > 12 && let Rounding::Digits(n @ 1..) = rounding && usize::from(n) < whole.len() {
        let (first, more) = whole[..usize::from(n)].split_at(1);
        let power: String = (whole.len() - 1).to_string().chars().filter_map(|c| Script::Super.convert(c)).collect();
        return format!("{first}{}{more} × 10{power}", if more.is_empty() { "" } else { "." });
    }
    format!("{whole}{}{decimals}", if decimals.is_empty() { "" } else { "." })
}

/// The exact form of an answer the way it's written at school, if it's short: "2 × √(2)" is 2√2.
fn exactly(exact: &str) -> Option<String> {
    if !exact.contains(['√', 'π']) && !exact.contains("ln(") || exact.contains(['[', '"', '\'', '^']) {
        return None;
    }
    let mut out = String::new();
    let mut rest = exact;
    while let Some(at) = rest.find("√(") {
        out += &rest[..at];
        let inside = &rest[at + "√(".len()..];
        let end = inside.find(')')?;
        let number = inside[..end].bytes().all(|b| b.is_ascii_digit());
        out += &if number { format!("√{}", &inside[..end]) } else { format!("√({})", &inside[..end]) };
        rest = &inside[end + 1..];
    }
    out += rest;
    // "2i × π" is 2πi.
    let parts: Vec<&str> = out.split(" × ").collect();
    let imaginary = parts.iter().filter(|p| p.ends_with('i')).count() == 1;
    let out = if imaginary && !out.contains(['+', '−', '/', '(']) {
        let without: String = parts.iter().map(|p| p.trim_end_matches('i')).collect();
        format!("{without}i")
    } else {
        out.replace(" × ", "")
    };
    let out = out.replace(" / ", "/").replace('−', "-");
    let units = out.split(|c: char| !c.is_alphabetic() || c == 'π').any(|w| !["", "i", "ln", "e"].contains(&w));
    (!units && out.chars().count() < 25).then_some(out)
}

/// Whether `sum` was already typed as `exact`.
fn typed_as(sum: &str, exact: &str) -> bool {
    let plain = |text: &str| text.replace("sqrt", "√").replace("pi", "π").chars().filter(|c| !" ()*×·".contains(*c)).collect::<String>();
    plain(sum) == plain(exact)
}

/// Whether `answer` might not be in the unit that was asked for. qalc doesn't say when it can't be.
fn doubtful(answer: &str, to: &str) -> bool {
    let (got, wanted) = (plain_words(answer), plain_words(to));
    wanted.iter().all(|w| is_unit(w)) && (got.len() > wanted.len() + 1 || !wanted.iter().all(|w| got.contains(w)))
}

/// "50 F to C" is about temperature, though to qalc those letters are farads and coulombs.
fn temperatures(from: &str, to: &str) -> Option<(String, f64)> {
    let sign = usize::from(from.starts_with('-'));
    let len = sign + number_len(&from[sign..]);
    let to = scale_of(to)?;
    let unit = scale_of(from[len..].trim()).filter(|_| len > sign)?;
    let number: f64 = from[..len].replace(',', "").parse().ok()?;
    let kelvins = match unit {
        "celsius" => number + 273.15,
        "fahrenheit" => number + 459.67,
        _ => number,
    };
    // Rounding shouldn't make -273.15 too cold.
    Some((format!("{} {unit} to {to}", &from[..len]), kelvins + 1e-9))
}

fn scale_of(unit: &str) -> Option<&'static str> {
    let unit = ["degrees", "degree", "deg", "°"].iter().find_map(|d| unit.strip_prefix(d)).unwrap_or(unit).trim();
    Some(match unit {
        "C" => "celsius",
        "F" => "fahrenheit",
        "K" => "kelvin",
        _ => match unit.to_lowercase().trim_end_matches('s') {
            "celsiu" | "centigrade" => "celsius",
            "fahrenheit" => "fahrenheit",
            "kelvin" => "kelvin",
            "rankine" => "rankine",
            _ => return None,
        },
    })
}

/// The fraction that a decimal such as 0.1111111 was cut off from, if there's a simple one.
fn repeating(number: &str) -> Option<(u64, u64)> {
    let digits = number.split_once('.')?.1;
    let value: f64 = number.parse().ok()?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) || digits.len() < 5 || !(0.0..1000.0).contains(&value) {
        return None;
    }
    // Any decimal is close to some fraction, so the fewer the digits, the simpler it has to be.
    let precision = 0.1f64.powi(digits.len().min(13) as i32);
    let limit = (0.01 / precision).sqrt().min(1000.0) as u64;
    let bottom = (1..=limit).find(|b| ((value * *b as f64).round() / *b as f64 - value).abs() < precision)?;
    let top = (value * bottom as f64).round() as u64;
    // Something like 0.12500 stops there, so qalc has it right already.
    let stops = 10u64.pow(9).is_multiple_of(bottom);
    (!stops && top > 0).then_some((top, bottom))
}

/// Whether every unit in `answer` was in `sum` too.
fn uses_units_of(sum: &str, answer: &str) -> bool {
    let given = plain_words(sum);
    let long = |w: &str| PREFIXES.iter().any(|(long, short)| w.starts_with(short) && sum.contains(long));
    plain_words(answer).iter().all(|w| given.contains(w) || given.contains(&w.trim_end_matches('s')) || long(w))
}

/// `sum` the way qalc takes it.
pub fn prepared(sum: &str, pemdas: bool) -> Result<String, String> {
    Ok(repeated_units(&tidy(&reword(&known::fill_in(sum).0).0, pemdas)?))
}

pub fn understand(out: &str) -> Result<Answer, String> {
    let mut warning = None;
    let mut note = None;
    let mut results = Vec::new();
    for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(error) = line.strip_prefix("error: ") {
            let unknown = error.split('"').nth(1).filter(|_| error.contains("not a valid"));
            return Err(match unknown {
                Some(word) => format!("qalc doesn't know \"{word}\""),
                None => error.trim_end_matches('.').to_owned(),
            });
        }
        match line.strip_prefix("warning: ") {
            Some(w) => warning = Some(w.trim_end_matches('.').to_owned()),
            None if line.contains("since the exchange rates") => note = Some("Exchange rates may be out of date".to_owned()),
            None => results.push(line),
        }
    }
    // It asks about old exchange rates on the same line as the answer.
    let line = results.last().map_or("", |l| l.rsplit("now? ").next().unwrap_or(l));
    if line == "aborted" {
        return Err("that takes too long".to_owned());
    }
    if warning.as_ref().is_some_and(|w| w.starts_with("Misplaced")) {
        return Err("something is missing from that sum".to_owned());
    }
    if warning.as_ref().is_some_and(|w| w.contains("overflow")) {
        return Err(TOO_BIG.to_owned());
    }
    // √(x²) = x comes back as x ≥ 0.
    if results.len() > 1 && line.starts_with("x ") && [" ≥ ", " ≤ ", " > ", " < "].iter().any(|sign| line.contains(sign)) {
        return Ok(Answer { solved: true, ..Answer::new(results[results.len() - 2], line) });
    }
    // The first sign that isn't inside something like solve(x² = 4).
    let depth = |at: usize| line[..at].matches('(').count().saturating_sub(line[..at].matches(')').count());
    let signs = line.match_indices(" = ").chain(line.match_indices(" ≈ ")).map(|(at, _)| at);
    let Some(at) = signs.filter(|at| depth(*at) == 0).min() else {
        // It's just how qalc works, and not what's wrong.
        warning.take_if(|w| w.starts_with("Unknown variables"));
        return Err(warning.unwrap_or_else(|| "that isn't a sum".to_owned()));
    };
    let solved = results.len() > 1 && results[results.len() - 2].contains(" = ");
    let reading = if solved { results[results.len() - 2].trim_end_matches(" ≈") } else { &line[..at] };
    let answer = if solved { line } else { after_last_sign(line) };
    let limit = answer == "−∞" && (reading.contains("ln(") || reading.contains("log("));
    // 5 + ∞ is still ∞, but ∞ - ∞ could be anything.
    let infinite = reading.contains('∞') && ["+∞", "−∞"].contains(&answer);
    let answer = if infinite { answer.trim_start_matches('+') } else { answer };
    if infinite {
    } else if limit {
        note = Some("It drops forever on the way to 0".to_owned());
    } else if ["tan(1.570796327)", "tan(4.71238898)"].contains(&answer) {
        return Err("the tangent has no value there".to_owned());
    } else if answer == reading && !answer.contains('\'') || answer.contains('∞') || answer.ends_with(" / 0") {
        return Err(warning.unwrap_or_else(|| "there's no answer to that".to_owned()));
    }
    match answer {
        "true" => return Err(ALWAYS.to_owned()),
        "false" if reading.contains(['x', 'y', 'z']) => return Err("no real number makes that true".to_owned()),
        "false" => return Err(NEVER.to_owned()),
        _ if reading.starts_with("save(") => return Err("there's nothing to work out".to_owned()),
        _ => {}
    }
    // sin(x) = 0.5 has an answer for every turn: x ≈ 6.283185307n + 0.5235987756.
    if solved && answer.split(' ').any(|part| part.strip_suffix('n').is_some_and(|n| n.ends_with(|c: char| c.is_ascii_digit()))) {
        note = Some("n is any whole number".to_owned());
    }
    let exact = line[at..].strip_prefix(" = ").and_then(|rest| rest.rsplit_once(" ≈ ")).filter(|_| !solved);
    let mut answer = pretty(answer);
    if reading.starts_with("solve(") && let Some(list) = answer.strip_prefix('[').and_then(|a| a.strip_suffix(']')) {
        answer = list.split("  ").collect::<Vec<_>>().join(" or ");
    }
    let reading = without_brackets(&reading.replace(" × percent", "%"));
    Ok(Answer { reading, answer, solved, note, exact: exact.map(|(exact, _)| exact.to_owned()) })
}

/// Take the brackets off the "(50%)" of "(50%) × 80".
fn without_brackets(reading: &str) -> String {
    let mut out = String::new();
    let mut rest = reading;
    while let Some(at) = rest.find('(') {
        let inside = &rest[at + 1..];
        let number = number_len(inside);
        out += &rest[..at];
        let function = out.ends_with(char::is_alphanumeric);
        match inside[number..].strip_prefix("%)") {
            Some(after) if number > 0 && !function => {
                out += &format!("{}%", &inside[..number]);
                rest = after;
            }
            _ => {
                out.push('(');
                rest = inside;
            }
        }
    }
    out + rest
}

fn after_last_sign(line: &str) -> &str {
    let end = |sign: &str| line.rfind(sign).map(|at| at + sign.len());
    let from = [" = ", " ≈ "].into_iter().filter_map(end).max().unwrap_or(0);
    &line[from..]
}

/// Use a normal minus sign, and write 6.02E23 mol^-1 as 6.02 × 10²³ mol⁻¹.
pub fn pretty(answer: &str) -> String {
    let mut answer = without_zeros(&answer.replace('−', "-"));
    if answer.starts_with("0x") {
        return answer;
    }
    // Its name for a year.
    if let Some(number) = answer.strip_suffix(" a_j") {
        answer = format!("{number} year{}", if number == "1" { "" } else { "s" });
    }
    answer = answer.replace("a_j", "year");
    answer = small(&answer).unwrap_or(answer);
    let mut out = String::new();
    let mut rest = answer.as_str();
    while let Some(at) = rest.find(['E', '^']) {
        let (start, end) = (&rest[..at], &rest[at + 1..]);
        let sign = usize::from(end.starts_with('-'));
        let len = sign + end[sign..].bytes().take_while(u8::is_ascii_digit).count();
        let power = rest[at..].starts_with('^');
        out.push_str(start);
        if !power && len > sign && start.ends_with("0") && start.contains('.') {
            out.truncate(out.trim_end_matches('0').trim_end_matches('.').len());
        }
        if len > sign && (power || start.ends_with(|c: char| c.is_ascii_digit())) {
            // 1/2E29 is 1/(2 × 10²⁹).
            let number = out.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |at| at + out[at..].chars().next().map_or(1, char::len_utf8));
            let below = !power && out[..number].ends_with('/');
            if below && out[number..] == *"1" {
                out.truncate(number);
                out.push_str("10");
            } else if !power {
                if below {
                    out.insert(number, '(');
                }
                out.push_str(" × 10");
            }
            let bracket = below && out[number..].starts_with('(');
            out.extend(end[..len].chars().filter_map(|c| Script::Super.convert(c)));
            if bracket {
                out.push(')');
            }
            rest = &end[len..];
        } else {
            out.push_str(&rest[at..=at]);
            rest = end;
        }
    }
    out + rest
}

/// 0.08555783710 as 0.0855578371.
fn without_zeros(answer: &str) -> String {
    let mut out = String::new();
    let mut rest = answer;
    while let Some(at) = rest.find('.') {
        let len = rest[at + 1..].bytes().take_while(u8::is_ascii_digit).count();
        let decimals = rest[at + 1..at + 1 + len].trim_end_matches('0');
        out += &rest[..at];
        if !decimals.is_empty() || len == 0 {
            out += &format!(".{decimals}");
        }
        rest = &rest[at + 1 + len..];
    }
    out + rest
}

/// 0.000056 as 5.6E-5, which is easier to read.
fn small(answer: &str) -> Option<String> {
    let (sign, number) = answer.strip_prefix('-').map_or(("", answer), |n| ("-", n));
    let decimals = number.strip_prefix("0.0000")?;
    let len = decimals.bytes().take_while(u8::is_ascii_digit).count();
    let (digits, rest) = decimals.split_at(len);
    let first = digits.trim_start_matches('0');
    if first.is_empty() || rest.contains(" + ") || rest.starts_with('E') {
        return None;
    }
    let power = 5 + digits.len() - first.len();
    let point = if first.len() > 1 { "." } else { "" };
    Some(format!("{sign}{}{point}{}E-{power}{rest}", &first[..1], &first[1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sums_in_sentences() {
        for (line, sum) in [
            ("sqrt(69420)", "sqrt(69420)"),
            ("so the hypotenuse is sqrt(3^2 + 4^2)", "sqrt(3^2 + 4^2)"),
            ("Question 3: 5+5", "5+5"),
            ("Q3. 5 x 3 ", "5 x 3"),
            ("F = ma = 5*9.81", "5*9.81"),
            ("the cost is $1,250.50 * 3", "$1,250.50 * 3"),
            ("**Total:** 5+5", "5+5"),
            ("see chapter 4, (3+4)*2", "(3+4)*2"),
            ("pH is -log(3.2e-5)", "-log(3.2e-5)"),
            ("bits: log₂(8)", "log₂(8)"),
            ("3² + 4²", "3² + 4²"),
            ("d = 25 m/s * 4 s", "25 m/s * 4 s"),
            ("F = 9.81 m/s² * 70 kg", "9.81 m/s² * 70 kg"),
            ("KE = 0.5 * 2 kg * (3 m/s)^2", "0.5 * 2 kg * (3 m/s)^2"),
            ("area is pi*2^2", "pi*2^2"),
            ("12.5% * 80", "12.5% * 80"),
            ("5!", "5!"),
            ("it is -5+3", "-5+3"),
            ("√16", "√16"),
            ("max(3, 4)", "max(3, 4)"),
            ("2 sin(30 deg)", "2 sin(30 deg)"),
            ("4**3", "4**3"),
            ("so 5//2", "5//2"),
            ("cos(60 degrees)", "cos(60 degrees)"),
            ("5 meters * 3 meters", "5 meters * 3 meters"),
            ("5 squared", "5 squared"),
            ("20% of 50", "20% of 50"),
            ("we take π", "π"),
            ("e", "e"),
            ("this is Faraday's constant", "Faraday's constant"),
            ("Stefan-Boltzmann constant", "Stefan-Boltzmann constant"),
            ("avogadro's number / 48124371283", "avogadro's number / 48124371283"),
            ("E = 9.11e-31 kg * speed of light^2", "9.11e-31 kg * speed of light^2"),
            ("n = 36 g / molar mass of H₂O", "36 g / molar mass of H₂O"),
            ("20% of the speed of light", "20% of the speed of light"),
            ("so 3 times the speed of light", "3 times the speed of light"),
            ("2 x electron mass", "2 x electron mass"),
            ("5 * the gas constant", "5 * the gas constant"),
            ("- gas constant", "gas constant"),
            ("- 5+3", "5+3"),
            ("  * 2*3", "2*3"),
            ("**R:** gas constant", "gas constant"),
        ] {
            assert_eq!(find(line), Some(sum), "{line}");
        }
    }

    #[test]
    fn leaves_everything_else_alone() {
        for line in [
            "", "x", "y", "in 2024", "x + 5 + 3", "2x + 5 + 3", "x² + 5 + 1", "a - 5 + 3", "x -5+3", "f(2+3)", "5 +",
            "(3+4", "3+4)", "5 5", "cost + 3*4", "wow!", "H₂O", "5 km", "50%", "the total", "x * (3+4)", "5+3 apples",
            "2 * * 3", "**5+5**", "é+1", "x × 3 + 4", "()", "sqrt()", "2+x*3", "--5", "x₁ + 5 + 2", "-5",
            "we use e", "vitamin e", "**bold**", "**5**", "a//2", "barn^{3/2}",
            "specific gas constant", "Richardson-Boltzmann constant", "x * gas constant", "Q: 3 gas constant",
            "half the electron mass", "x * the gas constant", "x - the gas constant", "twice the speed of light",
            "a third of the speed of light", "x times the speed of light", "n x gas constant",
        ] {
            assert_eq!(find(line), None, "{line}");
        }
    }

    #[test]
    fn guesses_at_conversions_and_constants() {
        for (line, sums) in [
            ("5 km in miles", &["5 km in miles"][..]),
            ("Run: 5 km in miles", &["5 km in miles"]),
            ("so 3 times 5 km as miles", &["3 times 5 km as miles", "5 km as miles"]),
            ("barn^{3/2} in liters", &["barn^{3/2} in liters"]),
            ("speed of light in km/s", &["speed of light in km/s"]),
            ("notes in class", &[]),
            ("from 9 to 5", &[]),
            ("nothing here", &[]),
            ("", &[]),
        ] {
            assert_eq!(guesses(line), sums, "{line}");
        }
    }

    #[test]
    fn rewords_for_qalc() {
        for (sum, worded) in [
            ("5 km in miles", "5 km to miles"),
            ("1.5 as a fraction", "1.5 to fraction"),
            ("5 ft 3 in to cm", "5 ft 3 in to cm"),
            ("5 in in cm", "5 in to cm"),
            ("12 in x 4 in", "12 in x 4 in"),
            ("5 cubic meters in liters", "5 meters^3 to liters"),
            ("3 m squared", "3 m^2"),
            ("1.5 kWh", "1.5 (kW*h)"),
            ("1 ohm in base units", "1 ohm to base"),
        ] {
            assert_eq!(reword(sum), (worded.to_owned(), false));
        }
        assert_eq!(reword("185cm in feet and inches"), ("185cm to feet ".to_owned(), true));
    }

    #[test]
    fn tidies_for_qalc() {
        for (sum, tidied) in [
            ("log(100)", "log(100, 10)"),
            ("log₂(8) + log_5(25) + log10(3)", "log(8, 2) + log(25, 5) + log(3, 10)"),
            ("log(8, 2)", "log(8, 2)"),
            ("log(max(1,2))*2", "log(max(1,2), 10)*2"),
            ("log(100", "log(100, 10)"),
            ("1,234,567 + (1,000)", "1234567 + (1000)"),
            ("max(1,000) + 1,00", "max(1,000) + 1,00"),
            ("5 x 3 x (2)", "5 * 3 * (2)"),
            ("2 x + 3", "2 x + 3"),
            ("prolog(2)", "prolog(2)"),
            ("8/2(2+2)", "8/2*(2+2)"),
            ("1 + 8/(2) (3)(4)", "1 + 8/(2) *(3)*(4)"),
            ("2(3)", "2(3)"),
            ("1/2 + sin^2(1) + sin^-1(1) + log2(8)", "1/2 + sin^2(1) + sin^-1(1) + log(8, 2)"),
            ("8/sqrt(4)(2)", "8/sqrt(4)*(2)"),
            ("1/2 + sin(1)", "1/2 + sin(1)"),
            ("10 J / 5 (kg)", "10 J / 5 (kg)"),
        ] {
            assert_eq!(tidy(sum, false).unwrap(), tidied);
        }
        assert_eq!(tidy("12 in x 4 in", false).unwrap(), "12 in * 4 in");
        assert_eq!(tidy("2^{3/2", false).unwrap(), "2^(3/2)");
        assert!(tidy("H₂ + 1", false).is_err() && tidy("3) + 2", false).is_err());
        assert_eq!(tidy("5²^3", false).unwrap(), "5^(2)^3");
        assert_eq!(tidy("8/2(2+2)", true).unwrap(), "8/2(2+2)");
    }

    #[test]
    fn recognises_repeating_decimals() {
        for (number, fraction) in [
            ("0.11111111111111111", Some((1, 9))),
            ("0.33333", Some((1, 3))),
            ("0.142857142857", Some((1, 7))),
            ("0.66667", Some((2, 3))),
            ("1.3333333", Some((4, 3))),
            // Those stop, or aren't close enough to anything simple.
            ("0.12500", None),
            ("0.333", None),
            ("0.31416", None),
            ("3.14159265", None),
            ("0.00000", None),
            ("5", None),
            ("x.11111", None),
        ] {
            assert_eq!(repeating(number), fraction, "{number}");
        }
    }

    #[test]
    fn writes_answers_plainly() {
        assert_eq!(pretty("2.007333333E23 kg"), "2.007333333 × 10²³ kg");
        assert_eq!(pretty("−1E−20"), "-1 × 10⁻²⁰");
        assert_eq!(pretty("0x1E5"), "0x1E5");
        assert_eq!(pretty("5 EUR"), "5 EUR");
        assert_eq!(pretty("0.00000005670374419 W/(m²·K⁴)"), "5.670374419 × 10⁻⁸ W/(m²·K⁴)");
        assert_eq!(pretty("−0.00005"), "-5 × 10⁻⁵");
        assert_eq!(pretty("0.0005 m"), "0.0005 m");
        assert_eq!((pretty("53 a_j"), pretty("1 a_j"), pretty("5 m/a_j")), ("53 years".into(), "1 year".into(), "5 m/year".into()));
        assert_eq!(pretty("6.02E23 mol^−1"), "6.02 × 10²³ mol⁻¹");
    }

    fn has_qalc() -> bool {
        let found = Command::new("qalc").arg("--version").output().is_ok();
        if !found {
            eprintln!("skipped: qalc isn't installed");
        }
        found
    }

    /// Work out some sums, a few at a time.
    fn check(sums: &[(&str, Result<&str, &str>)]) {
        if !has_qalc() {
            return;
        }
        std::thread::scope(|scope| {
            for part in sums.chunks(sums.len().div_ceil(4)) {
                scope.spawn(move || {
                    let dir = tempfile::tempdir().unwrap();
                    for (sum, wanted) in part {
                        let calc = Calc { folder: dir.path().to_owned(), ..Calc::default() };
                        let got = calc.work_out(sum, "").map(|a| a.shown());
                        assert_eq!(got.as_deref().map_err(String::as_str), *wanted, "{sum}");
                    }
                });
            }
        });
    }

    #[test]
    fn right_answers() {
        check(&[
            ("sqrt(69420)", Ok("= 263.4767542")),
            ("7/2", Ok("= 3.5")),
            ("-5 + 3", Ok("= -2")),
            ("log(100)", Ok("= 2")),
            ("log₂(8)", Ok("= 3")),
            ("max(3, 4)", Ok("= 4")),
            ("80 - 15%", Ok("= 68")),
            ("2^0.5", Ok("= 1.414213562")),
            ("sin(30 deg)", Ok("= 0.5")),
            ("1,000 * 3", Ok("= 3000")),
            ("5 km to miles", Ok("= 3.106855961 mi")),
            ("6.022*10^23 / 2", Ok("= 3.011 × 10²³")),
            ("9.81 m/s² * 70 kg", Ok("= 686.7 N")),
            ("x + 1 = 3", Ok("x = 2")),
            ("5 km in miles", Ok("= 3.106855961 mi")),
            ("185 cm to feet and inches", Ok("= 6 ft 0.8346456693 in")),
            ("5 cm x 3 cm", Ok("= 15 cm²")),
            ("5 mm * 3", Ok("= 15 mm")),
            ("6 g / (18 g/mol)", Ok("= 0.3333333333 mol")),
            ("faraday's constant", Ok("= 96485.33212 C/mol")),
            ("Stefan-Boltzmann constant", Ok("= 5.670374419 × 10⁻⁸ W/(m²·K⁴)")),
            ("boltzmann's constant", Ok("= 1.380649 × 10⁻²³ J/K")),
            ("avogadros number / 2", Ok("= 3.01107038 × 10²³ mol⁻¹")),
            ("speed of light in km/s", Ok("= 299792.458 km/s")),
            ("speed of sound", Ok("= 343 m/s")),
            ("20% of the speed of light", Ok("= 59958491.6 m/s")),
            ("3 times the speed of light", Ok("= 899377374 m/s")),
            ("2 x speed of sound", Ok("= 686 m/s")),
            ("36.03 g / molar mass of H₂O", Ok("= 2 mol")),
            ("molar mass of carbon", Ok("= 12.011 g/mol")),
            ("galactic year in years", Ok("= 230000000 years")),
            ("galactic year", Ok("= 230000000 years")),
            ("5.3 decades in years", Ok("= 53 years")),
            ("50 years in decades", Ok("= 5 decades")),
            ("1 metric ton in pounds", Ok("= 2204.622622 lb")),
            ("50 rankin in C", Ok("= -245.3722222 °C")),
            ("-40 F in C", Ok("= -40 °C")),
            ("20°C in kelvin", Ok("= 293.15 K")),
            ("68 degrees fahrenheit to celsius", Ok("= 20 °C")),
            ("0.11111111111111111 as a fraction", Ok("= 1/9")),
            ("0.25 as a fraction", Ok("= 1/4")),
            ("300 GB/month in TB/day", Ok("= 0.009856262834 TB/d")),
            ("1 ohm in V", Ok("= 1 V/A")),
            ("1 ohm", Ok("= 1 V/A")),
            ("1 ohm in base units", Ok("= 1 kg·m²/(A²·s³)")),
            ("sqrt(-1)", Ok("= i")),
            ("5 to hex", Ok("= 0x5")),
            ("0.5 as a percentage", Ok("= 50%")),
            ("what is 5 plus 5?", Ok("= 10")),
            ("solve(x^2=4)", Ok("= 2 or -2")),
            ("2^x + log(x) = 3", Ok("x ≈ 1.497990825")),
            ("25 celsius + 5 celsius", Ok("= 30 °C")),
            ("2+2=4", Ok("true")),
            ("2+2=5", Ok("false")),
            ("e^(iπ) = -1", Ok("true")),
        ]);
    }

    #[test]
    fn says_what_is_wrong() {
        check(&[
            ("x^2 + 1 = 0", Err("no real number makes that true")),
            ("3 +", Err("something is missing from that sum")),
            ("hello everyone", Err("that isn't a sum")),
            ("sin(x) = 2", Err("no real number makes that true")),
            ("5 kg to m", Err(MISMATCH)),
            ("1 coulomb in J/s", Err(MISMATCH)),
            ("5 kg in decades", Err(MISMATCH)),
            ("1/0", Err("Division by zero")),
            ("5 blorps + 2", Err("qalc doesn't know \"blorps\"")),
        ]);
        if has_qalc() {
            let dir = tempfile::tempdir().unwrap();
            for bad in ["", "sqrt(", "5 ++ * 3", "asdf(3)", "factor(2^300+1)", "x"] {
                let result = Calc { folder: dir.path().to_owned(), ..Calc::default() }.work_out(bad, "");
                assert!(result.is_err(), "{bad}: {result:?}");
            }
        }
    }

    #[test]
    fn reads_and_offers_answers() {
        if !has_qalc() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("qalc");
        let calc = Calc { folder: folder.clone(), ..Calc::default() };
        let get = |sum: &str| calc.work_out(sum, "");
        assert_eq!(get("sin(30)").unwrap().reading, "sin(30 radians)");
        assert!(get("sin(30)").unwrap().note.is_some());
        assert!(get("sin(pi/2)").unwrap().note.is_none());
        assert_eq!(get("5+5 =").unwrap().after("5+5 ="), "5+5 = 10");
        assert!(get("sqrt(-1)").unwrap().plain() && get("(1 + 2i) * 1.5").unwrap().plain());
        assert_eq!(get("Stefan-Boltzmann constant").unwrap().reading, "Stefan-Boltzmann constant");
        assert!(get("speed of sound").unwrap().note.is_some() && get("0.3333333 as a fraction").unwrap().note.is_some());
        assert!(get("5 km / 2").unwrap().plain() && get("3-5").unwrap().plain());
        assert!(!get("3 m + 2 s").unwrap().plain() && !get("x+1=3").unwrap().plain());
        assert_eq!(get("x+1=3").unwrap().after("x+1=3 "), "x+1=3 → x = 2");
        // The settings are ours, and qalc leaves them as they are.
        assert!(get("8/2(2+2)").is_ok());
        assert_eq!(fs::read_to_string(folder.join("qalc.cfg")).unwrap(), SETTINGS);
    }
}
