//! Finds sums in what was typed, and has qalc (from libqalculate) work them out.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::script::{self, Script};

const FUNCTIONS: &[&str] = &[
    "sqrt", "cbrt", "abs", "exp", "ln", "log", "sin", "cos", "tan", "asin", "acos", "atan", "arcsin", "arccos",
    "arctan", "sinh", "cosh", "tanh", "round", "floor", "ceil", "mean", "median", "min", "max", "gcd", "lcm",
];
const CONSTANTS: &[&str] = &["pi", "π", "e"];
/// Constants by the names people write, and qalc's names for them.
const NAMED: &[(&str, &str)] = &[
    ("avogadro number", "avogadro"),
    ("avogadro constant", "avogadro"),
    ("planck constant", "planck"),
    ("boltzmann constant", "boltzmann"),
    ("faraday constant", "faraday"),
    ("gas constant", "gas_constant"),
    ("gravitational constant", "newtonian_constant"),
    ("coulomb constant", "coulombs_constant"),
    ("speed of light", "c"),
    ("elementary charge", "elementary_charge"),
    ("electron mass", "electron_mass"),
    ("proton mass", "proton_mass"),
    ("neutron mass", "neutron_mass"),
];
/// Units recognised inside a note. The calculator box takes any that qalc knows.
const UNITS: &[&str] = &[
    "m", "km", "cm", "mm", "nm", "in", "ft", "mi", "g", "kg", "mg", "s", "ms", "min", "h", "hr", "L", "mL", "mol",
    "mmol", "K", "N", "kN", "J", "kJ", "MJ", "W", "kW", "kWh", "V", "mV", "A", "mA", "C", "Pa", "kPa", "atm", "Hz",
    "kHz", "MHz", "GHz", "eV", "cal", "kcal", "deg", "rad", "mph", "lb", "feet", "foot", "inches", "inch",
];
/// Units written out, which may have an "s" on the end or "kilo" and so on in front.
const LONG_UNITS: &[&str] = &[
    "meter", "metre", "yard", "mile", "gram", "tonne", "second", "minute", "hour", "day", "week", "year", "liter",
    "litre", "mole", "newton", "joule", "watt", "volt", "amp", "ampere", "ohm", "hertz", "pascal", "kelvin",
    "celsius", "fahrenheit", "degree", "radian", "pound", "ounce", "gallon", "calorie",
    "acre", "hectare", "ton", "pint", "byte", "bit", "atmosphere", "barn",
];
const PREFIXES: &[(&str, &str)] =
    &[("kilo", "k"), ("centi", "c"), ("milli", "m"), ("micro", "µ"), ("nano", "n"), ("mega", "M"), ("giga", "G")];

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The sum as qalc understood it, for spotting a mistake.
    pub reading: String,
    pub answer: String,
    /// Whether it solved an equation, so `answer` is like "x = 2".
    solved: bool,
    /// Something to watch out for.
    pub note: Option<&'static str>,
}

impl Answer {
    pub fn shown(&self) -> String {
        if self.solved { self.answer.clone() } else { format!("= {}", self.answer) }
    }

    /// Whether it's just a number, perhaps with a unit, and so worth offering without being asked.
    pub fn plain(&self) -> bool {
        let number = self.answer.strip_prefix('-').unwrap_or(&self.answer);
        !self.solved
            && number.starts_with(|c: char| c.is_ascii_digit())
            && !self.answer.contains(['[', '^'])
            && (!self.answer.contains(" + ") || self.answer.chars().all(|c| " +-/".contains(c) || c.is_ascii_digit()))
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
fn without_equals(sum: &str) -> &str {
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

        if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
            i = at + number_len(rest);
            if skip {
                continue;
            }
            if value {
                (start, depth, works, units) = (None, 0, false, false);
            }
            start.get_or_insert(at);
            last = Last::Number;
        } else if is_word(c) {
            let word = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
            i = at + word.len();
            let then = line[i..].trim_start().chars().next();
            let base = word.trim_end_matches(|c: char| c == '_' || plain_digit(c).is_some());
            let times = (word == "x" && value && line[..at].ends_with(' ') && line[i..].starts_with(' '))
                || (word == "of" && line[..at].trim_end().ends_with('%'));
            if skip && times {
                continue;
            } else if FUNCTIONS.contains(&if base == "log" { base } else { word }) && then == Some('(') {
                if skip {
                    continue;
                }
                start.get_or_insert(at);
                works = true;
                last = Last::Operator;
            } else if times && then.is_some_and(|c| c.is_ascii_digit() || c == '(') {
                works = true;
                last = Last::Operator;
            } else if matches!(word, "squared" | "cubed") && value && !skip {
                works = true;
                last = Last::Value;
            } else if is_unit(word)
                && (matches!(last, Last::Number | Last::Unit) || (units && last == Last::Operator))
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
                _ if skip && "(){},+-*/^×÷·%!°√".contains(c) => continue,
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
    let sum = line[start.filter(|_| whole && !skip)?..].trim_end();
    // "e" is only taken as the number when it's all there is.
    let constant = CONSTANTS.contains(&sum) && (sum != "e" || line.trim() == "e");
    (works || constant).then_some(sum)
}

/// Other things `line` might end with: a named constant, or something like "5 km in miles".
/// Words are only guessed at here, so it's up to qalc whether they make sense.
pub fn guesses(line: &str) -> Vec<&str> {
    let line = line.trim_end();
    let starts = |c: fn(char) -> bool| {
        line.char_indices().filter(move |(i, first)| c(*first) && !line[..*i].ends_with(|b: char| b.is_alphanumeric() || b == '.'))
    };
    let named = starts(char::is_alphabetic).map(|(i, _)| &line[i..]).find(|end| {
        let end = plain_name(end).to_ascii_lowercase();
        NAMED.iter().any(|(name, _)| *name == end)
    });
    if let Some(name) = named {
        return vec![name];
    }
    let from = [": ", "= ", ", ", "; ", ". "].iter().filter_map(|s| line.rfind(s)).max().map_or(0, |i| i + 2);
    let Some(to) = [" in ", " to ", " as ", " into "].iter().filter_map(|s| line.rfind(s)).max() else {
        return Vec::new();
    };
    let target = line[to + 1..].split_once(' ').map_or("", |(_, target)| target);
    if target.split_whitespace().count() > 4 || !target.starts_with(char::is_alphabetic) {
        return Vec::new();
    }
    let constant = |i: usize| {
        let rest = plain_name(&line[i..]).to_ascii_lowercase();
        NAMED.iter().any(|(name, _)| rest.starts_with(name))
    };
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
    starts(|c| c.is_alphanumeric() || c == '(' || c == '-')
        .filter(|(i, c)| (from..to).contains(i) && (!c.is_alphabetic() || constant(*i) || (*i == first && starts_with_unit(*i))) && whole(*i))
        .take(3)
        .map(|(i, _)| &line[i..])
        .collect()
}

/// "Avogadro's number" and "Avogadro number" are the same.
fn plain_name(name: &str) -> String {
    name.replace("'s ", " ").replace("’s ", " ")
}

fn is_unit(word: &str) -> bool {
    let long = word.strip_suffix('s').filter(|w| LONG_UNITS.contains(w) || w.len() > 5).unwrap_or(word);
    let long = PREFIXES.iter().find_map(|(p, _)| long.strip_prefix(p)).unwrap_or(long);
    UNITS.contains(&word) || LONG_UNITS.contains(&long)
}

fn is_word(c: char) -> bool {
    (c.is_alphanumeric() || c == '_') && script::kind(c) != Some(Script::Super)
        || script::kind(c) == Some(Script::Sub)
}

/// The value of a normal or subscript digit.
fn plain_digit(c: char) -> Option<char> {
    let small = script::kind(c) == Some(Script::Sub);
    Some(if small { script::plain(c) } else { c }).filter(char::is_ascii_digit)
}

fn number_len(text: &str) -> usize {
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
    let mut sum = plain_name(sum);
    for (name, qalc) in NAMED {
        if let Some(at) = sum.to_ascii_lowercase().find(name) {
            sum.replace_range(at..at + name.len(), qalc);
        }
    }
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
            "cubic" | "square" if is_word(next) => {
                out.extend([parts[i + 1].clone(), if part == "cubic" { "^3" } else { "^2" }.into()]);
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
            "in" | "as" | "into" if before.is_some() && is_word(next)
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
fn tidy(sum: &str) -> Result<String, String> {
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
            '{' => {
                open.push((false, String::new()));
                out.push('(');
            }
            '(' => {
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

/// Work out `sum`. `folder` is where qalc's settings are kept.
pub fn work_out(sum: &str, folder: &Path) -> Result<Answer, String> {
    let mut sum = without_equals(sum).trim_end_matches('?');
    if sum.is_empty() {
        return Err("type a sum first".to_owned());
    }
    for start in ["what is ", "What is ", "what's ", "What's ", "the ", "The "] {
        sum = sum.strip_prefix(start).unwrap_or(sum).trim_start();
    }
    calculate(sum, folder).map_err(|e| {
        // It names just the "h" of "hello", which wouldn't make sense to anyone.
        let part = e.strip_prefix("qalc doesn't know ").is_some_and(|word| {
            !sum.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == word.trim_matches('"'))
        });
        if part { "that isn't a sum".to_owned() } else { e }
    })
}

fn calculate(sum: &str, folder: &Path) -> Result<Answer, String> {
    let (worded, mixed) = reword(sum);
    let ready = tidy(&worded)?;
    if mixed {
        let mut answer = understand(&qalc(&ready, folder, Some("mixed"))?)?;
        answer.answer = answer.answer.replace(" + ", " ");
        return Ok(answer);
    }
    let mut answer = understand(&qalc(&ready, folder, None)?)?;
    if answer.solved && !answer.answer.starts_with(['x', 'y', 'z']) {
        return estimate(&ready, answer.reading, folder);
    }
    // qalc likes to answer in millimoles or picojoules. Unless that was asked for, don't.
    if !ready.contains(" to ") && !uses_units_of(sum, &answer.answer) {
        let plain = qalc(&ready, folder, Some("plain")).and_then(|out| understand(&out));
        answer = in_given_unit(sum, &ready, &answer.answer, folder).or(plain.ok()).unwrap_or(answer);
    }
    let meant = ["rad", "pi", "π"].iter().any(|word| sum.contains(word));
    if answer.reading.contains("radian") && !meant && !answer.solved {
        answer.note = Some("For degrees: sin(30 deg)");
    }
    Ok(answer)
}

/// An area or volume in the unit that was typed, so that 5 cm × 3 cm is in cm².
fn in_given_unit(sum: &str, ready: &str, answer: &str, folder: &Path) -> Option<Answer> {
    let power = match answer.rsplit_once(' ')?.1.strip_suffix(['²', '³'])?.chars().all(char::is_alphabetic) {
        true if answer.ends_with('²') => "^2",
        true => "^3",
        false => return None,
    };
    let unit = sum.split(|c: char| !c.is_ascii_alphabetic()).find(|w| w.len() < 9 && is_unit(w))?;
    let converted = understand(&qalc(&format!("({ready}) to {unit}{power}"), folder, None).ok()?).ok()?;
    (converted.answer.split(' ').count() == 2).then_some(converted)
}

/// The value of `letter` from the equation in `line`, such as "x + 3 = 5". None if it isn't one.
pub fn solve(letter: char, line: &str, folder: &Path) -> Option<Result<Answer, String>> {
    let equation = line.rsplit(": ").next()?.trim_start_matches(['-', '*', '>', ' ']);
    if equation.matches('=').count() != 1 || without_equals(equation) != equation.trim() {
        return None;
    }
    let mut found = false;
    let mut from = 0;
    // The x in 2ˣ counts too.
    let full_size: String =
        equation.chars().flat_map(|c| script::kind(c).map(|_| ' ').into_iter().chain([script::plain(c)])).collect();
    for word in full_size.split(|c: char| !c.is_alphabetic()) {
        let at = from + full_size[from..].find(word)?;
        from = at + word.len();
        found |= word.starts_with(letter) && word.len() == 1;
        // Other letters would be taken as units: P*V as poise times volts.
        let after_number = full_size[..at].trim_end().ends_with(|c: char| c.is_ascii_digit() || c == '/');
        let known = "xyz".contains(word) || CONSTANTS.contains(&word) || FUNCTIONS.contains(&word);
        if !known && !(is_unit(word) && after_number) {
            return None;
        }
    }
    if !found {
        return None;
    }
    let first = work_out(equation, folder);
    if first.as_ref().is_ok_and(|a| a.solved && a.answer.starts_with(letter)) {
        return Some(first);
    }
    // With more than one letter, qalc has to be told which one to find.
    let asked = reword(equation).0;
    let out = tidy(&asked).and_then(|ready| qalc(&format!("solve({ready}, {letter})"), folder, None));
    match out.and_then(|out| understand(&out)) {
        Ok(a) if !a.answer.contains(['[', '"']) && !a.answer.contains("solve") => Some(Ok(Answer {
            reading: equation.trim().to_owned(),
            answer: format!("{letter} = {}", a.answer),
            solved: true,
            note: None,
        })),
        _ => first.err().map(Err),
    }
}

/// Find one answer to an equation that qalc can't solve exactly.
fn estimate(sum: &str, reading: String, folder: &Path) -> Result<Answer, String> {
    let cant = || Err("qalc can't solve that one".to_owned());
    let letters: Vec<&str> = ["x", "y", "z"]
        .into_iter()
        .filter(|l| sum.split(|c: char| !c.is_alphabetic()).any(|w| w == *l))
        .collect();
    let (Some((left, right)), [letter]) = (sum.split_once('='), letters.as_slice()) else { return cant() };
    let out = qalc(&format!("newtonsolve({left} - ({right}), 1, {letter})"), folder, None)?;
    match understand(&out) {
        Ok(a) if a.plain() => Ok(Answer {
            reading,
            answer: format!("{letter} ≈ {}", a.answer),
            solved: true,
            note: Some("There may be other answers too"),
        }),
        _ => cant(),
    }
}

/// Whether every unit in `answer` was in `sum` too.
fn uses_units_of(sum: &str, answer: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphabetic() || script::kind(c).is_some()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
    };
    let given = words(sum);
    let long = |w: &str| PREFIXES.iter().any(|(long, short)| w.starts_with(short) && sum.contains(long));
    words(answer).iter().all(|w| given.contains(w) || long(w))
}

/// Run qalc, with its usual settings or one of the variations on them.
fn qalc(sum: &str, folder: &Path, variation: Option<&str>) -> Result<String, String> {
    let folder = &variation.map_or(folder.to_owned(), |v| folder.join(v));
    let settings = match variation {
        Some("mixed") => SETTINGS.replace("mixed_units_conversion=0", "mixed_units_conversion=3"),
        Some(_) => format!("{SETTINGS}use_prefixes=0\n"),
        None => SETTINGS.to_owned(),
    };
    let file = folder.join("qalc.cfg");
    if fs::read_to_string(&file).ok().as_deref() != Some(&settings) {
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(&file, settings))
            .map_err(|e| format!("can't write qalc's settings: {e}"))?;
    }
    let out = Command::new("qalc")
        .args(["-m", "1000", "--", sum])
        .env("QALCULATE_USER_DIR", folder)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "first run: sudo pacman -S libqalculate".to_owned())?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn understand(out: &str) -> Result<Answer, String> {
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
            None if line.contains("since the exchange rates") => note = Some("Exchange rates may be out of date"),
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
    // The first sign that isn't inside something like solve(x² = 4).
    let depth = |at: usize| line[..at].matches('(').count().saturating_sub(line[..at].matches(')').count());
    let signs = line.match_indices(" = ").chain(line.match_indices(" ≈ ")).map(|(at, _)| at);
    let Some(at) = signs.filter(|at| depth(*at) == 0).min() else {
        return Err(warning.unwrap_or_else(|| "that isn't a sum".to_owned()));
    };
    let solved = results.len() > 1 && results[results.len() - 2].contains(" = ");
    let reading = if solved { results[results.len() - 2].trim_end_matches(" ≈") } else { &line[..at] };
    let answer = if solved { line } else { after_last_sign(line) };
    if answer == reading || answer.contains('∞') {
        return Err(warning.unwrap_or_else(|| "there's no answer to that".to_owned()));
    }
    match answer {
        "true" => return Err("that's always true".to_owned()),
        "false" if reading.contains(['x', 'y', 'z']) => return Err("no number makes that true".to_owned()),
        "false" => return Err("that's never true".to_owned()),
        _ if reading.starts_with("save(") => return Err("there's nothing to work out".to_owned()),
        _ => {}
    }
    // sin(x) = 0.5 has an answer for every turn: x ≈ 6.283185307n + 0.5235987756.
    if solved && answer.split(' ').any(|part| part.strip_suffix('n').is_some_and(|n| n.ends_with(|c: char| c.is_ascii_digit()))) {
        note = Some("n is any whole number");
    }
    let mut answer = pretty(answer);
    if reading.starts_with("solve(") && let Some(list) = answer.strip_prefix('[').and_then(|a| a.strip_suffix(']')) {
        answer = list.split("  ").collect::<Vec<_>>().join(" or ");
    }
    Ok(Answer { reading: reading.to_owned(), answer, solved, note })
}

fn after_last_sign(line: &str) -> &str {
    let end = |sign: &str| line.rfind(sign).map(|at| at + sign.len());
    let from = [" = ", " ≈ "].into_iter().filter_map(end).max().unwrap_or(0);
    &line[from..]
}

/// Use a normal minus sign, and write 6.02E23 mol^-1 as 6.02 × 10²³ mol⁻¹.
fn pretty(answer: &str) -> String {
    let answer = answer.replace('−', "-");
    if answer.starts_with("0x") {
        return answer;
    }
    let mut out = String::new();
    let mut rest = answer.as_str();
    while let Some(at) = rest.find(['E', '^']) {
        let (start, end) = (&rest[..at], &rest[at + 1..]);
        let sign = usize::from(end.starts_with('-'));
        let len = sign + end[sign..].bytes().take_while(u8::is_ascii_digit).count();
        let power = rest[at..].starts_with('^');
        out.push_str(start);
        if len > sign && (power || start.ends_with(|c: char| c.is_ascii_digit())) {
            if !power {
                out.push_str(" × 10");
            }
            out.extend(end[..len].chars().filter_map(|c| Script::Super.convert(c)));
            rest = &end[len..];
        } else {
            out.push_str(&rest[at..=at]);
            rest = end;
        }
    }
    out + rest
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
            ("the cost is $1,250.50 * 3", "1,250.50 * 3"),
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
            ("this is Faraday's constant", &["Faraday's constant"]),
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
            ("Avogadro’s number * 2", "avogadro * 2"),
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
        ] {
            assert_eq!(tidy(sum).unwrap(), tidied);
        }
        assert_eq!(tidy("12 in x 4 in").unwrap(), "12 in * 4 in");
        assert_eq!(tidy("2^{3/2").unwrap(), "2^(3/2)");
        assert!(tidy("H₂ + 1").is_err() && tidy("3) + 2").is_err());
        assert_eq!(tidy("5²^3").unwrap(), "5^(2)^3");
    }

    #[test]
    fn writes_answers_plainly() {
        assert_eq!(pretty("2.007333333E23 kg"), "2.007333333 × 10²³ kg");
        assert_eq!(pretty("−1E−20"), "-1 × 10⁻²⁰");
        assert_eq!(pretty("0x1E5"), "0x1E5");
        assert_eq!(pretty("5 EUR"), "5 EUR");
        assert_eq!(pretty("6.02E23 mol^−1"), "6.02 × 10²³ mol⁻¹");
    }

    #[test]
    fn works_things_out() {
        if Command::new("qalc").arg("--version").output().is_err() {
            eprintln!("skipped: qalc isn't installed");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("qalc");
        let get = |sum: &str| work_out(sum, &folder);
        for (sum, answer) in [
            ("sqrt(69420)", "= 263.4767542"),
            ("7/2", "= 3.5"),
            ("-5 + 3", "= -2"),
            ("log(100)", "= 2"),
            ("log₂(8)", "= 3"),
            ("max(3, 4)", "= 4"),
            ("80 - 15%", "= 68"),
            ("2^0.5", "= 1.414213562"),
            ("sin(30 deg)", "= 0.5"),
            ("1,000 * 3", "= 3000"),
            ("5 km to miles", "= 3.106855961 mi"),
            ("6.022*10^23 / 2", "= 3.011 × 10²³"),
            ("9.81 m/s² * 70 kg", "= 686.7 N"),
            ("x + 1 = 3", "x = 2"),
            ("5 km in miles", "= 3.106855961 mi"),
            ("185 cm to feet and inches", "= 6 ft 0.8346456693 in"),
            ("5 cm x 3 cm", "= 15 cm²"),
            ("5 mm * 3", "= 15 mm"),
            ("6 g / (18 g/mol)", "= 0.3333333333 mol"),
            ("faraday's constant", "= 96485.33212 C/mol"),
            ("what is 5 plus 5?", "= 10"),
            ("solve(x^2=4)", "= 2 or -2"),
            ("2^x + log(x) = 3", "x ≈ 1.497990825"),
            ("25 celsius + 5 celsius", "= 30 °C"),
        ] {
            assert_eq!(get(sum).map(|a| a.shown()), Ok(answer.to_owned()), "{sum}");
        }
        assert_eq!(get("sin(30)").unwrap().reading, "sin(30 radians)");
        assert!(get("sin(30)").unwrap().note.is_some());
        assert!(get("sin(pi/2)").unwrap().note.is_none());
        assert_eq!(get("5+5 =").unwrap().after("5+5 ="), "5+5 = 10");
        assert!(get("5 km / 2").unwrap().plain() && get("3-5").unwrap().plain());
        assert!(!get("3 m + 2 s").unwrap().plain() && !get("x+1=3").unwrap().plain());
        assert_eq!(get("x+1=3").unwrap().after("x+1=3 "), "x+1=3 → x = 2");
        for (sum, problem) in [
            ("2+2=5", "that's never true"),
            ("2+2=4", "that's always true"),
            ("x^2 + 1 = 0", "no number makes that true"),
            ("3 +", "something is missing from that sum"),
            ("hello there", "that isn't a sum"),
            ("5 blorps + 2", "qalc doesn't know \"blorps\""),
        ] {
            assert_eq!(get(sum), Err(problem.to_owned()));
        }
        for bad in ["", "1/0", "sqrt(", "5 ++ * 3", "asdf(3)", "hello there", "factor(2^300+1)", "x"] {
            let result = get(bad);
            assert!(result.is_err(), "{bad}: {result:?}");
        }
        // The settings are ours, and qalc leaves them as they are.
        assert!(get("8/2(2+2)").is_ok());
        assert_eq!(fs::read_to_string(folder.join("qalc.cfg")).unwrap(), SETTINGS);
    }
}
