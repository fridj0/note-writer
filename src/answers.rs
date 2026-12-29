//! Decides what a line is asking for: a sum, a letter, an equation to solve, or something in words.

use crate::calc::{self, Answer, Calc, MISMATCH, Rounding, Worked, is_unit, number_len, understand};
use crate::eggs;
use crate::known;
use crate::letters::{self, How, Letters, Read, only_name, strip_label, strip_marks};
use crate::script::{self, Script};
use crate::words;

/// A line, taken apart.
struct Asked<'t> {
    letters: Letters,
    /// The end of the line, after any other equations: "2x + 1" of "x = 4, y = 2x + 1".
    tail: &'t str,
    /// Whether there was an equals sign before it.
    equation: bool,
    /// How to read it.
    how: How,
}

impl Calc {
    /// How to read a sum that was typed.
    fn how(&self) -> How {
        How { pemdas: self.pemdas, ..How::default() }
    }

    /// Take `line` apart, given the text `above` it.
    fn asked<'t>(&self, line: &'t str, above: &str) -> Asked<'t> {
        let mut letters = Letters::above(above);
        let mut parts = letters::parts(line);
        let last = strip_label(parts.pop().unwrap_or_default());
        for part in parts {
            letters.add(part);
        }
        let sign = last.char_indices().rfind(|(_, c)| "=≈".contains(*c));
        let tail = sign.map_or(last, |(at, c)| last[at + c.len_utf8()..].trim());
        let value_of = sign.and_then(|(at, _)| only_name(last[..at].rsplit(char::is_whitespace).find(|w| !w.is_empty())?));
        Asked { letters, tail, equation: sign.is_some(), how: How { loose: sign.is_some(), value_of, ..self.how() } }
    }

    /// What to put after the "=" that `line` ended with, given the text `above` it.
    /// None if it doesn't ask for anything.
    pub fn finish(&self, line: &str, above: &str) -> Option<Worked> {
        // 0x1F
        let mut typed = line.trim_end();
        for end in [" in decimal", " to decimal", " as decimal", " in base 10"] {
            typed = typed.strip_suffix(end).unwrap_or(typed);
        }
        let line = &words::usual(line, true);
        let last = |text: &str| text.trim_end().rsplit(' ').next().unwrap_or_default().to_owned();
        let (from, to) = (last(typed), last(line));
        if (from.starts_with("0x") || from.starts_with("0b")) && from != to {
            return Some(Ok(Answer::new(&from, &to)));
        }
        if let Some([plus, minus]) = either_sign(line) {
            let (plus, minus) = (self.finish(&plus, above)?, self.finish(&minus, above)?);
            return Some(plus.and_then(|plus| Ok(both(line, plus, minus?))));
        }
        let (line, calc) = self.rounded_to(line);
        let line = line.trim_end();
        let asked = self.asked(line, above);
        let tail = asked.tail;
        if calc.strict {
            // 3.14159 to 2 decimal places, perhaps with a unit.
            let amount = tail.trim_start_matches(['-', '$', '€', '£']);
            let number = number_len(amount);
            // 1e-10 has to be written out first.
            let written_out = !amount[..number].contains(['e', 'E']);
            if number > 0 && !written_out {
                return Some(calc.calculate(tail));
            }
            if number > 0 && (amount.len() == number || quantity(tail, &asked).is_some()) {
                return Some(Ok(Answer::new(tail, &calc.round(&tail.replace(',', "")))));
            }
        }
        if only_name(tail).is_some() {
            if let Some(found) = calc.resolve(tail, &asked.letters) {
                return Some(found);
            }
            if let Some((qalc, about, true)) = known::symbol(tail) {
                return Some(calc.calculate(qalc).map(|a| Answer { reading: tail.to_owned(), ..a }.with_note(about)));
            }
        }
        if let Some(found) = calc.each_in(tail, &asked.letters) {
            return Some(found);
        }
        if let Some(done) = calc.command(line, &asked.letters) {
            return Some(done);
        }
        // The letters on both sides are what matters here, and not their values.
        if asked.equation && let Some(equation) = letters::parts(line).last().filter(|p| p.contains('=')).map(|p| p.trim())
            && Letters::default().read(equation, How { loose: true, ..self.how() }).is_some_and(|read| calc.always(&read))
        {
            return Some(Ok(Answer::new(equation, "true").with_note(TRIED)));
        }
        if quantity(tail, &asked).is_some() {
            return known::answer(line).or_else(|| calc.other_units(tail)).map(Ok);
        }
        if let Some(answer) = calc.several_units(tail) {
            return Some(Ok(answer));
        }
        if let Some(imaginary) = imaginary(tail).filter(|_| !asked.letters.has("i")) {
            let sum = imaginary.replace("pi", "π").replace("iπ", "i*π").replace("πi", "π*i");
            let worked = calc.calculate(&sum).map(|a| Answer { reading: tail.to_owned(), ..a });
            return Some(worked).filter(|w| !w.as_ref().is_ok_and(|a| same(&a.answer, tail)));
        }
        if let Some(percent) = tail.strip_suffix('%').filter(|n| !n.is_empty() && number_len(n) == n.len()) {
            return Some(calc.calculate(&format!("{percent}/100")).map(|a| Answer { reading: tail.to_owned(), exact: None, note: None, ..a }));
        }
        let mut problem = None;
        let mut keep = |worked: Worked| match worked {
            Ok(answer) if answer.plain() => Some(answer),
            // 5 kg + 3 m stays as it is.
            Ok(answer) if answer.answer.contains(" + ") && !answer.solved => {
                problem = problem.take().or(Some(MISMATCH.to_owned()));
                None
            }
            Ok(_) => None,
            Err(e) => {
                problem = problem.take().or(Some(e));
                None
            }
        };
        match calc.with_letters(&asked, tail) {
            Some(Ok(answer)) => return (!same(&answer.answer, tail)).then_some(Ok(answer)),
            Some(Err(e)) => _ = keep(Err(e)),
            None => {}
        }
        let found = calc::find(line);
        // All of "5 plus 3 times 2", and not just the "3 times 2".
        let more = found.is_some_and(|sum| words::symbols(line).is_some_and(|(start, _)| start < sum.as_ptr() as usize - line.as_ptr() as usize));
        if more && let Some(answer) = calc.in_words(line).and_then(&mut keep) {
            return Some(Ok(answer));
        }
        if let Some(sum) = found {
            return keep(calc.plain_sum(sum)).map(Ok).or(problem.map(Err));
        }
        if let Some(answer) = known::answer(line).or_else(|| egg(line)) {
            return Some(Ok(answer));
        }
        let suffix = suffixes(tail).find_map(|part| keep(calc.with_values(&asked, part)?));
        let found = suffix.or_else(|| keep(calc.in_words(line)?)).or_else(|| {
            let end = tail.char_indices().find(|(i, c)| c.is_ascii_digit() && quantity(&tail[*i..], &asked).is_some());
            // Not the 8 hours of "$12 * 8 hours".
            let alone = |before: &str| before.ends_with(' ') && !before.trim_end().ends_with(|c| "+-*/^×÷·(".contains(c));
            end.filter(|(i, _)| alone(&tail[..*i])).and_then(|(i, _)| calc.other_units(&tail[i..]))
        });
        if let Some(answer) = found {
            return Some(Ok(answer));
        }
        // These are only guesses, so there's nothing to say about most of what goes wrong.
        for sum in calc::guesses(line) {
            match calc.calculate(sum) {
                Ok(answer) if answer.plain() => return Some(Ok(answer)),
                Err(e) if e == calc::TOO_COLD => return Some(Err(e)),
                Err(e) if e == MISMATCH => problem = Some(e),
                _ => {}
            }
        }
        problem.map(Err)
    }

    /// The answer to show next to `line` while it's being typed, if it's clearly a sum.
    pub fn glance(&self, line: &str, above: &str) -> Option<Answer> {
        let line = &words::usual(line, false);
        if dates_or_hours(line) {
            return None;
        }
        if let Some([plus, minus]) = either_sign(line) {
            // 5.2 ± 0.3 is as short as it gets.
            let sides = plus.rsplit(['=', ':']).next()?;
            if !sides.contains(|c: char| "*^/×÷·√(".contains(c)) {
                return None;
            }
            return Some(both(line, self.glance(&plus, above)?, self.glance(&minus, above)?));
        }
        let (line, calc) = self.rounded_to(line);
        let line = line.trim_end();
        if !line.ends_with(|c: char| c.is_alphanumeric() || ")}!%°²³|π∞".contains(c) || script::kind(c).is_some()) {
            return None;
        }
        let asked = self.asked(line, above);
        let tail = asked.tail;
        if tail.is_empty() || only_name(tail).is_some() && !asked.equation || quantity(tail, &asked).is_some() || known::zero_over_zero(tail) {
            return None;
        }
        let answer = calc.obvious(line, tail, &asked)?;
        // "5 = 5" isn't worth saying.
        (answer.plain() && !same(&answer.answer, tail)).then_some(answer)
    }

    fn obvious(&self, line: &str, tail: &str, asked: &Asked) -> Option<Answer> {
        // With an m above, "m in miles" is about that one, and not about a metre.
        if let Some(key) = converted(tail).and_then(|(name, _)| only_name(name))
            && (asked.letters.has(&key) || !asked.letters.about(&key).is_empty())
        {
            return self.each_in(tail, &asked.letters).or_else(|| self.with_values(asked, tail))?.ok();
        }
        let works = |text: &str| text.contains(|c: char| "+-−*/^×÷·√!%(".contains(c) || script::kind(c) == Some(Script::Super));
        let digits = tail.contains(|c: char| c.is_ascii_digit());
        if (works(tail) || digits || asked.equation)
            && let Some(worked) = self.with_values(asked, tail)
        {
            return worked.ok();
        }
        let found = calc::find(line);
        let more = found.is_some_and(|sum| words::symbols(line).is_some_and(|(start, _)| start < sum.as_ptr() as usize - line.as_ptr() as usize));
        if let Some(sum) = found.filter(|_| !more) {
            // Dates, scores, page numbers and "wow, 5!" aren't sums, unless there's nothing else.
            let bare = !sum.contains(|c: char| c.is_alphabetic() || " +*^×÷·√(".contains(c));
            // Lab 3 (2) isn't one either.
            let numbered = sum != tail && !sum.contains(|c: char| "+-−*/^×÷·√!%".contains(c)) && sum.contains(" (");
            let marks = sum.matches(['-', '/']).count();
            let alone = sum == tail && (asked.equation || !line.contains(", ") || !sum.ends_with('!'));
            let fine = if bare { alone && marks < 2 } else { !numbered && (works(sum) || sum == tail) };
            return if fine && typed_quantity(sum).is_none() { self.plain_sum(sum).ok() } else { None };
        }
        if let Some(part) = suffixes(tail).filter(|part| works(part)).find_map(|part| self.with_values(asked, part)) {
            return part.ok();
        }
        let than = words::symbols(line).is_some_and(|(start, _)| line[start..].contains(" than ") && !line[..start].trim().is_empty());
        if !than && let Some(worked) = self.in_words(line).filter(|w| w.as_ref().is_ok_and(Answer::plain)) {
            return worked.ok();
        }
        // "5 km in miles", but not "from 9 to 5" or "chapter 5 in history".
        let sums = calc::guesses(line);
        let target = [" in ", " to ", " as ", " into "].iter().filter_map(|w| Some(line.rfind(w)? + w.len())).max()?;
        let units = letters::plain_words(&line[target..]);
        let clear = !units.is_empty() && units.iter().all(|w| is_unit(w) || calc::PARTICLES.contains(w) || ["per", "square", "cubic", "and"].contains(w))
            || known::unit(line, target).is_some_and(|(len, _)| target + len == line.len());
        for sum in sums.into_iter().filter(|_| clear) {
            match self.calculate(sum) {
                Ok(answer) if answer.plain() => return Some(answer),
                // The 1 K of "-1 K in C" is fine, but that isn't what it says.
                Err(e) if e == calc::TOO_COLD => return None,
                _ => {}
            }
        }
        None
    }

    /// Work out what was typed in the calculator.
    pub fn work_out(&self, sum: &str, above: &str) -> Worked {
        let sum = &words::usual(sum, true);
        let mut sum = calc::without_equals(sum).trim_end_matches('?');
        if sum.is_empty() {
            return Err("type a sum first".to_owned());
        }
        if let Some([plus, minus]) = either_sign(sum) {
            return Ok(both(sum, self.work_out(&plus, above)?, self.work_out(&minus, above)?));
        }
        if let Some(answer) = egg(sum) {
            return Ok(answer);
        }
        for start in ["what is ", "What is ", "what's ", "What's ", "the ", "The "] {
            sum = sum.strip_prefix(start).unwrap_or(sum).trim_start();
        }
        if let Some(answer) = known::answer(sum) {
            return Ok(answer);
        }
        if ["limit ", "lim "].iter().any(|word| sum.starts_with(word)) {
            return Err("limits are more than nw can do".to_owned());
        }
        let (sum, calc) = self.rounded_to(sum);
        let several = letters::parts(sum).iter().rev().skip(1).any(|p| p.contains('='));
        let mut asked = if several { self.asked(sum, above) } else { Asked { letters: Letters::above(above), tail: sum, equation: false, how: self.how() } };
        asked.how.loose = true;
        let asked = asked;
        let (letters, tail) = (&asked.letters, asked.tail);
        if only_name(tail).is_some() {
            if let Some(found) = calc.resolve(tail, letters) {
                return found;
            }
            if let Some((qalc, about, _)) = known::symbol(tail) {
                return calc.calculate(qalc).map(|a| Answer { reading: tail.to_owned(), ..a }.with_note(about));
            }
        }
        if let Some(found) = calc.each_in(tail, letters) {
            return found;
        }
        if let Some(done) = calc.command(sum, letters) {
            return done;
        }
        if tail.contains('=') && let Some(solved) = calc.equation(tail, letters) {
            return solved;
        }
        if quantity(tail, &asked).is_some() && let Some(answer) = calc.other_units(tail) {
            return Ok(answer);
        }
        // The "plus" of "5 plus (3)" isn't a letter or a unit.
        let signs = ["plus", "minus", "times", "over", "divided"];
        let worded = letters::plain_words(tail).iter().any(|w| signs.contains(w) || words::is_big(w)) && words::symbols(tail).is_some_and(|(start, _)| start == 0);
        if worded {
            match calc.in_words(tail) {
                Some(Ok(answer)) if answer.plain() => return Ok(answer),
                Some(Err(e)) if e == calc::TOO_BIG => return Err(e),
                _ => {}
            }
        }
        if let Some(Ok(answer)) = calc.with_letters(&asked, tail) {
            return Ok(answer);
        }
        let worked = calc.plain_sum(tail);
        // 2 + 2 = 5
        if tail.contains('=') && let Err(e) = &worked && [calc::ALWAYS, calc::NEVER].contains(&e.as_str()) {
            // qalc has a unit called "a", and one called "b".
            if Letters::default().read(tail, asked.how.clone()).is_some_and(|read| !read.unknown.is_empty()) {
                return Err("that isn't always true".to_owned());
            }
            return Ok(Answer { solved: true, ..Answer::new(tail, if e == calc::ALWAYS { "true" } else { "false" }) });
        }
        if worked.is_err() && let Some(Ok(answer)) = calc.in_words(tail) {
            return Ok(answer);
        }
        worked.map_err(|e| {
            // It names just the "h" of "hello", which wouldn't make sense to anyone.
            let part = e.strip_prefix("qalc doesn't know ").is_some_and(|word| {
                !tail.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == word.trim_matches('"'))
            });
            if part { "that isn't a sum".to_owned() } else { e }
        })
    }

    /// Take "to 3 decimal places" off the end of a sum.
    fn rounded_to<'t>(&self, sum: &'t str) -> (&'t str, Calc) {
        match words::rounding(sum) {
            Some((sum, rounding)) => (sum, Calc { rounding: Some(rounding), strict: true, ..self.clone() }),
            None => (sum, self.clone()),
        }
    }

    // --- letters ---

    /// Work out a sum with letters in it, or tidy it up if they don't all have a value.
    /// None if there's nothing special about it, or nothing to do.
    fn with_letters(&self, asked: &Asked, text: &str) -> Option<Worked> {
        if text.starts_with(|c: char| c.is_ascii_digit()) && calc::counts(text) {
            return Some(self.calculate(text));
        }
        let read = |constants| asked.letters.read(text, How { constants, ..asked.how.clone() });
        let constants = || {
            let read = read(true).filter(|r| r.constants && r.unknown.is_empty())?;
            self.numbers(&read, text).ok().filter(Answer::plain)
        };
        let Some(read) = read(false) else {
            // "mg" isn't loose enough to be anything until m is known.
            let read = read(true).filter(|r| r.given && r.unknown.is_empty())?;
            return Some(self.numbers(&read, text));
        };
        if !read.special && !read.given && read.unknown.is_empty() {
            return None;
        }
        if read.unknown.is_empty() {
            return Some(self.numbers(&read, text));
        }
        // c is the speed of light in c × 1 second, but in 3c + 4c it could be anything.
        let physical = read.given || read.constants || read.sum.contains(' ');
        if physical && let Some(answer) = constants() {
            return Some(Ok(answer));
        }
        match self.algebra(&read, text) {
            Some(answer) => Some(Ok(answer)),
            None if physical => None,
            None => constants().map(Ok),
        }
    }

    /// Like `with_letters`, but only if every letter means something.
    fn with_values(&self, asked: &Asked, text: &str) -> Option<Worked> {
        let read = |constants| asked.letters.read(text, How { constants, loose: false, ..asked.how.clone() });
        let known = |r: &Read| r.unknown.is_empty() && (r.given || r.constants && r.special);
        let read = read(false).filter(known).or_else(|| read(true).filter(|r| known(r) && r.given))?;
        Some(self.numbers(&read, text))
    }

    /// Work out a sum without letters that stand for something. Every way of asking for one ends up here
    /// or in `with_letters`, which read it alike: qalc alone would make 8/2(2+2) 1 and not 16.
    fn plain_sum(&self, sum: &str) -> Worked {
        match Letters::default().read(sum, self.how()) {
            Some(read) if read.special && read.unknown.is_empty() => self.numbers(&read, sum),
            _ => self.calculate(sum),
        }
    }

    /// Work out something that has no unknown letters left.
    fn numbers(&self, read: &Read, text: &str) -> Worked {
        let mut answer = self.calculate(&read.sum)?;
        if !read.given || !read.special && answer.reading.len() > 60 {
            answer.reading = text.trim().to_owned();
        }
        answer.note = read.note.clone().or(answer.note);
        if answer.answer.contains(" + ") && !answer.plain() {
            return Err(MISMATCH.to_owned());
        }
        Ok(answer)
    }

    /// Tidy up a sum that has unknown letters in it. None if that changes nothing.
    fn algebra(&self, read: &Read, text: &str) -> Option<Answer> {
        if read.unknown == ["i"]
            && let Some(letter) = read.stand_in("i")
            && let Ok(answer) = self.calculate(&read.sum.replace(letter, "i"))
            && answer.plain()
        {
            return Some(Answer { reading: text.trim().to_owned(), ..answer });
        }
        let calc = Calc { names: read.unknown.clone(), ..self.clone() };
        let mut answer = calc.calculate(&read.sum).ok()?;
        let shown = calc.formula(&answer);
        if !settled(&shown) || same_letters(&shown, text) {
            return self.identity(read, text);
        }
        let reading = without_quotes(&answer.reading);
        // f(a) turns into something that can't be made any simpler.
        let same = same_letters(&reading, &shown);
        answer.reading = if read.given && !same { reading } else { text.trim().to_owned() };
        (answer.answer, answer.exact) = (shown, None);
        answer.note = read.note.clone();
        Some(answer)
    }

    /// A shorter way to put something like 1 + tan²(x), which qalc leaves as it is.
    fn identity(&self, read: &Read, text: &str) -> Option<Answer> {
        const NAMES: [&str; 6] = ["sin", "cos", "tan", "sec", "csc", "cot"];
        let first = |text: &str| NAMES.iter().filter_map(|name| text.find(&format!("{name}("))).min();
        let [name] = &read.unknown[..] else { return None };
        let angle = bracketed(&read.sum[first(&read.sum)? + 3..])?;
        // tan²(x) by itself is as short as it gets.
        let outside = read.sum.replace(angle, "");
        if !outside.contains(['+', '-', '/', '*']) {
            return None;
        }
        let shown = match angle.chars().count() {
            1 => name.as_str(),
            _ => text.char_indices().filter(|(_, c)| *c == '(').find_map(|(at, _)| {
                let before = text[..at].trim_end_matches(|c| script::kind(c) == Some(Script::Super));
                NAMES.iter().any(|name| before.ends_with(name)).then(|| bracketed(&text[at..])).flatten()
            })?,
        };
        let mut options = vec![("1".to_owned(), "1".to_owned()), ("0".to_owned(), "0".to_owned())];
        options.extend(NAMES.iter().map(|f| (format!("{f}({angle})"), format!("{f}({shown})"))));
        options.extend(NAMES.iter().map(|f| (format!("{f}({angle})^2"), format!("{f}²({shown})"))));
        if angle.chars().count() == 1 {
            options.extend(["sin", "cos", "tan"].map(|f| (format!("{f}(2*{angle})"), format!("{f}(2{shown})"))));
        }
        let formulas: Vec<&str> = [read.sum.as_str()].into_iter().chain(options.iter().map(|(sum, _)| sum.as_str())).collect();
        let values = self.at_places(read, &formulas)?;
        let found = values[1..].iter().position(|v| alike(&values[0], v))?;
        Some(Answer::new(text.trim(), &options[found].1))
    }

    /// Whether an equation is true whatever its letters are, as in sin(2x) = 2sin(x)cos(x).
    fn always(&self, read: &Read) -> bool {
        let Some((left, right)) = read.sum.split_once('=').filter(|_| !read.unknown.is_empty()) else { return false };
        self.at_places(read, &[left, right]).is_some_and(|values| alike(&values[0], &values[1]))
    }

    /// What each formula comes to with several numbers for its letters. Not all of them have a
    /// real value everywhere.
    fn at_places(&self, read: &Read, formulas: &[&str]) -> Option<Vec<Vec<Option<f64>>>> {
        let letters: Vec<char> = read.unknown.iter().map(|name| read.stand_in(name)).collect::<Option<_>>()?;
        let at = |formula: &str, place: usize| {
            letters.iter().enumerate().fold(format!("({formula})"), |sum, (i, letter)| {
                sum.replace(*letter, &format!("({})", PLACES[(place + 3 * i) % PLACES.len()]))
            })
        };
        let sums: Vec<String> = formulas.iter().flat_map(|f| (0..PLACES.len()).map(move |place| (f, place))).map(|(f, place)| at(f, place)).collect();
        let calc = Calc { rounding: Some(Rounding::Digits(20)), ..self.clone() };
        let out = calc.qalc(&calc::prepared(&format!("[{}]", sums.join("; ")), self.pemdas).ok()?, None).ok()?;
        let list = out.trim_end().strip_suffix(']')?.rsplit_once('[')?.1;
        let values: Vec<Option<f64>> = list.split("; ").map(|v| v.replace('−', "-").parse().ok()).collect();
        (values.len() == sums.len()).then(|| values.chunks(PLACES.len()).map(<[_]>::to_vec).collect())
    }

    /// "x in deg", when x is one of several things (6.28n + 2.36 or 6.28n + 0.785), or when
    /// it's an equation that says what it is.
    fn each_in(&self, text: &str, letters: &Letters) -> Option<Worked> {
        let (name, to) = converted(text)?;
        let key = only_name(name)?;
        let solved = match letters.either(&key) {
            None if letters.has(&key) => return None,
            None => match self.resolve(name, letters)? {
                Ok(answer) if !is_formula(&answer) => Some(answer),
                _ if letters::plain_words(to).iter().skip(1).all(|w| is_unit(w)) => return Some(Err(format!("there's no number for {} yet", name.trim()))),
                _ => return None,
            },
            Some(_) => None,
        };
        let value = solved.as_ref().map(Answer::alone).unwrap_or_default();
        let options = letters.either(&key).unwrap_or_else(|| value.split(" or ").collect());
        let mut mismatch = false;
        let mut one = |number: &str| {
            let worked = self.calculate(&format!("{}{to}", number.trim()));
            mismatch |= worked.as_ref().is_err_and(|e| e == MISMATCH);
            worked.ok().filter(Answer::plain).map(|a| a.answer)
        };
        let mut turns = false;
        let all: Option<Vec<String>> = options.iter().map(|option| {
            let Some((turn, rest)) = option.split_once('n') else { return one(option) };
            turns = true;
            let turn = one(turn)?;
            let digits = turn.find(|c: char| !c.is_ascii_digit() && !"-.".contains(c)).unwrap_or(turn.len());
            let turn = format!("{}n{}", &turn[..digits], &turn[digits..]);
            let rest = rest.trim();
            let Some(sign) = rest.chars().next() else { return Some(turn) };
            let number = one(rest.strip_prefix(['+', '-', '−'])?)?;
            Some(format!("{turn} {} {number}", if sign == '+' { '+' } else { '-' }))
        }).collect();
        if mismatch {
            return Some(Err(MISMATCH.to_owned()));
        }
        let note = if turns { Some("n is any whole number".to_owned()) } else { solved.and_then(|a| a.note) };
        Some(Ok(Answer { note, ..Answer::new(text.trim(), &all?.join(" or ")) }))
    }

    /// An answer with letters in it, written the way it's done at school.
    fn formula(&self, answer: &Answer) -> String {
        // Fractions are better than decimals here, unless they're worse.
        let exact = answer.exact.as_deref().filter(|e| longest_number(e) < 4 && e.chars().count() < 40);
        joined(&without_brackets(&exact.map_or(self.round(&answer.answer), calc::pretty)))
    }

    /// What the letter called `name` is, going by the lines above. None if they don't say.
    fn resolve(&self, name: &str, letters: &Letters) -> Option<Worked> {
        let about = letters.about(&only_name(name)?);
        if about.is_empty() {
            return None;
        }
        let (mut formula, mut problem) = (None, None);
        for (at, text, given) in about.iter().take(6) {
            let found = if *given { self.value(name, *at, text, letters) } else { self.solve(name, Some(*at), text, letters) };
            match found {
                Some(Ok(answer)) if is_formula(&answer) => formula = formula.or(Some(answer)),
                Some(Ok(answer)) => return Some(Ok(answer)),
                Some(Err(e)) => problem = problem.or(Some(e)),
                None => {}
            }
        }
        if let Some(answer) = self.together(name, letters) {
            return Some(Ok(answer));
        }
        formula.map(Ok).or(problem.map(Err))
    }

    /// The value that `name` was given, worked out.
    fn value(&self, name: &str, at: usize, text: &str, letters: &Letters) -> Option<Worked> {
        let how = How { without: Some(at), loose: true, value_of: only_name(name), ..self.how() };
        let read = letters.read(text, how.clone())?;
        let as_typed = || Answer::new(name.trim(), text);
        if read.unknown.is_empty() {
            let number = text.trim_start_matches(['-', '$', '€', '£']);
            let typed = number_len(number) == number.len() && !number.is_empty();
            if !read.given && (typed || typed_quantity(text).is_some()) {
                return Some(match self.strict {
                    false => Ok(as_typed()),
                    true if text.contains(['e', 'E']) => self.calculate(text),
                    true => Ok(Answer::new(name.trim(), &self.round(&text.replace(',', "")))),
                });
            }
            return Some(self.numbers(&read, text));
        }
        let with = letters.read(text, How { constants: true, ..how });
        if let Some(with) = with.filter(|r| r.unknown.is_empty() && (r.given || r.sum.contains(' ')))
            && let Ok(answer) = self.numbers(&with, text)
        {
            return Some(Ok(answer));
        }
        Some(Ok(self.algebra(&read, text).unwrap_or_else(as_typed)))
    }

    /// Solve `equation` for the letter called `name`.
    fn solve(&self, name: &str, at: Option<usize>, equation: &str, letters: &Letters) -> Option<Worked> {
        let name = name.trim();
        let target = only_name(name)?;
        let how = How { target: Some(target), without: at, loose: true, ..self.how() };
        let mut read = letters.read(equation, how.clone())?;
        read.stand_in(name)?;
        if read.unknown.len() > 1
            && let Some(with) = letters.read(equation, How { constants: true, ..how })
            && with.unknown.len() == 1
            && (with.given || with.sum.contains(' '))
        {
            read = with;
        }
        let stand_in = read.stand_in(name)?;
        let shown = read.unknown.iter().find(|n| only_name(n) == only_name(name)).cloned()?;
        if read.unknown.len() == 1 {
            let mut answer = match self.calculate(&read.sum.replace(stand_in, "x")) {
                Ok(answer) => answer,
                Err(e) => return Some(Err(e)),
            };
            if !answer.solved {
                return None;
            }
            if shown != "x" {
                for sign in ["=", "≈", "≥", "≤", ">", "<"] {
                    answer.answer = answer.answer.replace(&format!("x {sign} "), &format!("{shown} {sign} "));
                }
            }
            answer.reading = equation.to_owned();
            answer.note = read.note.or(answer.note);
            return Some(Ok(answer));
        }
        let calc = Calc { names: read.unknown.clone(), ..self.clone() };
        let formula = calc.isolate(&read.sum, stand_in, equation).or_else(|| calc.quadratic(&read.sum, stand_in))?;
        let answer = Answer { solved: true, note: read.note, ..Answer::new(equation, &format!("{shown} = {formula}")) };
        Some(Ok(answer))
    }

    /// Rearrange an equation so that `letter` is on its own.
    fn isolate(&self, equation: &str, letter: char, typed: &str) -> Option<String> {
        // Decimals are better left as they are, instead of being turned into fractions.
        let how = if equation.contains('.') { [None, Some("exact")] } else { [Some("exact"), None] };
        how.into_iter().find_map(|how| {
            let answer = understand(&self.qalc(&format!("solve({equation}, {letter})"), how).ok()?).ok()?;
            let exact = answer.exact.as_ref().filter(|e| longest_number(e) < 4).unwrap_or(&answer.answer);
            let list = exact.strip_prefix('[').and_then(|a| a.strip_suffix(']')).unwrap_or(exact);
            let items: Vec<&str> = list.split("  ").flat_map(|item| item.split(" or ")).collect();
            // It can add an answer that only works by dividing by zero.
            let fine = |item: &&str| items.len() == 1 || *item != "0" && !item.contains("/ 0)");
            let shown: Vec<String> = items.iter().copied().filter(fine).map(|item| self.neat(&in_order(item, &self.names, typed))).collect();
            let shown = shown.join(" or ");
            (settled(&shown) && (longest_number(&shown) < 5 || how.is_none())).then_some(shown)
        })
    }

    /// Solve something like ax² + bx + c = 0, which qalc only does with numbers.
    fn quadratic(&self, equation: &str, letter: char) -> Option<String> {
        let (left, right) = equation.split_once('=')?;
        let at = |x: &str| format!("(({right})-({left}))").replace(letter, x);
        let work_out = |sum: &str| understand(&self.qalc(sum, Some("exact")).ok()?).ok().map(|a| a.answer);
        let mut sums = [format!("({}+{})/2-{}", at("1"), at("(-1)"), at("0")), format!("({}-{})/2", at("1"), at("(-1)")), at("0")];
        // Anything that isn't a quadratic doesn't fit at some other place.
        let [a, b, c] = &sums;
        if work_out(&format!("{}-4*({a})-2*({b})-({c})", at("2")))? != "0" {
            return None;
        }
        if work_out(a)?.starts_with('-') {
            sums = sums.map(|part| format!("(-({part}))"));
        }
        let [a, b, c] = &sums;
        let below = self.neat(&work_out(&format!("2*({a})"))?);
        let first = self.neat(&work_out(&format!("-({b})"))?);
        let root = self.neat(&work_out(&format!("({b})^2-4*({a})*({c})"))?);
        if below == "0" || ![&below, &first, &root].into_iter().all(|part| settled(part)) {
            return None;
        }
        let above = format!("{first} ± √({root})");
        Some(match below.as_str() {
            "1" => above,
            _ if below.chars().filter(|c| c.is_alphanumeric()).count() == 1 => format!("({above})/{below}"),
            _ => format!("({above})/({below})"),
        })
    }

    /// One of qalc's formulas, written the way it's done at school.
    fn neat(&self, formula: &str) -> String {
        let formula = calc::pretty(&self.round(formula));
        joined(&without_brackets(&one_root(&without_brackets(&formula))))
    }

    /// Solve several equations at once, such as x + y = 10 and x - y = 2.
    fn together(&self, name: &str, letters: &Letters) -> Option<Answer> {
        let numbers = letters.numeric();
        let mut names = vec![name.trim().to_owned()];
        let mut sums = Vec::new();
        for equation in letters.equations.iter().rev().take(6) {
            let how = How { target: only_name(name), loose: true, ..self.how() };
            let Some(read) = numbers.read(equation, how) else { continue };
            if !read.sum.contains('=') || !read.unknown.iter().any(|n| names.iter().any(|m| only_name(m) == only_name(n))) {
                continue;
            }
            for unknown in &read.unknown {
                if !names.iter().any(|n| only_name(n) == only_name(unknown)) {
                    names.push(unknown.clone());
                }
            }
            sums.push(letters::quoted(&read.sum, &read.unknown));
            if sums.len() >= names.len() {
                break;
            }
        }
        if names.len() < 2 || names.len() != sums.len() {
            return None;
        }
        let quoted: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
        let out = self.qalc(&format!("multisolve([{}]; [{}])", sums.join("; "), quoted.join("; ")), None).ok()?;
        let answer = understand(&out).ok()?.answer;
        let first = answer.strip_prefix('[')?.strip_suffix(']')?.split("  ").next()?;
        let fine = first.trim_start_matches('-').starts_with(|c: char| c.is_ascii_digit()) && !first.contains('"');
        let together: Vec<&str> = letters.equations.iter().rev().take(sums.len()).map(String::as_str).collect();
        fine.then(|| Answer {
            answer: format!("{} = {}", names[0], self.round(first)),
            solved: true,
            ..Answer::new(&together.into_iter().rev().collect::<Vec<_>>().join(", "), "")
        })
    }

    /// Solve an equation for the one letter in it that isn't known. None if that doesn't need
    /// anything from the lines above.
    fn equation(&self, text: &str, letters: &Letters) -> Option<Worked> {
        let read = letters.read(text, How { loose: true, ..self.how() })?;
        if self.always(&read) {
            return Some(Ok(Answer { solved: true, ..Answer::new(text, "true") }.with_note(TRIED)));
        }
        if read.unknown.len() == 1 {
            let solved = self.solve(&read.unknown[0], None, text, letters);
            // e^(iπ) = -1
            let imaginary = || self.calculate(&read.sum.replace(read.stand_in("i")?, "i")).err().filter(|e| e == calc::ALWAYS);
            if matches!(solved, Some(Err(_))) && imaginary().is_some() {
                return Some(Ok(Answer { solved: true, ..Answer::new(text, "true") }));
            }
            return solved;
        }
        // "a = 2b + c" could only be about the first one.
        let first = only_name(text.split('=').next()?)?;
        (read.unknown.len() > 1).then(|| self.solve(&first, None, text, &Letters::default())).flatten()
    }

    /// Things to do with a formula: "solve F = ma for a", "expand (a+b)²".
    fn command(&self, line: &str, letters: &Letters) -> Option<Worked> {
        let line = strip_marks(line).trim_end_matches(['=', ' ', '?']);
        // "factor(84)" is "factor 84".
        let call = ["factor", "expand", "simplify"].iter().find_map(|w| line.strip_prefix(w)?.strip_prefix('(')?.strip_suffix(')').map(|inside| (w, inside)));
        let line = &call.filter(|(_, inside)| balanced(inside)).map_or(line.to_owned(), |(word, inside)| format!("{word} {inside}"));
        let lower = line.to_ascii_lowercase();
        let after = |words: &str| lower.starts_with(words).then(|| line[words.len()..].trim());
        for (words, how) in [("factor ", "factor"), ("factorise ", "factor"), ("factorize ", "factor"), ("prime factors of ", "factor"), ("expand ", ""), ("simplify ", "")] {
            let Some(formula) = after(words).filter(|f| !f.contains('=')) else { continue };
            let read = Letters::default().read(formula, How { loose: true, ..self.how() })?;
            if read.unknown.is_empty() {
                // 12 is 2² × 3.
                let whole = how == "factor" && formula.bytes().all(|b| b.is_ascii_digit());
                let found = whole.then(|| self.symbolic(&format!("{formula} to factors"), formula)).flatten();
                return found.or_else(|| (how == "factor").then(|| Err("that's not something nw can factor".to_owned())));
            }
            let calc = Calc { names: read.unknown.clone(), ..self.clone() };
            let sum = if how.is_empty() { read.sum } else { format!("{} to factor", read.sum) };
            return calc.symbolic(&sum, formula);
        }
        let twice = ["second derivative of ", "the second derivative of ", "d²/dx² ", "d^2/dx^2 "].iter().find_map(|w| after(w));
        let derivative = ["derivative of ", "the derivative of ", "d/dx ", "differentiate "].iter().find_map(|w| after(w)).or(twice);
        if let Some(formula) = derivative {
            // "x^2 at x = 3"
            let (formula, place) = formula.rsplit_once(" at ").map_or((formula, None), |(f, place)| (f.trim(), Some(place)));
            let formula = formula.split_once('=').map_or(formula, |(_, f)| f.trim());
            let read = Letters::default().read(formula, How { loose: true, ..self.how() })?;
            if read.unknown.is_empty() {
                return Some(Ok(Answer::new(&format!("derivative of {formula}"), "0")));
            }
            let by = read.stand_in("x").or_else(|| read.stand_in(read.unknown.first().filter(|_| read.unknown.len() == 1)?))?;
            let calc = Calc { names: read.unknown.clone(), ..self.clone() };
            let times = if twice.is_some() { 2 } else { 1 };
            let what = if twice.is_some() { "second derivative" } else { "derivative" };
            let found = calc.symbolic(&format!("diff({}, {by}, {times})", read.sum), &format!("{what} of {formula}"))?;
            let (Some(place), Ok(found)) = (place, &found) else { return Some(found) };
            let place = place.rsplit('=').next()?.trim();
            let mut letters = Letters::default();
            let by = read.unknown.first().filter(|_| read.unknown.len() == 1).map_or("x", String::as_str);
            letters.add(&format!("{by} = {place}"));
            let read = letters.read(&found.answer, How { loose: true, constants: true, ..How::default() }).filter(|r| r.unknown.is_empty())?;
            return Some(self.calculate(&read.sum).map(|worked| Answer { reading: format!("{what} of {formula} at {place}"), ..worked }));
        }
        let integral = ["integral of ", "the integral of ", "integrate "].iter().find_map(|w| after(w));
        if let Some(formula) = integral {
            // "x^2 from 0 to 3", or "x^2 dx".
            let (formula, ends) = match formula.rsplit_once(" from ") {
                Some((formula, ends)) => (formula, Some(ends.split_once(" to ")?)),
                None => (formula, None),
            };
            let by = formula.rsplit_once(" d").filter(|(_, by)| by.chars().count() == 1);
            let (formula, by) = by.map_or((formula.trim(), None), |(formula, by)| (formula.trim(), Some(by)));
            let read = Letters::default().read(formula, How { loose: true, ..self.how() })?;
            let only = read.unknown.first().filter(|_| read.unknown.len() == 1);
            let by = by.and_then(|by| read.stand_in(by)).or_else(|| read.stand_in("x")).or_else(|| read.stand_in(only?))?;
            let calc = Calc { names: read.unknown.clone(), ..self.clone() };
            let Some((from, to)) = ends else {
                return calc.symbolic(&format!("integrate({}, undefined, undefined, {by})", read.sum), &format!("integral of {formula}"));
            };
            let end = |text: &str| Letters::default().read(text.trim(), How { loose: true, constants: true, ..self.how() }).map(|r| r.sum);
            let sum = format!("integrate({}, {}, {}, {by})", read.sum, end(from)?, end(to)?);
            // Without an answer, qalc leaves the ends out: ln(x) + C.
            let out = calc.qalc(&sum, None).ok().filter(|out| !out.contains(" + C") && !out.contains('∫') && !out.contains(" = integrate("));
            let Some(answer) = out.and_then(|out| understand(&out).ok()) else {
                return Some(Err("that integral doesn't have an answer nw can find".to_owned()));
            };
            let (shown, decimal) = (self.formula(&answer), self.round(&answer.answer));
            let answer = |a: &str| Answer::new(&format!("integral of {formula} from {} to {}", from.trim(), to.trim()), a);
            if read.unknown.len() > 1 || number_len(decimal.trim_start_matches(['-', '−'])) == 0 || same(&shown, &decimal) {
                return settled(&shown).then(|| Ok(answer(&shown)));
            }
            // Nobody knows what erf(1) is.
            let strange = ["erf", "fresnel", "int(", "Si(", "Ci(", "Ei(", "li(", "gamma", "polylog"].iter().any(|name| shown.contains(name));
            return Some(Ok(if strange || !settled(&shown) { answer(&decimal) } else { answer(&shown).with_note(&format!("≈ {decimal}")) }));
        }
        for words in ["roots of ", "the roots of ", "zeros of ", "the zeros of "] {
            let Some(formula) = after(words).filter(|f| !f.contains('=')) else { continue };
            let nothing = Letters::default();
            let equation = format!("{formula} = 0");
            let read = nothing.read(&equation, How { loose: true, ..self.how() })?;
            return self.solve(read.unknown.first()?, None, &equation, &nothing);
        }
        let solve = after("solve ");
        let about = solve.unwrap_or(line);
        // "for x: 2x = 10" and "2x = 10 for x".
        let first = about.strip_prefix("for ").and_then(|a| a.split_once([':', ',', ' ']));
        let (equation, name) = match first.or(about.rsplit_once(" in terms of ").filter(|(e, _)| e.contains('='))) {
            Some((name, equation)) if solve.is_some() && first.is_some() => (equation, name),
            Some((equation, name)) => (equation, name),
            None => match about.rsplit_once(" for ").filter(|_| solve.is_some() || line.contains("solve for ")) {
                Some((equation, name)) => (equation, name),
                None => (about.strip_prefix("for ").filter(|_| solve.is_some()).map_or(about, |_| ""), about.strip_prefix("for ").unwrap_or("")),
            },
        };
        let equation = equation.trim().trim_end_matches(" solve").trim_end_matches([',', ';', ' ']);
        if equation.contains('=') && (solve.is_some() || !name.is_empty()) {
            let nothing = Letters::default();
            if !name.is_empty() {
                return self.solve(only_name(name).is_some().then_some(name)?, None, equation, &nothing);
            }
            let read = nothing.read(equation, How { loose: true, ..self.how() })?;
            return self.solve(read.unknown.first()?, None, equation, &nothing);
        }
        // "x in terms of y", with an equation above.
        if let Some((wanted, _)) = line.split_once(" in terms of ").filter(|(w, _)| only_name(w).is_some()) {
            return self.resolve(wanted, letters);
        }
        (solve.is_some() && equation.is_empty()).then(|| self.resolve(name, letters)).flatten()
    }

    fn symbolic(&self, sum: &str, formula: &str) -> Option<Worked> {
        let out = self.qalc(sum, None).ok()?;
        let answer = match understand(&out) {
            Ok(answer) => answer,
            Err(_) if sum.ends_with(" to factors") && formula.parse::<u64>().is_ok_and(|n| n > 1) => return Some(Ok(Answer::new(formula, "prime"))),
            Err(_) => return None,
        };
        let shown = self.formula(&answer);
        settled(&shown).then(|| Ok(Answer::new(formula, &shown)))
    }

    // --- words, and amounts by themselves ---

    fn in_words(&self, line: &str) -> Option<Worked> {
        let (_, sum) = words::symbols(line)?;
        let worked = match typed_quantity(&sum) {
            Some(_) => self.other_units(&sum).or_else(|| Some(Answer::new(&sum, &with_symbols(&sum)))).map(Ok)?,
            None => self.plain_sum(&sum),
        };
        Some(worked)
    }

    /// "1 h 30 min" in one unit.
    fn several_units(&self, text: &str) -> Option<Answer> {
        let mut words = text.split_whitespace();
        let mut units = Vec::new();
        let feet = text.split_once('\'').and_then(|(feet, inches)| Some((feet, inches.trim().strip_suffix(['"', '″'])?)));
        if let Some((feet, inches)) = feet {
            if [feet, inches].iter().any(|n| n.is_empty() || number_len(n) != n.len()) {
                return None;
            }
            units.extend(["ft", "in"]);
        } else {
            while let Some(number) = words.next() {
                let len = number_len(number);
                units.push(if len > 0 && len < number.len() { &number[len..] } else { words.next().filter(|_| len > 0)? });
            }
        }
        const KINDS: &[(&str, &str)] = &[
            ("year years yr yrs week weeks day days d h hr hrs hour hours min mins minute minutes s sec secs second seconds", ""),
            ("ft feet foot in inch inches yd yard yards", "cm"),
            ("lb lbs pound pounds oz ounce ounces stone", "kg"),
        ];
        let (_, to) = KINDS.iter().find(|(names, _)| units.iter().all(|u| names.split(' ').any(|n| n == *u)))?;
        let last = units.last().filter(|_| units.len() > 1)?;
        let answer = self.calculate(&format!("{text} to {}", if to.is_empty() { last } else { to })).ok()?;
        Some(Answer { reading: text.trim().to_owned(), ..answer })
    }

    /// Something like "1 mile" in other units, or at least written neatly. None if there's no
    /// better way to put it.
    fn other_units(&self, text: &str) -> Option<Answer> {
        let text = text.trim();
        let mut typed = typed_quantity(text)?;
        // Nobody has 72 farads.
        if let Some(number) = typed.strip_suffix(" F") {
            typed = format!("{number} °F");
        }
        let neat = with_symbols(&typed);
        let answer = |answer: String| Some(Answer { answer: self.round(&answer), ..Answer::new(text, "") });
        let differs = |a: &str| letters::plain_words(a) != letters::plain_words(&neat);
        if !typed.contains(' ') {
            // 1e5 is 100000.
            let worked = self.calculate(&typed).ok()?;
            return (worked.answer != text).then(|| Answer { reading: text.to_owned(), exact: None, note: None, ..worked });
        }
        let (number, unit) = typed.split_once(' ')?;
        if unit == "mol" {
            let particles = self.calculate(&format!("{number} mol to particles")).ok()?;
            return answer(particles.answer);
        }
        // Metric units are left alone, apart from putting them neatly.
        let metric = !unit.starts_with('(') && letters::plain_words(unit).iter().all(|w| METRIC.contains(w));
        if !metric {
            let to = LIKED.iter().find(|(units, _)| units.split('|').any(|u| u == unit || u == unit.trim_end_matches('s'))).map(|(_, to)| *to);
            let tries = match to {
                Some(to) => vec![(format!("{typed} to {to}"), None)],
                None => vec![(typed.clone(), Some("plain")), (format!("{typed} to base"), None)],
            };
            for (sum, variation) in tries {
                let worked = calc::prepared(&sum, self.pemdas).and_then(|sum| self.qalc(&sum, variation)).and_then(|out| understand(&out));
                if let Ok(worked) = worked && worked.plain() && (unit.starts_with('(') || differs(&worked.answer)) {
                    return answer(worked.answer);
                }
            }
        }
        let same = |t: &str| t.replace([' ', ','], "");
        (same(&neat) != same(text)).then(|| answer(neat)).flatten()
    }
}

/// Units that need no explaining.
const METRIC: &[&str] = &["m", "s", "kg", "g", "km", "cm", "mm", "mol", "K", "C", "°C", "A", "cd"];
/// What to show some units in, where qalc's choice isn't what anyone would use.
const LIKED: &[(&str, &str)] = &[
    ("L|mL|liter|litre|milliliter|millilitre", "cm^3"),
    ("gallon|gal|liquid_pint|liquid_quart|barrel|bushel|peck", "L"),
    ("cup|fluid_ounce|tablespoon|teaspoon|dram", "mL"),
    ("min|minute|hour|h|hr|hrs|mins|day|d|week|fortnight|(0.01 s)", "s"),
    ("month|year|yr|decade|(10 year)", "day"),
    ("pound|lb|lbs|stone|ton|short_ton|long_ton|slug|tonne", "kg"),
    ("ounce|oz|troy_ounce|grain", "g"),
    ("kph|km/h|mph|mi/h|knot|ft/s", "m/s"),
    ("psi|atm|bar|torr|mmHg|mbar", "kPa"),
    ("horsepower|hp", "W"),
    ("inch|in|inches|inche", "cm"),
    ("foot|ft|feet|yard|yd|fathom|rod|chain|(9 inch)|(18 inch)|(67 inch)", "m"),
    ("mile|mi|furlong|(3 mile)|nautical_mile", "km"),
    ("acre", "m^2"),
    ("hectare|ha", "m^2"),
    ("cal|calorie", "J"),
    ("kcal|kWh|MWh|Wh", "kJ"),
    ("eV|electronvolt|keV|MeV|GeV", "J"),
    ("astronomical_unit|AU|lightyear|ly|light_second|light_minute|light_hour", "km"),
    ("parsec|pc", "lightyear"),
    ("B|byte", "bit"),
    ("kB|MB|GB|TB", "bit"),
    ("KiB|MiB|GiB|TiB", "B"),
    ("°F|fahrenheit|rankine", "celsius"),
    ("celsius", "kelvin"),
    ("degree|deg", "radian"),
    ("radian|rad", "degree"),
];

/// Written as numbers and units for qalc, if `text` is just an amount of something: "3 m/s^2".
fn quantity(text: &str, asked: &Asked) -> Option<String> {
    amount(text, |bare| asked.letters.read(bare, How { loose: false, ..asked.how.clone() }))
}

fn typed_quantity(text: &str) -> Option<String> {
    amount(text, |bare| Letters::default().read(bare, How::default()))
}

fn amount(text: &str, read: impl Fn(&str) -> Option<Read>) -> Option<String> {
    let text = text.trim();
    let sign = if text.starts_with(['-', '−']) { "-" } else { "" };
    let bare = text.trim_start_matches(['-', '−']);
    let len = number_len(bare);
    if len == 0 {
        return None;
    }
    let read = read(bare)?;
    if read.given || read.constants || !read.unknown.is_empty() {
        return None;
    }
    if len == bare.len() {
        return bare.contains(['e', 'E']).then(|| format!("{sign}{}", read.sum));
    }
    // Everything in one pair of brackets is a number with its units.
    let inside = read.sum.strip_prefix('(')?.strip_suffix(')')?;
    let number = number_len(inside);
    let units = inside[number..].strip_prefix(' ')?;
    let balanced = units.chars().try_fold(0, |depth, c| match c {
        '(' => Some(depth + 1),
        ')' => (depth > 0).then_some(depth - 1),
        _ => Some(depth),
    });
    (number > 0 && balanced == Some(0) && !units.contains(" in ")).then(|| format!("{sign}{} {units}", &inside[..number]))
}

/// Whether two sums are written with the same characters.
fn same(a: &str, b: &str) -> bool {
    let bare = |text: &str| text.chars().filter(|c| !c.is_whitespace() && *c != ',').collect::<String>();
    bare(a) == bare(b)
}

/// Whether `line` ends with something like "2026-01-31", "1914-1918", "2020/21", "1990s - 2000s" or "5 - 6 pm".
fn dates_or_hours(line: &str) -> bool {
    let line = line.trim_end().trim_end_matches([')', ']']).to_ascii_lowercase();
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    // Lab 3 (2026-01-31), or 31/1/26.
    let last = line.rsplit(|c: char| c.is_whitespace() || "([".contains(c)).next().unwrap_or("");
    let date = |mark: char| {
        let parts: Vec<&str> = last.split(mark).collect();
        let sizes: Vec<usize> = parts.iter().filter(|p| digits(p)).map(|p| p.len()).collect();
        parts.len() == 3 && matches!(sizes[..], [4, 1..=2, 1..=2] | [1..=2, 1..=2, 2 | 4])
    };
    if ['-', '/', '.'].into_iter().any(date) {
        return true;
    }
    if let Some(hour) = line.strip_suffix("am").or(line.strip_suffix("pm")) {
        return hour.trim_end().ends_with(|c: char| c.is_ascii_digit());
    }
    let Some(mark) = line.rfind(['-', '/']) else { return false };
    let year = |text: &str| {
        let text = text.strip_suffix('s').unwrap_or(text);
        text.len() == 4 && digits(text) && (1000..2200).contains(&text.parse().unwrap_or(0))
    };
    let (before, after) = (line[..mark].trim_end(), line[mark + 1..].trim_start());
    let from = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
    let first = before[..before.len() - from.len()].trim_end();
    let more = first.ends_with(|c: char| "+-*/^×÷·√.,".contains(c));
    let short = after.len() == 2 && digits(after) && line[mark..].len() == 3;
    // 1500 - 1200 is a sum.
    let later = from.trim_end_matches('s') < after.trim_end_matches('s') || line.as_bytes()[mark] == b'/';
    year(from) && !more && (year(after) && later || short && line.as_bytes()[mark] == b'/')
}

/// "5 kg/m^2" as "5 kg/m²".
fn with_symbols(typed: &str) -> String {
    let Some((number, units)) = typed.split_once(' ') else { return typed.to_owned() };
    let mut out = format!("{number} ");
    let mut power = false;
    let below: Vec<&str> = units.split('/').collect();
    let several = below.len() > 2 && below.iter().all(|u| !u.contains(['(', ')']));
    let units = if several { format!("{}/({})", below[0], below[1..].join("*")) } else { units.to_owned() };
    for c in units.chars() {
        match c {
            '^' => power = true,
            '*' | ' ' => (out, power) = (out + "·", false),
            '-' | '0'..='9' if power => out.extend(Script::Super.convert(c)),
            _ => {
                out.push(c);
                power = false;
            }
        }
    }
    out
}

/// Sums with nothing but numbers and i in them, such as i² and (1 + i)^2.
fn imaginary(text: &str) -> Option<&str> {
    let fits = |c: char| c.is_ascii_digit() || " .+-*/^×÷·()iπ√".contains(c) || script::kind(c) == Some(Script::Super);
    let works = |c: char| "+-*/^×÷·(√".contains(c) || script::kind(c) == Some(Script::Super);
    // And e^(iπ).
    let plain = text.replace("pi", "π").replace("e^", "");
    (plain.contains('i') && !plain.contains("ii") && plain.chars().all(fits) && text.contains(works)).then_some(text)
}

/// "3 ± 1" as "3 + 1" and "3 - 1".
fn either_sign(line: &str) -> Option<[String; 2]> {
    let sign = ["±", "+/-"].into_iter().find(|sign| line.contains(sign))?;
    (line.matches(sign).count() == 1).then(|| ["+", "-"].map(|one| line.replace(sign, one)))
}

fn both(line: &str, plus: Answer, minus: Answer) -> Answer {
    if plus.answer == minus.answer {
        return Answer { reading: line.trim().to_owned(), ..plus };
    }
    Answer::new(line.trim(), &format!("{} or {}", plus.answer, minus.answer))
}

fn egg(line: &str) -> Option<Answer> {
    eggs::answer(line).map(|egg| Answer::new(egg.reading, egg.answer))
}

/// What `text` ends with, starting from later and later words, but not from the first.
fn suffixes(text: &str) -> impl Iterator<Item = &str> {
    let starts: Vec<usize> = text.match_indices(' ').map(|(at, _)| at + 1).collect();
    let from = starts.len().saturating_sub(16);
    let fine = |part: &&str| part.starts_with(|c: char| c.is_alphanumeric() || "(-√".contains(c)) && !part.starts_with("- ");
    // A minus sign or so in front means that isn't where the sum starts.
    let starts = starts.into_iter().skip(from).filter(|at| !text[..*at].trim_end().ends_with(|c| "+-−*/^×÷·(".contains(c)));
    starts.map(|at| &text[at..]).filter(fine).filter(|part| only_name(part).is_none())
}

const TRIED: &str = "Checked with several different numbers";
/// Numbers to try in a formula, with nothing special about them.
const PLACES: [f64; 8] = [0.37, 1.21, 2.53, -0.83, -2.9, 4.11, 0.052, 7.9];

/// Whether two formulas come to the same thing wherever both of them have a value.
fn alike(a: &[Option<f64>], b: &[Option<f64>]) -> bool {
    let both: Vec<(f64, f64)> = a.iter().zip(b).filter_map(|(a, b)| Some(((*a)?, (*b)?))).collect();
    let near = |(a, b): &(f64, f64)| match a.abs().min(b.abs()) {
        0.0 => (a - b).abs() < 1e-20,
        _ => (a - b).abs() <= 1e-12 * a.abs().max(b.abs()),
    };
    both.len() > 3 && both.iter().all(near)
}

/// Whether qalc got anywhere with an equation or formula.
fn settled(formula: &str) -> bool {
    !formula.is_empty() && !["solve(", "[", "\"", "∞", "undefined", "diff(", "factorial("].iter().any(|bad| formula.contains(bad))
}

/// The two parts of "x in deg". The second starts with the " in ".
fn converted(text: &str) -> Option<(&str, &str)> {
    [" in ", " to ", " as "].iter().find_map(|word| text.split_once(word).map(|(what, _)| text.split_at(what.len())))
}

/// Whether an answer still has letters in it that could be known.
fn is_formula(answer: &Answer) -> bool {
    let value = answer.alone();
    !value.trim_start_matches('-').starts_with(|c: char| c.is_ascii_digit() || c == 'π')
        || letters::plain_words(&value).iter().any(|w| !is_unit(w) && !["or", "i", "n", "π"].contains(w))
        || only_letters(&value)
}

/// "2x", where qalc would never write a unit without a space.
fn only_letters(value: &str) -> bool {
    let number = number_len(value.trim_start_matches('-'));
    let rest = &value.trim_start_matches('-')[number..];
    number > 0 && rest.starts_with(char::is_alphabetic) && !rest.starts_with(['i', 'n', 'π'])
}

/// Take the quotes off names, without joining anything.
fn without_quotes(text: &str) -> String {
    text.replace(['\'', '"'], "")
}

/// "2'a' × 'b'" as "2ab".
fn joined(formula: &str) -> String {
    let mut out = String::new();
    let mut rest = formula;
    // Whether what came before was the end of a short name, or of its power.
    let mut after_name = false;
    while let Some(c) = rest.chars().next() {
        if c == '\'' || c == '"' {
            let Some(end) = rest[1..].find(c) else { break };
            let name = &rest[1..=end];
            let short = name.chars().filter(|c| c.is_alphabetic() && script::kind(*c).is_none()).count() < 3;
            // Long names need some space.
            if !short && out.ends_with(|c: char| c.is_alphanumeric()) {
                out.push(' ');
            }
            // e^x × x, not e^xx.
            after_name = short && !out.ends_with('^');
            out += name;
            rest = &rest[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix(" × ")
            && (after_name && after.starts_with(['\'', '"', '('])
                || out.ends_with(|c: char| c.is_ascii_digit()) && after.starts_with('π')
                || out.ends_with(|c: char| c.is_ascii_digit() || c == ')') && ["sin", "cos", "tan", "sec", "csc", "cot", "ln", "log"].iter().any(|f| after.starts_with(f)))
        {
            rest = after;
            continue;
        }
        // cbrt(V) as V^(1/3).
        if let Some(inside) = rest.strip_prefix("cbrt").and_then(bracketed) {
            let inner = joined(inside);
            out += &if inner.chars().count() == 1 { format!("{inner}^(1/3)") } else { format!("({inner})^(1/3)") };
            rest = &rest["cbrt()".len() + inside.len()..];
            continue;
        }
        after_name = c == 'π' || after_name && script::kind(c) == Some(Script::Super);
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out += rest;
    out.replace(" / ", "/").replace(" × √(", "√(").replace(") × (", ")(")
}

/// How long the longest number in `text` is.
fn longest_number(text: &str) -> usize {
    text.split(|c: char| !c.is_ascii_digit()).map(str::len).max().unwrap_or(0)
}

/// What's inside the brackets that `text` starts with, if it does.
fn bracketed(text: &str) -> Option<&str> {
    let mut depth = 0;
    let end = text.strip_prefix('(').and(text.char_indices().find(|(_, c)| {
        depth += i32::from(*c == '(') - i32::from(*c == ')');
        depth == 0
    }))?;
    Some(&text[1..end.0])
}

/// Whether `text` has something like a plus outside of any brackets.
fn has_outside(text: &str, signs: &[&str]) -> bool {
    let mut depth = 0;
    text.char_indices().any(|(at, c)| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        depth == 0 && signs.iter().any(|s| text[at..].starts_with(s))
    })
}

/// "('T'² × 'g') / 'm'" without the brackets, and the same for ones around everything.
fn without_brackets(formula: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    while let Some(c) = formula[at..].chars().next() {
        if let Some(inside) = bracketed(&formula[at..])
            && (out.is_empty() || out.ends_with([' ', '(']) && !out.ends_with("/ "))
            && !has_outside(inside, &[" + ", " - ", " / "])
        {
            let after = &formula[at + inside.len() + 2..];
            if after.starts_with(" / ") || after.is_empty() && out.is_empty() {
                out += &without_brackets(inside);
                at += inside.len() + 2;
                continue;
            }
        }
        if at == 0 && let Some(inside) = bracketed(formula).filter(|i| i.len() + 2 == formula.len()) {
            return without_brackets(inside);
        }
        out.push(c);
        at += c.len_utf8();
    }
    out
}

/// "√(2) × √('a' / 'b')" as "√(2'a' / 'b')".
fn one_root(formula: &str) -> String {
    let mut formula = formula.to_owned();
    for root in ["√", "cbrt"] {
        let mut from = 0;
        while let Some(at) = formula[from..].find(&format!("{root}(")).map(|at| at + from) {
            from = at + root.len();
            let Some(first) = bracketed(&formula[from..]).map(str::to_owned) else { break };
            let after = &formula[from + first.len() + 2..];
            let sum = |text: &str| has_outside(text, &[" + ", " - ", " / "]);
            let times = after.strip_prefix(&format!(" × {root}"));
            let over = after.strip_prefix(&format!(" / {root}")).or_else(|| after.strip_prefix(&format!(" / ({root}")));
            let (second, both) = if let Some(second) = times.and_then(bracketed).filter(|_| !sum(&first)) {
                let both = match second.strip_prefix("1 / ") {
                    Some(below) => format!("{first} / {below}"),
                    None if has_outside(second, &[" + ", " - "]) => format!("{first}({second})"),
                    None if first.ends_with(|c: char| c.is_ascii_digit()) && second.starts_with(['\'', '"', '(']) => format!("{first}{second}"),
                    None => format!("{first} × {second}"),
                };
                (second, both)
            } else if let Some(second) = over.and_then(bracketed).filter(|_| !sum(&first)) {
                (second, format!("{first} / ({second})"))
            } else {
                continue;
            };
            let extra = usize::from(times.is_none() && after.starts_with(" / ("));
            let sign = if times.is_some() { " × " } else { " / " }.len();
            let end = from + first.len() + 2 + sign + extra + root.len() + second.len() + 2;
            if extra > 0 && !formula[end..].starts_with(')') {
                // There's more at the bottom: join that up first.
                continue;
            }
            formula.replace_range(from..end + extra, &format!("({both})"));
            from = 0;
        }
    }
    formula
}

/// Put letters that are multiplied in the order they were typed in: "nRT", not "RTn".
fn in_order(formula: &str, names: &[String], typed: &str) -> String {
    let words = letters::plain_words(typed);
    let mut out = String::new();
    let mut rest = formula;
    while let Some(c) = rest.chars().next() {
        // As many names in a row as there are, each with its power.
        let mut found = Vec::new();
        let mut len = 0;
        while let Some(quote) = rest[len..].chars().next().filter(|c| "'\"".contains(*c)) {
            let Some(end) = rest[len + 1..].find(quote) else { break };
            let after = len + end + 2;
            let power = rest[after..].find(|c| script::kind(c) != Some(Script::Super)).unwrap_or(rest.len() - after);
            found.push((&rest[len + 1..len + 1 + end], &rest[len..after + power]));
            len = after + power;
            match rest[len..].strip_prefix(" × ") {
                Some(more) if more.starts_with(['\'', '"']) => len += " × ".len(),
                _ => break,
            }
        }
        if found.is_empty() {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if !out.ends_with("/ ") && !rest[len..].starts_with(['^', '!']) {
            // The same letters next to each other say the most: it's "at" if there was ½at².
            let together = words.iter().find(|w| found.iter().all(|(name, _)| w.contains(name)));
            found.sort_by_key(|(name, _)| match together {
                Some(word) => word.find(name),
                None => names.iter().position(|n| n == name),
            });
        }
        out += &found.iter().map(|(_, text)| *text).collect::<Vec<_>>().join(" × ");
        rest = &rest[len..];
    }
    out
}

/// Whether two formulas are made of the same things, perhaps in a different order.
fn same_letters(a: &str, b: &str) -> bool {
    let sorted = |text: &str| {
        let text = text.replace("sqrt", "√").replace("**", "^").replace("abs", "");
        let mut chars: Vec<char> = text.chars().map(|c| if c == '−' { '-' } else { script::plain(c) })
            .filter(|c| !" ×*·()|^".contains(*c)).collect();
        chars.sort_unstable();
        chars
    };
    sorted(a) == sorted(b)
}

/// Whether every bracket in `text` is closed again, and none is closed too early.
fn balanced(text: &str) -> bool {
    let mut open = 0i32;
    text.chars().all(|c| {
        open += i32::from(c == '(') - i32::from(c == ')');
        open >= 0
    }) && open == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// One sum a line, with the lines above it before it: `x = 5 | 2x => 10`. An answer of `-` is none,
    /// and one that starts with `!` is what's wrong with it.
    fn check(sums: &str, find: impl Fn(&Calc, &str, &str) -> Option<Worked> + Sync) {
        if Command::new("qalc").arg("--version").output().is_err() {
            eprintln!("skipped: qalc isn't installed");
            return;
        }
        let sums: Vec<&str> = sums.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let next = AtomicUsize::new(0);
        let work = || {
            let dir = tempfile::tempdir().unwrap();
            let calc = Calc { folder: dir.path().to_owned(), ..Calc::default() };
            let mut wrong = Vec::new();
            while let Some(sum) = sums.get(next.fetch_add(1, Ordering::Relaxed)) {
                let (asked, wanted) = sum.rsplit_once(" => ").unwrap();
                let lines = asked.replace(" | ", "\n");
                let (above, line) = lines.rsplit_once('\n').unwrap_or(("", &lines));
                let got = match find(&calc, line, above) {
                    None => "-".to_owned(),
                    Some(Ok(answer)) => answer.alone(),
                    Some(Err(problem)) => format!("! {problem}"),
                };
                if got != wanted {
                    wrong.push(format!("{asked} => {got}, and not {wanted}"));
                }
            }
            wrong
        };
        let wrong: Vec<String> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
            workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
        });
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// What typing `=` after each sum gives.
    fn finishes(sums: &str) {
        check(sums, |calc, line, above| calc.finish(&format!("{line} "), above));
    }

    #[test]
    fn uses_formulas() {
        finishes(
            r"
            F = ma | a => F/m
            E = mc^2 | c => √(E/m) or -√(E/m)
            mgh = ½mv² | v => √(2gh) or -√(2gh)
            KE = ½mv² | m = 2 kg | v = 3 m/s | KE => 9 J
            KE = ½mv² | m = 2 kg | KE = 9 J | v => 3 m/s or -3 m/s
            v = u + at | u = 5 m/s | a = 2 m/s² | v = 11 m/s | t => 3 s
            v² = u² + 2as | s => (v² - u²)/(2a)
            PV = nRT | n = 2 mol | T = 300 K | V = 50 L | P => 99773.55142 Pa
            PV = nRT | P = 101325 Pa | V = 1 L | T = 298 K | n => 0.04089461871 mol
            V = 12 V, R = 4 ohm | I = V/R => 3 A
            F = GMm/r² | r => √(GMm/F) or -√(GMm/F)
            1/f = 1/u + 1/v | f => uv/(u + v)
            F = ma | F = 10 N | m = 2 kg | a in ft/s² => 16.40419948 ft/s²
            2x = 10 km | x in m => 5000 m
            2x = 1 | x as a fraction => 1/2
            F = ma | F = 10 N | m = 2 kg | a in kg => ! those measure different things
            F = ma | m = 2 kg | a in m/s² => ! there's no number for a yet
            sin(x) = sqrt(2)/2 | x in deg => 360n° + 135° or 360n° + 45°
            y = e^(kt) | t => ln(y)/k
            T = 2π√(l/g) | l => T²g/(4π²)
            V = 4/3πr³ | r => (3V/(4π))^(1/3)
            ax² + bx + c = 0 | x => (-b ± √(b² - 4ac))/(2a)
            s = ut + ½at² | t => (-u ± √(2as + u²))/a
            density = mass/volume | mass => density × volume
            density = mass/volume | density = 2 g/cm^3 | volume = 10 cm^3 | mass => 20 g
            solve F = ma for a => F/m
            F = ma in terms of m => F/a
            Given: m = 5 kg and a = 2 m/s² | F = ma => 10 N
            m = 5 kg | F = mg => 49.03325 N
            g = 10 | m = 5 | mg => 50
            T = 300 K | k_B T => 4.141947 × 10⁻²¹ J
            λ = 500 nm | f = c/λ => 5.99584916 × 10¹⁴ Hz
            F = mgsin(30°) | m = 2 kg | F => 9.80665 N
            q = mcΔT | m = 100 g | c = 4.184 J/(g K) | ΔT = 20 K | q => 8368 J
            E = mc^2 | m = 2 kg | E => 1.797510357 × 10¹⁷ J
            ",
        );
    }

    #[test]
    fn remembers_letters() {
        finishes(
            r"
            a = 3, b = 4 | ab => 12
            a = 3; b = 4; a + b => 7
            a = 3 | b = 4 | c = sqrt(a^2 + b^2) => 5
            a = 3 | b = 4 | a² + b² = c² | c => 5 or -5
            r = 5 cm | A = πr² => 78.53981634 cm²
            r = 5 cm | V = 4/3πr^3 => 523.5987756 cm³
            x = 5 | x^2 + 3x - 1 => 39
            x = 5 | y = 2x + 1 | 2y => 22
            x = 5 | x = 6 | x => 6
            x = 5 | x = x + 1 | x => 5
            x = x + 1 | x => ! no real number makes that true
            v_0 = 5 m/s | v₀ * 2 => 10 m/s
            mass = 5 kg | acceleration = 2 m/s^2 | force = mass * acceleration => 10 N
            price = $5 | price * 3 => $15
            - x = 4 | - 2x => 8
            1. x = 4 | 2. 3x + 1 => 13
            f(x) = x² + 1 | f(3) => 10
            f(x) = x² + 1 | g(x) = 2x | f(g(2)) => 17
            f(x) = x² + 1 | f(x+h) => h² + 2hx + x² + 1
            f(x) = 2x | x => -
            T = 25 °C | T + 5 => ! those measure different things
            i = 3 | i² => 9
            M = 5 kg | 2 M => 10 kg
            ",
        );
    }

    #[test]
    fn solves_equations() {
        finishes(
            r"
            2x + 3 = 7 | x => 2
            2x + 3 = 7 => -
            x² - 5x + 6 = 0 | x => 3 or 2
            2x + y = 10 | x - y = 2 | y => 2
            2x + 3y = 12 | y => 4 - (2/3)x
            solve x² + 1 = 0 => ! no real number makes that true
            solve 2^x = 8 => 3
            zeros of x^3 - x => 1 or 0 or -1
            ",
        );
    }

    #[test]
    fn does_algebra() {
        finishes(
            r"
            (x+1)² => x² + 2x + 1
            (x+1)(x-1) => x² - 1
            2x + 3x => 5x
            x + 1 => -
            x^2 * x^3 => x⁵
            (x²-1)/(x-1) => x + 1
            x/x => 1
            √(x²) => |x|
            x/2 + x/3 => (5/6)x
            expand (x+1)(x+2)(x+3) => x³ + 6x² + 11x + 6
            expand((x+1)(x+2)) => x² + 3x + 2
            factor x² - 4 => (x - 2)(x + 2)
            factor 360 => 2³ × 3² × 5
            factor 17 => prime
            prime factors of 84 => 2² × 3 × 7
            simplify 2x + 3x => 5x
            1/2x => 0.5x
            derivative of x³ => 3x²
            derivative of sin(2t) => 2cos(2t)
            second derivative of x^3 => 6x
            d/dx sin(x) => cos(x)
            integral of x^2 from 0 to 3 => 9
            integral of 2t dt => t² + C
            integral of sin(x) from 0 to pi => 2
            integral of e^(-x) from 0 to inf => 1
            integral of 1/x from 1 to inf => ! that integral doesn't have an answer nw can find
            1 + tan²(x) => sec²(x)
            1/cos(x) => sec(x)
            1 + tan²(x) = sec²(x) => true
            sin(2x) = 2sin(x)cos(x) => true
            sin(2x) = 2sin(x) => -
            ",
        );
    }

    #[test]
    fn reads_numbers() {
        finishes(
            r"
            0.1 + 0.2 => 0.3
            3 + 4i => -
            2i + 1 => 1 + 2i
            e^(iπ) => -1
            1.2.3 + 4 => -
            -2^2 => -4
            2^3^2 => 512
            2^100 => 1.2676506 × 10³⁰
            1/3*3 => 1
            sqrt(8) => 2.828427125
            ln(-1) => πi
            ln(0) => -∞
            0⁰ => ! there's no answer to that
            1--2 => 3
            10C3 => 120
            5! / 3! => 20
            0.5! => 0.8862269255
            17 % 5 => 2
            1 1/2 + 1/4 => 1.75
            ½ + ½ => 1
            1,000 + 1 => 1001
            12 000 / 4 => 3000
            1.5e-3 * 2 => 0.003
            3 x 10^8 => 300000000
            0xFF in decimal => 255
            255 in hex => 0xFF
            255 in binary => 1111 1111
            |3 - 10| => 7
            average of 1, 2 and 3 => 2
            max(1, 2, 3) => 3
            5 ± 2 => 7 or 3
            ∛27 => 3
            [3 + 4] * 2 => 14
            8 / 2(2+2) => 16
            sin(30) => -0.9880316241
            sin(30°) => 0.5
            arcsin(1) => 1.570796327
            sin^-1(0.5) => 0.5235987756
            tan(90°) => ! the tangent has no value there
            log₂(1024) => 10
            6:2 => -
            1,5 + 2 => -
            5th root of 100 => 2.511886432
            5 quadrillion / 5 => 1 × 10¹⁵
            $5 million / 4 => $1250000
            1/∞ => 0
            1/inf => 0
            1/7 to the 20th decimal place => 0.14285714285714285714
            sec(60°) => 2
            ",
        );
    }

    /// Dividing and multiplying go from left to right, whether or not there's a sign, and however it's asked.
    #[test]
    fn follows_bedmas() {
        let sums = r"
            8/2(2+2) => 16
            8 / 2(2+2) => 16
            8÷2(2+2) => 16
            8/2*(2+2) => 16
            6/2(1+2) => 9
            1/2(4) => 2
            (3+5)/2(2+2) => 16
            8/(2)(4) => 16
            8/-2(2+2) => -16
            2*8/2/2(2) => 8
            12/3(2)/4(5) => 10
            4/2(3)^2 => 18
            2^3(2) => 16
            2^8/2(2) => 256
            5!/2(3) => 180
            10 - 2(3) => 4
            100 - 8/2(2+2) + 1 => 85
            8/2√4 => 8
            sqrt(16)/2sqrt(4) => 4
            8/2π => 12.56637061
            $8/2(2+2) => $16
            100 km / 2(4) => 200 km
            8/2(2+2) to 2 decimal places => 16.00
            20% of 8/2(2+2) => 3.2
            5 plus 8/2(2+2) => 21
            5 plus (12)(3)/12 => 8
            10 minus (3) => 7
            x = 8 | x/2(2+2) => 16
            x = 4 | 8/2x => 16
            10 km / 2 h => 5 km/h
            4.184 J/g·K * 100 g * 20 K => 8368 J
            v = 10 m/s | g = 9.8 m/s² | v²/2g => 5.102040816 m
            ";
        finishes(sums);
        check(sums, |calc, line, above| calc.glance(line, above).map(Ok));
        check(sums, |calc, line, above| Some(calc.work_out(line, above)));
        finishes("so the answer is 8/2(2+2) => 16");
        check("so the answer is 8/2(2+2) => 16", |calc, line, above| calc.glance(line, above).map(Ok));
    }

    #[test]
    fn follows_pemdas_if_chosen() {
        let sums = r"
            8/2(2+2) => 1
            8 ÷ 2(2+2) => 1
            8/2*(2+2) => 16
            8/2*4 => 16
            (3+5)/2(2+2) => 1
            8/(2)(4) => 1
            8/-2(2+2) => -1
            12/3(2)/4(5) => 0.1
            36/2(3)^2 => 2
            10 - 2(3) => 4
            100 - 8/2(2+2) + 1 => 100
            8/2√4 => 2
            $8/2(2+2) => $1
            100 km / 2(4) => 12.5 km
            8/2(2+2) to 2 decimal places => 1.00
            20% of 80/2(2+2) => 2
            5 plus 8/2(2+2) => 6
            half of 8 => 4
            x = 8 | x/2(2+2) => 1
            r = 5 cm | 4/3πr³ => 523.5987756 cm³
            10 km / 2 h => 5 km/h
            4.184 J/g·K * 100 g * 20 K => 8368 J
            v = 10 m/s | g = 9.8 m/s² | v²/2g => 5.102040816 m
            m = 2 kg | v = 3 m/s | ½mv² => 9 J
            ";
        let pemdas = |calc: &Calc| Calc { pemdas: true, ..calc.clone() };
        check(sums, |calc, line, above| pemdas(calc).finish(&format!("{line} "), above));
        check(sums, |calc, line, above| pemdas(calc).glance(line, above).map(Ok));
        check(sums, |calc, line, above| Some(pemdas(calc).work_out(line, above)));
        // Formulas are the same either way.
        let formulas = r"
            x = 4 | y = 8/2(x) | y => 16
            C = 20 | F = 9/5C + 32 | F => 68
            KE = 1/2mv² | m = 2 kg | v = 3 m/s | KE => 9 J
            ";
        check(formulas, |calc, line, above| pemdas(calc).finish(&format!("{line} "), above));
        check(formulas, |calc, line, above| Some(pemdas(calc).work_out(line, above)));
    }

    #[test]
    fn counts_money() {
        finishes(
            r"
            $5 + 10% => $5.50
            5€ + 3€ => €8
            20% off $50 => $40
            $1,250.50 * 3 => $3751.50
            $5 - $8 => -$3
            $5 + 3 => $8
            $5 - $5 => $0
            $20 / $4 => 5
            $5 * $3 => 15
            $12.50/hour * 8 hours => $100
            a 20% tip on $45 => $9
            what percent of 20 is 5 => 25%
            20% off 50 => 40
            5% => 0.05
            ",
        );
    }

    #[test]
    fn understands_words() {
        finishes(
            r"
            a third of 90 => 30
            three quarters of 80 => 60
            2 to the power of 10 => 1024
            12 less than 20 => 8
            negative 5 plus 3 => -2
            two and a half times 4 => 10
            log base 2 of 8 => 3
            gcd of 12 and 18 => 6
            how many feet in a mile => 5280 ft
            how many seconds are in 2 hours => 7200 s
            remainder of 17 divided by 5 => 2
            factorial of 5 => 120
            three meters per second squared => 3 m/s²
            so the total is 5 plus 3 => 8
            ",
        );
    }

    #[test]
    fn converts_units() {
        finishes(
            r#"
            5 ft 10 in in cm => 177.8 cm
            5'10" in cm => 177.8 cm
            1 h 30 min => 90 min
            10 in in cm => 25.4 cm
            3 in * 4 in => 12 in²
            72 F in C => 22.22222222 °C
            100 F => 37.77777778 °C
            25 C => -
            -1K in F => ! nothing is colder than absolute zero
            10 celsius - 5 C => 5 °C
            5 F to C => -15 °C
            π/6 in degrees => 30°
            45° in rad => 0.7853981634 rad
            2 mol in atoms => 1.204428152 × 10²⁴ atoms
            0.1 M * 0.5 L => 0.05 mol
            0.1 M HCl => -
            5 g / 58.44 g/mol => 0.0855578371 mol
            1 kWh => 3600 kJ
            500 nm => 5 × 10⁻⁷ m
            5 km => -
            1 kb in kB => 0.125 kB
            100 Mbps in MB/s => 12.5 MB/s
            2 m in s => ! those measure different things
            100 km/h in m/s => 27.77777778 m/s
            3 meters squared => 3 m²
            3 cubic meters => 3 m³
            2 m/s/s => 2 m/s²
            3 quartic meters => 3 m⁴
            1 foot in lightnanoseconds => 1.016703362 lightnanoseconds
            10 miles in leagues => 3.333333333 leagues
            1 GB/s in Mbps => 8000 Mbps
            1 smoot in inches => 67 in
            1 jiffy in seconds => 0.01 s
            1 coulomb in electrons => 6.241509074 × 10¹⁸ electrons
            6.02214076e23 atoms in moles => 1 mol
            1 mol => 6.02214076 × 10²³ particles
            1 mol in coulombs => ! those measure different things
            2 as => 2 × 10⁻¹⁸ s
            4.1 pH to hydronium concentration => 7.943282347 × 10⁻⁵ mol/L
            speed of sound in water => 1482 m/s
            speed of sound in steel => 5960 m/s
            two kilometers per hour in m/s => 0.5555555556 m/s
            "#,
        );
    }

    #[test]
    fn rounds() {
        finishes(
            r"
            1/7 to 3 decimal places => 0.143
            1234 to 2 sig figs => 1200
            0.004567 to 2 sf => 0.0046
            999.99 to 1 decimal place => 1000.0
            12345.678 to the nearest hundred => 12300
            12345.678 to the nearest hundredth => 12345.68
            $5.678 to the nearest cent => $5.68
            5.6789 km to 2 decimal places => 5.68 km
            1e-10 to 3 decimal places => 1.000 × 10⁻¹⁰
            6.02e23 to 2 sf => 6.0 × 10²³
            1e3 kg to 2 dp => 1000.00 kg
            2^100 to 3 sf => 1.27 × 10³⁰
            2^100 to 3 dp => 1.268 × 10³⁰
            0.99999 to 3 sf => 1.00
            9.99 to 2 sf => 10
            99.96 to 3 sf => 100
            1234567890123.456 to 2 dp => 1234567890123.46
            m = 1e-3 kg | m to 2 sf => 0.0010 kg
            x = 3.14159 | x to 2 dp => 3.14
            price = $4.999 | price to 2 dp => $5.00
            T = 25 °C | T to 1 dp => 25.0 °C
            g to 1 dp => 9.8 m/s²
            ",
        );
    }

    /// Compared with every digit worked out in full, by another program.
    #[test]
    fn big_factorials() {
        finishes(
            r"
            100000! => 2.824229408 × 10⁴⁵⁶⁵⁷³
            100001! to 60 digits => 2.82425765025442747777216451224031576383267970104048576282742 × 10⁴⁵⁶⁵⁷⁸
            250000! to 60 digits => 3.01822964014703946960205083456183279331218480168223128149649 × 10¹²⁴⁰⁹¹⁴
            1000000! => 8.263931688 × 10⁵⁵⁶⁵⁷⁰⁸
            1000001! to 50 digits => 8.2639399522629283936167084798187694638016391143119 × 10⁵⁵⁶⁵⁷¹⁴
            5000000! => 2.294767965 × 10³¹³²³³⁸¹
            10000000! to 50 digits => 1.2024234005159034561401534879443075697676801824948 × 10⁶⁵⁶⁵⁷⁰⁵⁹
            12345678! to 50 digits => 1.4572604577113098336599097748433086666376962314519 × 10⁸²¹⁸⁷⁹⁰⁴
            100000000! to 50 digits => 1.6172037949214623863387731856128040432923745306487 × 10⁷⁵⁶⁵⁷⁰⁵⁵⁶
            100000000! to 3 digits => 1.62 × 10⁷⁵⁶⁵⁷⁰⁵⁵⁶
            100,000,000! => 1.617203795 × 10⁷⁵⁶⁵⁷⁰⁵⁵⁶
            (1e8!) => 1.617203795 × 10⁷⁵⁶⁵⁷⁰⁵⁵⁶
            (10^20)! => 1.932849514 × 10¹⁹⁵⁶⁵⁷⁰⁵⁵¹⁸⁰⁹⁶⁷⁴⁸¹⁷²⁴⁵
            factorial of a billion => 9.904626579 × 10⁸⁵⁶⁵⁷⁰⁵⁵²²
            n = 10^9 | n! => 9.904626579 × 10⁸⁵⁶⁵⁷⁰⁵⁵²²
            n = 5 | n! => 120
            (10^40)! => ! that's too big to work out
            (2+3)! => 120
            10^9! => 1 × 10³⁶²⁸⁸⁰
            10!! => 3840
            1000! / 998! => 999000
            100! to the nearest hundred => 9.332621544 × 10¹⁵⁷
            10000000! to the nearest hundred => 1.202423401 × 10⁶⁵⁶⁵⁷⁰⁵⁹
            ",
        );
    }

    #[test]
    fn only_offers_answers_to_sums() {
        check(
            r"
            5+3 => 8
            20% of 50 => 10
            5 miles to km => 8.04672 km
            1500 - 1200 => 300
            17 mod 5 => 2
            5 m * 3 m => 15 m²
            100 over 4 => 25
            a = 2 | b = 3 | a + b => 5
            m = 5 km | m in miles => 3.106855961 mi
            F = ma | F = 10 N | m = 2 kg | a in ft/s² => 16.40419948 ft/s²
            F = ma | m in ft => -
            r = 5 cm | A = πr² => 78.53981634 cm²
            m = 2 kg | a = 3 m/s² | F = ma => 6 N
            1914 - 1918 => -
            World War 1 (1914 - 1918) => -
            today is 2026-12-28 => -
            read pages 12-15 => -
            it's 5:30 => -
            9am - 5pm => -
            555-123-4567 => -
            we won 3-2 => -
            C++ => -
            - 5 apples => -
            it cost $5 => -
            water boils at 100 C => -
            F = ma => -
            a^2 + b^2 = c^2 => -
            CO2 + H2O => -
            Fe^3+ => -
            2x => -
            A + B => -
            km/h => -
            one of the three => -
            Question 3 (5 marks) => -
            [1, 2] => -
            f(x) = x^2 => -
            5 > 3 => -
            user@example.com => -
            `5 + 3` => -
            1/0 => -
            0/0 => -
            3 + => -
            wow, 5! => -
            a = 5 | a cat => -
            s = 5 | it's => -
            m = 2 | I'm => -
            x = 5 | x => -
            there were 12 300 people => -
            2020/2021 => -
            mean = 5.2 ± 0.3 => -
            1.0.4 (2018-08-25) => -
            0.3.3 - 2021-04-14 => -
            Lab 3 (2026-12-28) => -
            Quiz 2 - 12/28/2026 => -
            Unit 3 (4) => -
            192.168.0.1 => -
            version 2.0.1 costs 5 + 3 => 8
            3 + 4i => -
            ",
            |calc, line, above| calc.glance(line, above).map(Ok),
        );
    }
}
