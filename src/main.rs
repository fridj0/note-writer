//! nw: a small, low-power note writer for the Linux text console.

mod answers;
mod app;
mod calc;
mod console;
mod editor;
mod eggs;
mod hear;
mod known;
mod letters;
mod library;
mod md;
mod portal;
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
use std::io::{Write, stderr, stdout};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::Backend;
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
  nw --agree    agree to the terms of the Wi-Fi you're on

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
        Some("--agree") => {
            let done = state_folder().and_then(|folder| portal::agree(&folder));
            let (Ok(text) | Err(text)) = &done;
            println!("{text}");
            return if done.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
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
            say("Segmentation fault (core dumped)");
            ExitCode::from(139)
        }
        Err(e) => {
            say(&format!("nw: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Print something after nw has closed. If its window has gone too, nobody is there to read it,
/// and `eprintln!` would crash.
fn say(text: &str) {
    let _ = writeln!(stderr(), "{text}");
}

/// A folder chosen with this environment variable, if it's set.
fn chosen(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home_folder() -> Result<PathBuf, String> {
    env::home_dir().ok_or("couldn't find your home folder".into())
}

fn state_folder() -> Result<PathBuf, String> {
    Ok(chosen("XDG_STATE_HOME").map_or_else(|| home_folder().map(|h| h.join(".local/state")), Ok)?.join("nw"))
}

/// Runs nw until it is closed. Says whether it should look like a crash.
fn start(file: Option<PathBuf>) -> Result<bool, String> {
    let home = home_folder()?;
    let settings = Settings::load(
        chosen("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("nw/settings"),
        home.clone(),
    );
    let root = notes_folder(chosen("NW_DIR"), settings.notes.clone(), &home);
    let root = std::path::absolute(root).map_err(|e| e.to_string())?;
    let state = state_folder()?.join("state");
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
    // Neither a bug in nw nor its window closing should cost any writing.
    app.save();
    if ratatui::try_restore().is_err() {
        // The window has gone. Dropping this would try to print a complaint to it, and crash.
        std::mem::forget(terminal);
    }
    let result = result.unwrap_or_else(|_| {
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
            redraw_all(terminal).map_err(|e| e.to_string())?;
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

/// Wipe the screen, so that the next draw draws everything.
///
/// `Terminal::clear` does this too, but asks the terminal where the cursor is first. The answer
/// arrives as if it were typed, and the thread that reads keys has those, so it never gets here.
fn redraw_all<B: Backend>(terminal: &mut Terminal<B>) -> Result<(), B::Error> {
    let size = terminal.size()?;
    terminal.resize(size.into())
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

#[cfg(test)]
mod tests {
    use std::io;

    use ratatui::backend::{ClearType, TestBackend, WindowSize};
    use ratatui::buffer::Cell;
    use ratatui::layout::{Position, Size};

    use super::*;

    /// A screen that never says where its cursor is, which is how it goes while nw reads keys.
    struct Silent(TestBackend);

    impl Backend for Silent {
        type Error = io::Error;

        fn get_cursor_position(&mut self) -> io::Result<Position> {
            Err(io::Error::other("no answer"))
        }

        fn draw<'a, I: Iterator<Item = (u16, u16, &'a Cell)>>(&mut self, content: I) -> io::Result<()> {
            self.0.draw(content).map_err(|e| match e {})
        }

        fn hide_cursor(&mut self) -> io::Result<()> {
            self.0.hide_cursor().map_err(|e| match e {})
        }

        fn show_cursor(&mut self) -> io::Result<()> {
            self.0.show_cursor().map_err(|e| match e {})
        }

        fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
            self.0.set_cursor_position(position).map_err(|e| match e {})
        }

        fn clear(&mut self) -> io::Result<()> {
            self.0.clear().map_err(|e| match e {})
        }

        fn clear_region(&mut self, part: ClearType) -> io::Result<()> {
            self.0.clear_region(part).map_err(|e| match e {})
        }

        fn size(&self) -> io::Result<Size> {
            self.0.size().map_err(|e| match e {})
        }

        fn window_size(&mut self) -> io::Result<WindowSize> {
            self.0.window_size().map_err(|e| match e {})
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.flush().map_err(|e| match e {})
        }
    }

    #[test]
    fn redraws_everything_without_asking_where_the_cursor_is() {
        let mut terminal = Terminal::new(Silent(TestBackend::new(5, 1))).unwrap();
        let draw = |terminal: &mut Terminal<Silent>| {
            terminal.draw(|frame| frame.render_widget("notes", frame.area())).unwrap();
        };
        draw(&mut terminal);
        redraw_all(&mut terminal).unwrap();
        terminal.backend().0.assert_buffer_lines(["     "]);
        draw(&mut terminal);
        terminal.backend().0.assert_buffer_lines(["notes"]);
    }
}
