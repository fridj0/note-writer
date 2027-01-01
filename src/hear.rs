//! Writing down what's being said. A program of its own, nw-listen, does the listening. It only
//! exists while that's turned on, so none of it uses any power the rest of the time.

use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use crate::app::Event;
use crate::editor::Editor;
use crate::shell::Program;

/// A pause this long starts a new paragraph, in seconds.
const NEW_PARAGRAPH: f32 = 4.0;
/// So does the end of a sentence once a paragraph is this long, in bytes.
const LONG: usize = 700;
/// Write the time at the start of a paragraph this often, to help find things later.
const TIME_EVERY: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, PartialEq)]
pub enum Heard {
    /// It has finished loading.
    Ready,
    /// What someone said, after a pause of this many seconds.
    Words(f32, String),
    /// Why it's stopping by itself.
    Stopping(String),
    /// Why it can't listen.
    Failed(String),
    /// It has gone. Says whether it ended the way it should.
    Gone(bool),
}

impl Heard {
    fn read(line: &str) -> Option<Heard> {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        Some(match kind {
            "ready" => Heard::Ready,
            "text" => {
                let (pause, words) = rest.split_once(' ')?;
                // Nothing that's said can move the cursor or start a new line.
                let words: String = words.chars().filter(|c| !c.is_control()).collect();
                Heard::Words(pause.parse().ok()?, Some(words.trim().to_owned()).filter(|w| !w.is_empty())?)
            }
            "end" => Heard::Stopping(rest.to_owned()),
            "error" => Heard::Failed(rest.to_owned()),
            _ => return None,
        })
    }
}

/// The program that's listening. It stops at once if this is dropped.
pub struct Listener {
    input: ChildStdin,
}

impl Listener {
    /// Start listening. What's heard arrives as events with this `number`. Anything that the
    /// program complains about goes in the file `log`.
    pub fn start(program: Program, log: &Path, number: u64, events: Sender<Event>) -> io::Result<Listener> {
        let _ = log.parent().map(fs::create_dir_all);
        let mut child = Command::new(program.0)
            .args(program.1)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(log).map_or_else(|_| Stdio::null(), Stdio::from))
            .spawn()?;
        let gone = || io::Error::from(io::ErrorKind::BrokenPipe);
        let input = child.stdin.take().ok_or_else(gone)?;
        let output = child.stdout.take().ok_or_else(gone)?;
        // This sleeps until something has been said.
        thread::spawn(move || {
            for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
                if let Some(heard) = Heard::read(&String::from_utf8_lossy(&line)) {
                    let _ = events.send(Event::Heard(number, heard));
                }
            }
            let fine = child.wait().is_ok_and(|status| status.success());
            let _ = events.send(Event::Heard(number, Heard::Gone(fine)));
        });
        Ok(Listener { input })
    }

    /// Stop listening, but write down what has been said so far.
    pub fn stop(&mut self) {
        // If it has gone already, it has stopped.
        let _ = self.input.write_all(b"stop\n");
    }
}

/// The listening program and what to start it with, or what has to be installed first.
pub fn program(home: &Path) -> Result<Program, String> {
    let data = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty());
    let speech = data.map_or_else(|| home.join(".local/share"), PathBuf::from).join("nw/speech");
    if !speech.join("encoder.int8.onnx").is_file() {
        return Err("Listening needs its speech files. Type nw-get-speech in the shell (F12) to download them".into());
    }
    let beside = env::current_exe().ok().map(|nw| nw.with_file_name("nw-listen")).filter(|p| p.is_file());
    let name = beside.map_or("nw-listen".into(), |p| p.to_string_lossy().into_owned());
    Ok((name, vec![speech.to_string_lossy().into_owned()]))
}

/// Get a note ready for what will be heard. If the cursor is at the end, put it on a line of its
/// own, which will stay below everything that's heard.
pub fn get_ready(ed: &mut Editor) {
    if ed.text()[ed.cursor()..].trim().is_empty() {
        ed.move_to(usize::MAX, false);
        if ed.line_start(ed.cursor()) != ed.cursor() {
            ed.insert_str("\n\n");
        }
    }
}

/// Remembers what was written down last, to tell where the next words go.
#[derive(Default)]
pub struct Scribe {
    /// The last thing written, which the next one follows if it's still there.
    last: String,
    /// How long the paragraph is so far.
    length: usize,
    timed: Option<Instant>,
}

impl Scribe {
    /// Write down what was said, as a quote, so that it's easy to tell from everything else.
    /// Returns where it went.
    ///
    /// It goes above the last line if that's empty or being typed on. That way the cursor can
    /// stay at the bottom, and notes end up next to what was being said at the time.
    pub fn write(&mut self, ed: &mut Editor, pause: f32, words: &str, time: &str) -> Range<usize> {
        let text = ed.text();
        let bottom = ed.line_start(text.len());
        let above = ed.cursor() >= bottom || text[bottom..].trim().is_empty();
        let paragraph_over = self.length >= LONG && self.last.ends_with(['.', '?', '!']);
        let follows = above
            && pause < NEW_PARAGRAPH
            && !paragraph_over
            && !self.last.is_empty()
            && text[..bottom].strip_suffix("\n\n").is_some_and(|before| before.ends_with(&self.last));
        let (at, new) = if follows {
            self.length += words.len();
            (bottom - 2, format!(" {words}"))
        } else {
            self.length = words.len();
            let at = if above { bottom } else { text.len() };
            let gap = match &text[..at] {
                before if before.is_empty() || before.ends_with("\n\n") => "",
                before if before.ends_with('\n') => "\n",
                _ => "\n\n",
            };
            let time = if self.timed.is_none_or(|t| t.elapsed() >= TIME_EVERY) {
                self.timed = Some(Instant::now());
                format!("{time} · ")
            } else {
                String::new()
            };
            (at, format!("{gap}> {time}{words}\n\n"))
        };
        ed.slip_in(at, &new);
        self.last = words.to_owned();
        at..at + new.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes in a note with the cursor at `|`, and gives it back the same way.
    fn write(scribe: &mut Scribe, note: &str, pause: f32, words: &str) -> String {
        let at = note.find('|').unwrap();
        let mut ed = Editor::new(note.replace('|', ""));
        ed.move_to(at, false);
        scribe.write(&mut ed, pause, words, "10:32");
        let mut text = ed.text().to_owned();
        text.insert(ed.cursor(), '|');
        text
    }

    #[test]
    fn reads_what_the_listener_says() {
        assert_eq!(Heard::read("ready"), Some(Heard::Ready));
        assert_eq!(Heard::read("text 1.5 It's  5 o'clock."), Some(Heard::Words(1.5, "It's  5 o'clock.".into())));
        assert_eq!(Heard::read("text 0.0 a\x1b[2Jb\r"), Some(Heard::Words(0.0, "a[2Jb".into())));
        assert_eq!(Heard::read("end Because"), Some(Heard::Stopping("Because".into())));
        assert_eq!(Heard::read("error No microphone found"), Some(Heard::Failed("No microphone found".into())));
        for junk in ["", "text", "text 1.0", "text 1.0  ", "text x y", "hello there"] {
            assert_eq!(Heard::read(junk), None, "{junk}");
        }
    }

    #[test]
    fn what_is_heard_goes_above_the_line_being_typed() {
        let mut s = Scribe::default();
        let note = write(&mut s, "# Cells\n\n|", 0.5, "Cells divide.");
        assert_eq!(note, "# Cells\n\n> 10:32 · Cells divide.\n\n|");
        let note = write(&mut s, &note, 0.6, "This is mitosis.");
        assert_eq!(note, "# Cells\n\n> 10:32 · Cells divide. This is mitosis.\n\n|");
        // Typing something doesn't get in its way, nor it in the way of typing.
        let note = write(&mut s, &note.replace('|', "test on Fri|"), 1.0, "Any questions?");
        assert_eq!(note, "# Cells\n\n> 10:32 · Cells divide. This is mitosis. Any questions?\n\ntest on Fri|");
        // Once that line is finished, what's heard next goes after it.
        let note = write(&mut s, &note.replace('|', "day\n|"), 0.6, "No? Good.");
        assert!(note.ends_with("Any questions?\n\ntest on Friday\n\n> No? Good.\n\n|"), "{note}");
        // A long pause starts a new paragraph.
        let note = write(&mut s, &note, 9.0, "Next.");
        assert!(note.ends_with("> No? Good.\n\n> Next.\n\n|"), "{note}");
    }

    #[test]
    fn what_is_heard_goes_at_the_end_when_writing_elsewhere() {
        let mut s = Scribe::default();
        let note = write(&mut s, "one|\ntwo", 0.5, "Hello.");
        assert_eq!(note, "one|\ntwo\n\n> 10:32 · Hello.\n\n");
        let note = write(&mut s, &note, 0.5, "Again.");
        assert_eq!(note, "one|\ntwo\n\n> 10:32 · Hello. Again.\n\n");
        // Changing what was heard is fine. What comes next just starts a new paragraph.
        let note = write(&mut s, &note.replace("Again", "Again, sorry").replace("sorry.", "sorry"), 0.5, "So.");
        assert_eq!(note, "one|\ntwo\n\n> 10:32 · Hello. Again, sorry\n\n> So.\n\n");
        assert_eq!(write(&mut Scribe::default(), "|", 0.5, "Hi."), "> 10:32 · Hi.\n\n|");
        assert_eq!(write(&mut Scribe::default(), "|\ntwo\n", 0.5, "Hi."), "|\ntwo\n\n> 10:32 · Hi.\n\n");
    }

    #[test]
    fn long_paragraphs_end_with_a_sentence() {
        let (mut s, mut note) = (Scribe::default(), "|".to_owned());
        for _ in 0..40 {
            note = write(&mut s, &note, 0.5, "This is a sentence that goes on for a bit,");
            note = write(&mut s, &note, 0.5, "and then it ends.");
        }
        let paragraphs: Vec<&str> = note.trim_end_matches(['\n', '|']).split("\n\n").collect();
        assert!(paragraphs.len() == 4 && paragraphs.iter().all(|p| p.starts_with("> ") && p.ends_with("ends.")));
        assert_eq!(note.matches("10:32").count(), 1);
    }

    #[test]
    fn starting_gives_the_cursor_its_own_line() {
        for (note, at, ready, cursor) in [
            ("", 0, "", 0),
            ("one", 3, "one\n\n", 5),
            ("one\n", 3, "one\n", 4),
            ("one\n", 4, "one\n", 4),
            ("one\ntwo", 3, "one\ntwo", 3),
        ] {
            let mut ed = Editor::new(note.into());
            ed.move_to(at, false);
            get_ready(&mut ed);
            assert_eq!((ed.text(), ed.cursor()), (ready, cursor), "{note:?}");
        }
    }
}
