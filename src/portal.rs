//! Agrees to the terms some Wi-Fi networks ask for, such as a school's Fortinet, without a browser.
//!
//! The network answers any plain web page with its own. That holds a form with a one-time code, and
//! the button to agree fills in an answer and sends the form back. The details differ between
//! networks, so this goes by the form it is given. It never sends a password.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

/// Answers with nothing at all, and the code 204, unless a network steps in.
const PROBE: &str = "http://connectivitycheck.gstatic.com/generate_204";

/// Agree to this network's terms if it asks for that. If it doesn't work, what the network
/// said is kept in `folder`.
pub fn agree(folder: &Path) -> Result<String, String> {
    agree_from(PROBE, folder, Duration::from_secs(1))
}

fn agree_from(probe: &str, folder: &Path, pause: Duration) -> Result<String, String> {
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let web = Web { cookies: folder.join("wifi-cookies") };
    let mut log = String::new();
    let result = attempt(&web, probe, pause, &mut log);
    let _ = fs::remove_file(&web.cookies);
    result.map_err(|e| {
        let file = folder.join("wifi-page.txt");
        // With nothing heard back there is nothing worth keeping.
        if log.is_empty() || fs::write(&file, log).is_err() {
            return e;
        }
        format!("{e}. What it said is in {}", file.display())
    })
}

fn attempt(web: &Web, probe: &str, pause: Duration, log: &mut String) -> Result<String, String> {
    let mut url = probe.to_owned();
    let mut page = web.get(&url)?;
    if page.code == 204 {
        return Ok("You're already online".into());
    }
    // It can take a few steps to get to the page with the form on it.
    let mut steps = 0;
    let form = loop {
        note(log, &format!("Asked for {url}"), &page);
        if let Some(form) = Form::find(&page.body) {
            break form;
        }
        let next = page.next.clone().or_else(|| sent_on(&page.body)).and_then(|to| join(&url, &to));
        steps += 1;
        match next {
            Some(next) if steps < 8 => url = next,
            _ => return Err("This network didn't show any terms to agree to".into()),
        }
        page = web.get(&url)?;
    };
    if form.wants_password {
        return Err("This network wants a name and password, so it needs a browser".into());
    }
    let Some(fields) = form.agreed() else {
        return Err("Couldn't tell which button agrees to the terms, so nothing was sent".into());
    };
    let to = join(&url, &form.action).filter(|to| host(to) == host(&url));
    let Some(to) = to else {
        return Err("The form goes to a different place, so nothing was sent".into());
    };
    let body = encode(&fields);
    let reply = web.send(&to, &url, &body, form.by_get)?;
    note(log, &format!("Sent {body}\nto {to}"), &reply);
    // The network can take a moment to let the laptop through.
    for wait in 0..4 {
        thread::sleep(pause * wait);
        if web.get(probe).is_ok_and(|p| p.code == 204) {
            return Ok("Agreed to the terms. You're online".into());
        }
    }
    Err("Sent the answer, but still not online".into())
}

fn note(log: &mut String, what: &str, page: &Page) {
    let next = page.next.as_ref().map(|n| format!(", sent on to {n}")).unwrap_or_default();
    *log += &format!("=== {what}\n=== Answer {}{next}\n{}\n\n", page.code, page.body);
}

struct Page {
    code: u16,
    /// Where it says to go instead.
    next: Option<String>,
    body: String,
}

struct Web {
    cookies: PathBuf,
}

impl Web {
    fn get(&self, url: &str) -> Result<Page, String> {
        self.curl(url, &[])
    }

    fn send(&self, url: &str, from: &str, body: &str, by_get: bool) -> Result<Page, String> {
        if by_get {
            let url = url.split('?').next().unwrap_or(url);
            return self.curl(&format!("{url}?{body}"), &["--referer", from]);
        }
        self.curl(url, &["--referer", from, "--data-raw", body])
    }

    fn curl(&self, url: &str, more: &[&str]) -> Result<Page, String> {
        let out = Command::new("curl")
            .args(["-q", "--silent", "--noproxy", "*", "--proto", "=http,https"])
            .args(["--connect-timeout", "5", "--max-time", "10", "--max-filesize", "2000000"])
            // These boxes sign their own certificates. Nothing secret is sent to them.
            .arg("--insecure")
            .arg("--cookie").arg(&self.cookies)
            .arg("--cookie-jar").arg(&self.cookies)
            .args(["--write-out", "\n%{http_code} %{redirect_url}"])
            .args(more)
            .args(["--url", url])
            .stdin(Stdio::null())
            .output()
            .map_err(|_| "curl isn't installed")?;
        if !out.status.success() {
            return Err("Couldn't reach the network. Is Wi-Fi on?".into());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let (body, last) = text.rsplit_once('\n').unwrap_or_default();
        let (code, next) = last.split_once(' ').unwrap_or_default();
        Ok(Page {
            code: code.parse().unwrap_or(0),
            next: Some(next.to_owned()).filter(|n| !n.is_empty()),
            body: body.to_owned(),
        })
    }
}

// --- the form ---

#[derive(Default, Debug)]
struct Form {
    action: String,
    by_get: bool,
    wants_password: bool,
    /// What is sent whichever button is pressed.
    fields: Vec<(String, String)>,
    buttons: Vec<Button>,
}

#[derive(Default, Debug)]
struct Button {
    name: String,
    value: String,
    text: String,
    /// The JavaScript it runs.
    click: String,
}

impl Form {
    /// The form on this page to do with agreeing, or failing that any other.
    fn find(html: &str) -> Option<Form> {
        let mut forms = Form::all(html);
        let best = forms.iter().position(|f| f.agreed().is_some()).or_else(|| forms.iter().position(|f| f.wants_password));
        (!forms.is_empty()).then(|| forms.swap_remove(best.unwrap_or(0)))
    }

    fn all(html: &str) -> Vec<Form> {
        let mut forms: Vec<Form> = Vec::new();
        let (mut in_form, mut in_button) = (false, false);
        for tag in tags(html) {
            if tag.name == "form" {
                let by_get = !tag.get("method").eq_ignore_ascii_case("post");
                forms.push(Form { action: tag.get("action").into(), by_get, ..Form::default() });
                (in_form, in_button) = (true, false);
                continue;
            }
            let Some(form) = forms.last_mut().filter(|_| in_form) else { continue };
            let button = || Button {
                name: tag.get("name").into(),
                value: tag.get("value").into(),
                text: format!("{} {} {}", tag.get("value"), tag.get("alt"), tag.get("title")),
                click: tag.get("onclick").into(),
            };
            let field = (tag.get("name").to_owned(), tag.get("value").to_owned());
            match (tag.name.as_str(), tag.get("type").to_ascii_lowercase().as_str()) {
                ("/form", _) => in_form = false,
                ("/button", _) => in_button = false,
                ("button" | "input", "reset") => {}
                ("button", _) => {
                    form.buttons.push(button());
                    in_button = true;
                }
                ("input", "submit" | "button" | "image") => form.buttons.push(button()),
                ("input", "password") => form.wants_password = true,
                ("input", kind @ ("checkbox" | "radio")) => {
                    let about = format!("{} {} {} {}", field.0, field.1, tag.get("id"), tag.text);
                    if tag.has("checked") || says_yes(&about) {
                        let value = if tag.has("value") { field.1 } else { "on".into() };
                        if kind == "radio" {
                            // Only one of these can be chosen.
                            form.fields.retain(|(name, _)| *name != field.0);
                        }
                        form.fields.push((field.0, value));
                    }
                }
                ("input", _) => form.fields.push(field),
                _ => {}
            }
            if in_button && let Some(button) = form.buttons.last_mut() {
                button.text += &format!(" {}", tag.text);
            }
        }
        for form in &mut forms {
            form.fields.retain(|(name, _)| !name.is_empty());
        }
        forms
    }

    /// What the browser would send after someone presses the button to agree.
    fn agreed(&self) -> Option<Vec<(String, String)>> {
        let mut fields = self.fields.clone();
        let mut button = self.buttons.iter().find(|b| says_yes(&b.text));
        // On a Fortinet, both buttons fill in this field before sending the form.
        if let Some((_, answer)) = fields.iter_mut().find(|(name, _)| name == "answer") {
            button = button.or_else(|| self.buttons.iter().find(|b| !says_no(&b.text)));
            *answer = button.and_then(|b| filled_in(&b.click)).unwrap_or_else(|| "1".into());
        } else if button.is_none() {
            return None;
        }
        if let Some(b) = button.filter(|b| !b.name.is_empty()) {
            fields.retain(|(name, _)| *name != b.name || name == "answer");
            if b.name != "answer" {
                fields.push((b.name.clone(), b.value.clone()));
            } else if let Some((_, answer)) = fields.iter_mut().find(|(name, _)| name == "answer") {
                answer.clone_from(&b.value);
            }
        }
        Some(fields)
    }
}

fn has_word(text: &str, words: &[&str]) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|w| words.iter().any(|x| w.eq_ignore_ascii_case(x)))
}

fn says_no(text: &str) -> bool {
    has_word(text, &["no", "not", "don", "dont", "decline", "disagree", "reject", "refuse", "deny", "cancel"])
}

fn says_yes(text: &str) -> bool {
    has_word(text, &["yes", "agree", "accept", "consent"]) && !says_no(text)
}

/// What a button's JavaScript puts in the answer: 1 for `sb('1')` or `this.form.answer.value = 1`.
fn filled_in(click: &str) -> Option<String> {
    let literal = |text: &str| {
        let text = text.trim_start();
        let found = match text.chars().next()? {
            quote @ ('"' | '\'') => text[1..].split(quote).next()?,
            _ => text.split(|c: char| !c.is_ascii_digit()).next()?,
        };
        (!found.is_empty()).then(|| found.to_owned())
    };
    let set = click.split_once("answer").and_then(|(_, rest)| rest.split_once('='));
    set.and_then(|(_, v)| literal(v)).or_else(|| literal(click.split_once('(')?.1))
}

fn encode(fields: &[(String, String)]) -> String {
    let escape = |text: &str| -> String {
        text.bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => char::from(b).to_string(),
                b' ' => "+".into(),
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    fields.iter().map(|(name, value)| format!("{}={}", escape(name), escape(value))).collect::<Vec<_>>().join("&")
}

// --- just enough HTML ---

struct Tag {
    /// In small letters, and starting with a slash if it ends something.
    name: String,
    attributes: Vec<(String, String)>,
    /// What is written between it and the next one.
    text: String,
}

impl Tag {
    fn get(&self, name: &str) -> &str {
        self.attributes.iter().find(|(n, _)| n == name).map_or("", |(_, v)| v)
    }

    fn has(&self, name: &str) -> bool {
        self.attributes.iter().any(|(n, _)| n == name)
    }
}

/// The part of `text` up to the first of these, and the rest from there on.
fn until(text: &str, stop: impl Fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(stop).unwrap_or(text.len()))
}

fn tags(html: &str) -> Vec<Tag> {
    let mut tags = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, r)| r);
            continue;
        }
        if !rest.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic()) {
            continue;
        }
        let slash = usize::from(rest.starts_with('/'));
        let (name, _) = until(&rest[slash..], |c| c.is_whitespace() || c == '>' || c == '/');
        let name = rest[..slash + name.len()].to_ascii_lowercase();
        rest = &rest[name.len()..];
        let mut attributes = Vec::new();
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/' || c == '=');
            if rest.is_empty() {
                break;
            }
            if let Some(after) = rest.strip_prefix('>') {
                rest = after;
                break;
            }
            let (attribute, after) = until(rest, |c| c.is_whitespace() || "=>/".contains(c));
            rest = after;
            let mut value = "";
            if let Some(after) = rest.trim_start().strip_prefix('=') {
                let after = after.trim_start();
                (value, rest) = match after.chars().next() {
                    Some(quote @ ('"' | '\'')) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
                    _ => until(after, |c| c.is_whitespace() || c == '>'),
                };
            }
            attributes.push((attribute.to_ascii_lowercase(), plain(value)));
        }
        if name == "script" || name == "style" {
            // Nothing in here is a tag, even if it looks like one.
            let end = rest.to_ascii_lowercase().find(&format!("</{name}"));
            rest = &rest[end.unwrap_or(rest.len())..];
        }
        let text = plain(until(rest, |c| c == '<').0);
        tags.push(Tag { name, attributes, text });
    }
    tags
}

/// Turn things like `&amp;` back into what they stand for.
fn plain(text: &str) -> String {
    let mut parts = text.split('&');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let found = part.split_once(';').and_then(|(name, rest)| {
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let number = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => number.parse(),
                    };
                    char::from_u32(number.ok()?)?
                }
            };
            Some((c, rest))
        });
        match found {
            Some((c, rest)) => {
                out.push(c);
                out += rest;
            }
            None => {
                out.push('&');
                out += part;
            }
        }
    }
    out
}

/// Where the page sends the browser by itself, with JavaScript or a refresh.
fn sent_on(html: &str) -> Option<String> {
    for (at, word) in html.match_indices("location") {
        let mut rest = &html[at + word.len()..];
        for how in [".href", ".replace", ".assign"] {
            rest = rest.strip_prefix(how).unwrap_or(rest);
        }
        let Some(rest) = rest.trim_start().strip_prefix(['=', '(']) else { continue };
        let rest = rest.trim_start();
        if let Some(quote @ ('"' | '\'')) = rest.chars().next()
            && let Some((url, _)) = rest[1..].split_once(quote)
        {
            return Some(url.replace("\\/", "/"));
        }
    }
    tags(html).iter().filter(|t| t.name == "meta" && t.get("http-equiv").eq_ignore_ascii_case("refresh")).find_map(|t| {
        let content = t.get("content");
        let at = content.to_ascii_lowercase().find("url=")?;
        Some(content[at + 4..].trim().trim_matches(['"', '\'']).to_owned())
    })
}

// --- addresses ---

/// Where a link on the page at `base` goes, if that is another web page.
fn join(base: &str, to: &str) -> Option<String> {
    let to = to.trim().split('#').next()?;
    let (scheme, rest) = base.split_once("://")?;
    let (place, path) = until(rest, |c| "/?#".contains(c));
    let path = path.split('#').next()?;
    let file = path.split('?').next()?;
    let before = until(to, |c| "/?".contains(c)).0;
    Some(if let Some((kind, _)) = before.split_once(':') {
        let web = kind.eq_ignore_ascii_case("http") || kind.eq_ignore_ascii_case("https");
        return (web && to[kind.len()..].starts_with("://")).then(|| to.to_owned());
    } else if to.is_empty() {
        format!("{scheme}://{place}{path}")
    } else if to.starts_with("//") {
        format!("{scheme}:{to}")
    } else if to.starts_with('/') {
        format!("{scheme}://{place}{to}")
    } else if to.starts_with('?') {
        format!("{scheme}://{place}{file}{to}")
    } else {
        let folder = file.rfind('/').map_or("/", |at| &file[..=at]);
        format!("{scheme}://{place}{folder}{to}")
    })
}

/// The name or number of the computer an address is on.
fn host(url: &str) -> Option<String> {
    let place = until(url.split_once("://")?.1, |c| "/?#\\".contains(c)).0;
    let place = place.rsplit('@').next()?;
    let host = match place.find(']') {
        Some(end) => &place[..=end],
        None => place.split(':').next()?,
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Fortinet's own page, as far as can be told without being at the school.
    const TERMS: &str = r#"<!DOCTYPE html><html><head><title>Firewall Disclaimer</title>
<script>function sb(val) { document.forms[0].answer.value = val; document.forms[0].submit(); }
var fake = '<form action="/wrong"><input type="submit" value="Yes">';</script></head><body>
<!-- <form action="/old"><input type="submit" value="I agree"></form> -->
<form action="/" method="post">
<input type="hidden" name="4Tredir" value="PROBE"><input type="hidden" name="magic" value="MAGIC">
<input type="hidden" name="answer" value="0">
<h1>Terms and Disclaimer Agreement</h1><p>You may not do anything fun &amp; must say you agree.</p>
<h2>Do you agree to the above terms?</h2>
<input type="submit" value="No, I decline" onclick="sb('0')">
<button type="submit" class=primary onclick="sb('1')">Yes, I <b>agree</b></button>
</form></body></html>"#;

    #[derive(Clone, Copy, PartialEq)]
    enum Redirect {
        Header,
        Script,
        Meta,
    }

    #[derive(Default)]
    struct Seen {
        online: bool,
        /// The code on the page that was last shown. It only works once.
        magic: Option<String>,
        pages: u32,
        sent: Vec<String>,
    }

    struct School {
        probe: String,
        seen: Arc<Mutex<Seen>>,
        folder: tempfile::TempDir,
    }

    /// A pretend network, which shows `terms` until they're agreed to.
    fn school(terms: &str, redirect: Redirect) -> School {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let home = format!("http://{}", server.local_addr().unwrap());
        let probe = format!("{home}/generate_204");
        let seen = Arc::new(Mutex::new(Seen::default()));
        let (terms, all, to) = (terms.replace("PROBE", &probe), seen.clone(), probe.clone());
        thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut line, mut first, mut length) = (String::new(), String::new(), 0);
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    if first.is_empty() {
                        first.clone_from(&line);
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let mut seen = all.lock().unwrap();
                let go = |to: &str| format!("HTTP/1.1 303 See Other\r\nLocation: {to}\r\nContent-Length: 0\r\n");
                let show = |html: &str| format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{html}", html.len());
                let mut words = first.split(' ');
                let (how, what) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
                let mut answer = match (how, what) {
                    ("GET", "/generate_204") if seen.online => "HTTP/1.1 204 No Content\r\n".into(),
                    ("GET", "/generate_204") => {
                        seen.pages += 1;
                        let to = format!("{home}/fgtauth?0123456789ab{:04x}", seen.pages);
                        match redirect {
                            Redirect::Header => go(&to),
                            Redirect::Script => show(&format!("<html><script language=\"JavaScript\">window.location=\"{to}\";</script></html>")),
                            Redirect::Meta => show(&format!("<META HTTP-EQUIV='Refresh' CONTENT='0; URL={to}'>")),
                        }
                    }
                    ("GET", page) if page.starts_with("/fgtauth?") => {
                        let magic = page.split_once('?').unwrap().1.to_owned();
                        let html = show(&terms.replace("MAGIC", &magic));
                        seen.magic = Some(magic);
                        html
                    }
                    ("POST", "/") => {
                        let magic = seen.magic.take();
                        let has = |field: &str| body.split('&').any(|f| f == field);
                        seen.online = magic.is_some_and(|m| has(&format!("magic={m}"))) && has("answer=1");
                        seen.sent.push(body);
                        if seen.online { go(&to) } else { show("<p>Access denied</p>") }
                    }
                    _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n".into(),
                };
                if !answer.contains("\r\n\r\n") {
                    answer += "\r\n";
                }
                stream.write_all(answer.replacen("\r\n", "\r\nConnection: close\r\n", 1).as_bytes()).unwrap();
            }
        });
        School { probe, seen, folder: tempfile::tempdir().unwrap() }
    }

    impl School {
        fn agree(&self) -> Result<String, String> {
            agree_from(&self.probe, self.folder.path(), Duration::from_millis(1))
        }

        fn sent(&self) -> Vec<String> {
            self.seen.lock().unwrap().sent.clone()
        }

        fn kept(&self) -> String {
            fs::read_to_string(self.folder.path().join("wifi-page.txt")).unwrap_or_default()
        }
    }

    #[test]
    fn agrees_however_it_is_sent_to_the_page() {
        for redirect in [Redirect::Header, Redirect::Script, Redirect::Meta] {
            let school = school(TERMS, redirect);
            assert_eq!(school.agree().unwrap(), "Agreed to the terms. You're online");
            assert_eq!(school.sent().len(), 1);
            // Doing it again does nothing, and there's nothing left lying around.
            assert_eq!(school.agree().unwrap(), "You're already online");
            assert_eq!(school.sent().len(), 1);
            assert_eq!(fs::read_dir(school.folder.path()).unwrap().count(), 0);
            // When the network forgets, there's a new code.
            school.seen.lock().unwrap().online = false;
            assert_eq!(school.agree().unwrap(), "Agreed to the terms. You're online");
        }
    }

    #[test]
    fn sends_what_the_browser_did_at_school() {
        let page = TERMS.replace("PROBE", PROBE).replace("MAGIC", "0123456789abcdef");
        let form = Form::find(&page).unwrap();
        let body = encode(&form.agreed().unwrap());
        assert_eq!(
            body,
            "4Tredir=http%3A%2F%2Fconnectivitycheck.gstatic.com%2Fgenerate_204&magic=0123456789abcdef&answer=1"
        );
        // The length the browser gave there on 2026-11-24.
        assert_eq!(body.len(), 97);
        let to = join("http://10.0.0.1:1000/fgtauth?0123456789abcdef", &form.action);
        assert_eq!((to.as_deref(), form.by_get), (Some("http://10.0.0.1:1000/"), false));
    }

    #[test]
    fn sends_nothing_it_is_unsure_of() {
        let try_page = |page: &str| {
            let school = school(page, Redirect::Header);
            let error = school.agree().unwrap_err();
            assert!(school.sent().is_empty(), "{:?}", school.sent());
            assert!(!school.folder.path().join("wifi-cookies").exists());
            (error, school.kept())
        };
        let (error, kept) = try_page(&TERMS.replace("<h1>", "<input type=password name=password><h1>"));
        assert!(error.starts_with("This network wants a name and password"), "{error}");
        assert!(kept.contains("type=password") && kept.contains("/fgtauth?0123456789ab0001"), "{kept}");
        let (error, _) = try_page("<p>This site is blocked.</p>");
        assert!(error.starts_with("This network didn't show any terms"), "{error}");
        let (error, _) = try_page("<form method=post action=/><input name=q><input type=submit value=Search></form>");
        assert!(error.starts_with("Couldn't tell which button"), "{error}");
        let (error, _) = try_page("<form method=post action=/><button>I do not agree</button></form>");
        assert!(error.starts_with("Couldn't tell which button"), "{error}");
        let (error, _) = try_page(&TERMS.replace("action=\"/\"", "action=\"http://example.com/\""));
        assert!(error.starts_with("The form goes to a different place"), "{error}");
    }

    #[test]
    fn keeps_what_it_saw_when_it_does_not_work() {
        // This one wants something else as its answer.
        let school = school(&TERMS.replace("sb('1')", "sb('maybe')"), Redirect::Header);
        let error = school.agree().unwrap_err();
        let file = school.folder.path().join("wifi-page.txt");
        assert_eq!(error, format!("Sent the answer, but still not online. What it said is in {}", file.display()));
        let kept = school.kept();
        for part in ["Terms and Disclaimer", "&answer=maybe", "Access denied", "sent on to"] {
            assert!(kept.contains(part), "{part} isn't in {kept}");
        }
        // With nothing listening there's nothing to keep.
        let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let error = agree_from(&format!("http://{gone}/"), folder.path(), Duration::ZERO).unwrap_err();
        assert_eq!(error, "Couldn't reach the network. Is Wi-Fi on?");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn finds_the_answer_in_different_forms() {
        let sent = |inside: &str| {
            let form = Form::find(&format!("<FORM METHOD=POST ACTION='/'>{inside}</FORM>")).unwrap();
            form.agreed().map(|fields| encode(&fields))
        };
        let answer = "<input type=hidden name=answer value=0>";
        for (button, body) in [
            ("<input type=submit value='I Accept' onclick='document.forms[0].answer.value=1;'>", "answer=1"),
            ("<input type=submit value=Yes onclick='document.getElementById(\"answer\").value = \"yes\"'>", "answer=yes"),
            ("<button onclick='sb(1)'>Accept</button><button onclick='sb(0)'>Decline</button>", "answer=1"),
            ("<button onclick='sb(0)'>Decline</button><button onclick='sb(1)'>Continue</button>", "answer=1"),
            ("<button onclick='go()'>Yes</button>", "answer=1"),
            ("<button name=answer value=0>No</button><button name=answer value=2>Yes</button>", "answer=2"),
            ("", "answer=1"),
        ] {
            assert_eq!(sent(&format!("{answer}{button}")).as_deref(), Some(body), "{button}");
        }
        // Networks that aren't Fortinet's.
        for (inside, body) in [
            ("<input type=checkbox name=tos> I agree<input type=checkbox name=ads> Send me ads<button>Accept</button>", Some("tos=on")),
            ("<input type=radio name=r value=n checked> No<input type=radio name=r value=y> I agree<button>Accept</button>", Some("r=y")),
            ("<input name=a value='x &amp; y'><input type=submit name=go value='I agree'>", Some("a=x+%26+y&go=I+agree")),
            ("<button>Disagree</button><button>Don't accept</button>", None),
            ("<button>Continue</button>", None),
        ] {
            assert_eq!(sent(inside).as_deref(), body, "{inside}");
        }
    }

    #[test]
    fn addresses() {
        let base = "http://10.0.0.1:1000/a/b?c=/d";
        for (to, full) in [
            ("/", Some("http://10.0.0.1:1000/")),
            ("", Some("http://10.0.0.1:1000/a/b?c=/d")),
            ("?x", Some("http://10.0.0.1:1000/a/b?x")),
            ("e?u=http://f", Some("http://10.0.0.1:1000/a/e?u=http://f")),
            ("//other/x#y", Some("http://other/x")),
            (" https://other/ ", Some("https://other/")),
            ("javascript:void(0)", None),
            ("file:///etc/passwd", None),
        ] {
            assert_eq!(join(base, to).as_deref(), full, "{to}");
        }
        assert_eq!(join("http://h", "x").as_deref(), Some("http://h/x"));
        assert_eq!(host("http://10.0.0.1:1000/x"), host("https://10.0.0.1:1003"));
        assert_ne!(host("http://10.0.0.1/"), host("http://10.0.0.1@example.com/"));
        assert_eq!(host("http://[::1]:80/").as_deref(), Some("[::1]"));
        assert_eq!(sent_on("if (top.location != self.location) {} location.replace('http:\\/\\/a\\/b')").as_deref(), Some("http://a/b"));
        assert_eq!(sent_on("<p>Your location: unknown</p>"), None);
    }

    #[test]
    fn broken_pages_do_no_harm() {
        let parts = ["<", ">", "form", "<form ", "<input ", "name=", "'", "\"", "&", ";", "#x", "é", "漢", "<!--", "-->", "/",
            "<script>", "</script", "=", " ", "location", "url=", "<meta http-equiv=refresh content=", "answer", "(", "İ"];
        let mut seed = 42u64;
        for _ in 0..5000 {
            let mut page = String::new();
            for _ in 0..20 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                page += parts[(seed % parts.len() as u64) as usize];
            }
            let _ = Form::find(&page).map(|f| f.agreed());
            let _ = sent_on(&page).map(|to| join("http://a/b", &to));
            let _ = (filled_in(&page), join("http://a/b", &page), host(&page));
        }
    }
}
