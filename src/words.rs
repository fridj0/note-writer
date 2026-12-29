//! Sums written out in words: "three meters per second squared" is 3 m/s².

use crate::calc::{PARTICLES, Rounding, is_unit, number_len};
use crate::known;
use crate::letters::plain_words;
use crate::script;

const NUMBERS: &[(&str, u128)] = &[
    ("zero", 0), ("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6), ("seven", 7), ("eight", 8),
    ("nine", 9), ("ten", 10), ("eleven", 11), ("twelve", 12), ("thirteen", 13), ("fourteen", 14), ("fifteen", 15),
    ("sixteen", 16), ("seventeen", 17), ("eighteen", 18), ("nineteen", 19), ("twenty", 20), ("thirty", 30),
    ("forty", 40), ("fifty", 50), ("sixty", 60), ("seventy", 70), ("eighty", 80), ("ninety", 90),
];
/// These are followed by how many zeros they have.
const BIG: &[(&str, u32)] = &[
    ("hundred", 2), ("thousand", 3), ("million", 6), ("billion", 9), ("trillion", 12), ("quadrillion", 15), ("quintillion", 18),
    ("sextillion", 21), ("septillion", 24), ("octillion", 27), ("nonillion", 30), ("decillion", 33),
];
const ORDINALS: &[&str] = &[
    "zeroth", "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh", "twelfth",
];
/// What goes before a number, and what to put around that number instead.
const BEFORE: &[(&str, &str, &str)] = &[
    ("factorial of", "(", ")!"),
    ("square root of", "sqrt(", ")"),
    ("cube root of", "cbrt(", ")"),
    ("root of", "sqrt(", ")"),
    ("natural logarithm of", "ln(", ")"),
    ("natural log of", "ln(", ")"),
    ("logarithm of", "log(", ")"),
    ("log of", "log(", ")"),
    ("ln of", "ln(", ")"),
    ("sine of", "sin(", ")"),
    ("sin of", "sin(", ")"),
    ("cosine of", "cos(", ")"),
    ("cos of", "cos(", ")"),
    ("tangent of", "tan(", ")"),
    ("tan of", "tan(", ")"),
    ("absolute value of", "abs(", ")"),
    ("square of", "(", ")^2"),
    ("cube of", "(", ")^3"),
    ("reciprocal of", "1/(", ")"),
    ("half of", "0.5*(", ")"),
    ("twice", "2*(", ")"),
    ("double", "2*(", ")"),
    ("triple", "3*(", ")"),
    ("negative", "-(", ")"),
    ("minus", "-(", ")"),
];
/// Things done to a list: "the sum of 2, 3 and 4".
const LISTS: &[(&str, &str, &str)] = &[
    ("sum of", "", " + "),
    ("product of", "", " * "),
    ("average of", "mean", ", "),
    ("mean of", "mean", ", "),
    ("median of", "median", ", "),
    ("total of", "", " + "),
    ("difference between", "", " - "),
    ("difference of", "", " - "),
    ("quotient of", "", " / "),
    ("maximum of", "max", ", "),
    ("max of", "max", ", "),
    ("largest of", "max", ", "),
    ("minimum of", "min", ", "),
    ("min of", "min", ", "),
    ("smallest of", "min", ", "),
    ("gcd of", "gcd", ", "),
    ("gcf of", "gcd", ", "),
    ("greatest common divisor of", "gcd", ", "),
    ("greatest common factor of", "gcd", ", "),
    ("highest common factor of", "gcd", ", "),
    ("lcm of", "lcm", ", "),
    ("least common multiple of", "lcm", ", "),
    ("lowest common multiple of", "lcm", ", "),
];
/// What the parts of a whole are called, from halves on.
const PARTS: &[&str] = &["half", "third", "quarter", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];
const BETWEEN: &[(&str, &str)] = &[
    ("plus", " + "),
    ("increased by", " + "),
    ("minus", " - "),
    ("decreased by", " - "),
    ("times", " * "),
    ("multiplied by", " * "),
    ("divided by", " / "),
    ("over", " / "),
    ("to the power of", "^"),
    ("to the power", "^"),
    ("raised to the power of", "^"),
    ("raised to", "^"),
    ("modulo", " mod "),
    ("mod", " mod "),
];
/// Units that people shorten.
const SHORT: &[(&str, &str)] = &[
    ("meter", "m"), ("metre", "m"), ("gram", "g"), ("second", "s"), ("minute", "min"), ("hour", "h"), ("newton", "N"),
    ("joule", "J"), ("watt", "W"), ("volt", "V"), ("ampere", "A"), ("amp", "A"), ("ohm", "Ω"), ("hertz", "Hz"),
    ("pascal", "Pa"), ("kelvin", "K"), ("mole", "mol"), ("liter", "L"), ("litre", "L"), ("coulomb", "C"),
    ("farad", "F"), ("tesla", "T"), ("mile", "mi"), ("foot", "ft"), ("feet", "ft"), ("inche", "in"), ("inch", "in"),
    ("pound", "lb"), ("yard", "yd"), ("celsius", "°C"), ("fahrenheit", "°F"),
];
const PREFIXES: &[(&str, &str)] =
    &[("kilo", "k"), ("centi", "c"), ("milli", "m"), ("micro", "µ"), ("nano", "n"), ("mega", "M"), ("giga", "G")];

/// The sum that `text` ends with, if there's one in words, written the usual way. Also returns
/// where it starts.
pub fn symbols(text: &str) -> Option<(usize, String)> {
    let text = text.trim_end().trim_end_matches('?');
    // The "root of 16" of "nth root of 16" isn't a square root.
    let nth = |start: usize| {
        let of = text[start..].get(..8).is_some_and(|w| w.eq_ignore_ascii_case("root of "));
        of && ["th", "st", "nd", "rd"].iter().any(|end| text[..start].trim_end().ends_with(end))
    };
    if let Some(found) = how_many(text) {
        return Some(found);
    }
    let starts = text.char_indices().filter(|(i, _)| *i == 0 || text[..*i].ends_with(' ') && !nth(*i)).map(|(i, _)| i);
    // Only the end of a long line could be a sum.
    let starts: Vec<usize> = starts.collect();
    starts[starts.len().saturating_sub(24)..].iter().find_map(|start| {
        // "the" and "a" can go before a sum, but don't start one.
        let mut said = Said { words: split(&text[*start..]), at: 0, needed: false };
        let mut sum = said.sum(false)?;
        // "one mile in km", but "1 mile in km" is fine as it is.
        let one = sum.contains(' ') && !sum.contains('(') && !sum.split(' ').any(|part| ["+", "-", "*", "/"].contains(&part));
        if text[*start..].starts_with(char::is_alphabetic) && one && let Some(to) = said.other_unit() {
            sum = format!("{sum} to {to}");
        }
        (said.at == said.words.len() && said.needed).then_some((*start, sum))
    })
}

/// `part` in brackets, unless it's just a number or a name.
fn bracketed(part: &str) -> String {
    let short = part.chars().all(|c| c.is_alphanumeric() || c == '.') || part.starts_with('(') && part.find(')') == Some(part.len() - 1);
    if short { part.to_owned() } else { format!("({part})") }
}

/// "how many feet in a mile" as "1 mi to ft".
fn how_many(text: &str) -> Option<(usize, String)> {
    let start = text.to_ascii_lowercase().rfind("how many ")?;
    let mut said = Said { words: split(&text[start..]), at: 2, needed: false };
    let unit = said.units()?;
    let _ = said.take("are there") || said.take("are") || said.take("is");
    let _ = said.take("in") || said.take("is");
    let one = said.take("a") || said.take("an");
    let number = if one { "1".to_owned() } else { said.number()? };
    let of = said.units()?;
    (said.at == said.words.len()).then(|| (start, format!("{number} {of} to {unit}")))
}

/// Words, with commas by themselves.
fn split(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for word in text.split_whitespace() {
        match word.strip_suffix(',').filter(|w| !w.is_empty()) {
            Some(before) => words.extend([before, ","]),
            None => words.push(word),
        }
    }
    words
}

/// Whether `word` is one like "million".
pub fn is_big(word: &str) -> bool {
    BIG.iter().any(|(name, _)| *name == word)
}

/// The 5 of "5th" and "fifth".
fn ordinal(word: &str) -> Option<u16> {
    let word = word.to_ascii_lowercase();
    let named = ORDINALS.iter().position(|name| *name == word).and_then(|n| n.try_into().ok());
    named.or_else(|| ["th", "st", "nd", "rd"].iter().find_map(|end| word.strip_suffix(end))?.parse().ok())
}

struct Said<'t> {
    words: Vec<&'t str>,
    at: usize,
    /// Whether there was anything that needed putting into symbols, besides a number.
    needed: bool,
}

impl Said<'_> {
    fn word(&self) -> Option<&str> {
        self.words.get(self.at).copied()
    }

    /// Move past `phrase`, if it comes next.
    fn take(&mut self, phrase: &str) -> bool {
        let words = phrase.split(' ').count();
        let next = self.words.get(self.at..self.at + words);
        let found = next.is_some_and(|next| next.iter().zip(phrase.split(' ')).all(|(a, b)| a.eq_ignore_ascii_case(b)));
        if found {
            self.at += words;
        }
        found
    }

    fn sum(&mut self, listing: bool) -> Option<String> {
        let mut out = self.part()?;
        while let Some(word) = self.word() {
            if listing && (word == "," || word == "and") {
                break;
            }
            if let Some((_, sign)) = BETWEEN.iter().find(|(words, _)| self.take(words)) {
                self.needed = true;
                let part = self.part()?;
                out = if *sign == "^" { format!("{}^{}", bracketed(&out), bracketed(&part)) } else { format!("{out}{sign}{part}") };
            } else if let Some(power) = self.nth_power() {
                self.needed = true;
                out = format!("{}^{power}", bracketed(&out));
            } else if self.take("to the") {
                self.needed = true;
                out = format!("{}^{}", bracketed(&out), bracketed(&self.part()?));
            } else if ["less than", "fewer than", "subtracted from"].iter().any(|words| self.take(words)) {
                self.needed = true;
                out = format!("{} - ({out})", self.part()?);
            } else if ["more than", "added to"].iter().any(|words| self.take(words)) {
                self.needed = true;
                out = format!("{} + {out}", self.part()?);
            } else if let Some(sign) = ["+", "-", "*", "/", "×", "÷", "^"].iter().find(|s| self.take(s)) {
                out = format!("{out} {sign} {}", self.part()?);
            } else {
                break;
            }
        }
        Some(out)
    }

    /// The rest of "one mile in kilometres", or of "one mole in atoms".
    fn other_unit(&mut self) -> Option<String> {
        if !["in", "to", "into", "as"].iter().any(|w| self.take(w)) {
            return None;
        }
        let from = self.at;
        let unit = self.units().filter(|_| self.at == self.words.len()).or_else(|| {
            let what = self.words[from..].join(" ");
            let particles = what.rsplit(' ').next().is_some_and(|w| PARTICLES.contains(&w));
            (particles || plain_words(&what).iter().all(|w| is_unit(w)) || known::unit(&what, 0).is_some_and(|(len, _)| len == what.len())).then_some(what)
        })?;
        (self.at, self.needed) = (self.words.len(), true);
        Some(unit)
    }

    /// "to the 5th power"
    fn nth_power(&mut self) -> Option<String> {
        let [to, the, nth, power] = self.words.get(self.at..self.at + 4)? else { return None };
        let whole = nth.bytes().all(|b| b.is_ascii_digit()).then(|| nth.parse().ok()).flatten();
        let power = ordinal(nth).or(whole).filter(|_| *to == "to" && *the == "the" && *power == "power")?;
        self.at += 4;
        Some(power.to_string())
    }

    fn part(&mut self) -> Option<String> {
        // A third of 90
        let before = self.at;
        if (self.take("a") || self.take("one")) && let Some(size) = self.size() {
            self.needed = true;
            return Some(if self.take("of") { format!("(1/{size}) * {}", self.part()?) } else { format!("(1/{size})") });
        }
        self.at = before;
        let _ = self.take("the") || self.take("a") && !self.word()?.starts_with("hundred");
        for (what, function) in [("log base", "log"), ("logarithm base", "log")] {
            if self.take(what) {
                self.needed = true;
                let base = self.number()?;
                return self.take("of").then_some(format!("{function}({}, {base})", self.part()?));
            }
        }
        if self.take("remainder of") || self.take("remainder when") {
            self.needed = true;
            let top = self.part()?;
            let _ = self.take("is");
            return self.take("divided by").then_some(format!("(({top}) mod ({}))", self.part()?));
        }
        // The 5th root of 32
        if let Some(nth) = self.word().and_then(ordinal)
            && self.words.get(self.at + 1..self.at + 3).is_some_and(|w| w[0].eq_ignore_ascii_case("root") && w[1].eq_ignore_ascii_case("of"))
        {
            self.at += 3;
            self.needed = true;
            return Some(format!("root({}, {nth})", self.part()?));
        }
        if let Some((_, start, end)) = BEFORE.iter().find(|(words, ..)| self.take(words)) {
            self.needed = true;
            if self.word() == Some("e") {
                self.at += 1;
                return Some(format!("{start}e{end}"));
            }
            return Some(format!("{start}{}{end}", self.part()?));
        }
        if let Some((_, function, between)) = LISTS.iter().find(|(words, ..)| self.take(words)) {
            self.needed = true;
            let mut parts = vec![self.sum(true)?];
            while self.take(",") | self.take("and") {
                parts.push(self.sum(true)?);
            }
            return (parts.len() > 1).then(|| format!("{function}({})", parts.join(between)));
        }
        let mut number = self.number()?;
        // Three quarters, and two and a half.
        if let Some(size) = self.size() {
            self.needed = true;
            number = format!("({number}/{size})");
        } else if self.take("and") {
            let one = self.take("a");
            let top = if one { "1".to_owned() } else { self.number().unwrap_or_default() };
            let size = self.size().filter(|_| !top.is_empty());
            if let Some(size) = size {
                self.needed = true;
                number = format!("({number}+{top}/{size})");
            } else {
                self.at = self.words[..self.at].iter().rposition(|w| *w == "and")?;
            }
        }
        if number.contains('/') && self.take("of") {
            self.needed = true;
            return Some(format!("({number}) * {}", self.part()?));
        }
        if self.take("percent") || self.take("%") {
            let of = self.take("of");
            self.needed |= of;
            return Some(if of { format!("{number}% * {}", self.part()?) } else { format!("{number}%") });
        }
        let Some(unit) = self.units() else {
            let power = if self.take("squared") { "^2" } else if self.take("cubed") { "^3" } else { "" };
            self.needed |= !power.is_empty();
            let factorial = self.take("factorial");
            self.needed |= factorial;
            return Some(format!("{number}{power}{}", if factorial { "!" } else { "" }));
        };
        Some(format!("{number} {unit}"))
    }

    /// What to divide by for "thirds".
    fn size(&mut self) -> Option<usize> {
        let word = self.word()?.to_lowercase();
        let one = match word.as_str() {
            "halves" => "half",
            "fourth" | "fourths" => "quarter",
            word => word.strip_suffix('s').unwrap_or(word),
        };
        let size = PARTS.iter().position(|part| *part == one)? + 2;
        self.at += 1;
        Some(size)
    }

    fn number(&mut self) -> Option<String> {
        let mut number = self.whole_number()?;
        // "five point two"
        if self.word() == Some("point") && number.bytes().all(|b| b.is_ascii_digit()) {
            let from = self.at;
            self.at += 1;
            let mut decimals = String::new();
            while let Some(word) = self.word() {
                match NUMBERS.iter().find(|(n, v)| *v < 10 && word.eq_ignore_ascii_case(n)) {
                    Some((_, digit)) => decimals += &digit.to_string(),
                    None if decimals.is_empty() && word.bytes().all(|b| b.is_ascii_digit()) => decimals += word,
                    None => break,
                }
                self.at += 1;
            }
            if decimals.is_empty() {
                self.at = from;
            } else {
                self.needed = true;
                number = format!("{number}.{decimals}");
            }
        }
        Some(number)
    }

    fn whole_number(&mut self) -> Option<String> {
        let word = self.word()?;
        if ["pi", "π"].contains(&word) {
            self.at += 1;
            return Some("pi".to_owned());
        }
        let sign = usize::from(word.starts_with('-'));
        if word.len() > sign && number_len(&word[sign..]) == word.len() - sign {
            let mut number = word.replace(',', "");
            self.at += 1;
            // "3 million", though that needs the words.
            while let Some((_, zeros)) = BIG.iter().find(|(name, _)| self.word() == Some(name)) {
                self.at += 1;
                self.needed = true;
                number = if *zeros > 12 { format!("({number}*10^{zeros})") } else { format!("({number}*{})", 10u64.pow(*zeros)) };
            }
            return Some(number);
        }
        // Something already in symbols, such as "(3+4)".
        if word.starts_with(|c: char| c == '(' || c.is_ascii_digit()) && word.chars().all(|c| c.is_ascii_digit() || "()+-*/^.%²³!".contains(c)) {
            let word = word.to_owned();
            self.at += 1;
            return Some(word);
        }
        let (mut total, mut part, mut any) = (0u128, 0u128, false);
        while let Some(word) = self.word() {
            let word = word.to_lowercase();
            let pieces: Vec<&str> = word.split('-').collect();
            let small: Option<Vec<u128>> = pieces.iter().map(|p| NUMBERS.iter().find(|(n, _)| n == p).map(|(_, v)| *v)).collect();
            if let Some(values) = small {
                // "five five" isn't a number.
                let value: u128 = values.iter().sum();
                if part % 10 != 0 || (part % 100 != 0 && value >= 10) {
                    break;
                }
                part += value;
            } else if let Some((_, zeros)) = BIG.iter().find(|(name, _)| *name == word) {
                part = part.max(1);
                if *zeros == 2 {
                    part = part.checked_mul(100)?;
                } else {
                    total = total.checked_add(part.checked_mul(10u128.pow(*zeros))?)?;
                    part = 0;
                }
            } else if word == "and" && any && self.words.get(self.at + 1).is_some_and(|w| NUMBERS.iter().any(|(n, _)| w.split('-').next() == Some(n))) && part >= 100 {
                // "a hundred and five"
            } else {
                break;
            }
            any = true;
            self.at += 1;
        }
        any.then(|| (total + part).to_string())
    }

    /// "kilograms per square meter" as kg/m^2.
    fn units(&mut self) -> Option<String> {
        let mut out = self.unit()?;
        loop {
            if self.take("per") {
                // "5 per 2" isn't about units.
                self.needed = true;
                out = format!("{out}/{}", self.unit()?);
            } else if let Some(more) = self.unit() {
                self.needed = true;
                out = format!("{out}*{more}");
            } else {
                // Not "m/s/s", which qalc makes a mess of.
                return Some(repeated(&out));
            }
        }
    }

    fn unit(&mut self) -> Option<String> {
        let before = self.at;
        let power = if self.take("square") { "^2" } else if self.take("cubic") { "^3" } else if self.take("quartic") { "^4" } else { "" };
        let unit = self.word().filter(|w| (is_unit(w) || short(w).is_some()) && !["in", "a"].contains(w)).map(|w| short(w).unwrap_or(w.to_owned()));
        let Some(unit) = unit else {
            self.at = before;
            return None;
        };
        self.at += 1;
        let after = if !power.is_empty() { "" } else if self.take("squared") { "^2" } else if self.take("cubed") { "^3" } else { "" };
        self.needed |= !power.is_empty() || !after.is_empty();
        Some(format!("{unit}{power}{after}"))
    }
}

/// The symbol for a unit that was written out.
fn short(word: &str) -> Option<String> {
    let find = |word: &str| {
        SHORT.iter().find(|(long, _)| word == *long || word.strip_suffix('s') == Some(long)).map(|(_, short)| *short)
    };
    let word = word.to_lowercase();
    find(&word).map(str::to_owned).or_else(|| {
        PREFIXES.iter().find_map(|(long, prefix)| Some(format!("{prefix}{}", word.strip_prefix(long).and_then(find)?)))
    })
}

/// "m/s/s/s" as "m/s^3".
pub fn repeated(units: &str) -> String {
    let mut parts = units.split('/');
    let mut out = parts.next().unwrap_or_default().to_owned();
    let mut below: Vec<(&str, usize)> = Vec::new();
    for part in parts {
        match below.iter_mut().find(|(unit, _)| *unit == part) {
            Some((_, times)) => *times += 1,
            None => below.push((part, 1)),
        }
    }
    for (unit, times) in below {
        out.push('/');
        out += &if times > 1 { format!("{unit}^{times}") } else { unit.to_owned() };
    }
    out
}

/// `text` with everything that can be typed in more than one way typed the way the rest of nw
/// takes it. `asked` is whether it ended with "=", so that it has to be a sum.
pub fn usual(text: &str, asked: bool) -> String {
    let chars: Vec<char> = text.replace('∛', "³√").replace('∜', "⁴√").chars().map(usual_sign).collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let digits = |from: usize| (from..).take_while(|i| digit(*i)).count();
    let is = |i: usize, c: char| chars.get(i) == Some(&c);
    let gap = |i: usize| chars.get(i).is_some_and(|c| " \u{a0}\u{2009}\u{202f}".contains(*c));
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        // Whether a number or word could start here.
        let fresh = !out.ends_with(|c: char| c.is_alphanumeric() || c == '.' || c == ',');
        if c.is_ascii_digit() && fresh {
            let len = digits(i);
            // 0x1F and 0b101
            let base = if is(i + 1, 'x') { 16 } else { 2 };
            let end = i + 2 + (i + 2..).take_while(|i| chars.get(*i).is_some_and(|c| c.is_digit(base))).count();
            if c == '0' && len == 1 && (is(i + 1, 'x') || is(i + 1, 'b')) && end > i + 2 && !chars.get(end).is_some_and(|c| c.is_alphanumeric())
                && let Ok(number) = u64::from_str_radix(&chars[i + 2..end].iter().collect::<String>(), base)
            {
                out += &number.to_string();
                let rest: String = chars[end..].iter().collect();
                let said = ["in decimal", "to decimal", "as decimal", "in base 10"].contains(&rest.trim());
                i = if said { chars.len() } else { end };
                continue;
            }
            // 1 000 000
            let mut end = i + len;
            while (1..=3).contains(&len) && gap(end) && digits(end + 1) == 3 {
                end += 4;
            }
            if end > i + len {
                out.extend(chars[i..end].iter().filter(|c| c.is_ascii_digit()));
                i = end;
                continue;
            }
            // 1 1/2
            let top = i + len + 1;
            let slash = top + digits(top);
            let bottom = slash + 1;
            let end = bottom + digits(bottom);
            let number = |from: usize, to: usize| chars[from..to].iter().collect::<String>().parse::<u32>().ok();
            if gap(i + len) && slash > top && is(slash, '/') && end > bottom && !(is(end, '.') && digit(end + 1)) && !is(end, '/')
                && let (Some(whole), Some(top), Some(bottom)) = (number(i, i + len), number(top, slash), number(bottom, end))
                && top < bottom && bottom <= 64
            {
                let value = f64::from(whole) + f64::from(top) / f64::from(bottom);
                let decimal = value.to_string();
                out += &if decimal.len() < 11 { decimal } else { format!("({whole}+{top}/{bottom})") };
                i = end;
                continue;
            }
            // 1,00,000 is how it's written in India.
            let end = (i + len..).step_by(3).find(|at| !(is(*at, ',') && digits(at + 1) == 2)).unwrap_or(i + len);
            if len < 3 && end > i + len && is(end, ',') && digits(end + 1) == 3 {
                out.extend(chars[i..end + 4].iter().filter(|c| c.is_ascii_digit()));
                i = end + 4;
                continue;
            }
            // 10C3 and 10P3
            let letter = i + len;
            let end = letter + 1 + digits(letter + 1);
            if (is(letter, 'C') || is(letter, 'P')) && end > letter + 1 && !chars.get(end).is_some_and(|c| c.is_alphanumeric()) {
                let part = |from: usize, to: usize| chars[from..to].iter().collect::<String>();
                let function = if is(letter, 'C') { "binomial" } else { "perm" };
                out += &format!("{function}({}, {})", part(i, letter), part(letter + 1, end));
                i = end;
                continue;
            }
            out.extend(&chars[i..i + len]);
            i += len;
            continue;
        }
        let after_number = out.trim_end().ends_with(|c: char| c.is_ascii_digit() || c == ')');
        // 3x10^8 and 3 X 4
        if after_number && (c == 'x' && !out.ends_with(' ') && digit(i + 1) || c == 'X' && out.ends_with(' ') && gap(i + 1) && digit(i + 2)) {
            out.push('×');
            i += 1;
            continue;
        }
        // [3 + 4] * 2
        if c == '[' || c == '{' && !out.ends_with(['^', '_']) {
            let inside: String = chars[i + 1..].iter().take_while(|c| !"[]{}".contains(**c)).collect();
            let sum = inside.contains(|c: char| c.is_ascii_digit()) && inside.contains(|c| "+-*/^×÷·√".contains(c));
            let fits = inside.chars().all(|c| c.is_ascii_digit() || " .,+-*/^×÷·√()".contains(c) || script::kind(c).is_some());
            let end = i + 1 + inside.chars().count();
            if sum && fits && (is(end, ']') && c == '[' || is(end, '}') && c == '{') && !is(end + 1, '(') {
                out += &format!("({})", usual(&inside, asked));
                i = end + 1;
                continue;
            }
        }
        // 17 % 5
        let spaced = i > 0 && gap(i - 1) && gap(i + 1) && digit(i + 2);
        if c == '%' && after_number && (spaced || asked && i > 0 && digit(i - 1) && digit(i + 1)) {
            out += if spaced { "mod" } else { " mod " };
            i += 1;
            continue;
        }
        // "3 – 5" is a sum if there's an equals sign after it. Otherwise it could be anything.
        if c == '–' && asked && (gap(i + 1) == out.ends_with(' ')) {
            out.push('-');
            i += 1;
            continue;
        }
        // ³√27
        if let Some(root) = "²³⁴⁵⁶⁷⁸⁹".chars().position(|r| r == c).filter(|_| is(i + 1, '√') && fresh) {
            let from = i + 2;
            let mut depth = 0;
            let end = if is(from, '(') {
                let close = (from..chars.len()).find(|i| {
                    depth += i32::from(is(*i, '(')) - i32::from(is(*i, ')'));
                    depth == 0
                });
                close.map_or(chars.len(), |at| at + 1)
            } else {
                let from = from + usize::from(is(from, '-'));
                from + (from..).take_while(|i| digit(*i) || is(*i, '.') && digit(*i + 1)).count()
            };
            if end > from {
                let inside: String = chars[from..end].iter().collect();
                out += &match root {
                    0 => format!("sqrt({inside})"),
                    1 => format!("cbrt({inside})"),
                    _ => format!("root({inside}, {})", root + 2),
                };
                i = end;
                continue;
            }
        }
        if c.is_alphabetic() && fresh {
            // C(10, 3), nCr(10, 3) and "10 choose 3"
            let word: String = chars[i..].iter().take_while(|c| c.is_alphabetic()).collect();
            let end = i + word.chars().count();
            let function = match word.as_str() {
                "C" | "nCr" | "ncr" | "choose" => "binomial",
                "P" | "nPr" | "npr" | "permute" => "perm",
                _ => "",
            };
            let inside: String = chars[end..].iter().skip(1).take_while(|c| **c != ')').collect();
            let whole = |text: &str| !text.trim().is_empty() && text.trim().bytes().all(|b| b.is_ascii_digit());
            if !function.is_empty() && is(end, '(') && inside.split_once(',').is_some_and(|(n, r)| whole(n) && whole(r)) {
                out += function;
                i = end;
                continue;
            }
            let number = out.trim_end().rfind(|c: char| !c.is_ascii_digit()).map_or(0, |at| at + 1);
            if ["choose", "nCr", "nPr"].contains(&word.as_str()) && after_number && gap(end) && digit(end + 1) && out.is_char_boundary(number) && whole(&out[number..]) {
                let next = end + 1 + digits(end + 1);
                let below: String = chars[end + 1..next].iter().collect();
                let above = out.split_off(number);
                out += &format!("{function}({}, {below})", above.trim());
                i = next;
                continue;
            }
            // qalc takes "inf" for inches. The one of v_inf is part of a name.
            let infinite = ["inf", "Inf", "infinity", "Infinity"].contains(&word.as_str()) && !out.ends_with('_');
            out += if infinite && !is(end, '_') { "∞" } else { &word };
            i = end;
            continue;
        }
        out.push(c);
        i += 1;
    }
    // Not the word "as", when it's the only thing after a number.
    if let Some(number) = out.trim_end().strip_suffix("as").map(str::trim).filter(|n| asked && !n.is_empty() && number_len(n) == n.len()) {
        return format!("{number} attoseconds");
    }
    let out = big_money(&out).unwrap_or(out);
    percentages(&out).or_else(|| acidity(&out)).unwrap_or(out)
}

/// The sign that's used for every one that looks like it.
fn usual_sign(c: char) -> char {
    match c {
        '−' | '‐' | '‑' | '﹣' | '－' => '-',
        '⋅' | '∙' => '·',
        '∕' | '⁄' | '／' => '/',
        '∗' | '＊' => '*',
        '＋' => '+',
        '✕' | '✖' | '⨯' => '×',
        '＝' => '=',
        _ => c,
    }
}

/// "$5 million" as "$5000000".
fn big_money(text: &str) -> Option<String> {
    let (at, sign) = text.match_indices(['$', '€', '£']).next()?;
    let amount = &text[at + sign.len()..];
    let len = number_len(amount);
    let after = amount[len..].strip_prefix(' ').filter(|_| len > 0)?;
    let (name, zeros) = BIG.iter().find(|(name, zeros)| (6..=12).contains(zeros) && after.strip_prefix(name).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric)))?;
    let (whole, part) = amount[..len].split_once('.').unwrap_or((&amount[..len], ""));
    let zeros = (*zeros as usize).checked_sub(part.len())?;
    let rest = &after[name.len()..];
    if text[..at].trim().is_empty() && rest.trim().is_empty() {
        return None;
    }
    let whole = format!("{}{part}{}", whole.replace(',', ""), "0".repeat(zeros));
    Some(format!("{}{sign}{}{}", &text[..at], whole.trim_start_matches('0'), big_money(rest).unwrap_or(rest.to_owned())))
}

/// "25 as a percentage of 200", and the other ways to say it, as "25/200 to percent".
fn percentages(text: &str) -> Option<String> {
    let line = text.trim_end().trim_end_matches('?');
    let start = |part: &str| part.rfind(' ').map_or(0, |at| at + 1);
    let amount = |part: &str| {
        let bare = part.trim_start_matches(['$', '€', '£']);
        !bare.is_empty() && number_len(bare) == bare.len()
    };
    for percent in ["percentage", "percent", "%"] {
        for between in [" as a {} of ", " is what {} of ", " as {} of "] {
            let Some((part, all)) = line.split_once(&between.replace("{}", percent)) else { continue };
            let from = start(part);
            if amount(&part[from..]) && amount(all) {
                return Some(format!("{}{}/{all} to percent", &part[..from], &part[from..]));
            }
        }
        for before in ["what {} of ", "What {} of "] {
            let Some((first, rest)) = line.split_once(&before.replace("{}", percent)) else { continue };
            let Some((all, part)) = rest.split_once(" is ") else { continue };
            if amount(part) && amount(all) {
                return Some(format!("{first}{part}/{all} to percent"));
            }
        }
        // 20% off 50, and a 20% tip on 45
        for (what, less) in [(" off ", true), (" tip on ", false), (" tax on ", false), (" interest on ", false)] {
            let Some((off, price)) = line.split_once(&format!("{}{percent}{what}", if percent == "%" { "" } else { " " })) else { continue };
            let from = start(off);
            let price = price.strip_prefix("of ").unwrap_or(price);
            if amount(&off[from..]) && amount(price) {
                let sum = if less { format!("{price} - {}%", &off[from..]) } else { format!("{}% of {price}", &off[from..]) };
                return Some(format!("{}{sum}", &off[..from]));
            }
        }
    }
    None
}

/// "4.1 pH to hydronium concentration" as "10^-4.1 mol/L".
fn acidity(text: &str) -> Option<String> {
    let line = text.trim_end().trim_end_matches('?');
    let (about, wanted) = [" to ", " in ", " as "].iter().filter_map(|w| line.rsplit_once(w)).max_by_key(|(about, _)| about.len())?;
    let wanted = wanted.strip_prefix("the ").unwrap_or(wanted);
    let ion = wanted.strip_suffix(" concentration").or(wanted.strip_prefix("concentration of ")).unwrap_or(wanted);
    let power = match ion.trim_matches(['[', ']']) {
        "hydronium" | "hydronium ions" | "hydrogen ion" | "hydrogen ions" | "H+" | "H⁺" | "H3O+" | "H3O⁺" | "H₃O⁺" | "concentration" => "",
        "hydroxide" | "hydroxide ions" | "OH-" | "OH⁻" => "-14+",
        _ => return None,
    };
    let is_number = |n: &str| !n.is_empty() && number_len(n) == n.len();
    let (before, after) = about.split_once("pH")?;
    let after = after.trim_start_matches([' ', '=', ':']);
    let after = after.strip_prefix("of ").unwrap_or(after);
    let (before, number) = if is_number(after) { (before, after) } else {
        let before = before.trim_end();
        let from = before.rfind(' ').map_or(0, |at| at + 1);
        (&before[..from], Some(&before[from..]).filter(|n| after.is_empty() && is_number(n))?)
    };
    let sign = if power.is_empty() { "-" } else { "" };
    Some(format!("{before}(10^({power}{sign}{number}) mol/L) to mol/L"))
}

/// More than this only fills up the note.
const MOST_DIGITS: u16 = 1000;

/// "1/7 to 3 decimal places" is 1/7, rounded.
pub fn rounding(text: &str) -> Option<(&str, Rounding)> {
    let text = text.trim_end();
    let lower = text.to_ascii_lowercase();
    let nearest = [
        ("whole number", Rounding::Places(0)), ("integer", Rounding::Places(0)), ("one", Rounding::Places(0)),
        ("tenth", Rounding::Places(1)), ("hundredth", Rounding::Places(2)), ("thousandth", Rounding::Places(3)),
        ("cent", Rounding::Places(2)), ("ten", Rounding::Zeros(1)), ("10", Rounding::Zeros(1)),
        ("hundred", Rounding::Zeros(2)), ("100", Rounding::Zeros(2)), ("thousand", Rounding::Zeros(3)),
        ("1000", Rounding::Zeros(3)), ("million", Rounding::Zeros(6)),
    ];
    for (name, rounding) in nearest {
        if let Some(rest) = lower.strip_suffix(name).and_then(|r| r.strip_suffix(" to the nearest ")) {
            return Some((unrounded(&text[..rest.len()]), rounding));
        }
    }
    let kinds: &[(&str, bool)] = &[
        ("decimal places", true), ("decimal place", true), ("decimals", true), ("places", true), ("d.p.", true), ("dp", true),
        ("decimal digits", true), ("significant figures", false), ("significant digits", false), ("significant figure", false), ("significant digit", false), ("sig figs", false), ("sig fig", false),
        ("sigfigs", false), ("sig. figs.", false), ("s.f.", false), ("sf", false), ("digits", false), ("digit", false),
    ];
    let bare = lower.trim_end_matches(')');
    let (rest, places) = kinds.iter().find_map(|(name, places)| Some((bare.strip_suffix(name)?.trim_end(), *places)))?;
    let start = rest.rfind([' ', '(']).map_or(0, |at| at + 1);
    let word = &rest[start..];
    let before = rest[..start].trim_end();
    // "to the 20th decimal place"
    let nth = before.strip_suffix(" to the").and_then(|before| Some((before, ordinal(word)?)));
    let (before, number) = match nth {
        Some(nth) => nth,
        None => {
            let number = word.parse().ok().or_else(|| NUMBERS.iter().find(|(n, _)| *n == word).map(|(_, v)| *v as u16))?;
            (before.strip_suffix(" to").or(before.strip_suffix(['(', ',']))?, number)
        }
    };
    if number > MOST_DIGITS || !places && number == 0 {
        return None;
    }
    Some((unrounded(&text[..before.len()]), if places { Rounding::Places(number) } else { Rounding::Digits(number) }))
}

fn unrounded(text: &str) -> &str {
    let text = text.trim_end().trim_end_matches(',');
    text.strip_suffix(" rounded").or(text.strip_suffix(" correct")).unwrap_or(text).trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_in_words() {
        for (text, sum) in [
            ("three meters per second squared", "3 m/s^2"),
            ("5 kilograms per square meter", "5 kg/m^2"),
            ("3 cubic meters", "3 m^3"),
            ("3 meters cubed", "3 m^3"),
            ("3 meters per second per second", "3 m/s^2"),
            ("factorial of 5", "(5)!"),
            ("so the factorial of five", "(5)!"),
            ("the square root of 16", "sqrt(16)"),
            ("square root of 16 plus 9", "sqrt(16) + 9"),
            ("twenty-five plus one hundred and five", "25 + 105"),
            ("three million times 2", "3000000 * 2"),
            ("two quadrillion plus 1", "2000000000000000 + 1"),
            ("5th root of 100", "root(100, 5)"),
            ("the fourth root of 81", "root(81, 4)"),
            ("one mile in km", "1 mi to km"),
            ("two kilometers per hour in m/s", "2 km/h to m/s"),
            ("3 million times 2", "(3*1000000) * 2"),
            ("the sum of 5, 6 and 7", "(5 + 6 + 7)"),
            ("average of 3, 4, and 5", "mean(3, 4, 5)"),
            ("20 percent of 50", "20% * 50"),
            ("2 to the power of 10", "2^10"),
            ("2 to the 10th power", "2^10"),
            ("5 squared plus 3", "5^2 + 3"),
            ("sine of 30 degrees", "sin(30 degrees)"),
            ("half of 30", "0.5*(30)"),
            ("5 factorial", "5!"),
            ("5 newton meters", "5 N*m"),
            ("I have 5 times 3", "5 * 3"),
            ("(3+4) times 2", "(3+4) * 2"),
        ] {
            assert_eq!(symbols(text).map(|(_, s)| s).as_deref(), Some(sum), "{text}");
        }
        for text in [
            "", "five", "5 km", "5", "one of these", "five apples plus two", "the end", "times", "per second", "one two", "over and over",
            "a minus", "second", "in one minute", "chapter five",
        ] {
            assert_eq!(symbols(text), None, "{text}");
        }
    }

    #[test]
    fn how_to_round() {
        for (text, rest, rounding_to) in [
            ("1/7 to 3 decimal places", "1/7", Rounding::Places(3)),
            ("1/7 to 3 dp", "1/7", Rounding::Places(3)),
            ("1/7 (3 dp)", "1/7", Rounding::Places(3)),
            ("1/7, 3 sf", "1/7", Rounding::Digits(3)),
            ("1/7 rounded to three sig figs", "1/7", Rounding::Digits(3)),
            ("2/3 to the nearest tenth", "2/3", Rounding::Places(1)),
            ("pi to 30 digits", "pi", Rounding::Digits(30)),
            ("1/7 to 250 digits", "1/7", Rounding::Digits(250)),
            ("1/7 to the 20th decimal place", "1/7", Rounding::Places(20)),
        ] {
            assert_eq!(rounding(text), Some((rest, rounding_to)), "{text}");
        }
        for text in ["", "5 km to miles", "digits", "3 digits", "to 3 dp", "it has 3 decimal places"] {
            assert_eq!(rounding(text), None, "{text}");
        }
    }
}
