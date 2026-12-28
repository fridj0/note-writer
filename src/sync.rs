//! Keeps versions of the notes folder in git and exchanges them with GitHub.

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use crate::library::TRASH;

fn git(root: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(root)
        // Give up on a dead connection, and never stop to ask for a passphrase.
        .args(["-c", "http.lowSpeedLimit=500", "-c", "http.lowSpeedTime=15"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=10")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "git isn't installed".to_owned())
}

/// Run git and return what it printed, or its last line of complaint.
fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = git(root, args)?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let line = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("git failed");
    Err(line.trim().to_owned())
}

fn ok(root: &Path, args: &[&str]) -> bool {
    git(root, args).is_ok_and(|o| o.status.success())
}

/// Save a version of every note, then swap changes with GitHub if it is set up.
/// `stamp` is the date and time to label the version with.
pub fn sync(root: &Path, stamp: &str) -> Result<String, String> {
    prepare(root)?;
    let mut identity = Vec::new();
    if !ok(root, &["config", "user.email"]) || !ok(root, &["config", "user.name"]) {
        identity = vec!["-c", "user.name=nw", "-c", "user.email=nw@localhost"];
    }
    let with_identity = |args: &[&'static str], last: &str| {
        let mut all = identity.clone();
        all.extend(args);
        all.push(last);
        run(root, &all)
    };

    run(root, &["add", "-A"])?;
    if !ok(root, &["diff", "--cached", "--quiet"]) {
        with_identity(&["commit", "-q", "-m"], &format!("Notes, {stamp}"))?;
    }

    let remotes = run(root, &["remote"])?;
    let Some(remote) = remotes.lines().next() else {
        return Ok("Saved a version here. GitHub isn't set up yet (see the README)".into());
    };
    if let Err(e) = run(root, &["fetch", "-q", remote]) {
        return Err(format!("Saved a version here, but {}", explain(&e)));
    }
    let branch = run(root, &["symbolic-ref", "--short", "HEAD"])?;
    let theirs = format!("{remote}/{branch}");
    if ok(root, &["rev-parse", "-q", "--verify", &theirs])
        && with_identity(&["merge", "-q", "--no-edit", "--allow-unrelated-histories"], &theirs)
            .is_err()
    {
        let clashes = run(root, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
        let _ = run(root, &["merge", "--abort"]);
        let name = clashes.lines().next().unwrap_or("a note").to_owned();
        return Err(format!("Not synced: {name} changed here and on GitHub in ways that clash"));
    }
    if !ok(root, &["rev-parse", "-q", "--verify", "HEAD"]) {
        return Ok("There are no notes to sync yet".into());
    }
    match run(root, &["push", "-q", "-u", remote, &branch]) {
        Ok(_) => Ok("Synced with GitHub".into()),
        Err(e) => Err(format!("Saved a version here, but {}", explain(&e))),
    }
}

fn prepare(root: &Path) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    fs::create_dir_all(root).map_err(text)?;
    if !root.join(".git").exists() {
        run(root, &["init", "-q", "-b", "main"])?;
    }
    let info = run(root, &["rev-parse", "--absolute-git-dir"])? + "/info";
    fs::create_dir_all(&info).map_err(text)?;
    let ensure = |file: &str, line: &str| {
        let path = format!("{info}/{file}");
        let mut now = fs::read_to_string(&path).unwrap_or_default();
        if now.lines().any(|l| l == line) {
            return Ok(());
        }
        if !now.is_empty() && !now.ends_with('\n') {
            now.push('\n');
        }
        fs::write(&path, format!("{now}{line}\n")).map_err(text)
    };
    ensure("exclude", &format!("/{TRASH}/"))?;
    ensure("exclude", ".*.nw-tmp")?;
    // If the same lines changed in both places, keep both rather than failing.
    ensure("attributes", "*.md merge=union")
}

fn explain(error: &str) -> &'static str {
    let e = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
    if has(&["could not read username", "authentication", "permission denied", "403"]) {
        "GitHub didn't accept the sign-in. Run: gh auth login"
    } else if has(&["not found", "does not appear"]) {
        "that GitHub repository wasn't found"
    } else {
        "couldn't reach GitHub. Is Wi-Fi on?"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Setup {
        dir: tempfile::TempDir,
    }

    impl Setup {
        /// Two copies of the notes, sharing one stand-in for GitHub.
        fn new() -> Setup {
            let dir = tempfile::tempdir().unwrap();
            run(dir.path(), &["init", "-q", "--bare", "-b", "main", "hub"]).unwrap();
            let s = Setup { dir };
            for name in ["laptop", "desktop"] {
                prepare(&s.at(name)).unwrap();
                run(&s.at(name), &["remote", "add", "origin", "../hub"]).unwrap();
            }
            s
        }

        fn at(&self, name: &str) -> std::path::PathBuf {
            self.dir.path().join(name)
        }

        fn write(&self, name: &str, text: &str) {
            let p = self.at(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.at(name)).unwrap()
        }

        fn sync(&self, name: &str) -> Result<String, String> {
            sync(&self.at(name), "today")
        }
    }

    #[test]
    fn works_without_github() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.md"), "x").unwrap();
        assert!(sync(dir.path(), "today").unwrap().contains("isn't set up"));
        assert_eq!(run(dir.path(), &["log", "--format=%s"]).unwrap(), "Notes, today");
        // Nothing new means no empty version.
        sync(dir.path(), "later").unwrap();
        assert_eq!(run(dir.path(), &["rev-list", "--count", "HEAD"]).unwrap(), "1");
    }

    #[test]
    fn exchanges_notes() {
        let s = Setup::new();
        assert!(s.sync("laptop").unwrap().contains("no notes"));
        s.write("laptop/bio/a.md", "from laptop\n");
        s.write("laptop/.trash/old.md", "gone\n");
        assert_eq!(s.sync("laptop").unwrap(), "Synced with GitHub");
        s.write("desktop/b.md", "from desktop\n");
        s.sync("desktop").unwrap();
        s.sync("laptop").unwrap();
        assert_eq!(s.read("desktop/bio/a.md"), "from laptop\n");
        assert_eq!(s.read("laptop/b.md"), "from desktop\n");
        assert!(!s.at("desktop/.trash").exists());
    }

    #[test]
    fn keeps_both_sides_of_the_same_line() {
        let s = Setup::new();
        s.write("laptop/a.md", "top\nmiddle\nend\n");
        s.sync("laptop").unwrap();
        s.sync("desktop").unwrap();
        s.write("laptop/a.md", "top\nlaptop\nend\n");
        s.write("desktop/a.md", "top\ndesktop\nend\n");
        s.sync("laptop").unwrap();
        s.sync("desktop").unwrap();
        let merged = s.read("desktop/a.md");
        assert!(merged.contains("laptop") && merged.contains("desktop"), "{merged}");
        assert!(!merged.contains("<<<<"));
    }

    #[test]
    fn a_clash_it_cannot_merge_loses_nothing() {
        let s = Setup::new();
        s.write("laptop/a.md", "one\n");
        s.sync("laptop").unwrap();
        s.sync("desktop").unwrap();
        fs::remove_file(s.at("laptop/a.md")).unwrap();
        s.write("desktop/a.md", "one\ntwo\n");
        s.sync("laptop").unwrap();
        let err = s.sync("desktop").unwrap_err();
        assert!(err.contains("a.md"), "{err}");
        assert_eq!(s.read("desktop/a.md"), "one\ntwo\n");
    }

    #[test]
    fn unreachable_github_still_saves_a_version() {
        let s = Setup::new();
        s.write("laptop/a.md", "x");
        run(&s.at("laptop"), &["remote", "set-url", "origin", "https://127.0.0.1:1/x"]).unwrap();
        let err = s.sync("laptop").unwrap_err();
        assert!(err.contains("Is Wi-Fi on?"), "{err}");
        assert!(ok(&s.at("laptop"), &["rev-parse", "HEAD"]));
    }
}
