//! What happens when the window nw is in goes away.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::Command;
use std::ptr::null_mut;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn closing_the_window_saves_and_does_not_crash() {
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("note.md");
    fs::write(&note, "").unwrap();

    let (mut ours, mut theirs) = (0, 0);
    let size = libc::winsize { ws_row: 40, ws_col: 120, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: every pointer is either to something above or null, which openpty allows.
    assert_eq!(unsafe { libc::openpty(&mut ours, &mut theirs, null_mut(), null_mut(), &size) }, 0);
    // SAFETY: openpty has just opened these, and nothing else owns them.
    let (ours, theirs) = unsafe { (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
    // SAFETY: these only change how our end works: nw doesn't get a copy of it, and reading from it
    // doesn't wait.
    unsafe {
        libc::fcntl(ours.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(ours.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK);
    }

    let mut nw = Command::new(env!("CARGO_BIN_EXE_nw"));
    nw.arg(&note)
        .env("NW_DIR", dir.path())
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("TERM", "xterm-256color")
        .stdin(theirs.try_clone().unwrap())
        .stdout(theirs.try_clone().unwrap())
        .stderr(theirs);
    // SAFETY: these calls are allowed between fork and exec.
    unsafe {
        nw.pre_exec(|| {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY, 0);
            Ok(())
        });
    }
    let mut child = nw.spawn().unwrap();
    // Otherwise this keeps the other end open too.
    drop(nw);

    let end = Instant::now() + Duration::from_secs(20);
    let wait = || {
        assert!(Instant::now() < end, "nw took too long");
        thread::sleep(Duration::from_millis(5));
    };
    let mut window = File::from(ours);
    let mut shown = Vec::new();
    let mut until = |window: &mut File, text: &str| {
        let mut some = [0; 4096];
        while !String::from_utf8_lossy(&shown).contains(text) {
            match window.read(&mut some) {
                Ok(n) => shown.extend(&some[..n]),
                Err(_) => wait(),
            }
        }
    };
    // Once nw has the screen to itself, anything typed shows up only if nw puts it there.
    until(&mut window, "\x1b[?1049h");
    window.write_all("Ω".as_bytes()).unwrap();
    // Close it as soon as that's there, which is before it would be saved anyway.
    until(&mut window, "Ω");
    assert_eq!(fs::read_to_string(&note).unwrap(), "");
    drop(window);

    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        wait();
    };
    assert_eq!(status.signal(), None, "nw crashed");
    assert_eq!(fs::read_to_string(&note).unwrap(), "Ω");
}
