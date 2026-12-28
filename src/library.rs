//! The notes folder: one sub-folder per class, one Markdown file per note.

use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::NaiveDate;

use crate::editor::find_in;
use crate::store::{Document, unused_path};

pub const TRASH: &str = ".trash";

pub struct Note {
    pub path: PathBuf,
    /// The top-level folder, or empty for notes that aren't in one.
    pub class: String,
    pub title: String,
    modified: SystemTime,
}

impl Note {
    /// "class/title".
    pub fn full_name(&self) -> String {
        if self.class.is_empty() {
            self.title.clone()
        } else {
            format!("{}/{}", self.class, self.title)
        }
    }
}

pub struct Library {
    pub root: PathBuf,
    /// Newest first.
    pub notes: Vec<Note>,
    pub classes: Vec<String>,
}

impl Library {
    pub fn open(root: PathBuf) -> Library {
        let mut lib = Library { root, notes: Vec::new(), classes: Vec::new() };
        lib.refresh();
        lib
    }

    pub fn refresh(&mut self) {
        self.notes.clear();
        self.classes.clear();
        let mut folders = vec![self.root.clone()];
        while let Some(dir) = folders.pop() {
            // A folder that can't be read is skipped; the rest are still listed.
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = entry.path();
                if name.starts_with('.') {
                    continue;
                }
                let Ok(meta) = fs::metadata(&path) else { continue };
                if meta.is_dir() {
                    if dir == self.root {
                        self.classes.push(name);
                    }
                    // Links to folders could loop, so only follow real ones.
                    if entry.file_type().is_ok_and(|t| t.is_dir()) {
                        folders.push(path);
                    }
                } else if is_note(&path) {
                    let (class, title) = self.name_of(&path);
                    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    self.notes.push(Note { path, class, title, modified });
                }
            }
        }
        self.classes.sort_by_key(|c| c.to_lowercase());
        self.notes
            .sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.title.cmp(&a.title)));
    }

    /// Class and title for a path. Files outside the notes folder have no class.
    pub fn name_of(&self, path: &Path) -> (String, String) {
        let bare = path.with_extension("");
        let rel = match bare.strip_prefix(&self.root) {
            Ok(rel) => rel.to_string_lossy().into_owned(),
            Err(_) => return (String::new(), file_name(path)),
        };
        match rel.split_once('/') {
            Some((class, title)) => (class.to_owned(), title.to_owned()),
            None => (String::new(), rel),
        }
    }

    pub fn in_class<'a>(&'a self, class: &'a str) -> impl Iterator<Item = &'a Note> {
        self.notes.iter().filter(move |n| n.class == class)
    }

    pub fn path_for(&self, class: &str, title: &str) -> PathBuf {
        let mut path = self.root.clone();
        if !class.is_empty() {
            path.push(clean_name(class));
        }
        // A title may name sub-folders. Each part is cleaned, so none can be "..".
        path.extend(without_md(title).split('/').map(clean_name));
        path.as_mut_os_string().push(".md");
        path
    }

    /// Where a new note should go, and what it starts with.
    /// Nothing is created until there is something to save.
    pub fn new_note(&self, class: &str, title: &str, date: &str) -> (PathBuf, String) {
        // The date and ".md" are added here, so don't repeat them if they were typed too.
        let typed = without_md(title);
        let (date, title) = match typed.split_at_checked(10) {
            Some((d, rest)) if d.parse::<NaiveDate>().is_ok() && (rest.is_empty() || rest.starts_with(' ')) => {
                (d, rest.trim())
            }
            _ => (date, typed),
        };
        let (name, text) = if title.is_empty() {
            (date.to_owned(), String::new())
        } else {
            (format!("{date} {}", clean_name(title)), format!("# {title}\n\n"))
        };
        let path = self.path_for(class, &name);
        let path = if path.exists() { numbered(&path) } else { path };
        (path, text)
    }

    /// Give a note a new class and title. An empty class means none.
    pub fn rename(&self, from: &Path, class: &str, title: &str) -> io::Result<PathBuf> {
        let title = title.trim();
        if title.is_empty() {
            return Err(io::Error::other("a note needs a name"));
        }
        let to = self.path_for(class, title);
        if to == from {
            return Ok(to);
        }
        if to.exists() {
            return Err(io::Error::other("there's already a note with that name"));
        }
        fs::create_dir_all(to.parent().unwrap())?;
        // A note that was never saved has no file to move yet.
        if from.exists() {
            fs::rename(from, &to)?;
        }
        Ok(to)
    }

    pub fn create_class(&self, name: &str) -> io::Result<String> {
        if name.trim().is_empty() {
            return Err(io::Error::other("a class needs a name"));
        }
        let name = clean_name(name);
        fs::create_dir_all(self.root.join(&name))?;
        Ok(name)
    }

    /// Move a note into the trash folder rather than deleting it.
    pub fn trash(&self, path: &Path) -> io::Result<()> {
        let bin = self.root.join(TRASH);
        fs::create_dir_all(&bin)?;
        let to = bin.join(path.file_name().unwrap_or_default());
        let to = if to.exists() { numbered(&to) } else { to };
        fs::rename(path, to)
    }

    /// Remove a class folder, which only works while it is empty.
    pub fn remove_class(&self, class: &str) -> io::Result<()> {
        fs::remove_dir(self.root.join(class))
    }
}

/// Shorten "2026-12-27 Cells" to "Cells" and "27 Dec", to fit in lists.
pub fn split_date(title: &str) -> (String, String) {
    let parsed = title
        .split_at_checked(10)
        .and_then(|(date, rest)| Some((date.parse::<NaiveDate>().ok()?, rest)));
    match parsed {
        Some((date, "")) => (date.format("%a %-d %b").to_string(), String::new()),
        Some((date, rest)) if rest.starts_with(' ') => {
            (rest.trim_start().to_owned(), date.format("%-d %b").to_string())
        }
        _ => (title.to_owned(), String::new()),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn is_note(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["md", "markdown", "txt"].contains(&e.to_ascii_lowercase().as_str()))
}

/// A typed name without the ending that nw adds itself.
fn without_md(name: &str) -> &str {
    let name = name.trim();
    match name.len().checked_sub(3).and_then(|at| name.split_at_checked(at)) {
        Some((start, end)) if end.eq_ignore_ascii_case(".md") => start.trim_end(),
        _ => name,
    }
}

/// Remove characters that a USB stick's filesystem or Linux wouldn't accept in a name.
fn clean_name(name: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '-' } else { c })
        .take(120)
        .collect();
    let name = name.trim_start_matches('.').trim_end_matches(['.', ' ']);
    if name.is_empty() { "untitled".to_owned() } else { name.to_owned() }
}

fn numbered(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    (2..100)
        .map(|n| path.with_file_name(format!("{stem} {n}.md")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| unused_path(path, "copy"))
}

/// How well `query` matches `name`, if its letters all appear in order.
pub fn fuzzy(query: &str, name: &str) -> Option<i32> {
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let mut score = 0;
    let mut at = 0;
    let mut last = None;
    for q in query.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let found = at + name[at..].iter().position(|&c| c == q)?;
        let word_start = found == 0 || !name[found - 1].is_alphanumeric();
        score += match last {
            Some(l) if found == l + 1 => 8,
            _ if word_start => 6,
            _ => 0,
        };
        score -= (found - at).min(5) as i32;
        last = Some(found);
        at = found + 1;
    }
    Some(score - name.len() as i32 / 8)
}

/// Every note's text, read once so that searching as you type doesn't touch the disk.
pub struct Corpus(Vec<Page>);

struct Page {
    path: PathBuf,
    name: String,
    text: String,
}

pub struct Hit {
    pub path: PathBuf,
    /// The note's "class/title".
    pub name: String,
    pub range: Range<usize>,
    /// The line it was found on, and where in that line.
    pub line: String,
    pub at: Range<usize>,
}

impl Corpus {
    pub fn load(lib: &Library) -> Corpus {
        let page = |n: &Note| {
            // The same text the editor would have, so that positions match.
            let text = Document::open(&n.path).ok()?.1;
            Some(Page { path: n.path.clone(), name: n.full_name(), text })
        };
        Corpus(lib.notes.iter().filter_map(page).collect())
    }

    /// The first match on each line, up to `limit` in total.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let mut hits = Vec::new();
        for Page { path, name, text } in &self.0 {
            let mut from = 0;
            while let Some(range) = find_in(text, query, from) {
                if hits.len() == limit {
                    return hits;
                }
                let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
                let end = text[range.end..].find('\n').map_or(text.len(), |i| range.end + i);
                let line = &text[start..end];
                let lead = line.len() - line.trim_start().len();
                let lead = lead.min(range.start - start);
                hits.push(Hit {
                    path: path.clone(),
                    name: name.clone(),
                    range: range.clone(),
                    line: line[lead..].to_owned(),
                    at: range.start - start - lead..range.end - start - lead,
                });
                from = end;
            }
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        for (p, t) in [
            ("biology/cells.md", "# Cells\n  Water is H₂O here\n"),
            ("biology/lab/week 1.md", "lab"),
            ("history/rome.md", "Rome and water"),
            ("loose.txt", "x"),
            ("biology/photo.png", "x"),
            (".git/config.md", "x"),
        ] {
            let p = root.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, t).unwrap();
        }
        (dir, Library::open(root))
    }

    #[test]
    fn lists_classes_and_notes() {
        let (_d, lib) = sample();
        assert_eq!(lib.classes, ["biology", "history"]);
        let mut names: Vec<_> = lib.notes.iter().map(Note::full_name).collect();
        names.sort();
        assert_eq!(names, ["biology/cells", "biology/lab/week 1", "history/rome", "loose"]);
    }

    #[test]
    fn missing_folder_is_just_empty() {
        let lib = Library::open("/nonexistent/notes".into());
        assert!(lib.notes.is_empty());
    }

    #[test]
    fn names_new_notes() {
        let (_d, lib) = sample();
        let day = "2026-12-27";
        let (p, t) = lib.new_note("biology", "", day);
        assert_eq!((p.clone(), t.as_str()), (lib.root.join("biology/2026-12-27.md"), ""));
        fs::write(&p, "x").unwrap();
        assert!(lib.new_note("biology", "", day).0.ends_with("biology/2026-12-27 2.md"));
        let (p, t) = lib.new_note("maths", " Acids/Limits: a? ", day);
        assert!(p.ends_with("maths/2026-12-27 Acids-Limits- a-.md"));
        assert_eq!(t, "# Acids/Limits: a?\n\n");
        // Nothing can climb out of the notes folder.
        let (p, _) = lib.new_note("..", "../../etc", day);
        assert_eq!(p, lib.root.join("untitled/2026-12-27 -..-etc.md"));
        assert_eq!(lib.path_for("..", "../a"), lib.root.join("untitled/untitled/a.md"));
    }

    #[test]
    fn typing_the_date_or_md_does_not_repeat_them() {
        let (_d, lib) = sample();
        let new = |typed| {
            let (path, text) = lib.new_note("maths", typed, "2026-12-27");
            (path.file_name().unwrap().to_string_lossy().into_owned(), text)
        };
        let pair = |name: &str, text: &str| (name.to_owned(), text.to_owned());
        assert_eq!(new("2026-12-27.md"), pair("2026-12-27.md", ""));
        assert_eq!(new("Limits.MD"), pair("2026-12-27 Limits.md", "# Limits\n\n"));
        assert_eq!(new("2026-12-20 Limits"), pair("2026-12-20 Limits.md", "# Limits\n\n"));
        assert_eq!(new("2026-12-27ish é.m"), pair("2026-12-27 2026-12-27ish é.m.md", "# 2026-12-27ish é.m\n\n"));
        assert_eq!(new(".md"), pair("2026-12-27.md", ""));
        assert_eq!(new("é"), pair("2026-12-27 é.md", "# é\n\n"));
        let from = lib.root.join("biology/cells.md");
        assert_eq!(lib.rename(&from, "biology", "tissue.md").unwrap(), lib.root.join("biology/tissue.md"));
    }

    #[test]
    fn renames_and_moves_without_overwriting() {
        let (_d, lib) = sample();
        let from = lib.root.join("biology/cells.md");
        assert!(lib.rename(&from, "history", "rome").is_err());
        let to = lib.rename(&from, "history", "tissue").unwrap();
        assert!(to.ends_with("history/tissue.md") && to.exists() && !from.exists());
        let nested = lib.root.join("biology/lab/week 1.md");
        assert_eq!(lib.rename(&nested, "biology", "lab/week 1").unwrap(), nested);
        assert_eq!(lib.rename(&to, "", "tissue").unwrap(), lib.root.join("tissue.md"));
    }

    #[test]
    fn trash_keeps_the_file() {
        let (_d, lib) = sample();
        for _ in 0..2 {
            let p = lib.root.join("biology/cells.md");
            fs::write(&p, "x").unwrap();
            lib.trash(&p).unwrap();
        }
        assert_eq!(fs::read_dir(lib.root.join(TRASH)).unwrap().count(), 2);
        assert!(lib.remove_class("biology").is_err());
    }

    #[test]
    fn fuzzy_prefers_closer_matches() {
        assert!(fuzzy("xyz", "biology").is_none());
        assert!(fuzzy("cell", "biology/cells") > fuzzy("cell", "chemistry/electrolysis lab"));
        assert!(fuzzy("bio ce", "biology/cells").is_some());
    }

    #[test]
    fn searches_every_note() {
        let (_d, lib) = sample();
        let corpus = Corpus::load(&lib);
        assert_eq!(corpus.search("water", 10).len(), 2);
        assert_eq!(corpus.search("water", 1).len(), 1);
        let hit = &corpus.search("h2o", 10)[0];
        assert_eq!(hit.line, "Water is H₂O here");
        assert_eq!(&hit.line[hit.at.clone()], "H₂O");
    }

    #[test]
    fn short_dates() {
        let split = |t| {
            let (name, date) = split_date(t);
            format!("{name}|{date}")
        };
        assert_eq!(split("2026-12-27 Cells"), "Cells|27 Dec");
        assert_eq!(split("2026-12-07"), "Mon 7 Dec|");
        assert_eq!(split("2026-12-27 2"), "2|27 Dec");
        assert_eq!(split("2026-13-40 x"), "2026-13-40 x|");
        assert_eq!(split("H₂O and other"), "H₂O and other|");
        assert_eq!(split("Cells"), "Cells|");
    }
}
