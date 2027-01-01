//! What nw is doing at any moment, and how keys change it.

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use chrono::{Local, Timelike};
use alacritty_terminal::event::Event as Told;
use ratatui::crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;

use crate::console::Console;
use crate::editor::{Editor, LineKind, find_all};
use crate::calc::{self, Answer, Calc};
use crate::eggs;
use crate::hear::{self, Heard, Listener, Scribe};
use crate::known;
use crate::letters;
use crate::library::{Corpus, Library, Note, fuzzy, split_date};
use crate::md;
use crate::script::{self, Kept, Script};
use crate::settings::{self, DIGITS, Settings};
use crate::shell::{Program, Shell};
use crate::store::{Document, write_atomic};
use crate::system::Battery;
use crate::theme::{THEMES, Theme};
use crate::view::View;
use crate::{portal, sync, system, ui, usb};

/// Save this long after typing stops.
const SAVE_AFTER: Duration = Duration::from_secs(2);
/// Save at least this often while typing continues, and wait this long after a failure.
const SAVE_EVERY: Duration = Duration::from_secs(30);
/// Work out what's being typed this long after typing stops.
const GLANCE_AFTER: Duration = Duration::from_millis(400);
/// See whether something in the shell changed the open note this long after it prints anything.
const LOOK_AFTER: Duration = Duration::from_secs(1);
const MAX_HITS: usize = 200;
/// How many recent notes the home screen lists.
const RECENT: usize = 5;

pub enum Event {
    Term(TermEvent),
    /// Background work finished, with something to say.
    Job(Result<String, String>),
    /// What the line being typed comes to, if anything.
    Glance(Option<Answer>),
    /// Something from the listener with this number.
    Heard(u64, Heard),
    /// Something happened in the shell.
    Shell(Told),
    /// The system asked us to stop.
    Stop,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    NewNote,
    OpenNote,
    SearchAll,
    Find,
    Sidebar,
    HideSidebar,
    Shell,
    WholeShell,
    HideShell,
    TextOnly,
    Heading,
    Bold,
    Italic,
    Bullets,
    Numbers,
    Checkbox,
    Quote,
    Superscript,
    Subscript,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Mark,
    Calculator,
    Digits,
    Order,
    GreyAnswers,
    Theme,
    Folder,
    Save,
    Listen,
    Rename,
    Move,
    NewClass,
    Trash,
    Sync,
    Usb,
    Smaller,
    Bigger,
    Dimmer,
    Brighter,
    Wifi,
    Agree,
    Sleep,
    PowerOff,
    Menu,
    Home,
    Quit,
}

type MenuItem = (Command, &'static str, &'static str);

/// The menus along the top. Each line is what it does, its name, and its key.
pub const MENUS: &[(&str, &[MenuItem])] = &[
    ("Note", &[
        (Command::NewNote, "New note", "Ctrl+N"),
        (Command::OpenNote, "Open a note", "Ctrl+O"),
        (Command::SearchAll, "Search all notes", "Ctrl+G"),
        (Command::Save, "Save now", "Ctrl+S"),
        (Command::Listen, "Write down what's said, or stop", "Ctrl+L"),
        (Command::Rename, "Rename", "Ctrl+R"),
        (Command::Move, "Move to another class", ""),
        (Command::Trash, "Move to the trash", ""),
        (Command::NewClass, "New class", ""),
        (Command::Folder, "Change the notes folder", ""),
        (Command::Home, "Home screen", "F2"),
        (Command::Quit, "Quit", "Ctrl+Q"),
    ]),
    ("Edit", &[
        (Command::Undo, "Undo", "Ctrl+Z"),
        (Command::Redo, "Redo", "Ctrl+Y"),
        (Command::Mark, "Start selecting text", "Ctrl+Space"),
        (Command::SelectAll, "Select everything", "Ctrl+A"),
        (Command::Copy, "Copy", "Ctrl+C"),
        (Command::Cut, "Cut", "Ctrl+X"),
        (Command::Paste, "Paste", "Ctrl+V"),
        (Command::Find, "Find in this note", "Ctrl+F"),
        (Command::Calculator, "Calculator", "Ctrl+K"),
        (Command::Digits, "Digits in answers", ""),
        (Command::Order, "Order of operations", ""),
        (Command::GreyAnswers, "Grey answers on or off", ""),
    ]),
    ("Format", &[
        (Command::Heading, "Heading (repeat for smaller)", ""),
        (Command::Bold, "Bold", ""),
        (Command::Italic, "Italic", ""),
        (Command::Superscript, "Superscript: x², or type x^2", "Ctrl+U"),
        (Command::Subscript, "Subscript: H₂O, or type H_2O", "Ctrl+D"),
        (Command::Bullets, "Bullet list", ""),
        (Command::Numbers, "Numbered list", ""),
        (Command::Checkbox, "Add or tick a checkbox", "Ctrl+T"),
        (Command::Quote, "Quote", ""),
    ]),
    ("View", &[
        (Command::Sidebar, "Go to the sidebar", "Ctrl+B"),
        (Command::HideSidebar, "Hide the sidebar", ""),
        (Command::TextOnly, "Hide everything but the text", "Ctrl+E"),
        (Command::Theme, "Colours", ""),
        (Command::Bigger, "Bigger text", "F4"),
        (Command::Smaller, "Smaller text", "F3"),
        (Command::Shell, "Go to the shell", "F12"),
        (Command::WholeShell, "Shell on the whole screen or not", "F11"),
        (Command::HideShell, "Hide the shell", ""),
    ]),
    ("Backup", &[
        (Command::Usb, "Copy notes to a USB stick", "F9"),
        (Command::Sync, "Sync with GitHub", "F6"),
    ]),
    ("Laptop", &[
        (Command::Brighter, "Brighter screen", "F8"),
        (Command::Dimmer, "Dimmer screen", "F7"),
        (Command::Wifi, "Turn Wi-Fi on or off", "F5"),
        (Command::Agree, "Agree to the Wi-Fi's terms", "F10"),
        (Command::Sleep, "Sleep", ""),
        (Command::PowerOff, "Shut down", ""),
    ]),
];

/// What a class is being chosen for.
#[derive(Clone)]
pub enum Purpose {
    NewNote,
    Move(PathBuf),
}

#[derive(Clone)]
pub enum Pick {
    Open(PathBuf, Option<Range<usize>>),
    Run(Command),
    CopyTo(usb::Stick),
    Theme(usize),
    Digits(usize),
    /// Whether to follow PEMDAS.
    Order(bool),
    /// Use this class, which may not exist yet. Empty means none.
    Class(Purpose, String),
    /// Ask what to call a new class first.
    NameClass(Purpose),
}

pub struct Item {
    pub label: String,
    pub detail: String,
    /// The part of `detail` to highlight.
    pub mark: Range<usize>,
    pick: Pick,
}

impl Item {
    fn new(label: impl Into<String>, detail: impl Into<String>, pick: Pick) -> Item {
        Item { label: label.into(), detail: detail.into(), mark: 0..0, pick }
    }

    fn note(note: &Note) -> Item {
        let (name, date) = split_date(&note.title);
        let detail = [note.class.as_str(), &date].into_iter().filter(|s| !s.is_empty());
        Item::new(name, detail.collect::<Vec<_>>().join(" · "), Pick::Open(note.path.clone(), None))
    }
}

pub enum Source {
    Notes,
    Contents(Corpus),
    Sticks(Vec<usb::Stick>),
    /// The colours, with the ones to go back to.
    Themes(usize),
    Digits,
    Order,
    /// The classes, starting on the one named.
    Classes(Purpose, String),
}

/// A list to choose from, narrowed by typing.
pub struct Picker {
    source: Source,
    pub title: &'static str,
    pub query: String,
    pub items: Vec<Item>,
    pub selected: usize,
}

pub enum Question {
    NewNote(String),
    Rename(PathBuf),
    /// A new class, and what to do with it once it has a name.
    NewClass(Option<Purpose>),
    Trash(PathBuf),
    RemoveClass(String),
    PowerOff,
    /// Quit even though something is running in the shell.
    Quit,
    /// Where to keep notes from now on.
    Folder,
    /// A sum, and its answer once worked out.
    Calculator(Option<Answer>),
}

pub struct Ask {
    question: Question,
    pub title: String,
    /// What to type, or what is being asked.
    pub text: String,
    /// What Enter does.
    pub action: &'static str,
    pub input: String,
}

impl Ask {
    /// Whether it wants an answer typed in, rather than just Enter or Esc.
    pub fn typed(&self) -> bool {
        use Question::*;
        matches!(self.question, NewNote(_) | Rename(_) | NewClass(_) | Calculator(_) | Folder)
    }

    /// For the calculator, the answer if there is one yet.
    pub fn calculator(&self) -> Option<Option<&Answer>> {
        match &self.question {
            Question::Calculator(answer) => Some(answer.as_ref()),
            _ => None,
        }
    }

    /// A note without a title is just called by its date.
    pub fn may_be_empty(&self) -> bool {
        matches!(self.question, Question::NewNote(_))
    }
}

/// Which menu is open, and which line of it is highlighted.
pub struct Menu {
    pub menu: usize,
    pub item: usize,
}

pub struct Find {
    pub query: String,
    /// Where the cursor was, so that typing more letters searches from there again.
    from: usize,
    pub hits: Vec<Range<usize>>,
    pub at: usize,
}

pub enum Popup {
    Menu(Menu),
    Pick(Picker),
    Ask(Ask),
    Find(Find),
}

#[derive(Clone, PartialEq, Debug)]
pub enum SideRow {
    /// Starts a new note.
    New,
    Class(String),
    /// Index into the library's notes.
    Note(usize),
}

/// The answer to a sum just typed in the note, or something else to offer.
struct Sum {
    /// The revision and cursor position it belongs to.
    at: (u64, usize),
    /// None for something silly, which is only shown in the note.
    answer: Option<Answer>,
    /// Whether it was asked for with "=".
    asked: bool,
    /// What Tab puts in the note, with a space first if there was one before the "=".
    text: String,
    /// Whether a space has been typed in front of it since.
    spaced: bool,
}

impl Sum {
    /// What to add at the cursor, which there may be a space in front of already.
    fn to_add(&self) -> &str {
        if self.spaced { self.text.strip_prefix(' ').unwrap_or(&self.text) } else { &self.text }
    }
}

/// Writing down what's being said.
struct Hearing {
    listener: Listener,
    number: u64,
    /// The note it goes in, which doesn't have to be the open one.
    note: PathBuf,
    scribe: Scribe,
    ready: bool,
    /// It's only working out the last of what was said.
    stopping: bool,
    /// What to say once it's over.
    outcome: Option<Message>,
    /// What to do once it's over.
    then: Option<Then>,
}

/// Something that waits for the last of what was heard.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Then {
    Quit,
    PowerOff,
    Sleep,
}

pub struct Message {
    pub text: String,
    pub error: bool,
}

pub struct App {
    pub theme: Theme,
    pub library: Library,
    pub ed: Editor,
    pub view: View,
    pub doc: Document,
    /// Showing the home screen rather than a note.
    pub home: bool,
    pub home_at: usize,
    pub popup: Option<Popup>,
    pub script: Option<Script>,
    /// The revision of the text when `script` was turned on.
    script_from: u64,
    pub sidebar: bool,
    pub side_focus: bool,
    pub side_at: usize,
    pub open_classes: HashSet<String>,
    pub text_only: bool,
    pub shell: Option<Shell>,
    pub shell_shown: bool,
    /// Keys go to the shell.
    pub shell_focus: bool,
    /// The shell gets the whole screen while it's in use, instead of part of it all the time.
    pub shell_whole: bool,
    /// What the program in the shell calls itself.
    pub shell_title: String,
    /// What to run instead of the user's own shell.
    program: Option<Program>,
    /// When to see whether something in the shell changed the open note.
    look_at: Option<Instant>,
    hearing: Option<Hearing>,
    /// How many times it has listened.
    heard: u64,
    /// What to listen with instead of nw-listen.
    ear: Option<Program>,
    /// How big the screen was when it was last drawn.
    pub screen: Rect,
    pub message: Option<Message>,
    sum: Option<Sum>,
    /// When to work out what's being typed.
    glance_at: Option<Instant>,
    /// The revision and cursor position being worked on.
    glancing: Option<(u64, usize)>,
    pub settings: Settings,
    /// Draw everything again, because the console's colours changed.
    pub repaint: bool,
    /// Jump the screen to the cursor instead of scrolling just enough.
    pub center: bool,
    pub done: bool,
    /// Whether to end by pretending to crash. Everything is saved by then.
    pub crashed: bool,
    /// Rows a page up or down should move by.
    pub page: usize,
    console: Option<Console>,
    font: Option<u32>,
    saved_revision: Option<u64>,
    first_change: Option<Instant>,
    last_change: Instant,
    retry_save: Option<Instant>,
    quit_anyway: bool,
    busy: bool,
    cursors: HashMap<PathBuf, usize>,
    words: Option<(u64, usize)>,
    /// Read once a minute, along with the minute it was read.
    battery: (u32, Option<Battery>),
    state_file: PathBuf,
    jobs: Sender<Event>,
}

/// What was open last time, as "key=value" lines.
#[derive(Default)]
pub struct State {
    pub last: Option<PathBuf>,
    cursor: usize,
    pub font: Option<u32>,
    sidebar: Option<bool>,
}

impl State {
    pub fn load(file: &Path) -> State {
        let mut state = State::default();
        for line in fs::read_to_string(file).unwrap_or_default().lines() {
            match line.split_once('=') {
                Some(("last", v)) => state.last = Some(v.into()),
                Some(("cursor", v)) => state.cursor = v.parse().unwrap_or(0),
                Some(("font", v)) => state.font = v.parse().ok(),
                Some(("sidebar", v)) => state.sidebar = Some(v == "1"),
                _ => {}
            }
        }
        state
    }
}

/// A path as people write it, with ~ for the home folder.
pub fn place(path: &Path) -> String {
    match env::home_dir().and_then(|home| Some(path.strip_prefix(home).ok()?.to_owned())) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn cant_work_out(problem: &str) -> String {
    if problem == "Division by zero" {
        let now = Local::now().timestamp_micros() as u64;
        return format!("{} can't divide by zero", known::garble(now));
    }
    format!("Can't work that out: {problem}")
}

fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

impl App {
    /// Open `file`. Without one, start at the home screen, with the last note or a new one
    /// for today behind it.
    pub fn new(
        root: PathBuf,
        file: Option<PathBuf>,
        state_file: PathBuf,
        settings: Settings,
        jobs: Sender<Event>,
        console: Option<Console>,
    ) -> Result<App, String> {
        let state = State::load(&state_file);
        let library = Library::open(root);
        let last = state.last.filter(|p| p.is_file());
        let cursor = if file.is_none() && last.is_some() { state.cursor } else { 0 };
        let home = file.is_none();
        let path = file
            .or(last)
            .unwrap_or_else(|| library.new_note("", "", &today()).0);
        let (doc, text) = Document::open(&path)
            .map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
        let mut ed = Editor::new(text);
        ed.move_to(cursor, false);
        let (class, _) = library.name_of(&path);
        Ok(App {
            theme: Theme { console: console.is_some(), at: settings.theme },
            open_classes: HashSet::from([class]),
            library,
            saved_revision: Some(ed.revision()),
            ed,
            view: View::new(console.as_ref().is_some_and(Console::own_font)),
            doc,
            home,
            home_at: 0,
            popup: None,
            script: None,
            script_from: 0,
            sidebar: state.sidebar.unwrap_or(true),
            side_focus: false,
            side_at: 0,
            text_only: false,
            shell: None,
            shell_shown: false,
            shell_focus: false,
            shell_whole: false,
            shell_title: String::new(),
            program: None,
            look_at: None,
            hearing: None,
            heard: 0,
            ear: None,
            screen: Rect::default(),
            message: None,
            center: true,
            done: false,
            page: 20,
            console,
            font: state.font,
            sum: None,
            glance_at: None,
            glancing: None,
            settings,
            repaint: false,
            first_change: None,
            last_change: Instant::now(),
            retry_save: None,
            quit_anyway: false,
            crashed: false,
            busy: false,
            cursors: HashMap::new(),
            words: None,
            battery: (Local::now().minute(), system::battery(None)),
            state_file,
            jobs,
        })
    }

    // --- facts for drawing ---

    pub fn dirty(&self) -> bool {
        self.saved_revision != Some(self.ed.revision())
    }

    pub fn words(&mut self) -> usize {
        let rev = self.ed.revision();
        match self.words {
            Some((r, n)) if r == rev => n,
            _ => {
                let has_letter = |w: &&str| w.contains(char::is_alphanumeric);
                let n = self.ed.text().split_whitespace().filter(has_letter).count();
                self.words = Some((rev, n));
                n
            }
        }
    }

    /// The size of the note's file, once saved.
    pub fn size(&self) -> usize {
        self.doc.size(self.ed.text())
    }

    fn here(&self) -> (u64, usize) {
        (self.ed.revision(), self.ed.cursor())
    }

    /// Whether keys go to the note, unless something is open on top of it.
    pub fn writing(&self) -> bool {
        !self.home && !self.side_focus && !self.shell_focus
    }

    fn offered(&self) -> Option<&Sum> {
        self.sum.as_ref().filter(|s| s.at == self.here() && self.writing())
    }

    /// The answer to the sum before the cursor, if it was just typed.
    pub fn sum(&self) -> Option<&Answer> {
        self.offered()?.answer.as_ref()
    }

    /// Whether that sum ended in "=", rather than being worked out without asking.
    pub fn asked(&self) -> bool {
        self.offered().is_some_and(|s| s.asked)
    }

    /// What to show in grey after the cursor, which Tab puts in the note.
    pub fn grey(&self) -> Option<&str> {
        let rest = &self.ed.text()[self.ed.cursor()..];
        let clear = rest.lines().next().is_none_or(|rest| rest.trim().is_empty());
        self.offered().filter(|_| clear && self.settings.grey).map(Sum::to_add)
    }

    pub fn battery(&self) -> Option<&Battery> {
        self.battery.1.as_ref()
    }

    pub fn side_rows(&self) -> Vec<SideRow> {
        let mut rows = vec![SideRow::New];
        let loose = self.library.in_class("").next().map(|_| String::new());
        for class in self.library.classes.iter().cloned().chain(loose) {
            let open = self.open_classes.contains(&class);
            rows.push(SideRow::Class(class.clone()));
            if open {
                let notes = self.library.notes.iter().enumerate();
                rows.extend(notes.filter(|(_, n)| n.class == class).map(|(i, _)| SideRow::Note(i)));
            }
        }
        rows
    }

    /// The home screen's choices, each with the heading it goes under.
    pub fn home_items(&self) -> Vec<(&'static str, Item)> {
        let mut items = Vec::new();
        let doc = &self.doc.path;
        if !self.ed.text().is_empty() || doc.exists() {
            let (class, title) = self.library.name_of(doc);
            let name = split_date(&title).0;
            let detail = if class.is_empty() { name } else { format!("{class} / {name}") };
            items.push(("", Item::new("Keep writing", detail, Pick::Open(doc.clone(), None))));
        }
        items.push(("", Item::new("New note", "", Pick::Run(Command::NewNote))));
        if !self.library.notes.is_empty() {
            items.push(("", Item::new("Open a note", "", Pick::Run(Command::OpenNote))));
            items.push(("", Item::new("Search all notes", "", Pick::Run(Command::SearchAll))));
        }
        let recent = self.library.notes.iter().filter(|n| n.path != *doc).take(RECENT);
        items.extend(recent.map(|n| ("Recent notes", Item::note(n))));
        items.push(("", Item::new("Quit", "", Pick::Run(Command::Quit))));
        items
    }

    /// Where the note being named in `ask` would be kept.
    pub fn saves_as(&self, ask: &Ask) -> Option<String> {
        let path = match &ask.question {
            Question::NewNote(class) => self.library.new_note(class, &ask.input, &today()).0,
            Question::Rename(from) if !ask.input.trim().is_empty() => {
                self.library.path_for(&self.library.name_of(from).0, ask.input.trim())
            }
            Question::Folder => return None,
            _ => return None,
        };
        Some(place(&path))
    }

    // --- time ---

    fn save_due(&self) -> Option<Instant> {
        if !self.dirty() {
            return None;
        }
        let first = self.first_change.unwrap_or(self.last_change);
        let due = (self.last_change + SAVE_AFTER).min(first + SAVE_EVERY);
        Some(self.retry_save.map_or(due, |r| r.max(due)))
    }

    /// How long nw can sleep if no key is pressed. `None` means indefinitely.
    pub fn sleep_for(&self) -> Option<Duration> {
        let save = self.save_due().map(|d| d.saturating_duration_since(Instant::now()));
        let clock = (!self.text_only).then(|| {
            let now = Local::now();
            let ms = u64::from(now.second()) * 1000 + u64::from(now.timestamp_subsec_millis());
            Duration::from_millis(60_050 - ms.min(60_000))
        });
        let glance = self.glance_at.filter(|_| self.glancing.is_none()).map(|d| d.saturating_duration_since(Instant::now()));
        let look = self.look_at.map(|d| d.saturating_duration_since(Instant::now()));
        save.into_iter().chain(clock).chain(glance).chain(look).min()
    }

    pub fn tick(&mut self) {
        let minute = Local::now().minute();
        if minute != self.battery.0 && !self.text_only {
            self.battery = (minute, system::battery(self.battery.1.as_ref()));
        }
        if self.save_due().is_some_and(|d| d <= Instant::now()) {
            self.save();
        }
        if self.glancing.is_none() && self.glance_at.is_some_and(|d| d <= Instant::now()) {
            self.glance_at = None;
            self.glance();
        }
        if self.look_at.is_some_and(|d| d <= Instant::now()) {
            self.look_at = None;
            self.reload();
        }
    }

    // --- answers offered without asking ---

    /// Something was typed, so see what can be offered after it.
    fn offer(&mut self) {
        if !self.settings.grey || self.offered().is_some() {
            return;
        }
        self.sum = None;
        let Some((above, line)) = self.typing() else { return };
        if let Some(silly) = eggs::offer(line) {
            // ", down by a river" follows straight on.
            let space = if silly.starts_with(['\n', ',', '.', ' ']) { "" } else { " " };
            let text = format!("{space}{silly}");
            let spaced = line.ends_with(' ');
            self.sum = Some(Sum { at: self.here(), answer: None, asked: false, text, spaced });
        } else if calc::may_be_sum(line) && !md::in_code(self.ed.text(), above.len()) {
            self.glance_at = Some(Instant::now() + GLANCE_AFTER);
        }
    }

    /// The text above the cursor's line and the line itself, if the cursor is at its end.
    fn typing(&self) -> Option<(&str, &str)> {
        let (text, at) = (self.ed.text(), self.ed.cursor());
        let rest = &text[at..self.ed.line_end(at)];
        let start = self.ed.line_start(at);
        (rest.trim().is_empty() && self.ed.selection().is_none()).then(|| (&text[..start], &text[start..at]))
    }

    /// Work out what's being typed, on the side so that it never holds up typing.
    fn glance(&mut self) {
        let Some((above, line)) = self.typing().filter(|_| self.sum.is_none()) else { return };
        let (above, line) = (above.to_owned(), line.to_owned());
        let (calc, jobs) = (self.calc(), self.jobs.clone());
        self.glancing = Some(self.here());
        thread::spawn(move || {
            // Whatever goes wrong in there, nw has to hear that it's over.
            let answer = catch_unwind(AssertUnwindSafe(|| calc.glance(&line, &above))).ok().flatten();
            let _ = jobs.send(Event::Glance(answer));
        });
    }

    fn glanced(&mut self, answer: Option<Answer>) {
        let Some(at) = self.glancing.take().filter(|at| *at == self.here()) else { return };
        let Some(answer) = answer.filter(|_| self.sum.is_none() && self.settings.grey) else { return };
        let spaced = self.ed.text()[..at.1].ends_with(' ');
        let text = format!(" {}", answer.shown());
        self.sum = Some(Sum { at, answer: Some(answer), asked: false, text, spaced });
    }

    // --- saving and opening ---

    fn say(&mut self, text: impl Into<String>) {
        self.message = Some(Message { text: text.into(), error: false });
    }

    fn complain(&mut self, text: impl Into<String>) {
        self.message = Some(Message { text: text.into(), error: true });
    }

    /// Save if needed. Returns false, having said why, if it couldn't.
    pub fn save(&mut self) -> bool {
        if !self.dirty() {
            return true;
        }
        match self.doc.save(self.ed.text()) {
            Ok(kept) => {
                self.saved_revision = Some(self.ed.revision());
                self.first_change = None;
                self.retry_save = None;
                if !self.library.notes.iter().any(|n| n.path == self.doc.path) {
                    self.library.refresh();
                }
                if let Some(copy) = kept {
                    let name = copy.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.complain(format!("This note was also changed elsewhere. Kept that as “{name}”"));
                    self.library.refresh();
                }
                true
            }
            Err(e) => {
                self.retry_save = Some(Instant::now() + SAVE_EVERY);
                self.complain(format!("Couldn't save: {e}"));
                false
            }
        }
    }

    fn save_state(&self) {
        let mut out = format!(
            "last={}\ncursor={}\nsidebar={}\n",
            self.doc.path.display(),
            self.ed.cursor(),
            u8::from(self.sidebar)
        );
        if let Some(font) = self.font {
            out += &format!("font={font}\n");
        }
        // Losing this only means nw forgets which note was open.
        let _ = write_atomic(&self.state_file, out.as_bytes());
    }

    /// Where the "0/0 =" in front of the cursor is, if that's what was just typed.
    fn typed_zero_over_zero(&self) -> Option<Range<usize>> {
        let at = self.ed.cursor();
        let start = self.ed.line_start(at);
        let line = self.ed.text()[start..at].strip_suffix('=')?;
        let sum = calc::find(line).filter(|sum| known::zero_over_zero(sum))?;
        let before = line.trim_end().strip_suffix(sum)?;
        Some(start + before.len()..at)
    }

    /// Whether ending now would interrupt something.
    fn in_use(&self) -> bool {
        self.running().is_some() || self.hearing.is_some()
    }

    /// What 0/0 does: "crash", but only once the note is safely saved. It takes what was
    /// `typed` with it, and leaves everything around that alone.
    fn crash(&mut self, typed: Option<Range<usize>>) {
        let erase = typed.is_some();
        if let Some(typed) = typed {
            self.ed.select(typed);
            self.ed.delete();
        }
        if self.save() {
            self.save_state();
            self.crashed = true;
            self.done = true;
        } else if erase {
            self.ed.undo();
        }
    }

    /// Switch to another note, saving this one first.
    fn open(&mut self, path: &Path, select: Option<Range<usize>>) -> bool {
        if path == self.doc.path {
            self.show(select);
            return true;
        }
        if !self.save() {
            return false;
        }
        let (doc, text) = match Document::open(path) {
            Ok(opened) => opened,
            Err(e) => {
                self.complain(format!("Couldn't open that note: {e}"));
                return false;
            }
        };
        self.cursors.insert(self.doc.path.clone(), self.ed.cursor());
        let clipboard = std::mem::take(&mut self.ed.clipboard);
        self.ed = Editor::new(text);
        self.ed.clipboard = clipboard;
        self.ed.move_to(self.cursors.get(path).copied().unwrap_or(0), false);
        self.doc = doc;
        self.saved_revision = Some(self.ed.revision());
        self.first_change = None;
        self.script = None;
        self.words = None;
        self.view.restart();
        self.open_classes.insert(self.library.name_of(path).0);
        self.show(select);
        self.save_state();
        true
    }

    fn show(&mut self, select: Option<Range<usize>>) {
        self.home = false;
        self.side_focus = false;
        self.center = true;
        if let Some(range) = select {
            self.ed.move_to(range.end, false);
        }
    }

    fn new_note(&mut self, class: &str, typed: &str) {
        // Saving first means the new note can't be given this one's name.
        if !self.save() {
            return;
        }
        let (path, text) = self.library.new_note(class, typed, &today());
        if self.open(&path, None) && !text.is_empty() {
            self.ed = Editor::new(text);
            self.ed.move_to(usize::MAX, false);
            // The title is worth keeping even if nothing else gets typed.
            self.saved_revision = None;
            self.save();
        }
    }

    /// The class to put a new note in.
    fn current_class(&self) -> String {
        if self.side_focus {
            match self.side_rows().get(self.side_at) {
                Some(SideRow::Class(c)) => return c.clone(),
                Some(SideRow::Note(i)) => return self.library.notes[*i].class.clone(),
                Some(SideRow::New) | None => {}
            }
        }
        self.library.name_of(&self.doc.path).0
    }

    /// The note to rename, move or trash: the one highlighted in the sidebar, or the open one.
    fn target(&self) -> PathBuf {
        match self.side_rows().get(self.side_at) {
            Some(SideRow::Note(i)) if self.side_focus => self.library.notes[*i].path.clone(),
            _ => self.doc.path.clone(),
        }
    }

    /// Files opened from elsewhere by name aren't nw's to move around.
    fn is_ours(&mut self, path: &Path) -> bool {
        let ours = path.starts_with(&self.library.root);
        if !ours {
            self.complain("This file isn't in your notes folder, so nw won't move or rename it");
        }
        ours
    }

    /// Save everything and get ready to exit.
    fn quit(&mut self) {
        if self.save() || self.quit_anyway {
            match self.running() {
                Some(name) => {
                    let text = format!("“{name}” is still running in the shell. Quit anyway?");
                    self.ask(Question::Quit, "Quit", text, "Quit");
                }
                None => self.leave(Then::Quit),
            }
        } else {
            self.warn_before_quitting();
        }
    }

    fn warn_before_quitting(&mut self) {
        self.quit_anyway = true;
        if let Some(m) = &mut self.message {
            m.text += ". Press Ctrl+Q again to quit without saving";
        }
    }

    /// Save and go, once everything that has been said is written down. Asking twice doesn't wait.
    fn leave(&mut self, then: Then) {
        if let Some(hearing) = &mut self.hearing
            && hearing.then != Some(then)
        {
            hearing.then = Some(then);
            hearing.stopping = true;
            hearing.listener.stop();
            self.say("Writing down the last of what was said first. Do that again to not wait");
            return;
        }
        self.hearing = None;
        if !self.save() && !(then == Then::Quit && self.quit_anyway) {
            if then == Then::Quit {
                self.warn_before_quitting();
            }
            return;
        }
        let problem = match then {
            Then::Quit => {
                self.save_state();
                self.done = true;
                return;
            }
            Then::PowerOff => {
                self.save_state();
                system::power_off().err().map(|e| format!("Couldn't shut down: {e}"))
            }
            Then::Sleep => system::suspend().err().map(|e| format!("Couldn't sleep: {e}")),
        };
        if let Some(problem) = problem {
            self.complain(problem);
        }
    }

    // --- listening ---

    /// What to show while it's listening, and whether it can be relied on yet.
    pub fn listening(&self) -> Option<(&'static str, bool)> {
        self.hearing.as_ref().map(|h| match h {
            Hearing { stopping: true, .. } => ("• Finishing", false),
            Hearing { ready: false, .. } => ("• Loading", false),
            _ if h.note != self.doc.path => ("• Listening for another note", true),
            _ => ("• Listening", true),
        })
    }

    /// Start writing down what's said, or stop. Asking again while it's stopping doesn't wait.
    fn listen(&mut self) {
        if let Some(mut hearing) = self.hearing.take() {
            if !hearing.stopping {
                hearing.stopping = true;
                hearing.listener.stop();
                self.say("The microphone is off. Writing down the last of what was said…");
                self.hearing = Some(hearing);
            } else if let Some(then) = hearing.then {
                self.leave(then);
            } else {
                self.say("Stopped listening");
            }
            return;
        }
        let program = self.ear.clone().map_or_else(|| hear::program(&self.settings.home), Ok);
        let program = match program {
            Ok(program) => program,
            Err(problem) => return self.complain(problem),
        };
        self.heard += 1;
        match Listener::start(program, &self.ear_log(), self.heard, self.jobs.clone()) {
            Ok(listener) => {
                self.sum = None;
                hear::get_ready(&mut self.ed);
                self.hearing = Some(Hearing {
                    listener,
                    number: self.heard,
                    note: self.doc.path.clone(),
                    scribe: Scribe::default(),
                    ready: false,
                    stopping: false,
                    outcome: None,
                    then: None,
                });
                self.say("Listening. Words appear after a few seconds, and Ctrl+L stops");
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.complain("Couldn't start listening: nw-listen isn't installed");
            }
            Err(e) => self.complain(format!("Couldn't start listening: {e}")),
        }
    }

    /// Where the listener's own complaints go.
    fn ear_log(&self) -> PathBuf {
        self.state_file.with_file_name("listening.txt")
    }

    fn heard(&mut self, number: u64, heard: Heard) {
        // Anything else is from one that was told to go at once.
        let Some(hearing) = self.hearing.as_mut().filter(|h| h.number == number) else { return };
        match heard {
            Heard::Ready => hearing.ready = true,
            Heard::Words(pause, words) => self.write_down(pause, &words),
            Heard::Stopping(text) => {
                hearing.stopping = true;
                hearing.outcome = Some(Message { text, error: false });
            }
            Heard::Failed(text) => hearing.outcome = Some(Message { text, error: true }),
            Heard::Gone(fine) => {
                let (outcome, then) = (hearing.outcome.take(), hearing.then);
                self.hearing = None;
                self.message = Some(outcome.unwrap_or_else(|| match fine {
                    true => Message { text: "Stopped listening".into(), error: false },
                    false => {
                        let text = format!("Listening stopped by mistake. {} may say why", place(&self.ear_log()));
                        Message { text, error: true }
                    }
                }));
                if let Some(then) = then {
                    self.leave(then);
                }
            }
        }
    }

    fn write_down(&mut self, pause: f32, words: &str) {
        let before = self.here();
        let Some(hearing) = &mut self.hearing else { return };
        let time = Local::now().format("%H:%M").to_string();
        if hearing.note != self.doc.path {
            let (note, cursors) = (&hearing.note, &mut self.cursors);
            let scribe = &mut hearing.scribe;
            let written = Document::open(note).and_then(|(mut doc, text)| {
                let mut ed = Editor::new(text);
                ed.move_to(cursors.get(note).copied().unwrap_or(0), false);
                scribe.write(&mut ed, pause, words, &time);
                cursors.insert(note.clone(), ed.cursor());
                doc.save(ed.text())
            });
            if let Err(e) = written {
                self.complain(format!("Couldn't write down what was said: {e}"));
            }
            return;
        }
        // Whatever is going on where the cursor is carries on.
        let put = hearing.scribe.write(&mut self.ed, pause, words, &time);
        let here = self.here();
        if let Some(sum) = self.sum.as_mut().filter(|s| s.at == before) {
            sum.at = here;
        }
        if self.glancing == Some(before) {
            self.glancing = Some(here);
        }
        if self.script_from == before.0 {
            self.script_from = here.0;
        }
        if let Some(Popup::Find(f)) = &mut self.popup {
            let hit = f.hits.get(f.at).map(|h| h.start);
            let after = |at: usize| if at >= put.start { at + put.len() } else { at };
            f.from = after(f.from);
            f.hits = find_all(self.ed.text(), &f.query);
            f.at = hit.and_then(|hit| f.hits.iter().position(|h| h.start >= after(hit))).unwrap_or(0);
        }
        self.changed();
    }

    // --- the shell ---

    /// The program running in the shell, if it isn't just waiting for a command.
    fn running(&self) -> Option<String> {
        self.shell.as_ref()?.busy()
    }

    fn go_to_shell(&mut self) {
        // What's run there may well read the note.
        self.save();
        self.script = None;
        self.text_only = false;
        self.side_focus = false;
        self.shell_shown = true;
        self.shell_focus = true;
        if self.shell.is_none() {
            let (columns, rows) = ui::shell_size(self);
            // The notes folder doesn't exist until there's a note in it.
            let root = &self.library.root;
            let folder = if root.is_dir() { root } else { &self.settings.home };
            match Shell::start(self.program.clone(), folder.clone(), columns, rows, self.jobs.clone()) {
                Ok(shell) => self.shell = Some(shell),
                Err(e) => {
                    self.hide_shell();
                    self.complain(format!("Couldn't start a shell: {e}"));
                }
            }
        }
    }

    /// Go back to the note or the home screen, which may have changed in the meantime.
    fn leave_shell(&mut self) {
        self.shell_focus = false;
        self.reload();
        self.library.refresh();
        self.side_at = self.side_at.min(self.side_rows().len().saturating_sub(1));
    }

    fn hide_shell(&mut self) {
        self.shell_shown = false;
        if self.shell_focus {
            self.leave_shell();
        }
    }

    fn told(&mut self, told: Told) {
        match told {
            Told::Exit => {
                self.shell = None;
                self.shell_title.clear();
                self.hide_shell();
            }
            Told::Title(title) => self.shell_title = title,
            Told::ResetTitle => self.shell_title.clear(),
            Told::ClipboardStore(_, text) => {
                self.ed.clipboard = text;
                self.say("Copied. Ctrl+V pastes it in a note");
            }
            Told::Wakeup => {
                self.look_at.get_or_insert_with(|| Instant::now() + LOOK_AFTER);
            }
            asked => {
                if let Some(shell) = &self.shell {
                    shell.answer(asked, self.theme);
                }
            }
        }
    }

    /// Nearly every key belongs to whatever is running in the shell.
    fn shell_key(&mut self, key: KeyEvent) {
        match (key.code, key.modifiers) {
            (KeyCode::F(12), KeyModifiers::NONE) => self.run(Command::Shell),
            (KeyCode::F(11), KeyModifiers::NONE) => self.run(Command::WholeShell),
            (code, held) => {
                let Some(shell) = &self.shell else { return };
                if code == KeyCode::Insert && held == KeyModifiers::SHIFT {
                    shell.paste(&self.ed.clipboard);
                } else {
                    shell.key(key);
                }
            }
        }
    }

    // --- events ---

    pub fn handle(&mut self, event: Event) {
        let writing = self.writing();
        match event {
            Event::Term(TermEvent::Key(key)) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Term(TermEvent::Paste(text)) => match &mut self.popup {
                None if self.shell_focus => {
                    if let Some(shell) = &self.shell {
                        shell.paste(&text);
                    }
                }
                None if writing => {
                    self.ed.insert_str(&text);
                    self.edited();
                }
                None | Some(Popup::Menu(_)) => {}
                Some(_) => {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        self.popup_key(KeyEvent::from(KeyCode::Char(c)));
                    }
                }
            },
            Event::Term(_) => {}
            Event::Job(result) => {
                self.busy = false;
                match result {
                    Ok(text) => self.say(text),
                    Err(text) => self.complain(text),
                }
                self.library.refresh();
                self.side_at = self.side_at.min(self.side_rows().len().saturating_sub(1));
                self.reload();
            }
            Event::Glance(answer) => self.glanced(answer),
            Event::Heard(number, heard) => self.heard(number, heard),
            Event::Shell(told) => self.told(told),
            Event::Stop => {
                self.save();
                self.save_state();
                self.done = true;
            }
        }
    }

    /// Pick up changes that syncing made to the open note. If there are unsaved edits,
    /// saving will notice instead, and keep both versions.
    fn reload(&mut self) {
        if !self.dirty()
            && let Ok(Some(text)) = self.doc.changed_on_disk()
        {
            self.ed.replace_all(&text);
            self.saved_revision = Some(self.ed.revision());
        }
    }

    fn edited(&mut self) {
        self.view.forget_column();
        self.changed();
    }

    /// The text isn't what it was, so it needs saving.
    fn changed(&mut self) {
        if self.dirty() {
            let now = Instant::now();
            self.last_change = now;
            self.first_change.get_or_insert(now);
        }
    }

    fn key(&mut self, key: KeyEvent) {
        self.message = None;
        // Tab puts the answer in, and a space or saving leaves it there to use. Anything else drops it.
        let saving = key.code == KeyCode::Char('s') && key.modifiers == KeyModifiers::CONTROL;
        if !saving {
            self.glance_at = None;
            if !matches!(key.code, KeyCode::Tab | KeyCode::Char(' ')) || !key.modifiers.is_empty() {
                self.sum = None;
            }
        }
        if key.code != KeyCode::Char('q') {
            self.quit_anyway = false;
        }
        if self.popup.is_some() {
            self.popup_key(key);
        } else if self.shell_focus {
            self.shell_key(key);
        } else if let Some(command) = shortcut(key) {
            self.run(command);
        } else if self.home {
            self.home_key(key);
        } else if self.side_focus {
            self.side_key(key);
        } else {
            self.text_key(key);
        }
    }

    fn text_key(&mut self, key: KeyEvent) {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let before = self.ed.revision();
        let at = self.ed.cursor();
        let vertical = |app: &mut App, by: isize| {
            app.script = None;
            let to = app.view.move_rows(&app.ed, by);
            app.ed.move_to(to, shift);
        };
        let goal = match key.code {
            KeyCode::Up if ctrl => Some(self.ed.block_up(at)),
            KeyCode::Down if ctrl => Some(self.ed.block_down(at)),
            KeyCode::Up => return vertical(self, -1),
            KeyCode::Down => return vertical(self, 1),
            KeyCode::PageUp => return vertical(self, -(self.page as isize)),
            KeyCode::PageDown => return vertical(self, self.page as isize),
            KeyCode::Left if ctrl || alt => Some(self.ed.word_left(at)),
            KeyCode::Right if ctrl || alt => Some(self.ed.word_right(at)),
            KeyCode::Char('b') if alt => Some(self.ed.word_left(at)),
            KeyCode::Char('f') if alt => Some(self.ed.word_right(at)),
            KeyCode::Char('<' | ',') if alt => Some(0),
            KeyCode::Char('>' | '.') if alt => Some(usize::MAX),
            KeyCode::Home if ctrl => Some(0),
            KeyCode::End if ctrl => Some(usize::MAX),
            KeyCode::Home => Some(self.view.row_start(&self.ed)),
            KeyCode::End => Some(self.view.row_end(&self.ed)),
            // Without Shift, an arrow first lands on the edge of what was selected.
            KeyCode::Left => match self.ed.selection() {
                Some(r) if !shift && !self.ed.marking() => Some(r.start),
                _ => Some(self.ed.prev(at)),
            },
            KeyCode::Right => match self.ed.selection() {
                Some(r) if !shift && !self.ed.marking() => Some(r.end),
                _ => Some(self.ed.next(at)),
            },
            _ => None,
        };
        if let Some(to) = goal {
            self.script = None;
            self.view.forget_column();
            self.ed.move_to(to, shift);
            return;
        }
        match key.code {
            KeyCode::Char('h' | 'w') if ctrl => self.ed.delete_word_left(),
            KeyCode::Backspace if ctrl || alt => self.ed.delete_word_left(),
            KeyCode::Backspace => match self.small_beside(true) {
                Some(small) => self.ed.erase_small(small, true),
                None => self.ed.backspace(),
            },
            KeyCode::Delete if ctrl || alt => self.ed.delete_word_right(),
            KeyCode::Char('d') if alt => self.ed.delete_word_right(),
            KeyCode::Delete => match self.small_beside(false) {
                Some(small) => self.ed.erase_small(small, false),
                None => self.ed.delete(),
            },
            KeyCode::Enter if self.ed.marking() => self.run(Command::Copy),
            KeyCode::Char('j') if ctrl => self.enter(),
            KeyCode::Enter => self.enter(),
            // The console sends Shift+Tab as Alt+Tab.
            KeyCode::BackTab => self.ed.outdent(),
            KeyCode::Tab if shift || alt => self.ed.outdent(),
            KeyCode::Tab => match self.offered().is_some().then(|| self.sum.take()).flatten() {
                Some(sum) => {
                    self.ed.clear_selection();
                    self.ed.insert_str(sum.to_add());
                }
                None => self.ed.indent(),
            },
            KeyCode::Esc if self.script.is_some() => self.script = None,
            KeyCode::Esc if self.ed.marking() => self.ed.clear_selection(),
            KeyCode::Esc => self.run(Command::Menu),
            KeyCode::Char(c) if !ctrl && !alt => {
                // "=" is always full size, so that sums still work in superscript.
                let first = before == self.script_from;
                let small = self.script.filter(|s| c != '=' && self.ed.type_small(c, *s, first));
                if small.is_none() {
                    // Anything else, like a space or the next element, ends it.
                    self.script = None;
                }
                let answered = c == ' ' && self.offered().is_some();
                match small {
                    Some(script) => self.check_small(script, c),
                    None => {
                        if let Some((script, c)) = self.ed.type_char(c) {
                            self.check_small(script, c);
                        }
                        if c == '=' {
                            // Only when it's typed: erasing back to it shouldn't do this again.
                            match self.typed_zero_over_zero() {
                                // A joke isn't worth stopping what someone is running or hearing.
                                Some(typed) if !self.in_use() => self.crash(Some(typed)),
                                _ => self.work_out_line(),
                            }
                        } else if answered && let Some(sum) = &mut self.sum {
                            sum.at = (self.ed.revision(), self.ed.cursor());
                            sum.spaced = true;
                        } else {
                            self.repeat_under_stress();
                        }
                    }
                }
            }
            _ => {}
        }
        if self.ed.revision() != before {
            // Erasing back to the "=" brings the answer back.
            let erased = matches!(key.code, KeyCode::Backspace | KeyCode::Char('h' | 'w')) && self.ed.cursor() < at;
            if erased && self.ed.text()[self.ed.cursor()..].lines().next().is_none_or(|rest| rest.trim().is_empty()) {
                self.work_out_line();
            }
            self.edited();
            if !matches!(key.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::Enter | KeyCode::Delete) {
                self.offer();
            }
        }
    }

    /// What's drawn small just before the cursor, or just after it.
    fn small_beside(&self, before: bool) -> Option<Kept> {
        let kept = self.view.small_beside(&self.ed, self.ed.cursor(), before);
        kept.filter(|_| self.ed.selection().is_none())
    }

    /// Say so if `c` was meant to be small and won't look it.
    fn check_small(&mut self, script: Script, c: char) {
        let name = script.name();
        if script.draw(c, true).is_none() {
            self.say(format!("There's no {name} {c}, so this stays as you typed it"));
        } else if script.draw(c, self.view.own_font).is_none() {
            self.say(format!("A {name} {c} only looks small on the text console"));
        }
    }

    /// King Crimson's "Indiscipline": "I repeat myself when under stress. I repeat myself when…"
    fn repeat_under_stress(&mut self) {
        let Some((_, line)) = self.typing() else { return };
        let words = letters::strip_marks(line).trim();
        if words.eq_ignore_ascii_case("I repeat myself when under stress") && line.ends_with(['s', 'S']) {
            self.ed.repeat_line();
        }
    }

    /// If the line up to the cursor ends in "=", work out the sum in front of it.
    fn work_out_line(&mut self) {
        let at = self.ed.cursor();
        let start = self.ed.line_start(at);
        let text = self.ed.text();
        let Some(line) = text[start..at].trim_end_matches(' ').strip_suffix('=') else { return };
        if line.ends_with(['=', '<', '>', '!']) {
            return;
        }
        match self.calc().finish(line, &text[..start]) {
            Some(Ok(answer)) => {
                let space = if line.ends_with(' ') { " " } else { "" };
                let text = format!("{space}{}", answer.alone());
                self.sum = Some(Sum { at: self.here(), answer: Some(answer), asked: true, text, spaced: false });
                self.sum.as_mut().unwrap().spaced = self.ed.text()[..at].ends_with(' ');
            }
            Some(Err(problem)) => self.say(cant_work_out(&problem)),
            None => {}
        }
    }

    fn calc(&self) -> Calc {
        Calc { folder: self.state_file.with_file_name("qalc"), rounding: self.settings.rounding(), pemdas: self.settings.pemdas, ..Calc::default() }
    }

    fn calculator_key(&mut self, mut ask: Ask, key: KeyEvent, changed: bool) {
        let Question::Calculator(answer) = &mut ask.question else { return };
        if changed {
            *answer = None;
        } else if key.code == KeyCode::Enter {
            if let Some(answer) = answer {
                self.script = None;
                self.ed.insert_str(&answer.after(&ask.input));
                return self.edited();
            }
            if known::zero_over_zero(&ask.input) && !self.in_use() {
                self.crash(None);
            }
            match self.calc().work_out(&ask.input, self.ed.text()) {
                Ok(worked) => *answer = Some(worked),
                Err(e) => self.complain(cant_work_out(&e)),
            }
        }
        ask.action = if answer.is_some() { "Add to note" } else { "Work it out" };
        self.popup = Some(Popup::Ask(ask));
    }

    fn enter(&mut self) {
        self.script = None;
        self.ed.enter();
    }

    fn home_key(&mut self, key: KeyEvent) {
        let items = self.home_items();
        let last = items.len() - 1;
        let at = self.home_at.min(last);
        self.home_at = match key.code {
            KeyCode::Up | KeyCode::BackTab => at.checked_sub(1).unwrap_or(last),
            KeyCode::Down | KeyCode::Tab => if at == last { 0 } else { at + 1 },
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::Enter => return self.choose(items[at].1.pick.clone()),
            KeyCode::Esc => return self.run(Command::Menu),
            _ => at,
        };
    }

    fn side_key(&mut self, key: KeyEvent) {
        let rows = self.side_rows();
        let row = rows.get(self.side_at).cloned();
        match key.code {
            KeyCode::Up => self.side_at = self.side_at.saturating_sub(1),
            KeyCode::Down => self.side_at = (self.side_at + 1).min(rows.len().saturating_sub(1)),
            KeyCode::Home => self.side_at = 0,
            KeyCode::End => self.side_at = rows.len().saturating_sub(1),
            KeyCode::Esc | KeyCode::Tab => self.side_focus = false,
            KeyCode::Enter | KeyCode::Right | KeyCode::Left => match row {
                Some(SideRow::Class(c)) => {
                    let open = self.open_classes.contains(&c);
                    if open && key.code != KeyCode::Right {
                        self.open_classes.remove(&c);
                    } else if !open && key.code != KeyCode::Left {
                        self.open_classes.insert(c);
                    }
                }
                Some(SideRow::Note(i)) if key.code == KeyCode::Left => {
                    let class = self.library.notes[i].class.clone();
                    self.side_at = rows.iter().position(|r| *r == SideRow::Class(class.clone())).unwrap_or(0);
                }
                Some(SideRow::Note(i)) => {
                    let path = self.library.notes[i].path.clone();
                    self.open(&path, None);
                }
                Some(SideRow::New) if key.code == KeyCode::Enter => self.run(Command::NewNote),
                Some(SideRow::New) | None => {}
            },
            KeyCode::Char('n') => self.run(Command::NewNote),
            KeyCode::Char('c') => self.run(Command::NewClass),
            KeyCode::Char('r') if matches!(row, Some(SideRow::Note(_))) => self.run(Command::Rename),
            KeyCode::Char('m') if matches!(row, Some(SideRow::Note(_))) => self.run(Command::Move),
            KeyCode::Char('d') | KeyCode::Delete => match row {
                Some(SideRow::Note(_)) => self.run(Command::Trash),
                Some(SideRow::Class(c)) if !c.is_empty() => {
                    if self.library.in_class(&c).next().is_some() {
                        self.complain(format!("“{c}” still has notes in it"));
                    } else {
                        let text = format!("Remove the empty class “{c}”?");
                        self.ask(Question::RemoveClass(c), "Remove a class", text, "Remove it");
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    // --- commands ---

    pub fn run(&mut self, command: Command) {
        let before = self.ed.revision();
        // Anything else works on the open note, so show it.
        self.home &= works_from_home(command) || command == Command::Listen && self.hearing.is_some();
        match command {
            Command::NewNote => {
                let class = self.current_class();
                self.pick(Source::Classes(Purpose::NewNote, class), "New note: which class is it for?");
            }
            Command::OpenNote => self.pick(Source::Notes, "Open a note"),
            Command::SearchAll => {
                self.save();
                self.library.refresh();
                let corpus = Corpus::load(&self.library);
                self.pick(Source::Contents(corpus), "Search all notes");
            }
            Command::Menu => {
                // With text selected, copying it is the likeliest thing to want.
                let wanted = if self.ed.selection().is_some() && !self.home { Command::Copy } else { Command::NewNote };
                let find = |(menu, (_, items)): (usize, &(&str, &[MenuItem]))| {
                    let item = items.iter().position(|i| i.0 == wanted)?;
                    Some(Menu { menu, item })
                };
                self.popup = MENUS.iter().enumerate().find_map(find).map(Popup::Menu);
            }
            Command::Home => {
                self.save();
                self.library.refresh();
                self.home = true;
                self.home_at = 0;
                self.side_focus = false;
                self.text_only = false;
            }
            Command::Find => {
                let query = match self.ed.selected_text() {
                    Some(s) if !s.contains('\n') => s.to_owned(),
                    _ => String::new(),
                };
                let from = self.ed.selection().map_or(self.ed.cursor(), |r| r.start);
                self.popup = Some(Popup::Find(Find { query, from, hits: Vec::new(), at: 0 }));
                self.update_find();
            }
            Command::Sidebar => {
                if self.side_focus {
                    self.side_focus = false;
                    self.sidebar = false;
                } else {
                    self.text_only = false;
                    self.sidebar = true;
                    self.side_focus = true;
                    self.library.refresh();
                    self.side_to_current();
                }
            }
            Command::HideSidebar => {
                self.sidebar = false;
                self.side_focus = false;
            }
            Command::Shell if self.shell_focus => self.leave_shell(),
            Command::Shell => self.go_to_shell(),
            Command::WholeShell => {
                self.shell_whole = !(self.shell_focus && self.shell_whole);
                if !self.shell_focus {
                    self.go_to_shell();
                }
            }
            Command::HideShell => {
                self.hide_shell();
                self.say(match self.shell {
                    Some(_) => "It carries on out of sight. F12 brings it back",
                    None => "There's no shell open. F12 starts one",
                });
            }
            Command::TextOnly => {
                self.text_only = !self.text_only;
                self.side_focus = false;
                if self.text_only {
                    self.say("Just your writing. Ctrl+E brings everything back, and Esc still opens the menus");
                }
            }
            Command::Heading => self.ed.toggle_line(LineKind::Heading),
            Command::Bold => self.ed.toggle_around("**"),
            Command::Italic => self.ed.toggle_around("*"),
            Command::Bullets => self.ed.toggle_line(LineKind::Bullet),
            Command::Numbers => self.ed.toggle_line(LineKind::Number),
            Command::Quote => self.ed.toggle_line(LineKind::Quote),
            Command::Checkbox => self.ed.toggle_checkbox(),
            Command::Superscript => self.toggle_script(Script::Super),
            Command::Subscript => self.toggle_script(Script::Sub),
            Command::Calculator => {
                self.side_focus = false;
                let selected = self.ed.selected_text().filter(|s| !s.trim().contains('\n'));
                let input = selected.unwrap_or_default().trim().to_owned();
                self.ask(Question::Calculator(None), "Calculator", "Sum", "Work it out");
                if let Some(Popup::Ask(ask)) = &mut self.popup {
                    ask.input = input;
                }
            }
            Command::Undo => {
                if !self.ed.undo() {
                    self.say("Nothing to undo");
                }
            }
            Command::Redo => {
                if !self.ed.redo() {
                    self.say("Nothing to redo");
                }
            }
            Command::Cut => self.ed.cut(),
            Command::Copy => {
                let what = if self.ed.selection().is_some() { "Copied" } else { "Copied this line" };
                self.ed.copy();
                self.say(format!("{what}. Ctrl+V pastes it"));
            }
            Command::Paste => self.ed.paste(),
            Command::SelectAll => self.ed.select_all(),
            Command::Mark => self.ed.toggle_mark(),
            Command::Listen => self.listen(),
            Command::Save => {
                if self.save() && self.message.is_none() {
                    self.say(match self.doc.path.exists() {
                        true => format!("Saved as {}", place(&self.doc.path)),
                        false => "Nothing to save yet".to_owned(),
                    });
                }
            }
            Command::Rename => {
                let path = self.target();
                if self.is_ours(&path) {
                    let title = self.library.name_of(&path).1;
                    self.ask(Question::Rename(path), "Rename", "Name", "Rename");
                    if let Some(Popup::Ask(ask)) = &mut self.popup {
                        ask.input = title;
                    }
                }
            }
            Command::Move => {
                let path = self.target();
                if self.is_ours(&path) {
                    let class = self.library.name_of(&path).0;
                    self.pick(Source::Classes(Purpose::Move(path), class), "Move to which class?");
                }
            }
            Command::NewClass => self.ask(Question::NewClass(None), "New class", "Name", "Create"),
            Command::Trash => {
                let path = self.target();
                if self.is_ours(&path) {
                    let text = format!("Move “{}” to the trash?", self.library.name_of(&path).1);
                    self.ask(Question::Trash(path), "Move to the trash", text, "Move it");
                }
            }
            Command::Sync => {
                if self.save() {
                    let root = self.library.root.clone();
                    let stamp = Local::now().format("%Y-%m-%d %H:%M").to_string();
                    self.start_job("Syncing with GitHub…", move || sync::sync(&root, &stamp));
                }
            }
            Command::Usb => self.start_usb(),
            Command::Smaller | Command::Bigger => match &mut self.console {
                Some(console) => {
                    let size = console.resize_font(command == Command::Bigger);
                    self.view.own_font = console.own_font();
                    self.font = Some(size);
                    self.say(format!("Text size {size}"));
                }
                None => self.complain("Use your terminal's own setting to change the text size here"),
            },
            Command::Theme => self.pick(Source::Themes(self.theme.at), "Colours"),
            Command::Digits => self.pick(Source::Digits, "Digits in answers"),
            Command::Order => self.pick(Source::Order, "Order of operations"),
            Command::GreyAnswers => {
                self.settings.grey = !self.settings.grey;
                self.sum = None;
                self.say(match self.settings.grey {
                    true => "Answers show up in grey as you type, and Tab puts one in the note",
                    false => "No more grey answers. Typing = after a sum still works it out",
                });
                self.keep_settings();
            }
            Command::Folder => {
                let now = place(&self.library.root);
                self.ask(Question::Folder, "Change the notes folder", "Folder", "Use it");
                if let Some(Popup::Ask(ask)) = &mut self.popup {
                    ask.input = now;
                }
            }
            Command::Dimmer | Command::Brighter => {
                match system::brightness(command == Command::Brighter) {
                    Ok(text) => self.say(text),
                    Err(e) => self.complain(e),
                }
            }
            Command::Wifi => self.start_job("Switching Wi-Fi…", system::toggle_wifi),
            Command::Agree => {
                let folder = self.state_file.parent().map(Path::to_path_buf).unwrap_or_default();
                self.start_job("Agreeing to the Wi-Fi's terms…", move || portal::agree(&folder));
            }
            Command::Sleep => self.leave(Then::Sleep),
            Command::PowerOff => {
                self.ask(Question::PowerOff, "Shut down", "Save and shut down the laptop?", "Shut down");
            }
            Command::Quit => self.quit(),
        }
        if self.ed.revision() != before {
            self.edited();
        }
    }

    fn keep_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.complain(format!("Couldn't keep that for next time: {e}"));
        }
    }

    fn use_theme(&mut self, theme: usize) {
        if theme != self.theme.at {
            self.theme.at = theme;
            if let Some(console) = &self.console {
                console.use_theme(theme);
                self.repaint = true;
            }
        }
    }

    /// Show the theme that's highlighted.
    fn try_theme(&mut self, p: &Picker) {
        if let Source::Themes(_) = p.source
            && let Some(Item { pick: Pick::Theme(theme), .. }) = p.items.get(p.selected)
        {
            self.use_theme(*theme);
        }
    }

    /// Keep notes in another folder from now on. The ones there are stay where they are.
    fn change_folder(&mut self, typed: &str) -> io::Result<()> {
        let folder = settings::typed_folder(typed, &self.settings.home).map_err(io::Error::other)?;
        if !self.save() {
            return Err(io::Error::other("this note couldn't be saved first"));
        }
        fs::create_dir_all(&folder)?;
        if folder != self.library.root {
            let library = Library::open(folder.clone());
            // Open something from there, so that the next note doesn't end up in the old folder.
            let next = library.notes.first().map_or_else(|| library.new_note("", "", &today()).0, |n| n.path.clone());
            let before = std::mem::replace(&mut self.library, library);
            if !self.open(&next, None) {
                self.library = before;
                return Ok(());
            }
            self.open_classes = HashSet::from([self.library.name_of(&next).0]);
            self.side_at = 0;
            self.run(Command::Home);
        }
        self.settings.notes = Some(folder);
        self.say(match env::var_os("NW_DIR").filter(|v| !v.is_empty()) {
            Some(_) => "Changed, but only until you quit: NW_DIR is set, and that goes first".to_owned(),
            None => format!("Notes are now kept in {}", place(&self.library.root)),
        });
        self.keep_settings();
        Ok(())
    }

    fn toggle_script(&mut self, script: Script) {
        if !self.ed.script_selection(script) {
            self.script = if self.script == Some(script) { None } else { Some(script) };
            self.script_from = self.ed.revision();
        } else if let Some(text) = self.ed.selected_text()
            && let Some(c) = script::kept(text)
                .into_iter()
                .flat_map(|k| text[k.letters].chars())
                .find(|c| script.draw(*c, self.view.own_font).is_none())
        {
            self.check_small(script, c);
        }
    }

    fn start_job(&mut self, doing: &str, work: impl FnOnce() -> Result<String, String> + Send + 'static) {
        if self.busy {
            self.complain("Still working on the last thing");
            return;
        }
        self.busy = true;
        self.say(doing);
        let jobs = self.jobs.clone();
        thread::spawn(move || {
            let _ = jobs.send(Event::Job(work()));
        });
    }

    fn start_usb(&mut self) {
        if !self.save() {
            return;
        }
        match usb::find() {
            Err(e) => self.complain(e),
            Ok(sticks) => match &sticks[..] {
                [] => self.complain("No USB stick found"),
                [stick] => self.copy_to(stick.clone()),
                _ => self.pick(Source::Sticks(sticks), "Copy notes to which stick?"),
            },
        }
    }

    fn copy_to(&mut self, stick: usb::Stick) {
        let root = self.library.root.clone();
        let doing = format!("Copying to {}…", stick.name);
        self.start_job(&doing, move || usb::copy_to(&stick, &root));
    }

    fn side_to_current(&mut self) {
        self.open_classes.insert(self.library.name_of(&self.doc.path).0);
        let is_current =
            |r: &SideRow| matches!(r, SideRow::Note(i) if self.library.notes[*i].path == self.doc.path);
        self.side_at = self.side_rows().iter().position(is_current).unwrap_or(0);
    }

    // --- questions ---

    fn ask(&mut self, question: Question, title: impl Into<String>, text: impl Into<String>, action: &'static str) {
        let (title, text) = (title.into(), text.into());
        self.popup = Some(Popup::Ask(Ask { question, title, text, action, input: String::new() }));
    }

    /// Give a note another class or title.
    fn relocate(&mut self, from: &Path, class: &str, title: &str) -> io::Result<()> {
        let current = from == self.doc.path;
        if current && !self.save() {
            return Ok(());
        }
        let to = self.library.rename(from, class, title)?;
        if let Some(cursor) = self.cursors.remove(from) {
            self.cursors.insert(to.clone(), cursor);
        }
        if let Some(hearing) = self.hearing.as_mut().filter(|h| h.note == from) {
            hearing.note = to.clone();
        }
        let (class, title) = self.library.name_of(&to);
        self.open_classes.insert(class.clone());
        self.library.refresh();
        if current {
            self.doc.path = to.clone();
            self.save_state();
        }
        // Keep the sidebar on the note it was on.
        let is_it = |r: &SideRow| matches!(r, SideRow::Note(i) if self.library.notes[*i].path == to);
        self.side_at = self.side_rows().iter().position(is_it).unwrap_or(0);
        let class = if class.is_empty() { "No class".to_owned() } else { class };
        self.say(format!("Now in {class}, called “{title}”"));
        Ok(())
    }

    fn answer(&mut self, ask: &Ask) -> io::Result<()> {
        match &ask.question {
            Question::NewNote(class) => self.new_note(class, &ask.input),
            Question::Rename(from) => {
                let class = self.library.name_of(from).0;
                self.relocate(from, &class, &ask.input)?;
            }
            Question::NewClass(Some(purpose)) if !ask.input.trim().is_empty() => {
                self.choose(Pick::Class(purpose.clone(), ask.input.trim().to_owned()));
            }
            Question::NewClass(_) => {
                let name = self.library.create_class(&ask.input)?;
                self.library.refresh();
                self.open_classes.insert(name.clone());
                let row = SideRow::Class(name);
                self.home = false;
                self.text_only = false;
                self.sidebar = true;
                self.side_focus = true;
                self.side_at = self.side_rows().iter().position(|r| *r == row).unwrap_or(0);
            }
            // It has its own keys.
            Question::Calculator(_) => {}
            Question::Folder => self.change_folder(&ask.input)?,
            Question::Trash(path) => {
                let current = *path == self.doc.path;
                if current && !self.save() {
                    return Ok(());
                }
                if path.exists() {
                    self.library.trash(path)?;
                }
                // Anything more that's said would bring it back.
                self.hearing.take_if(|h| h.note == *path);
                self.library.refresh();
                if current {
                    let class = self.library.name_of(path).0;
                    let next = self.library.in_class(&class).next().or(self.library.notes.first());
                    let next = match next {
                        Some(n) => n.path.clone(),
                        None => self.library.new_note(&class, "", &today()).0,
                    };
                    if next == *path {
                        // Trashed today's only note: start it again, empty.
                        self.doc.path = self.library.root.join(".none");
                    }
                    self.open(&next, None);
                }
                self.side_at = self.side_at.min(self.side_rows().len().saturating_sub(1));
                self.say("Moved to the trash (the .trash folder in your notes)");
            }
            Question::RemoveClass(class) => {
                self.library.remove_class(class)?;
                self.library.refresh();
                self.side_at = self.side_at.saturating_sub(1);
            }
            Question::Quit => self.leave(Then::Quit),
            Question::PowerOff => self.leave(Then::PowerOff),
        }
        Ok(())
    }

    // --- popups ---

    fn popup_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(mut popup) = self.popup.take() else { return };
        if let Popup::Menu(menu) = popup {
            return self.menu_key(menu, key);
        }
        if ctrl && key.code == KeyCode::Char('q') {
            return self.quit();
        }
        if key.code == KeyCode::Esc || (ctrl && key.code == KeyCode::Char('c')) {
            if let Popup::Pick(Picker { source: Source::Themes(before), .. }) = popup {
                self.use_theme(before);
            }
            return;
        }
        let input = match &mut popup {
            Popup::Pick(p) => Some(&mut p.query),
            Popup::Ask(a) if a.typed() => Some(&mut a.input),
            Popup::Ask(_) | Popup::Menu(_) => None,
            Popup::Find(f) => Some(&mut f.query),
        };
        let changed = input.is_some_and(|text| edit_line(text, key));
        match popup {
            Popup::Menu(_) => {}
            Popup::Ask(ask) if ask.calculator().is_some() => self.calculator_key(ask, key, changed),
            Popup::Ask(ask) => {
                if key.code == KeyCode::Enter {
                    let Err(e) = self.answer(&ask) else { return };
                    self.complain(format!("Couldn't do that: {e}"));
                }
                self.popup = Some(Popup::Ask(ask));
            }
            Popup::Pick(mut p) => {
                let last = p.items.len().saturating_sub(1);
                match key.code {
                    KeyCode::Enter => {
                        if let Some(item) = p.items.get(p.selected) {
                            return self.choose(item.pick.clone());
                        }
                    }
                    KeyCode::Up => p.selected = p.selected.checked_sub(1).unwrap_or(last),
                    KeyCode::Down | KeyCode::Tab => {
                        p.selected = if p.selected == last { 0 } else { p.selected + 1 }
                    }
                    KeyCode::PageUp => p.selected = p.selected.saturating_sub(10),
                    KeyCode::PageDown => p.selected = (p.selected + 10).min(last),
                    _ if changed => self.fill(&mut p),
                    _ => {}
                }
                self.try_theme(&p);
                self.popup = Some(Popup::Pick(p));
            }
            Popup::Find(mut f) => {
                let n = f.hits.len();
                let next = matches!(key.code, KeyCode::Enter | KeyCode::Down)
                    || (ctrl && key.code == KeyCode::Char('f'));
                if next && n > 0 {
                    f.at = (f.at + 1) % n;
                } else if key.code == KeyCode::Up && n > 0 {
                    f.at = (f.at + n - 1) % n;
                }
                self.popup = Some(Popup::Find(f));
                if changed {
                    self.update_find();
                } else {
                    self.go_to_hit();
                }
            }
        }
    }

    fn menu_key(&mut self, mut menu: Menu, key: KeyEvent) {
        let items = MENUS[menu.menu].1;
        let (last_menu, last) = (MENUS.len() - 1, items.len() - 1);
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Left | KeyCode::BackTab => {
                menu = Menu { menu: menu.menu.checked_sub(1).unwrap_or(last_menu), item: 0 };
            }
            KeyCode::Right | KeyCode::Tab => {
                menu = Menu { menu: if menu.menu == last_menu { 0 } else { menu.menu + 1 }, item: 0 };
            }
            KeyCode::Up => menu.item = menu.item.checked_sub(1).unwrap_or(last),
            KeyCode::Down => menu.item = if menu.item == last { 0 } else { menu.item + 1 },
            KeyCode::Home => menu.item = 0,
            KeyCode::End => menu.item = last,
            KeyCode::Enter => {
                let command = items[menu.item].0;
                self.run(command);
                // These usually take a few presses to get right.
                if !matches!(command, Command::Bigger | Command::Smaller | Command::Brighter | Command::Dimmer) {
                    return;
                }
            }
            _ => match shortcut(key) {
                Some(Command::Menu) => return,
                Some(command) => return self.run(command),
                None => {}
            },
        }
        self.popup = Some(Popup::Menu(menu));
    }

    fn update_find(&mut self) {
        if let Some(Popup::Find(f)) = &mut self.popup {
            f.hits = find_all(self.ed.text(), &f.query);
            f.at = f.hits.iter().position(|h| h.start >= f.from).unwrap_or(0);
        }
        self.go_to_hit();
    }

    fn go_to_hit(&mut self) {
        if let Some(Popup::Find(f)) = &self.popup
            && let Some(hit) = f.hits.get(f.at)
        {
            self.ed.clear_selection();
            self.ed.move_to(hit.end, false);
            self.view.forget_column();
        }
    }

    fn pick(&mut self, source: Source, title: &'static str) {
        if matches!(source, Source::Notes) {
            self.library.refresh();
        }
        let mut p = Picker { source, title, query: String::new(), items: Vec::new(), selected: 0 };
        self.fill(&mut p);
        self.popup = Some(Popup::Pick(p));
    }

    /// Fill in the choices that match what has been typed.
    fn fill(&self, p: &mut Picker) {
        p.selected = 0;
        let mut scored: Vec<(i32, Item)> = Vec::new();
        let mut add = |name: &str, item: Item| {
            if let Some(score) = fuzzy(&p.query, name) {
                // An empty query keeps the original order.
                scored.push((if p.query.is_empty() { 0 } else { score }, item));
            }
        };
        match &p.source {
            Source::Notes => {
                for note in &self.library.notes {
                    add(&note.full_name(), Item::note(note));
                }
            }
            Source::Sticks(sticks) => {
                for stick in sticks {
                    add(&stick.name, Item::new(&stick.name, "", Pick::CopyTo(stick.clone())));
                }
            }
            Source::Themes(_) => {
                for (i, theme) in THEMES.iter().enumerate() {
                    add(theme.name, Item::new(theme.name, "", Pick::Theme(i)));
                }
            }
            Source::Digits => {
                for (i, (name, _, rounding)) in DIGITS.iter().enumerate() {
                    let calc = Calc { rounding: *rounding, ..Calc::default() };
                    let example = match rounding {
                        Some(_) => calc.round("142.857142857142857142857142857142857"),
                        None => "142.8571429".to_owned(),
                    };
                    add(name, Item::new(*name, format!("1000/7 = {example}"), Pick::Digits(i)));
                }
            }
            Source::Order => {
                add("BEDMAS", Item::new("BEDMAS", "left to right: 8/2(2+2) = 16", Pick::Order(false)));
                add("PEMDAS", Item::new("PEMDAS", "2(2+2) first: 8/2(2+2) = 1", Pick::Order(true)));
            }
            Source::Classes(purpose, _) => {
                for class in &self.library.classes {
                    let count = match self.library.in_class(class).count() {
                        1 => "1 note".to_owned(),
                        n => format!("{n} notes"),
                    };
                    add(class, Item::new(class, count, Pick::Class(purpose.clone(), class.clone())));
                }
                add("No class", Item::new("No class", "", Pick::Class(purpose.clone(), String::new())));
            }
            Source::Contents(corpus) => {
                // One letter would match nearly every line.
                if p.query.trim().chars().count() < 2 {
                    p.items.clear();
                    return;
                }
                p.items = corpus
                    .search(p.query.trim(), MAX_HITS)
                    .into_iter()
                    .map(|hit| Item {
                        label: hit.name,
                        detail: hit.line,
                        mark: hit.at,
                        pick: Pick::Open(hit.path, Some(hit.range)),
                    })
                    .collect();
                return;
            }
        }
        scored.sort_by_key(|(score, _)| -score);
        p.items = scored.into_iter().map(|(_, item)| item).collect();
        match p.source {
            Source::Themes(now) if p.query.is_empty() => p.selected = now,
            Source::Digits if p.query.is_empty() => p.selected = self.settings.digits,
            Source::Order if p.query.is_empty() => p.selected = usize::from(self.settings.pemdas),
            _ => {}
        }
        if let Source::Classes(purpose, start) = &p.source {
            let typed = p.query.trim();
            let classes = &self.library.classes;
            if typed.is_empty() {
                // "No class" comes straight after the classes.
                p.selected = classes.iter().position(|c| c == start).unwrap_or(classes.len());
                p.items.push(Item::new("+ New class…", "", Pick::NameClass(purpose.clone())));
            } else if !classes.iter().any(|c| c.to_lowercase() == typed.to_lowercase()) {
                let pick = Pick::Class(purpose.clone(), typed.to_owned());
                p.items.push(Item::new(format!("+ New class “{typed}”"), "", pick));
            }
        }
    }

    pub fn searching_contents(p: &Picker) -> bool {
        matches!(p.source, Source::Contents(_))
    }

    pub fn choosing_class(p: &Picker) -> bool {
        matches!(p.source, Source::Classes(..))
    }

    fn choose(&mut self, pick: Pick) {
        match pick {
            Pick::Open(path, range) => {
                self.open(&path, range);
            }
            Pick::Run(command) => self.run(command),
            Pick::CopyTo(stick) => self.copy_to(stick),
            Pick::Theme(theme) => {
                self.use_theme(theme);
                self.settings.theme = theme;
                self.say(format!("Colours: {}", THEMES[theme].name));
                self.keep_settings();
            }
            Pick::Digits(digits) => {
                self.settings.digits = digits;
                self.say(format!("Digits in answers: {}", DIGITS[digits].0.to_lowercase()));
                self.keep_settings();
            }
            Pick::Order(pemdas) => {
                self.settings.pemdas = pemdas;
                // A grey answer from before could be wrong now.
                self.sum = None;
                self.say(format!("Order of operations: {}", if pemdas { "PEMDAS" } else { "BEDMAS" }));
                self.keep_settings();
            }
            Pick::NameClass(purpose) => {
                self.ask(Question::NewClass(Some(purpose)), "New class", "Name", "Next");
            }
            Pick::Class(Purpose::NewNote, class) => {
                let place = if class.is_empty() { String::new() } else { format!(" in {class}") };
                self.ask(Question::NewNote(class), format!("New note{place}"), "Title", "Create");
            }
            Pick::Class(Purpose::Move(path), class) => {
                let title = self.library.name_of(&path).1;
                if let Err(e) = self.relocate(&path, &class, &title) {
                    self.complain(format!("Couldn't move it: {e}"));
                }
            }
        }
    }
}

/// Take the last word off, or the last folder of a path.
fn cut_word(text: &mut String) {
    let kept = text.trim_end().trim_end_matches('/');
    let cut = kept.rfind([' ', '/']).map_or(0, |i| i + 1);
    text.truncate(cut);
}

/// Apply a key to a one-line input. Returns whether it changed.
fn edit_line(text: &mut String, key: KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('h' | 'w') if ctrl => cut_word(text),
        KeyCode::Char('u') if ctrl => text.clear(),
        KeyCode::Backspace if ctrl || key.modifiers.contains(KeyModifiers::ALT) => cut_word(text),
        KeyCode::Backspace => drop(text.pop()),
        KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => text.push(c),
        _ => return false,
    }
    true
}

fn works_from_home(command: Command) -> bool {
    use Command::*;
    matches!(command, NewNote | OpenNote | SearchAll | NewClass | Theme | Digits | Order | GreyAnswers | Folder | Save | Sync | Usb | Smaller | Bigger
        | Dimmer | Brighter | Wifi | Agree | Sleep | PowerOff | Shell | WholeShell | HideShell | Menu | Home | Quit)
}

fn shortcut(key: KeyEvent) -> Option<Command> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    Some(match key.code {
        KeyCode::F(1) => Command::Menu,
        KeyCode::F(2) => Command::Home,
        KeyCode::F(3) => Command::Smaller,
        KeyCode::F(4) => Command::Bigger,
        KeyCode::F(5) => Command::Wifi,
        KeyCode::F(6) => Command::Sync,
        // These two match the pictures on the laptop's keys.
        KeyCode::F(7) => Command::Dimmer,
        KeyCode::F(8) => Command::Brighter,
        KeyCode::F(9) => Command::Usb,
        KeyCode::F(10) => Command::Agree,
        KeyCode::F(11) => Command::WholeShell,
        KeyCode::F(12) => Command::Shell,
        KeyCode::Char(c) if ctrl => match c.to_ascii_lowercase() {
            ' ' | '@' => Command::Mark,
            'a' => Command::SelectAll,
            'b' => Command::Sidebar,
            'c' => Command::Copy,
            'd' => Command::Subscript,
            'e' => Command::TextOnly,
            'f' => Command::Find,
            'g' => Command::SearchAll,
            'k' => Command::Calculator,
            'l' => Command::Listen,
            'n' => Command::NewNote,
            'o' => Command::OpenNote,
            'p' => Command::Menu,
            'q' => Command::Quit,
            'r' => Command::Rename,
            's' => Command::Save,
            't' => Command::Checkbox,
            'u' => Command::Superscript,
            'v' => Command::Paste,
            'x' => Command::Cut,
            'y' => Command::Redo,
            'z' => Command::Undo,
            _ => return None,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::sync::mpsc::{Receiver, channel};

    struct Desk {
        app: App,
        screen: Terminal<TestBackend>,
        root: PathBuf,
        jobs: Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    /// A desk with the note open rather than the home screen.
    fn desk(files: &[(&str, &str)]) -> Desk {
        let mut d = home_desk(files);
        d.app.home = false;
        d.draw();
        d
    }

    fn home_desk(files: &[(&str, &str)]) -> Desk {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let (tx, jobs) = channel();
        let settings = Settings::load(dir.path().join("settings"), dir.path().to_owned());
        let app = App::new(root.clone(), None, dir.path().join("state"), settings, tx, None).unwrap();
        let screen = Terminal::new(TestBackend::new(110, 30)).unwrap();
        let mut desk = Desk { app, screen, root, jobs, _dir: dir };
        // Tests shouldn't start whatever shell this machine has, with all its settings.
        desk.run_in_shell("exec cat");
        // Nor listen to what's going on around it.
        desk.hear("exec cat > /dev/null");
        desk.draw();
        desk
    }

    impl Desk {
        fn draw(&mut self) -> String {
            self.screen.draw(|f| crate::ui::draw(f, &mut self.app)).unwrap();
            let buf = self.screen.backend().buffer();
            let width = buf.area.width as usize;
            let cells: Vec<&str> = buf.content().iter().map(|c| c.symbol()).collect();
            cells.chunks(width).map(|row| row.concat() + "\n").collect()
        }

        fn press(&mut self, code: KeyCode, mods: KeyModifiers) {
            self.app.handle(Event::Term(TermEvent::Key(KeyEvent::new(code, mods))));
            self.draw();
        }

        /// Keys by name, such as "^s" for Ctrl+S or "<Enter>"; anything else is typed.
        fn keys(&mut self, keys: &str) {
            let mut rest = keys;
            while let Some(c) = rest.chars().next() {
                if let Some((name, after)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
                    let code = match name {
                        "Enter" => KeyCode::Enter,
                        "Esc" => KeyCode::Esc,
                        "Up" => KeyCode::Up,
                        "Down" => KeyCode::Down,
                        "Left" => KeyCode::Left,
                        "Right" => KeyCode::Right,
                        "Home" => KeyCode::Home,
                        "End" => KeyCode::End,
                        "Tab" => KeyCode::Tab,
                        "Back" => KeyCode::Backspace,
                        "Del" => KeyCode::Delete,
                        f => KeyCode::F(f[1..].parse().unwrap()),
                    };
                    self.press(code, KeyModifiers::NONE);
                    rest = after;
                } else if c == '^' {
                    let key = rest[1..].chars().next().unwrap();
                    self.press(KeyCode::Char(key), KeyModifiers::CONTROL);
                    rest = &rest[1 + key.len_utf8()..];
                } else {
                    self.press(KeyCode::Char(c), KeyModifiers::NONE);
                    rest = &rest[c.len_utf8()..];
                }
            }
        }

        fn run_in_shell(&mut self, script: &str) {
            self.app.program = Some(("sh".into(), vec!["-c".into(), script.into()]));
        }

        fn hear(&mut self, script: &str) {
            self.app.ear = Some(("sh".into(), vec!["-c".into(), script.into()]));
        }

        /// Draw until the screen has `text` on it.
        fn until(&mut self, text: &str) -> String {
            self.wait_for(text, |_, screen| screen.contains(text))
        }

        fn wait_for(&mut self, what: &str, done: impl Fn(&App, &str) -> bool) -> String {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let screen = self.draw();
                if done(&self.app, &screen) {
                    return screen;
                }
                let left = end.saturating_duration_since(Instant::now());
                let event = self.jobs.recv_timeout(left);
                self.app.handle(event.unwrap_or_else(|_| panic!("never saw {what}:\n{screen}")));
            }
        }

        fn files(&self) -> Vec<String> {
            let lib = Library::open(self.root.clone());
            let mut names: Vec<_> = lib.notes.iter().map(|n| n.full_name()).collect();
            names.sort();
            names
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.root.join(name)).unwrap()
        }
    }

    #[test]
    fn first_run_starts_a_dated_note_and_saves_it() {
        let mut d = desk(&[]);
        assert!(d.draw().contains("Start typing. Press Esc"));
        assert_eq!(d.files(), [""; 0]);
        d.keys("hello");
        assert!(d.app.dirty() && d.app.sleep_for().unwrap() <= SAVE_AFTER);
        assert!(d.draw().contains("editing"));
        d.app.tick();
        assert!(d.app.dirty(), "saved too early");
        d.app.last_change -= SAVE_AFTER;
        d.app.tick();
        assert!(!d.app.dirty());
        assert_eq!(d.files(), [today()]);
        let screen = d.draw();
        assert!(screen.contains("saved") && screen.contains("1 word "), "{screen}");
    }

    #[test]
    fn long_typing_still_saves() {
        let mut d = desk(&[]);
        d.keys("a");
        d.app.first_change = Some(Instant::now() - SAVE_EVERY);
        d.app.last_change = Instant::now();
        d.app.tick();
        assert!(!d.app.dirty());
    }

    #[test]
    fn scripts() {
        let mut d = desk(&[]);
        d.keys("H^d2O and x^u2 y 10^u-3<Enter>4");
        assert_eq!(d.app.ed.text(), "H₂O and x² y 10⁻³\n4");
        d.keys("^d1<Up>2");
        assert_eq!(d.app.ed.text(), "H₂2O and x² y 10⁻³\n4₁");
    }

    #[test]
    fn scripts_typed_like_latex() {
        let mut d = desk(&[]);
        // "<" and "^" are special in these tests, so type the characters directly.
        let mut write = |s: &str| s.chars().for_each(|c| d.app.key(KeyEvent::from(KeyCode::Char(c))));
        write("Cr_2O_7^{2+} x_n");
        d.keys("<Enter>");
        assert_eq!(d.app.ed.text(), "Cr₂O₇²⁺ xₙ\n");
        "T_{C}".chars().for_each(|c| d.app.key(KeyEvent::from(KeyCode::Char(c))));
        assert_eq!(d.app.ed.text(), "Cr₂O₇²⁺ xₙ\nT_{C}");
        let screen = d.draw();
        assert!(screen.contains("A subscript C only looks small on the text console"), "{screen}");
        d.app.message = None;
        " x_{!}".chars().for_each(|c| d.app.key(KeyEvent::from(KeyCode::Char(c))));
        let screen = d.draw();
        assert!(screen.contains("There's no subscript !, so this stays as you typed it"), "{screen}");
    }

    #[test]
    fn sums_use_names_with_small_letters() {
        if !has_qalc() {
            return;
        }
        for (note, sum, wanted) in [
            ("F_{g} = 12\n", "F_{g}*2 =", "24"),
            ("F_{g} = 12\n", "F_g*2 =", "24"),
            ("K_c = 3\n", "K_{c}+1 =", "4"),
            ("K_{eq} = 5\nK_{c} = 2\n", "K_{eq}*K_{c} =", "10"),
        ] {
            let mut d = desk(&[]);
            d.app.ed.insert_str(note);
            sum.chars().for_each(|c| d.app.key(KeyEvent::from(KeyCode::Char(c))));
            assert!(d.app.sum().is_some_and(|s| s.alone() == wanted), "{note}{sum}\n{}", d.draw());
        }
    }

    #[test]
    fn letters_only_the_console_has_small() {
        let mut d = desk(&[]);
        d.keys("K^deq = 2 A^uT x^d2C_");
        assert_eq!(d.app.ed.text(), "K_{eq} = 2 A^{T} x₂C_");
        // Terminals have some of the raised capitals.
        assert!(d.draw().contains("K_{eq} = 2 Aᵀ x₂C_"), "{}", d.draw());
        d.app.view.own_font = true;
        assert!(d.draw().contains("Kₑ\u{E171} = 2 Aᵀ x₂C_"), "{}", d.draw());
        // It opens up around the cursor, and isn't saved any differently.
        d.keys("<Home><Right><Right>");
        assert!(d.draw().contains("K_{eq} = 2 Aᵀ"), "{}", d.draw());
        // From outside, each letter is one key to erase.
        d.keys("<Home><Right><Del>");
        assert_eq!(d.app.ed.text(), "K_{q} = 2 A^{T} x₂C_");
        d.keys("<Right><Right><Right><Right><Back>");
        assert_eq!(d.app.ed.text(), "K = 2 A^{T} x₂C_");
        d.keys("^z^z");
        assert_eq!(d.app.ed.text(), "K_{eq} = 2 A^{T} x₂C_");
    }

    fn has_qalc() -> bool {
        let found = std::process::Command::new("qalc").arg("--version").output().is_ok();
        if !found {
            eprintln!("skipped: qalc isn't installed");
        }
        found
    }

    #[test]
    fn sums_typed_in_a_note() {
        if !has_qalc() {
            return;
        }
        let mut d = desk(&[]);
        d.keys("so it is sqrt(69420) =");
        assert!(d.draw().contains("sqrt(69420) = 263.4767542   Tab  Add to note"), "{}", d.draw());
        d.keys("<Tab>");
        assert_eq!(d.app.ed.text(), "so it is sqrt(69420) = 263.4767542");
        assert!(!d.draw().contains("Add to"));
        // Undo takes just the answer away.
        d.keys("^z");
        assert_eq!(d.app.ed.text(), "so it is sqrt(69420) =");
        // It still works after a space, and with the bars hidden.
        d.keys("^e<Enter>5+5= ");
        assert!(d.draw().contains("5 + 5 = 10"));
        d.keys("<Tab><Enter>");
        assert!(d.app.ed.text().ends_with("5+5= 10\n"));
        // Typing on, moving away or opening something else drops it, and Tab indents as usual.
        for dropped in ["6*7=x", "6*7=<Left>", "6*7=^k<Esc>", "q=", "about 5="] {
            d.keys(dropped);
            assert!(d.app.sum().is_none(), "{dropped}");
            d.keys("<End><Tab>");
            assert!(d.app.ed.text().ends_with("  "), "{dropped}");
            d.keys("<Enter>");
        }
        // In degrees or radians?
        d.keys("sin(30)=");
        assert!(d.draw().contains("For degrees: sin(30°)"), "{}", d.draw());
    }

    #[test]
    fn sums_the_way_people_write_them() {
        if !has_qalc() {
            return;
        }
        let sums = [
            // A space before the answer only if there's one before the "=".
            ("2+3=", "2+3=5"),
            ("2 + 3 =", "2 + 3 = 5"),
            ("3^2 =", "3² = 9"),
            ("5^2^3 =", "5^2^3 = 390625"),
            ("4**3 =", "4**3 = 64"),
            ("pi =", "pi = 3.141592654"),
            ("run: 5km in miles =", "run: 5km in miles = 3.106855961 mi"),
            ("1.5 as a fraction =", "1.5 as a fraction = 1 + 1/2"),
            ("5 cm x 3 cm =", "5 cm x 3 cm = 15 cm²"),
            ("Avogadro's number =", "Avogadro's number = 6.02214076 × 10²³ mol⁻¹"),
            ("stefan-boltzmann constant =", "stefan-boltzmann constant = 5.670374419 × 10⁻⁸ W/(m²·K⁴)"),
            ("avogadros number / 2 =", "avogadros number / 2 = 3.01107038 × 10²³ mol⁻¹"),
            ("18.015 g / molar mass of H_2O =", "18.015 g / molar mass of H₂O = 1 mol"),
            ("5.3 decades in years =", "5.3 decades in years = 53 years"),
            ("sqrt(-1) =", "sqrt(-1) = i"),
            ("1 ohm =", "1 ohm = 1 V/A"),
            ("Thela Hun Ginjeet =", "Thela Hun Ginjeet = Heat In The Jungle"),
            // "x =" solves the equation above it.
            ("x+3 = 5|x =", "x+3 = 5\nx = 2"),
            ("x^2 = 4||x =", "x² = 4\n\nx = 2 or -2"),
            ("Q1: 2^x + log(x) = 3|x=", "Q1: 2ˣ + log(x) = 3\nx=1.497990825"),
            ("y = 2x + 1|x =", "y = 2x + 1\nx = 0.5y - 0.5"),
            ("6*7=q|q =", "6*7=q\nq = 42"),
        ];
        std::thread::scope(|scope| {
            for part in sums.chunks(sums.len().div_ceil(4)) {
                scope.spawn(move || {
                    for (typed, wanted) in part {
                        let mut d = desk(&[]);
                        for c in typed.chars() {
                            let code = if c == '|' { KeyCode::Enter } else { KeyCode::Char(c) };
                            d.app.key(KeyEvent::from(code));
                        }
                        d.keys("<Tab>");
                        assert_eq!(d.app.ed.text(), *wanted);
                    }
                });
            }
        });
        for quiet in ["5 people in class =", "9/10 in maths =", "f(x) = 2x|x =", "a == b ="] {
            let mut d = desk(&[]);
            d.keys(&quiet.replace('|', "<Enter>"));
            assert!(d.app.sum().is_none() && d.app.message.is_none(), "{quiet}");
        }
        let mut d = desk(&[]);
        d.keys("1/0=");
        assert!(d.draw().contains("can't divide by zero"), "{}", d.draw());
        d.keys("<Enter>1 coulomb in J/s =");
        assert!(d.draw().contains("Can't work that out: those measure different things"), "{}", d.draw());
        // Typing past the "=" and erasing back to it brings the answer back.
        d.keys("<Enter>5+5= x<Back>");
        assert!(d.draw().contains("5 + 5 = 10"));
        d.keys("<Back><Back><Back>");
        assert!(d.app.sum().is_none());
        // "=" is full size and ends superscript.
        d.keys("<Enter>3^u2=");
        assert!(d.draw().contains("3² = 9") && d.app.script.is_none(), "{}", d.draw());
    }

    #[test]
    fn the_calculator_box() {
        if !has_qalc() {
            return;
        }
        let mut d = desk(&[]);
        d.keys("Run: ^k");
        assert!(d.draw().contains("Such as sqrt(69420)"));
        d.keys("5 km to miles<Enter>");
        let screen = d.draw();
        assert!(screen.contains("= 3.106855961 mi") && screen.contains("Read as 5 kilometers"), "{screen}");
        assert!(screen.contains("Add to note"), "{screen}");
        // Changing the sum clears the answer.
        d.keys("<Back>");
        assert!(!d.draw().contains("3.106855961") && d.draw().contains("Work it out"));
        d.keys("s<Enter><Enter>");
        assert_eq!(d.app.ed.text(), "Run: 5 km to miles = 3.106855961 mi");
        assert!(d.app.popup.is_none());
        // It starts with whatever is selected, and puts the answer after it.
        d.keys("^a^x7*6^a^k<Enter><Enter>");
        assert_eq!(d.app.ed.text(), "7*6 = 42");
        d.keys("^k1/0<Enter>");
        assert!(d.draw().contains("can't divide by zero"), "{}", d.draw());
        d.keys("<Esc>");
        assert_eq!(d.app.ed.text(), "7*6 = 42");
    }

    #[test]
    fn new_notes_go_in_the_current_class() {
        let mut d = desk(&[("biology/cells.md", "x")]);
        d.keys("^o<Enter>^n<Enter>Enzymes<Enter>They speed things up.^s");
        let name = format!("{} Enzymes", today());
        assert_eq!(d.files(), [format!("biology/{name}"), "biology/cells".into()]);
        assert_eq!(d.read(&format!("biology/{name}.md")), "# Enzymes\n\nThey speed things up.");
        // Typing a class that doesn't exist yet makes it.
        d.keys("^nhistory<Enter>Rome<Enter>^s");
        assert!(d.files().contains(&format!("history/{} Rome", today())));
        // The same title twice makes a second note.
        d.keys("^n<Enter>Rome<Enter>^s");
        assert!(d.files().contains(&format!("history/{} Rome 2", today())));
    }

    #[test]
    fn choosing_a_class() {
        let mut d = desk(&[("art/ink.md", "ink"), ("biology/cells.md", "cells")]);
        d.keys("^ocells<Enter>^n");
        let screen = d.draw();
        assert!(screen.contains("which class is it for?") && screen.contains("No class"), "{screen}");
        d.keys("<Down><Down><Enter>");
        assert!(d.draw().contains(" New class "));
        d.keys("<Enter>");
        assert!(d.draw().contains("a class needs a name"));
        d.keys("Maths<Enter>");
        let screen = d.draw();
        assert!(screen.contains(" New note in Maths ") && screen.contains("It will be saved as"), "{screen}");
        d.keys("Sets");
        let Some(Popup::Ask(ask)) = &d.app.popup else { panic!() };
        let path = d.app.saves_as(ask).unwrap();
        assert!(path.ends_with(&format!("/notes/Maths/{} Sets.md", today())), "{path}");
        // Changing your mind leaves nothing behind.
        d.keys("<Esc>");
        assert_eq!(d.files(), ["art/ink", "biology/cells"]);
        assert!(!d.root.join("Maths").exists());
        // An existing class is offered before a new one with a similar name.
        d.keys("^nbio<Enter>");
        assert!(d.draw().contains(" New note in biology "));
        d.keys("<Esc>^nbio<Down><Enter>");
        assert!(d.draw().contains(" New note in bio "));
    }

    #[test]
    fn moves_between_classes() {
        let mut d = desk(&[("art/ink.md", "ink"), ("biology/cells.md", "cells")]);
        d.keys("^ocells<Enter>");
        d.app.run(Command::Move);
        d.keys("art<Enter>");
        assert_eq!(d.files(), ["art/cells", "art/ink"]);
        assert!(d.draw().contains("Now in art, called “cells”"));
        d.keys("!^s");
        assert_eq!(d.read("art/cells.md"), "!cells");
        d.app.run(Command::Move);
        d.keys("no class<Enter>");
        assert_eq!(d.files(), ["art/ink", "cells"]);
        d.app.run(Command::Move);
        d.keys("Chemistry<Enter>");
        assert_eq!(d.files(), ["Chemistry/cells", "art/ink"]);
        // A name that's taken is explained, and can be fixed on the spot.
        d.app.run(Command::Move);
        d.keys("art<Enter>^r<Back><Back><Back><Back><Back>ink<Enter>");
        assert!(d.draw().contains("already a note with that name"));
        d.keys(" 2<Enter>");
        assert_eq!(d.files(), ["art/ink", "art/ink 2"]);
    }

    #[test]
    fn leaves_files_from_elsewhere_alone() {
        let mut d = desk(&[("n.md", "x")]);
        let other = d.root.parent().unwrap().join("other.md");
        fs::write(&other, "text").unwrap();
        d.app.open(&other, None);
        for command in [Command::Rename, Command::Move, Command::Trash] {
            d.app.run(command);
            assert!(d.app.popup.is_none());
            assert!(d.draw().contains("isn't in your notes folder"));
        }
    }

    #[test]
    fn home_screen() {
        let mut d = home_desk(&[]);
        let screen = d.draw();
        assert!(screen.contains("► New note") && screen.contains("Your notes are kept in"), "{screen}");
        assert!(!screen.contains("Keep writing") && !screen.contains("Open a note"), "{screen}");
        // Everything from here needs only arrows, Enter and a title.
        d.keys("<Enter><Enter>First<Enter>text^s");
        assert_eq!(d.files(), [format!("{} First", today())]);
        d.keys("<F2>");
        let screen = d.draw();
        assert!(screen.contains("► Keep writing") && screen.contains("First"), "{screen}");
        assert!(!screen.contains("Recent notes"));
        d.keys("<Enter>!");
        assert!(d.app.ed.text().ends_with("text!"));

        let mut d = home_desk(&[("bio/2026-12-27 Cells.md", "cells"), ("art/ink.md", "ink")]);
        let screen = d.draw();
        assert!(screen.contains("Recent notes") && screen.contains("bio · 27 Dec"), "{screen}");
        // Typing here goes nowhere, and closing a list comes back.
        d.keys("abc<Down><Enter><Esc>");
        assert!(d.app.home && d.app.ed.text().is_empty());
        d.keys("<End><Up><Enter>");
        assert!(!d.app.home);
        assert!(!d.app.ed.text().is_empty());
        d.keys("<F2><Up><Enter>");
        assert!(d.app.done);
    }

    #[test]
    fn esc_backs_out_one_step_at_a_time() {
        let mut d = desk(&[("n.md", "one two")]);
        d.keys("^on<Enter>^d<Esc>");
        assert!(d.app.script.is_none() && d.app.popup.is_none());
        d.keys("^ <Right><Esc>");
        assert!(!d.app.ed.marking() && d.app.popup.is_none());
        d.keys("<Esc>");
        assert!(matches!(d.app.popup, Some(Popup::Menu(_))));
        d.keys("<Esc>x");
        assert_eq!(d.app.ed.text(), "oxne two");
    }

    #[test]
    fn selecting_shows_its_keys_and_enter_copies() {
        let mut d = desk(&[("n.md", "one two")]);
        d.keys("^on<Enter><Esc><Right><Down><Down><Enter>");
        assert!(d.draw().contains("Use the arrows to select"));
        d.keys("<Right><Right><Right><Enter>");
        assert!(d.draw().contains("Copied."));
        assert_eq!((d.app.ed.text(), d.app.ed.clipboard.as_str()), ("one two", "one"));
        d.keys("<End>^v");
        assert_eq!(d.app.ed.text(), "one twoone");
        // With something selected, the menus open on Copy.
        d.keys("^a<Esc><Enter>");
        assert_eq!(d.app.ed.clipboard, "one twoone");
    }

    #[test]
    fn formatting_from_the_menu() {
        let mut d = desk(&[]);
        d.keys("Plan<Esc><Right><Right><Enter><Enter>");
        d.keys("<Esc><Right><Right><Down><Enter>big<Right><Right>.");
        assert_eq!(d.app.ed.text(), "# Plan\n**big**.");
        d.keys("<Enter><Esc><Left><Left><Left><Left><Up><Up><Enter>milk");
        assert_eq!(d.app.ed.text(), "# Plan\n**big**.\n- [ ] milk");
    }

    #[test]
    fn a_new_note_never_replaces_unsaved_text() {
        let mut d = desk(&[]);
        d.keys("important^n<Enter><Enter>");
        assert_eq!(d.read(&format!("{}.md", today())), "important");
        assert_eq!(d.app.ed.text(), "");
        d.keys("second^q");
        assert_eq!(d.read(&format!("{} 2.md", today())), "second");
        assert!(d.app.done);
    }

    #[test]
    fn switching_notes_saves_and_keeps_places() {
        let mut d = desk(&[("a/one.md", "first\nsecond"), ("a/two.md", "other")]);
        d.keys("^oone<Enter><Down>!^otwo<Enter>?^oone<Enter>");
        assert_eq!(d.read("a/one.md"), "first\n!second");
        assert_eq!(d.read("a/two.md"), "?other");
        assert_eq!(d.app.ed.cursor(), "first\n!".len());
    }

    #[test]
    fn a_failed_save_never_loses_the_text() {
        let mut d = desk(&[("a/one.md", "first"), ("a/two.md", "other")]);
        d.keys("^oone<Enter>new ");
        // A folder in the way of the file makes saving fail, even for root.
        fs::remove_file(d.root.join("a/one.md")).unwrap();
        fs::create_dir(d.root.join("a/one.md")).unwrap();
        d.keys("^otwo<Enter>");
        assert_eq!(d.app.ed.text(), "new first", "left the note without saving it");
        assert!(d.draw().contains("Couldn't save"));
        d.app.tick();
        assert!(d.app.save_due().unwrap() > Instant::now() + SAVE_AFTER, "retrying in a tight loop");
        d.keys("^q");
        assert!(!d.app.done);
        fs::remove_dir(d.root.join("a/one.md")).unwrap();
        d.keys("^q");
        assert!(d.app.done);
        assert_eq!(d.read("a/one.md"), "new first");
    }

    #[test]
    fn zero_over_zero_saves_before_it_crashes() {
        for (before, sum) in [("", "0/0="), ("so ", "0 / 0 ="), ("- ", "0.0/0 ="), ("0/0 is odd: ", "0/0 ="), ("naïve H₂O, ", "0/0=")] {
            // What was typed goes, and everything around it stays, on the same line too.
            for after in ["", " is odd", "é 0/0 = 1", "="] {
                let mut d = desk(&[("one.md", &format!("first\n{before}{after}\nlast 0/0 =\n"))]);
                let right = "<Right>".repeat(before.chars().count());
                d.keys(&format!("^oone<Enter><Down>{right}{sum}"));
                assert!(d.app.done && d.app.crashed, "{before}{sum}{after}");
                assert_eq!(d.read("one.md"), format!("first\n{before}{after}\nlast 0/0 =\n"));
            }
        }
        // Everything typed since the last save is kept, and an autosave of the sum is undone.
        let mut d = desk(&[("one.md", "")]);
        d.keys("^oone<Enter>new words<Enter>so 0/0 ^s");
        assert_eq!(d.read("one.md"), "new words\nso 0/0 ");
        d.keys("=");
        assert!(d.app.crashed);
        assert_eq!(d.read("one.md"), "new words\nso ");
        let direct_only = ["1+0/0=", "5*0/0=", "0/0*3=", "0/0/5=", "(1-1)/0=", "0/(2-2)=", "sin(0)/0=", "f(0)/0=", "x0/0=",
            "x+0/0=", "x + 0/0 =", "x * 0/0 =", "2 x 0/0 =", "- 1 - 0/0 =", "y = 3 + 0/0 =", "sqrt(0/0)=", "0/0 + 1 ="];
        for fine in ["0/5=", "5/0=", "10/0=", "0/0.5=", "0/0 x"].into_iter().chain(direct_only) {
            let mut d = desk(&[("one.md", "")]);
            d.keys(&format!("^oone<Enter>{fine}"));
            assert!(!d.app.done && !d.app.crashed, "{fine}");
        }
        // Opening the note again, or erasing back to the "=", doesn't do it again.
        let mut d = desk(&[("one.md", "0/0=")]);
        d.keys("^oone<Enter><End>x<Back>");
        assert!(!d.app.done);
        // In the box, it leaves the note as it was.
        d.keys("!^k0/0<Enter>");
        assert!(d.app.done && d.app.crashed);
        assert_eq!(d.read("one.md"), "0/0=!");
        // If the note can't be saved, it stays open.
        let mut d = desk(&[("one.md", "")]);
        d.keys("^oone<Enter>new ");
        fs::remove_file(d.root.join("one.md")).unwrap();
        fs::create_dir(d.root.join("one.md")).unwrap();
        d.keys("0/0=");
        assert!(!d.app.done && !d.app.crashed && d.draw().contains("Couldn't save"));
        d.keys("^k0/0<Enter>");
        assert!(!d.app.done && !d.app.crashed);
        assert_eq!(d.app.ed.text(), "new 0/0=");
    }

    #[test]
    fn typing_over_selected_text() {
        for c in (' '..='~').chain(['é', '²', '÷']) {
            for back in [false, true] {
                let mut d = desk(&[("one.md", "one\ntwo three 5+5")]);
                d.keys("^oone<Enter>");
                d.app.ed.move_to(if back { 17 } else { 0 }, false);
                d.app.ed.move_to(if back { 0 } else { 17 }, true);
                d.app.key(KeyEvent::from(KeyCode::Char(c)));
                assert_eq!(d.app.ed.text(), c.to_string());
                assert!(!d.app.done);
            }
        }
    }

    #[test]
    fn searches_every_note() {
        let mut d = desk(&[("bio/water.md", "\u{feff}# Water\r\nIt is H₂O.\r\n"), ("x.md", "none")]);
        d.keys("^ox<Enter>^gh2o");
        let screen = d.draw();
        assert!(screen.contains("bio/water") && screen.contains("It is H₂O."), "{screen}");
        d.keys("<Enter>");
        assert_eq!(&d.app.ed.text()[..d.app.ed.cursor()], "# Water\nIt is H₂O");
        d.keys("!^s");
        assert_eq!(d.read("bio/water.md"), "\u{feff}# Water\r\nIt is H₂O!.\r\n");
    }

    #[test]
    fn finds_without_risking_the_text() {
        let mut d = desk(&[("n.md", "cat dog cat bird Cat")]);
        d.keys("^on<Enter>^fcat");
        assert!(d.draw().contains("1 of 3"));
        d.keys("<Enter>");
        assert!(d.draw().contains("2 of 3"));
        d.keys("<Up><Up><Esc>!");
        assert_eq!(d.app.ed.text(), "cat dog cat bird Cat!");
        d.keys("^fzebra");
        assert!(d.draw().contains("Not found"));
        d.keys("<Enter><Up><Esc>");
    }

    #[test]
    fn sidebar_opens_renames_and_trashes() {
        let mut d = desk(&[("bio/cells.md", "cells"), ("bio/dna.md", "dna"), ("art/ink.md", "ink")]);
        d.keys("^ocells<Enter>^b");
        assert!(d.app.side_focus);
        assert!(d.draw().contains("▼ bio"));
        d.keys("r<Back><Back><Back><Back><Back>tissue<Enter>");
        assert_eq!(d.files(), ["art/ink", "bio/dna", "bio/tissue"]);
        assert!(d.draw().contains("Now in bio, called “tissue”"));
        d.keys("d<Esc>");
        assert!(d.draw().contains("bio / tissue"));
        assert_eq!(d.files().len(), 3);
        d.keys("d<Enter>");
        assert_eq!(d.files(), ["art/ink", "bio/dna"]);
        assert_eq!(d.read(".trash/tissue.md"), "cells");
        assert_eq!(d.app.ed.text(), "dna");
        // Nothing brings the trashed note back.
        d.keys("^q");
        assert_eq!(d.files(), ["art/ink", "bio/dna"]);
    }

    #[test]
    fn trashing_the_last_note_leaves_an_empty_one() {
        let mut d = desk(&[]);
        d.keys("oops^s");
        d.app.run(Command::Trash);
        d.keys("<Enter>");
        assert_eq!(d.files(), [""; 0]);
        assert_eq!(d.app.ed.text(), "");
        d.keys("again^s");
        assert_eq!(d.read(&format!("{}.md", today())), "again");
    }

    #[test]
    fn classes() {
        let mut d = desk(&[]);
        d.keys("^b");
        d.keys("cMaths<Enter>");
        assert!(d.draw().contains("Maths"));
        d.keys("n<Enter><Enter>1+1^s");
        assert_eq!(d.files(), [format!("Maths/{}", today())]);
        d.keys("^b<Home>d<Down>d");
        assert!(d.draw().contains("still has notes"));
    }

    #[test]
    fn menus_name_the_right_keys() {
        for (command, name, key) in MENUS.iter().flat_map(|(_, items)| *items) {
            let event = match (key.strip_prefix("Ctrl+"), key.strip_prefix('F')) {
                (Some("Space"), _) => KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL),
                (Some(k), _) => {
                    let k = k.to_ascii_lowercase().chars().next().unwrap();
                    KeyEvent::new(KeyCode::Char(k), KeyModifiers::CONTROL)
                }
                (_, Some(n)) => KeyEvent::from(KeyCode::F(n.parse().unwrap())),
                _ => continue,
            };
            assert_eq!(shortcut(event), Some(*command), "{name}");
        }
        let mut d = desk(&[]);
        // Every line of every menu can be reached with the arrows and is drawn.
        d.keys("<Esc>");
        for (name, items) in MENUS {
            assert!(d.draw().lines().next().unwrap().contains(name));
            for (_, item, _) in *items {
                assert!(d.draw().contains(item), "{item}");
                d.keys("<Down>");
            }
            d.keys("<Right>");
        }
        // A key shown in the menu also works while the menu is open.
        d.keys("^t");
        assert_eq!((d.app.ed.text(), d.app.popup.is_none()), ("- [ ] ", true));
        // The menu stays for things that take a few presses.
        d.app.popup = Some(Popup::Menu(Menu { menu: 3, item: 4 }));
        d.keys("<Enter>");
        assert!(matches!(d.app.popup, Some(Popup::Menu(_))));
    }

    /// Wait for what's being typed to be worked out.
    fn look(d: &mut Desk) {
        assert!(d.app.sleep_for().unwrap() <= GLANCE_AFTER);
        d.app.glance_at = Some(Instant::now());
        d.app.tick();
        let event = d.jobs.recv_timeout(Duration::from_secs(20)).unwrap();
        d.app.handle(event);
    }

    #[test]
    fn starless() {
        let mut d = desk(&[]);
        d.keys("- Starles");
        assert_eq!(d.app.grey(), None);
        d.keys("s");
        assert_eq!(d.app.grey(), Some(" and bible black"));
        assert!(d.draw().contains("- Starless and bible black") || d.draw().contains("Starless and bible black"));
        assert_eq!(d.app.ed.text(), "- Starless");
        // No sum is being worked out, and a space makes no difference.
        assert_eq!(d.app.glance_at, None);
        d.keys(" ");
        assert_eq!(d.app.grey(), Some("and bible black"));
        d.keys("<Tab>");
        assert_eq!(d.app.ed.text(), "- Starless and bible black");
        assert_eq!(d.app.grey(), None);
        d.keys("^z");
        assert_eq!(d.app.ed.text(), "- Starless ");
        // Anything else drops it, and Tab indents again.
        for dropped in ["x", "<Left>", "<Back>", "<Enter>"] {
            d.keys("<End><Enter>starless");
            assert!(d.app.grey().is_some());
            d.keys(dropped);
            assert_eq!(d.app.grey(), None, "{dropped}");
        }
        // Only at the end of a line.
        let mut d = desk(&[]);
        d.keys(" night<Home>starless");
        assert_eq!(d.app.grey(), None);
    }

    #[test]
    fn silly_answers_with_line_breaks() {
        let mut d = desk(&[]);
        d.keys("may the force be with you =");
        let screen = d.draw();
        assert!(screen.contains("And with you. F = ma"), "{screen}");
        d.keys("<Tab>");
        assert_eq!(d.app.ed.text(), "may the force be with you = And with you.\nF = ma");
        d.keys("<Enter>close to the edge");
        assert_eq!(d.app.grey(), Some(", down by a river"));
        d.keys("<Tab>");
        assert!(d.app.ed.text().ends_with("\nclose to the edge, down by a river"));
    }

    #[test]
    fn repeats_itself_when_under_stress() {
        let mut d = desk(&[]);
        d.keys("I repeat myself when under stres");
        assert!(!d.app.ed.text().contains('\n'));
        d.keys("s");
        let twice = "I repeat myself when under stress\nI repeat myself when under stress";
        assert_eq!(d.app.ed.text(), twice);
        assert_eq!(d.app.ed.cursor(), twice.len());
        // Undo takes away just the repeat.
        d.keys("^z");
        assert_eq!(d.app.ed.text(), "I repeat myself when under stress");
        // Case doesn't matter, and lists stay lists.
        let mut d = desk(&[("n.md", "above\n\nbelow\n")]);
        d.keys("^on<Enter><Down>  - i repeat myself when under stress!");
        let line = "  - i repeat myself when under stress";
        assert_eq!(d.app.ed.text(), format!("above\n{line}\n{line}!\nbelow\n"));
        // Only as a line of its own.
        for other in ["so I repeat myself when under stress", "I repeat myself when under stresses"] {
            let mut d = desk(&[]);
            d.keys(other);
            assert_eq!(d.app.ed.text().contains('\n'), other.ends_with("es"), "{other}");
        }
        let mut d = desk(&[]);
        d.keys(" and more<Home>I repeat myself when under stress");
        assert!(!d.app.ed.text().contains('\n'));
    }

    #[test]
    fn grey_answers() {
        if !has_qalc() {
            return;
        }
        let mut d = desk(&[]);
        d.keys("so 5 + 3");
        look(&mut d);
        assert_eq!(d.app.grey(), Some(" = 8"));
        let screen = d.draw();
        assert!(screen.contains("so 5 + 3 = 8") && screen.contains("Add to note"), "{screen}");
        assert_eq!(d.app.ed.text(), "so 5 + 3");
        d.keys(" ");
        assert_eq!(d.app.grey(), Some("= 8"));
        d.keys("^s");
        assert_eq!(d.app.grey(), Some("= 8"));
        d.keys("<Tab>");
        assert_eq!(d.app.ed.text(), "so 5 + 3 = 8");
        assert_eq!((d.app.grey(), d.app.glance_at), (None, None));
        // With everything hidden, only the note changes.
        d.keys("^e<Enter>2*8");
        look(&mut d);
        assert!(d.draw().contains("2*8 = 16") && !d.draw().contains("Add to note"), "{}", d.draw());
        d.keys("^e");
        // Typing "=" asks properly, whether or not there was one in grey.
        d.keys("<Enter>6*7");
        look(&mut d);
        d.keys("=");
        assert_eq!((d.app.asked(), d.app.grey()), (true, Some("42")));
        d.keys("<Tab><Enter>");
        assert!(d.app.ed.text().ends_with("6*7=42\n"));
        // It uses what's higher up.
        d.keys("m = 5 kg<Enter>a = 3 m/s²<Enter>F = m*a");
        look(&mut d);
        assert_eq!(d.app.grey(), Some(" = 15 N"));
    }

    #[test]
    fn late_grey_answers_are_dropped() {
        if !has_qalc() {
            return;
        }
        let mut d = desk(&[]);
        d.keys("5 + 3");
        d.app.glance_at = Some(Instant::now());
        d.app.tick();
        assert!(d.app.glancing.is_some());
        // Typed on before it was ready: the next look waits for this one.
        d.keys("0");
        d.app.glance_at = Some(Instant::now());
        d.app.tick();
        assert!(d.app.glance_at.is_some());
        let event = d.jobs.recv_timeout(Duration::from_secs(20)).unwrap();
        d.app.handle(event);
        assert_eq!(d.app.grey(), None);
        look(&mut d);
        assert_eq!(d.app.grey(), Some(" = 35"));
        // Nothing runs for ordinary writing, in code, in the middle of a line, or when it's turned off.
        for quiet in ["The French Revolution", "```<Enter>5 + 3", "<Enter>```<Enter> more<Home>5 + 3", "<End><Enter>5 + 3<Left>"] {
            d.keys("<End><Enter>");
            d.keys(quiet);
            assert_eq!(d.app.glance_at, None, "{quiet}");
        }
        d.keys("^s");
        d.app.run(Command::GreyAnswers);
        d.keys("<End><Enter>5 + 3");
        assert_eq!(d.app.glance_at, None);
        d.keys("<Enter>starless");
        assert_eq!(d.app.grey(), None);
        assert!(!Settings::load(d._dir.path().join("settings"), PathBuf::new()).grey);
        // "=" still works.
        d.keys("<Enter>5 + 3 =");
        assert!(d.app.asked() && d.draw().contains("Add to note"));
    }

    #[test]
    fn moving_and_deleting_by_words_and_blocks() {
        let mut d = desk(&[("n.md", "one two\nthree\n\n\nfour five\nsix\n")]);
        let ctrl = KeyModifiers::CONTROL;
        d.keys("^on<Enter>");
        let mut seen = Vec::new();
        for _ in 0..3 {
            d.press(KeyCode::Down, ctrl);
            seen.push(d.app.ed.cursor());
        }
        for _ in 0..3 {
            d.press(KeyCode::Up, ctrl);
            seen.push(d.app.ed.cursor());
        }
        assert_eq!(seen, [16, 30, 30, 16, 0, 0]);
        d.press(KeyCode::Down, ctrl | KeyModifiers::SHIFT);
        assert_eq!(d.app.ed.selection(), Some(0..16));
        d.keys("<Up>");
        d.press(KeyCode::Up, ctrl);
        d.press(KeyCode::Delete, ctrl);
        assert!(d.app.ed.text().starts_with("two\n") || d.app.ed.text().starts_with(" two\n"), "{}", d.app.ed.text());
        d.keys("<End>");
        d.press(KeyCode::Delete, KeyModifiers::ALT);
        assert!(d.app.ed.text().contains("twothree"));
        d.press(KeyCode::Backspace, ctrl);
        assert!(!d.app.ed.text().contains("two") && d.app.ed.text().contains("three"));
        // In a box too.
        d.keys("^fsome words again");
        d.press(KeyCode::Backspace, ctrl);
        assert!(d.draw().contains("some words ") && !d.draw().contains("again"));
    }

    #[test]
    fn choosing_colours() {
        let mut d = desk(&[]);
        let saved = d._dir.path().join("settings");
        let back = |d: &mut Desk| {
            d.draw();
            d.screen.backend().buffer()[(0, 15)].bg
        };
        let before = back(&mut d);
        d.app.run(Command::Theme);
        assert!(d.draw().contains("Gruvbox") && d.draw().contains("Paper"));
        // Looking changes the colours right away, and Esc puts them back.
        d.keys("<Down><Down>");
        assert_eq!(d.app.theme.at, 2);
        assert_ne!(back(&mut d), before);
        d.keys("<Esc>");
        assert_eq!((d.app.theme.at, back(&mut d)), (0, before));
        assert!(!saved.exists());
        d.app.run(Command::Theme);
        d.keys("nord<Enter>");
        assert_eq!(THEMES[d.app.theme.at].name, "Nord");
        let settings = Settings::load(saved, PathBuf::new());
        assert_eq!(THEMES[settings.theme].name, "Nord");
        // It starts on the one in use.
        d.app.run(Command::Theme);
        d.keys("<Enter>");
        assert_eq!(THEMES[d.app.theme.at].name, "Nord");
    }

    #[test]
    fn choosing_digits() {
        if !has_qalc() {
            return;
        }
        let mut d = desk(&[]);
        d.app.run(Command::Digits);
        let screen = d.draw();
        assert!(screen.contains("= 142.86 ") && screen.contains("= 142.8571429 "), "{screen}");
        d.keys("<Enter>1000/7 =<Tab><Enter>");
        assert_eq!(d.app.ed.text(), "1000/7 = 142.8571429\n");
        d.app.run(Command::Digits);
        d.keys("2 dec<Enter>1000/7 =<Tab><Enter>1/7 to 3 decimal places =<Tab>");
        assert_eq!(d.app.ed.text(), "1000/7 = 142.8571429\n1000/7 = 142.86\n1/7 to 3 decimal places = 0.143");
        assert_eq!(DIGITS[Settings::load(d._dir.path().join("settings"), PathBuf::new()).digits].0, "2 decimal places");
    }

    #[test]
    fn choosing_the_order_of_operations() {
        if !has_qalc() {
            return;
        }
        let mut d = desk(&[]);
        d.app.run(Command::Order);
        let screen = d.draw();
        assert!(screen.contains("8/2(2+2) = 16 ") && screen.contains("8/2(2+2) = 1 "), "{screen}");
        d.keys("<Enter>8/2(2+2) =<Tab><Enter>");
        d.app.run(Command::Order);
        d.keys("pem<Enter>8/2(2+2) =<Tab><Enter>");
        assert_eq!(d.app.ed.text(), "8/2(2+2) = 16\n8/2(2+2) = 1\n");
        assert!(Settings::load(d._dir.path().join("settings"), PathBuf::new()).pemdas);
        // It starts on the one in use.
        d.app.run(Command::Order);
        d.keys("<Enter>");
        assert!(d.app.settings.pemdas);
    }

    #[test]
    fn changing_the_notes_folder() {
        let mut d = desk(&[("old.md", "stays")]);
        let home = d._dir.path().to_owned();
        d.keys("^oold<Enter>more ");
        d.app.run(Command::Folder);
        assert!(d.draw().contains("notes"));
        d.keys("^u~/School/Notes<Enter>");
        assert!(d.app.popup.is_none(), "{}", d.draw());
        // What was being written is saved where it was, and nothing moves.
        assert!(d.read("old.md").contains("more"));
        assert_eq!(d.app.library.root, home.join("School/Notes"));
        assert_eq!(d.app.library.notes.len(), 0);
        d.app.home = false;
        d.keys("new here^s");
        assert_eq!(fs::read_dir(home.join("School/Notes")).unwrap().count(), 1);
        assert_eq!(d.files(), ["old"]);
        let settings = Settings::load(home.join("settings"), home.clone());
        assert_eq!(settings.notes, Some(home.join("School/Notes")));
        // Not a folder: it says so and keeps asking.
        d.app.run(Command::Folder);
        d.keys("^u~/notes/old.md<Enter>");
        assert!(matches!(&d.app.popup, Some(Popup::Ask(_))) && d.draw().contains("not a folder"), "{}", d.draw());
        d.keys("<Esc>");
        assert_eq!(d.app.library.root, home.join("School/Notes"));
        // And back.
        d.app.run(Command::Folder);
        d.keys("^u~/notes<Enter>");
        assert_eq!(d.app.library.notes.len(), 1);
        assert!(d.app.ed.text().contains("more"));
    }

    #[test]
    fn text_only_never_wakes_when_idle() {
        let mut d = desk(&[("n.md", "words here")]);
        d.keys("^on<Enter>");
        assert!(d.app.sleep_for().unwrap() <= Duration::from_millis(60_050));
        d.keys("^e");
        assert_eq!(d.app.sleep_for(), None);
        let screen = d.draw();
        assert!(screen.contains("Just your writing"));
        d.keys("<Down>");
        let screen = d.draw();
        assert!(!screen.contains("Menus") && !screen.contains("saved") && screen.contains("words here"));
        d.keys("<Esc>");
        assert!(d.draw().contains("Backup"));
    }

    #[test]
    fn remembers_the_last_note_and_place() {
        let mut d = desk(&[("a/one.md", "first"), ("a/two.md", "other")]);
        d.keys("^otwo<Enter><Right><Right>^b^b^q");
        let (tx, _rx) = channel();
        let again = App::new(d.root.clone(), None, d.app.state_file.clone(), d.app.settings.clone(), tx, None).unwrap();
        assert_eq!((again.ed.text(), again.ed.cursor(), again.sidebar), ("other", 2, false));
    }

    #[test]
    fn syncing_updates_the_open_note() {
        let mut d = desk(&[("n.md", "before")]);
        d.keys("^on<Enter>");
        d.app.start_job("Working…", || Ok("Done".into()));
        assert!(d.draw().contains("Working…"));
        let done = d.jobs.recv().unwrap();
        fs::write(d.root.join("n.md"), "after").unwrap();
        d.app.handle(done);
        assert_eq!(d.app.ed.text(), "after");
        assert!(d.draw().contains("Done"));
        // With unsaved edits, both versions are kept instead.
        d.keys("mine ");
        fs::write(d.root.join("n.md"), "theirs").unwrap();
        d.app.handle(Event::Job(Ok(String::new())));
        d.keys("^s");
        assert_eq!(d.read("n.md"), "mine after");
        assert_eq!(d.read("n (other version).md"), "theirs");
    }

    #[test]
    fn pasting_from_another_program() {
        let mut d = desk(&[("n.md", "")]);
        d.keys("^on<Enter>");
        d.app.handle(Event::Term(TermEvent::Paste("- a\r- b\r".into())));
        assert_eq!(d.app.ed.text(), "- a\n- b\n");
        d.keys("^f");
        d.app.handle(Event::Term(TermEvent::Paste("b\n".into())));
        assert!(d.draw().contains("1 of 1"));
    }

    #[test]
    fn shows_the_battery() {
        let mut d = desk(&[]);
        let mut shown = |battery| {
            d.app.battery.1 = battery;
            let screen = d.draw();
            let line = |y: usize| screen.lines().nth(y).unwrap().to_owned();
            (line(0), line(d.screen.backend().buffer().area.height as usize - 1))
        };
        assert!(!shown(None).0.contains('%'));
        let battery = || Some(Battery { percent: 83, watts: Some(4.21), usual_watts: Some(4.21), energy: Some(10.5), ..Battery::default() });
        assert!(shown(battery()).0.ends_with("   83% 2h 30m ■■■■■■■■□□ 4.2 W "));
        let charging = Battery { percent: 9, charging: true, energy: Some(3.0), ..Battery::default() };
        assert!(shown(Some(charging)).0.ends_with("   +9% ■□□□□□□□□□ "));
        let flat = Battery { percent: 1, ..Battery::default() };
        assert!(shown(Some(flat)).0.ends_with("   1% ■□□□□□□□□□ "));
        // Small screens have no room for a meter, and then for boxes.
        d.screen = Terminal::new(TestBackend::new(80, 24)).unwrap();
        d.app.battery.1 = battery();
        assert!(d.draw().lines().next().unwrap().ends_with("Menus   83% 2h 30m 4.2 W "));
        d.screen = Terminal::new(TestBackend::new(60, 12)).unwrap();
        assert!(d.draw().lines().last().unwrap().ends_with("   83% 2h 30m 4.2 W "));
        // Every menu can still be seen beside it.
        d.screen = Terminal::new(TestBackend::new(70, 24)).unwrap();
        let screen = d.draw();
        let line = screen.lines().next().unwrap();
        assert!(line.contains(" Laptop ") && line.ends_with("   83% 2h 30m 4.2 W "), "{line}");
    }

    #[test]
    fn boxes_name_what_is_in_them() {
        let mut d = desk(&[("bio/cells.md", "two words"), ("bio/water.md", "x")]);
        d.keys("^ocells<Enter>");
        let screen = d.draw();
        let lines: Vec<_> = screen.lines().collect();
        assert!(lines[1].starts_with("╭─┤ Notes ├─") && lines[1].contains("╮╭─┤ bio / cells ├─"), "{screen}");
        assert!(lines[1].ends_with("─┤ saved ├─╮"), "{screen}");
        assert!(lines[29].starts_with("╰─┤ Ctrl+B Choose here ├─"), "{screen}");
        assert!(lines[29].contains("╯╰─┤ 2 words · 9 bytes ├─") && lines[29].ends_with(" ├─╯"), "{screen}");
        // Messages cover the bottom edge, and the writing stays where it was.
        let row = |screen: &str| screen.lines().position(|l| l.contains("two words"));
        let before = row(&screen);
        d.keys("^ ");
        let marking = d.draw();
        assert!(marking.lines().last().unwrap().contains("Use the arrows to select"), "{marking}");
        assert!(before.is_some() && row(&marking) == before, "{marking}");
        // Too small for boxes, or only wanting the writing.
        d.keys("<Esc>");
        d.screen = Terminal::new(TestBackend::new(69, 30)).unwrap();
        assert!(!d.draw().contains('╭') && d.draw().contains("bio / cells  saved"), "{}", d.draw());
        d.screen = Terminal::new(TestBackend::new(110, 30)).unwrap();
        d.keys("^e");
        assert!(!d.draw().contains('╭'), "{}", d.draw());
    }

    #[test]
    fn long_notes_have_a_scrollbar() {
        let long = "line\n".repeat(200);
        let mut d = desk(&[("long.md", &long), ("short.md", "line")]);
        let bar = |d: &mut Desk| -> String {
            let screen = d.draw();
            screen.lines().skip(2).take(27).map(|l| l.chars().last().unwrap()).collect()
        };
        d.keys("^oshort<Enter>");
        assert_eq!(bar(&mut d), "│".repeat(27));
        d.keys("^olong<Enter>");
        d.press(KeyCode::Home, KeyModifiers::CONTROL);
        let top = bar(&mut d);
        assert!(top.starts_with('█') && top.ends_with('│'), "{top}");
        d.press(KeyCode::End, KeyModifiers::CONTROL);
        let end = bar(&mut d);
        assert!(end.starts_with('│') && end.ends_with('█'), "{end}");
        // In between, it's at neither end.
        for _ in 0..100 {
            d.press(KeyCode::Up, KeyModifiers::NONE);
        }
        let middle = bar(&mut d);
        assert!(middle.starts_with('│') && middle.ends_with('│') && middle.contains(['█', '▀', '▄']), "{middle}");
    }

    #[test]
    fn draws_at_any_size() {
        let long = "# Title\n\n- [x] done and dusted\n> quote 漢字 e\u{301} 👩‍🔬\n---\n```\ncode\n```\n".repeat(20);
        let mut d = desk(&[("some class with a long name/a very long title for a note indeed.md", &long)]);
        d.keys("^o<Enter>");
        d.app.battery.1 = Some(Battery { percent: 100, watts: Some(12.3), usual_watts: Some(1.0), energy: Some(60.0), ..Battery::default() });
        for (w, h) in [(1, 1), (19, 3), (20, 4), (21, 5), (40, 8), (80, 11), (70, 16), (81, 25), (240, 67)] {
            d.screen = Terminal::new(TestBackend::new(w, h)).unwrap();
            for keys in ["", "^b", "<Esc>", "^fdone", "<Esc>", "^gdone", "<Esc>", "<F1>", "<Right>",
                "<Up>", "<Right>", "<Up>", "<Esc>", "^n", "zz", "<Enter>", "a title", "<Esc>", "^r", "<Esc>", "<F2>",
                "<Down>", "<End>", "<F1>", "<Esc>", "<Home>", "<Enter>", "^e", "<F1>", "<Esc>", "^d", "^e", "^ ",
                "<Up>", "<Esc>", "<End>", "x", "<F12>", "漢字", "<Enter>", "<F11>", "<F12>", "<F12>", "<F11>", "<F12>",
                "<F2>", "<F12>", "<F11>", "<F11>", "<F12>", "<Down>", "<Enter>"] {
                d.keys(keys);
                d.draw();
            }
        }
    }

    #[test]
    fn a_shell_under_the_note() {
        let mut d = desk(&[("n.md", "some words")]);
        d.run_in_shell("cat n.md; stty size; while read -r line; do echo \"got $line\"; done; printf bye");
        d.keys("^on<Enter><End>!");
        assert!(d.app.dirty());
        d.keys("<F12>");
        // It starts in the notes folder, with what was just typed already saved.
        let screen = d.until("9 76");
        assert_eq!(screen.matches("some words!").count(), 2, "{screen}");
        let lines: Vec<_> = screen.lines().collect();
        assert!(lines[0].contains(" F12  Back to writing"), "{screen}");
        assert!(lines[19].starts_with('│') && lines[19].contains("╭─┤ Shell ├─"), "{screen}");
        assert!(lines[29].contains("╰─┤ F12 Back  F11 Whole screen  Ctrl+PgUp Scroll ├─"), "{screen}");
        // Keys that mean something to nw go to the shell all the same.
        d.keys("hi *there*<Enter>^a^n<F2><Esc>");
        d.until("got hi *there*");
        assert!(d.app.popup.is_none() && !d.app.home && d.app.ed.text() == "some words!");
        d.keys("^u<F12> more");
        assert_eq!(d.app.ed.text(), "some words! more");
        assert!(d.draw().contains("F12 Go to the shell"));
        // It's all still there on coming back, until it ends.
        d.keys("<F12>^d");
        d.wait_for("the end", |app, screen| app.shell.is_none() && !screen.contains("Shell"));
        d.keys("?");
        assert_eq!(d.app.ed.text(), "some words! more?");
    }

    #[test]
    fn a_shell_on_the_whole_screen() {
        let mut d = home_desk(&[("n.md", "words")]);
        d.run_in_shell("while :; do stty size; read -r line; done");
        // From the home screen, which has no sidebar beside it.
        d.keys("<F12>");
        assert!(d.until("9 108").contains("Your notes are kept in"));
        d.keys("<F11><Enter>");
        assert!(!d.until("27 108").contains("Your notes are kept in"));
        // Then it takes turns with the note.
        d.keys("<F12>");
        assert!(d.app.home && d.draw().contains("Your notes are kept in") && !d.draw().contains("27 108"));
        d.keys("^on<Enter>");
        assert!(!d.draw().contains("Shell"));
        d.keys("<F12>");
        assert!(d.draw().contains("27 108") && !d.draw().contains("Notes"));
        d.keys("<F11>");
        assert!(d.draw().contains("words"));
        // So does a screen that's too small for both, even one without boxes.
        d.screen = Terminal::new(TestBackend::new(60, 12)).unwrap();
        d.draw();
        d.keys("<Enter>");
        assert!(d.until("10 60").contains("F12  Back"));
        d.keys("<F12>");
        assert!(d.draw().contains("words") && !d.draw().contains("10 60"));
        // Hiding it doesn't stop it.
        d.screen = Terminal::new(TestBackend::new(110, 30)).unwrap();
        assert!(d.draw().contains("10 60"));
        d.app.run(Command::HideShell);
        assert!(!d.draw().contains("10 60") && d.draw().contains("F12 brings it back"));
        d.keys("<F12>");
        assert!(d.draw().contains("10 60"));
        // Only wanting the writing hides it too.
        d.keys("<F12>^e");
        assert!(!d.draw().contains("10 60"));
        d.keys("<F12>");
        assert!(d.draw().contains("10 60") && !d.app.text_only);
    }

    #[test]
    fn programs_in_the_shell_can_change_the_note() {
        let mut d = desk(&[("n.md", "before")]);
        d.run_in_shell("read -r x; echo after > n.md; echo new > other.md; echo done; read -r x");
        d.keys("^on<Enter><F12><Enter>");
        d.wait_for("done", |app, screen| screen.contains("done") && app.look_at.is_some());
        // It shows up by itself soon after, without waiting for a key.
        assert!(d.app.sleep_for().unwrap() <= LOOK_AFTER);
        thread::sleep(LOOK_AFTER);
        d.app.tick();
        assert_eq!((d.app.ed.text(), d.app.look_at), ("after\n", None));
        fs::write(d.root.join("n.md"), "again").unwrap();
        d.keys("<F12>");
        assert_eq!(d.app.ed.text(), "again");
        assert!(d.draw().contains("other"));
    }

    #[test]
    fn quitting_asks_about_what_is_running() {
        let mut d = desk(&[("n.md", "")]);
        d.app.program = Some(("bash".into(), ["--norc", "--noprofile", "-i"].map(String::from).to_vec()));
        d.keys("^on<Enter><F12>PS1='ready> '<Enter>");
        d.until("\nready> ".trim_start());
        // One that's only waiting can go.
        d.wait_for("a prompt", |app, _| app.running().is_none());
        d.keys("sleep 1234<Enter>");
        let end = Instant::now() + Duration::from_secs(20);
        while d.app.running().as_deref() != Some("sleep") {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(10));
        }
        d.keys("<F12>^q");
        assert!(d.draw().contains("“sleep” is still running in the shell. Quit anyway?") && !d.app.done);
        d.keys("<Esc>");
        // Nor does the 0/0 joke stop it.
        d.keys("0/0=");
        assert!(!d.app.done && d.app.ed.text() == "0/0=" && d.draw().contains("divide by zero"), "{}", d.draw());
        d.keys("^k0/0<Enter>");
        assert!(!d.app.done);
        d.keys("<Esc>^q<Enter>");
        assert!(d.app.done && !d.app.crashed);
        assert_eq!(d.read("n.md"), "0/0=");

        let mut d = desk(&[]);
        d.app.program = Some(("bash".into(), ["--norc", "--noprofile", "-i"].map(String::from).to_vec()));
        d.keys("<F12>");
        d.until("$ ");
        d.keys("<F12>^q");
        assert!(d.app.done);
    }

    /// Hears everything in one go, and one more thing when told to stop.
    const TALK: &str = "echo ready; echo 'text 0.5 Cells divide.'; echo 'text 1.0 Any questions?';
        read stop; echo 'text 1.0 Good.'; cat > /dev/null";

    /// The note without the time it was heard.
    fn heard(text: &str) -> String {
        let Some((before, after)) = text.split_once(" · ") else { return text.to_owned() };
        assert!(before.ends_with(|c: char| c.is_ascii_digit()) && before.as_bytes()[before.len() - 3] == b':');
        before[..before.len() - 5].to_owned() + after
    }

    #[test]
    fn writes_down_what_is_said() {
        let mut d = desk(&[("n.md", "# Cells\n")]);
        d.hear(&TALK.replace("; cat > /dev/null", ""));
        d.keys("^on<Enter><Down>");
        assert!(!d.draw().contains("Listening"));
        d.keys("^l");
        assert!(d.draw().contains("• Loading"));
        d.until("Any questions?");
        assert_eq!(heard(d.app.ed.text()), "# Cells\n\n> Cells divide. Any questions?\n\n");
        let screen = d.draw();
        assert!(screen.lines().next().unwrap().contains("• Listening"), "{screen}");
        // Typing goes below it, and undo only takes back what was typed.
        d.keys("ok 12/4");
        d.keys("^l");
        assert!(d.draw().contains("• Finishing"));
        let screen = d.until("Stopped listening");
        assert!(!screen.contains("• Finishing"), "{screen}");
        assert_eq!(heard(d.app.ed.text()), "# Cells\n\n> Cells divide. Any questions? Good.\n\nok 12/4");
        d.keys("^z^z^z^z^z^z^z^s");
        assert_eq!(heard(&d.read("n.md")), "# Cells\n\n> Cells divide. Any questions? Good.\n\n");
    }

    #[test]
    fn hearing_something_does_not_get_in_the_way() {
        let mut d = desk(&[("n.md", "a 1\n\na 2\n")]);
        d.keys("^on<Enter>^l");
        let say = |d: &mut Desk, words: &str| d.app.handle(Event::Heard(1, Heard::Words(0.5, words.into())));
        // The answer to a sum stays there to use.
        for _ in 0..3 {
            d.keys("<Down>");
        }
        d.keys("12/4=");
        say(&mut d, "One.");
        assert!(d.draw().contains("Add to note"));
        d.keys("<Tab>");
        assert!(d.app.ed.text().ends_with(" · One.\n\n12/4=3"));
        // So does one being worked out.
        d.keys("<Enter>20/4");
        d.app.glance_at = None;
        d.app.glance();
        say(&mut d, "Two.");
        d.wait_for("the answer", |app, _| app.grey() == Some(" = 5"));
        // Small letters stay small, and searching stays on what it found.
        d.keys("<Enter>x^u");
        say(&mut d, "Three.");
        d.keys("2");
        assert!(d.app.ed.text().ends_with("x²"), "{}", d.app.ed.text());
        d.keys("<Enter>^fa <Enter>");
        let at = |d: &Desk| d.app.ed.text()[..d.app.ed.cursor()].to_owned();
        let found = at(&d);
        say(&mut d, "A a a.");
        assert!(d.draw().contains("2 of 4") && at(&d) == found, "{}", d.draw());
        // Anything from one that has been stopped is ignored.
        let text = d.app.ed.text().to_owned();
        d.app.handle(Event::Heard(7, Heard::Words(0.5, "Old.".into())));
        d.app.handle(Event::Heard(7, Heard::Gone(true)));
        assert!(d.app.ed.text() == text && d.app.hearing.is_some());
    }

    #[test]
    fn keeps_listening_for_the_note_it_started_in() {
        let mut d = desk(&[("Bio/cells.md", "cells"), ("Chem/acids.md", "acids")]);
        d.keys("^ocells<Enter><End>^l^oacids<Enter>");
        let say = |d: &mut Desk, words: &str| d.app.handle(Event::Heard(1, Heard::Words(0.5, words.into())));
        d.app.handle(Event::Heard(1, Heard::Ready));
        say(&mut d, "One.");
        assert!(d.draw().contains("• Listening for another note"));
        assert_eq!((d.app.ed.text(), heard(&d.read("Bio/cells.md"))), ("acids", "cells\n\n> One.\n\n".into()));
        // It follows the note when that's renamed.
        let from = d.root.join("Bio/cells.md");
        d.app.relocate(&from, "Bio", "mitosis").unwrap();
        say(&mut d, "Two.");
        d.keys("^omitosis<Enter>");
        assert_eq!(heard(d.app.ed.text()), "cells\n\n> One. Two.\n\n");
        // The cursor is still below it all.
        d.keys("hi");
        say(&mut d, "Three.");
        assert_eq!(heard(d.app.ed.text()), "cells\n\n> One. Two. Three.\n\nhi");
        // It stays on from the home screen, and stopping it doesn't leave there.
        d.keys("<F2>");
        assert!(d.draw().contains("• Listening"));
        d.keys("^l");
        assert!(d.app.home && d.draw().contains("• Finishing"));
        d.keys("^l");
        assert!(d.app.home && d.app.hearing.is_none() && !d.draw().contains("• Finishing"));
        // The trash stops it.
        d.keys("<Enter>^l");
        assert!(d.app.hearing.is_some());
        d.app.run(Command::Trash);
        d.keys("<Enter>");
        assert!(d.app.hearing.is_none() && d.app.message.as_ref().is_some_and(|m| m.text.contains("trash")));
    }

    #[test]
    fn quitting_waits_for_the_last_words() {
        let mut d = desk(&[("n.md", "")]);
        d.hear(&TALK.replace("; cat > /dev/null", ""));
        d.keys("^on<Enter>^l");
        d.until("Any questions?");
        // The 0/0 joke doesn't cut it off.
        d.keys("0/0=");
        assert!(!d.app.done);
        d.keys("^q");
        assert!(!d.app.done && d.draw().contains("Writing down the last of what was said"));
        let end = Instant::now() + Duration::from_secs(20);
        while !d.app.done {
            let event = d.jobs.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap();
            d.app.handle(event);
        }
        assert_eq!(heard(&d.read("n.md")), "> Cells divide. Any questions? Good.\n\n0/0=");

        // Unless it's asked twice.
        let mut d = desk(&[("n.md", "")]);
        d.keys("^on<Enter>^l^q");
        assert!(!d.app.done);
        d.keys("^q");
        assert!(d.app.done && d.app.hearing.is_none());
        // Sleeping and shutting down wait as well.
        for then in [Then::Sleep, Then::PowerOff] {
            let mut d = desk(&[("n.md", "")]);
            d.keys("^l");
            d.app.leave(then);
            assert!(d.app.hearing.as_ref().is_some_and(|h| h.stopping && h.then == Some(then)));
        }
    }

    #[test]
    fn says_why_it_cannot_listen() {
        let mut d = desk(&[("n.md", "")]);
        for (script, says) in [
            ("echo error No microphone found; exit 1", "No microphone found"),
            ("echo end Stopped for a reason", "Stopped for a reason"),
            ("echo what went wrong >&2; exit 3", "Listening stopped by mistake"),
        ] {
            d.hear(script);
            d.keys("^l");
            d.until(says);
            assert!(d.app.hearing.is_none());
        }
        assert_eq!(fs::read_to_string(d.app.ear_log()).unwrap(), "what went wrong\n");
        d.app.ear = Some(("/no/such/program".into(), Vec::new()));
        d.keys("^l");
        assert!(d.draw().contains("nw-listen isn't installed"));
    }

    #[test]
    fn listening_shows_everywhere() {
        let mut d = desk(&[("n.md", "words")]);
        d.keys("^l");
        d.app.handle(Event::Heard(1, Heard::Ready));
        for (width, height) in [(160, 45), (110, 30), (80, 24), (50, 12), (40, 7), (20, 4)] {
            d.screen = Terminal::new(TestBackend::new(width, height)).unwrap();
            for keys in ["", "<F2>", "^e", "<Down>", "^e", "<F11>", "<F11>", "<F12>", "<Esc>", "<Esc>", "^f", "<Esc>"] {
                d.keys(keys);
                let screen = d.draw();
                assert!(screen.contains("• Listening"), "{keys} at {width} by {height}:\n{screen}");
            }
            // It never wakes anything by itself.
            d.keys("^e");
            assert_eq!(d.app.sleep_for(), None);
            d.keys("^e");
        }
    }

    #[test]
    fn a_shell_that_cannot_start() {
        let mut d = desk(&[]);
        d.app.program = Some(("/no/such/shell".into(), Vec::new()));
        d.keys("<F12>");
        assert!(d.draw().contains("Couldn't start a shell") && d.app.writing() && !d.app.shell_shown);
        d.keys("fine");
        assert_eq!(d.app.ed.text(), "fine");
    }

    #[test]
    fn looking_back_through_the_shell() {
        let mut d = desk(&[]);
        d.run_in_shell("for i in $(seq 100 199); do echo \"line $i\"; done; read -r x; printf '\\033[?1049hfull'; read -r x");
        d.keys("<F12>");
        assert!(!d.until("line 199").contains("line 150"));
        for _ in 0..5 {
            d.press(KeyCode::PageUp, KeyModifiers::CONTROL);
        }
        let screen = d.draw();
        assert!(screen.contains("line 150") && screen.contains("┤ ↑ 45 lines back ├"), "{screen}");
        d.press(KeyCode::PageDown, KeyModifiers::CONTROL);
        assert!(d.draw().contains("36 lines back"));
        // Typing goes back to the end.
        d.keys("x");
        assert!(d.draw().contains("line 199") && !d.draw().contains("lines back"));
        d.keys("<Enter>");
        d.until("full");
        d.press(KeyCode::PageUp, KeyModifiers::CONTROL);
        assert!(d.draw().contains("full") && !d.draw().contains("lines back"));
    }

    #[test]
    fn the_shell_answers_and_copies() {
        let mut d = desk(&[]);
        let back = d.app.theme.rgb(crate::theme::Slot::Back);
        // What's the background colour, where is the cursor, and copy "hello".
        d.run_in_shell(concat!(
            "stty raw -echo; printf '\\033]2;A title\\007\\033]52;c;aGVsbG8=\\007\\033]11;?\\007'; ",
            "head -c 24 | tr -d '\\033\\007'; printf '\\033[6n'; head -c 7 | tr -d '\\033'; ",
            "printf '\\033[?2004h ok'; head -c 17 | tr '\\033' '!'; stty -raw; read -r x",
        ));
        d.keys("<F12>");
        let screen = d.until("ok");
        let twice = |n: u8| format!("{n:02x}{n:02x}");
        let color = format!("]11;rgb:{}/{}/{}", twice(back.0), twice(back.1), twice(back.2));
        assert!(screen.contains(&format!("{color}[1;23R ok")), "{screen}");
        assert!(screen.contains("┤ Shell / A title ├"), "{screen}");
        assert_eq!(d.app.ed.clipboard, "hello");
        // What was copied can be pasted back, marked as pasted because it asked for that.
        d.press(KeyCode::Insert, KeyModifiers::SHIFT);
        d.until("![200~hello![201~");
    }

    /// Hammer the whole app with random keys: it must not panic, and what is on disk
    /// must match what is on screen after saving.
    #[test]
    fn random_keys() {
        // Side by side, because it's slow.
        std::thread::scope(|scope| {
            for seed in [7, 99, 2024, 31337] {
                scope.spawn(move || press_random_keys(seed));
            }
        });
    }

    fn press_random_keys(mut seed: u64) {
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut d = desk(&[("a/one.md", "# one\n- [ ] x\n"), ("b/two.md", "two\n\ntwo"), ("three.md", "")]);
        d.hear("echo ready; for n in 1 2 3 4; do echo text $n one.; echo text 9 漢 two; done; read x; echo text 0.1 end");
        let plain = [
            KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Right, KeyCode::Home, KeyCode::End,
            KeyCode::PageUp, KeyCode::PageDown, KeyCode::Enter, KeyCode::Esc, KeyCode::Tab, KeyCode::BackTab,
            KeyCode::Backspace, KeyCode::Delete, KeyCode::F(1), KeyCode::F(2), KeyCode::F(11), KeyCode::F(12),
        ];
        for i in 0..3000 {
            let (code, mods) = match next(10) {
                0..=3 => (plain[next(plain.len())], KeyModifiers::NONE),
                4 => (plain[next(8)], KeyModifiers::SHIFT),
                5 | 6 => {
                    let c = b"abcdefghjlmnoprstuvwxyz "[next(24)] as char;
                    (KeyCode::Char(c), KeyModifiers::CONTROL)
                }
                _ => {
                    let c = ['a', 'n', '2', ' ', '-', '#', '*', '`', '漢', '\u{301}', 'd', 'w', '=', '/', '0'][next(15)];
                    (KeyCode::Char(c), KeyModifiers::NONE)
                }
            };
            // Leave the machine itself alone: no sleeping, shutting down or real jobs.
            if let Some(Popup::Menu(m)) = &d.app.popup
                && matches!(MENUS[m.menu].1[m.item].0, Command::Sleep | Command::PowerOff | Command::Sync
                    | Command::Usb | Command::Wifi | Command::Agree | Command::Dimmer | Command::Brighter)
            {
                d.app.popup = None;
            }
            // Nor any folders outside the test's own.
            if matches!(&d.app.popup, Some(Popup::Ask(Ask { question: Question::Folder, .. }))) {
                d.app.popup = None;
            }
            d.press(code, mods);
            while let Ok(event) = d.jobs.try_recv() {
                d.app.handle(event);
            }
            // Anything the shell is asked to do has to leave the note alone.
            if i % 50 == 0 {
                assert!(d.app.save());
                if d.app.doc.path.exists() {
                    assert_eq!(fs::read_to_string(&d.app.doc.path).unwrap(), d.app.ed.text());
                }
            }
        }
    }
}
