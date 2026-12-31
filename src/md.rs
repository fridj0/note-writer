//! Works out how each byte of a Markdown line should look.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tag {
    Text,
    /// Markdown punctuation, shown faintly.
    Mark,
    Heading(u8),
    Strong,
    Emph,
    Code,
    Quote,
    /// A list bullet or number.
    Bullet,
    Unticked,
    Ticked,
    /// Text of a ticked item, or struck-out text.
    Done,
    Link,
    Rule,
}

pub fn is_fence(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with("```") || l.starts_with("~~~")
}

/// Whether the line starting at `at` is inside a code block.
pub fn in_code(text: &str, at: usize) -> bool {
    text[..at].lines().filter(|l| is_fence(l)).count() % 2 == 1
}

/// Where each line that starts or ends a code block is.
pub fn fences(text: &str) -> Vec<usize> {
    let mut at = 0;
    let starts = text.split('\n').map(|line| {
        at += line.len() + 1;
        (at - line.len() - 1, line)
    });
    starts.filter(|(_, line)| is_fence(line)).map(|(at, _)| at).collect()
}

pub fn is_rule(line: &str) -> bool {
    let l = line.trim();
    l.len() >= 3 && ["-", "*", "_"].iter().any(|c| l.trim_start_matches(c).is_empty())
}

pub fn tags(line: &str, in_code: bool) -> Vec<Tag> {
    let mut tags = vec![Tag::Text; line.len()];
    if is_fence(line) {
        tags.fill(Tag::Mark);
        return tags;
    }
    if in_code {
        tags.fill(Tag::Code);
        return tags;
    }
    if is_rule(line) {
        tags.fill(Tag::Rule);
        return tags;
    }
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && matches!(line.as_bytes().get(hashes), Some(b' ') | None) {
        tags[..hashes].fill(Tag::Mark);
        inline(line, hashes, line.len(), Tag::Heading(hashes as u8), &mut tags);
        return tags;
    }

    let mut at = line.len() - line.trim_start().len();
    let mut base = Tag::Text;
    while line[at..].starts_with("> ") || &line[at..] == ">" {
        tags[at] = Tag::Quote;
        base = Tag::Quote;
        at = (at + 2).min(line.len());
    }
    let rest = &line[at..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let marker = match rest.as_bytes() {
        [b'-' | b'*' | b'+', b' ', ..] => 1,
        b if (1..=9).contains(&digits)
            && matches!(b.get(digits), Some(b'.' | b')'))
            && b.get(digits + 1) == Some(&b' ') =>
        {
            digits + 1
        }
        _ => 0,
    };
    if marker > 0 {
        tags[at..at + marker].fill(Tag::Bullet);
        at += marker + 1;
        let ticked = match line.get(at..at + 3) {
            Some("[ ]") => Some(false),
            Some("[x]" | "[X]") => Some(true),
            _ => None,
        };
        if let Some(ticked) = ticked {
            tags[at..at + 3].fill(if ticked { Tag::Ticked } else { Tag::Unticked });
            at += 3;
            if ticked {
                base = Tag::Done;
            }
        }
    }
    inline(line, at, line.len(), base, &mut tags);
    tags
}

fn inline(line: &str, from: usize, to: usize, base: Tag, tags: &mut [Tag]) {
    tags[from..to].fill(base);
    let bytes = line.as_bytes();
    let mut i = from;
    while i < to {
        let rest = &line[i..to];
        // Only ever step onto ASCII bytes or whole characters.
        let step = rest.chars().next().map_or(1, char::len_utf8);
        let word_before = i > from && is_word(line[..i].chars().next_back());
        match bytes[i] {
            b'\\' if rest.len() > 1 && bytes[i + 1].is_ascii_punctuation() => {
                tags[i] = Tag::Mark;
                i += 2;
                continue;
            }
            b'`' => {
                let ticks = rest.bytes().take_while(|b| *b == b'`').count();
                if let Some(len) = rest[ticks..].find(&rest[..ticks]) {
                    let end = i + ticks + len + ticks;
                    tags[i..end].fill(Tag::Code);
                    tags[i..i + ticks].fill(Tag::Mark);
                    tags[end - ticks..end].fill(Tag::Mark);
                    i = end;
                    continue;
                }
            }
            b'*' | b'_' | b'~' if !(bytes[i] == b'_' && (word_before || rest.starts_with("_{"))) => {
                let double = [&rest[..1], &rest[..1]].concat();
                let (mark, tag) = match bytes[i] {
                    b'~' if rest.starts_with("~~") => ("~~", Tag::Done),
                    b'~' => ("", base),
                    _ if rest.starts_with(&double) => (double.as_str(), Tag::Strong),
                    _ => (&rest[..1], Tag::Emph),
                };
                if let Some(len) = span(rest, mark) {
                    let (a, b) = (i + mark.len(), i + mark.len() + len);
                    // Bold inside a heading stays heading coloured.
                    let tag = if matches!(base, Tag::Heading(_)) { base } else { tag };
                    inline(line, a, b, tag, tags);
                    tags[i..a].fill(Tag::Mark);
                    tags[b..b + mark.len()].fill(Tag::Mark);
                    i = b + mark.len();
                    continue;
                }
            }
            b'[' => {
                if let Some(mid) = rest.find("](")
                    && let Some(len) = rest[mid..].find(')')
                {
                    tags[i..i + mid + len + 1].fill(Tag::Mark);
                    tags[i + 1..i + mid].fill(Tag::Link);
                    i += mid + len + 1;
                    continue;
                }
            }
            b'h' if !word_before && (rest.starts_with("https://") || rest.starts_with("http://")) => {
                let len = rest.find([' ', '\t', '>', ')']).unwrap_or(rest.len());
                tags[i..i + len].fill(Tag::Link);
                i += len;
                continue;
            }
            _ => {}
        }
        i += step;
    }
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphanumeric)
}

/// Length of the text between `mark` at the start of `s` and its closing `mark`.
fn span(s: &str, mark: &str) -> Option<usize> {
    let inner = s.get(mark.len()..).filter(|_| !mark.is_empty())?;
    if inner.starts_with(char::is_whitespace) {
        return None;
    }
    let mut from = 0;
    while let Some(i) = inner[from..].find(mark).map(|i| i + from) {
        let before = &inner[..i];
        let after = &inner[i + mark.len()..];
        let closes = !before.is_empty()
            && !before.ends_with(char::is_whitespace)
            // A single * must not close on half of a **.
            && !(mark.len() == 1 && (after.starts_with(mark) || before.ends_with(mark)))
            && !(mark.starts_with('_') && is_word(after.chars().next()));
        if closes {
            return Some(i);
        }
        from = i + mark.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One letter per character, for easy comparison.
    fn show(line: &str) -> String {
        let t = tags(line, false);
        line.char_indices()
            .map(|(i, _)| match t[i] {
                Tag::Text => '.',
                Tag::Mark => 'm',
                Tag::Heading(n) => (b'0' + n) as char,
                Tag::Strong => 'S',
                Tag::Emph => 'E',
                Tag::Code => 'C',
                Tag::Quote => 'q',
                Tag::Bullet => 'b',
                Tag::Unticked => 'u',
                Tag::Ticked => 't',
                Tag::Done => 'd',
                Tag::Link => 'L',
                Tag::Rule => 'r',
            })
            .collect()
    }

    #[test]
    fn styles_lines() {
        for (line, want) in [
            ("## Hi", "mm222"),
            ("#tag", "...."),
            ("- a", "b.."),
            ("12. a", "bbb.."),
            ("- [ ] a", "b.uuu.."),
            ("- [x] a", "b.tttdd"),
            ("> a", "q.q"),
            ("---", "rrr"),
            ("```rust", "mmmmmmm"),
        ] {
            assert_eq!(show(line), want, "{line}");
        }
    }

    #[test]
    fn styles_inside_lines() {
        for (line, want) in [
            ("a **b** c", "..mmSmm.."),
            ("a *b* é", "..mEm.."),
            ("**a *b* c**", "mmSSmEmSSmm"),
            ("snake_case_name", "..............."),
            ("2 * 3 * 4", "........."),
            ("5*3", "..."),
            ("(a)_{b} _c_", "........mEm"),
            ("`a*b*`", "mCCCCm"),
            ("[a](b)", "mLmmmm"),
            ("~~a~~", "mmdmm"),
            (r"\*a*", "m..."),
            ("see http://a.b ok", "....LLLLLLLLLL..."),
            ("**", ".."),
            ("~", "."),
        ] {
            assert_eq!(show(line), want, "{line}");
        }
    }

    #[test]
    fn tracks_code_blocks() {
        let text = "a\n```\nb\n```\nc";
        assert!(!in_code(text, 0));
        assert!(in_code(text, 6));
        assert!(!in_code(text, 12));
        assert_eq!(tags("**b**", true), [Tag::Code; 5]);
        assert_eq!(fences(text), [2, 8]);
    }

    #[test]
    fn never_panics_on_odd_text() {
        let bits = ["*", "**", "_", "`", "~~", "[", "](", ")", " ", "é", "₂", "\\", "> ", "- ", "#", "http://", "x"];
        let mut seed = 88172645463325252u64;
        for _ in 0..50_000 {
            let mut line = String::new();
            for _ in 0..8 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                line.push_str(bits[(seed >> 9) as usize % bits.len()]);
            }
            assert_eq!(tags(&line, false).len(), line.len());
        }
    }
}
