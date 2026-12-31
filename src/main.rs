//! nw: a small, low-power note writer for the Linux text console.

mod answers;
mod app;
mod calc;
mod console;
mod editor;
mod eggs;
mod known;
mod letters;
mod library;
mod md;
mod script;
mod settings;
mod shell;
mod store;
mod sync;
mod system;
mod theme;
mod ui;
mod usb;
mod view;
mod words;

use std::env;
use std::io::stdout;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste};
use ratatui::crossterm::execute;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use app::{App, Event, State};
use console::Console;
use settings::{Settings, notes_folder};

/// The shortest time between drawing one lot of output from the shell and the next.
const FRAME: Duration = Duration::from_millis(33);

const HELP: &str = "\
nw - a small note writer

  nw            start at the home screen
  nw FILE       open or start a particular file

Notes are kept in ~/notes, unless you choose another folder inside nw or set $NW_DIR.
Inside nw, use the arrow keys and Enter to choose things, and Esc for the menus.
";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let file = args.next();
    match file.as_ref().and_then(|f| f.to_str()) {
        Some("-h" | "--help") => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some("-V" | "--version") => {
            println!("nw {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(f) if f.starts_with('-') => {
            eprint!("nw doesn't have an option called {f}.\n\n{HELP}");
            return ExitCode::FAILURE;
        }
        _ => {}
    }
    match start(file.map(PathBuf::from)) {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => {
            // Not a real crash. It looks like one because someone asked for 0/0.
            eprintln!("Segmentation fault (core dumped)");
            ExitCode::from(139)
        }
        Err(e) => {
            eprintln!("nw: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Runs nw until it is closed. Says whether it should look like a crash.
fn start(file: Option<PathBuf>) -> Result<bool, String> {
    let home = env::home_dir().ok_or("couldn't find your home folder")?;
    let set = |name: &str| env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let settings = Settings::load(
        set("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("nw/settings"),
        home.clone(),
    );
    let root = notes_folder(set("NW_DIR"), settings.notes.clone(), &home);
    let root = std::path::absolute(root).map_err(|e| e.to_string())?;
    let state = set("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state")).join("nw/state");
    let file = file.map(std::path::absolute).transpose().map_err(|e| e.to_string())?;

    let on_console = console::detect();
    let console = on_console.then(|| Console::start(State::load(&state).font, settings.theme));
    let (events, inbox) = mpsc::channel();
    // Open the note before touching the screen, so that any error can be read.
    let mut app = App::new(root, file, state, settings, events.clone(), console)?;

    let mut terminal = ratatui::try_init().map_err(|e| format!("this needs a terminal ({e})"))?;
    if !on_console {
        // Lets pasted text arrive in one piece, instead of as typing.
        let _ = execute!(stdout(), EnableBracketedPaste);
    }
    let result = catch_unwind(AssertUnwindSafe(|| run(&mut app, &mut terminal, events, inbox)));
    if !on_console {
        let _ = execute!(stdout(), DisableBracketedPaste);
    }
    ratatui::restore();
    let result = result.unwrap_or_else(|_| {
        // A bug in nw shouldn't cost any writing.
        app.save();
        Err("something went wrong, sorry. Your note was saved first if it could be".into())
    });
    result.map(|()| app.crashed)
}

fn run(
    app: &mut App,
    terminal: &mut ratatui::DefaultTerminal,
    events: Sender<Event>,
    inbox: mpsc::Receiver<Event>,
) -> Result<(), String> {
    listen(events, app.theme.console).map_err(|e| e.to_string())?;
    let mut typed = false;
    while !app.done {
        if std::mem::take(&mut app.repaint) {
            // The console only shows new colours on what's drawn after they change.
            terminal.clear().map_err(|e| e.to_string())?;
        }
        terminal.draw(|frame| ui::draw(frame, app)).map_err(|e| e.to_string())?;
        let drawn = Instant::now();
        // Nothing runs until a key is pressed, a save is due, the clock changes, or the shell
        // prints something.
        let first = match app.sleep_for() {
            Some(wait) => inbox.recv_timeout(wait),
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let mut next = match first {
            Err(RecvTimeoutError::Disconnected) => Some(Event::Stop),
            first => first.ok(),
        };
        // Take everything that is waiting before drawing once. Programs in the shell can print
        // far faster than anyone reads, so wait for more of that, but show what a key did at once.
        let mut soon = next.is_none();
        while !app.done && let Some(event) = next {
            soon |= match event {
                Event::Shell(_) => std::mem::take(&mut typed),
                Event::Term(_) => {
                    typed = true;
                    true
                }
                _ => true,
            };
            app.handle(event);
            let wait = if soon { Duration::ZERO } else { FRAME.saturating_sub(drawn.elapsed()) };
            next = inbox.recv_timeout(wait).ok();
        }
        app.tick();
    }
    Ok(())
}

/// Pass on keys, and requests to stop, from threads that sleep until there is one.
fn listen(events: Sender<Event>, on_console: bool) -> std::io::Result<()> {
    let mut signals = Signals::new([SIGTERM, SIGHUP, SIGINT])?;
    let stop = events.clone();
    thread::spawn(move || {
        for _ in signals.forever() {
            let _ = stop.send(Event::Stop);
        }
    });
    thread::spawn(move || {
        while let Ok(event) = event::read() {
            let event = if on_console { console::with_held_keys(event) } else { event };
            if events.send(Event::Term(event)).is_err() {
                return;
            }
        }
        // The terminal has gone.
        let _ = events.send(Event::Stop);
    });
    Ok(())
}
