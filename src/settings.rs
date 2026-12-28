//! Choices that are kept between runs, as "key=value" lines in ~/.config/nw/settings.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::calc::Rounding;
use crate::store::write_atomic;
use crate::theme::THEMES;

/// How many digits answers can have: what to call it, what to keep it as, and what it does.
pub const DIGITS: &[(&str, &str, Option<Rounding>)] = &[
    ("Normal", "normal", None),
    ("3 digits", "3", Some(Rounding::Digits(3))),
    ("4 digits", "4", Some(Rounding::Digits(4))),
    ("6 digits", "6", Some(Rounding::Digits(6))),
    ("1 decimal place", "1dp", Some(Rounding::Places(1))),
    ("2 decimal places", "2dp", Some(Rounding::Places(2))),
    ("3 decimal places", "3dp", Some(Rounding::Places(3))),
    ("4 decimal places", "4dp", Some(Rounding::Places(4))),
    ("15 digits", "15", Some(Rounding::Digits(15))),
    ("30 digits", "30", Some(Rounding::Digits(30))),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    file: PathBuf,
    /// The home folder, which "~" stands for.
    pub home: PathBuf,
    /// Which of the `THEMES`.
    pub theme: usize,
    /// Which of the `DIGITS`.
    pub digits: usize,
    /// Whether sums follow PEMDAS instead of BEDMAS. See `Calc::pemdas`.
    pub pemdas: bool,
    /// Whether to show answers in grey while typing.
    pub grey: bool,
    /// Where the notes are, if that was chosen in nw.
    pub notes: Option<PathBuf>,
}

impl Settings {
    /// Anything missing or odd is left as normal.
    pub fn load(file: PathBuf, home: PathBuf) -> Settings {
        let mut s = Settings { theme: 0, digits: 0, pemdas: false, grey: true, notes: None, file, home };
        for line in fs::read_to_string(&s.file).unwrap_or_default().lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "theme" => s.theme = THEMES.iter().position(|t| t.name.eq_ignore_ascii_case(value)).unwrap_or(0),
                "digits" => s.digits = DIGITS.iter().position(|(_, kept, _)| *kept == value).unwrap_or(0),
                "order" => s.pemdas = value.eq_ignore_ascii_case("pemdas"),
                "grey answers" => s.grey = value != "off",
                "notes" if !value.is_empty() => s.notes = Some(value.into()),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) -> io::Result<()> {
        let mut out = format!(
            "theme={}\ndigits={}\norder={}\ngrey answers={}\n",
            THEMES[self.theme].name,
            DIGITS[self.digits].1,
            if self.pemdas { "pemdas" } else { "bedmas" },
            if self.grey { "on" } else { "off" },
        );
        if let Some(notes) = &self.notes {
            out += &format!("notes={}\n", notes.display());
        }
        write_atomic(&self.file, out.as_bytes())
    }

    pub fn rounding(&self) -> Option<Rounding> {
        DIGITS[self.digits].2
    }
}

/// Where the notes are: `forced` if NW_DIR is set, then what was chosen in nw, then ~/notes,
/// or ~/Notes if that's the one there is.
pub fn notes_folder(forced: Option<PathBuf>, chosen: Option<PathBuf>, home: &Path) -> PathBuf {
    let (small, big) = (home.join("notes"), home.join("Notes"));
    let usual = if !small.is_dir() && big.is_dir() { big } else { small };
    forced.or(chosen).unwrap_or(usual)
}

/// A folder as someone typed it, such as "~/Projects/notes".
pub fn typed_folder(typed: &str, home: &Path) -> Result<PathBuf, String> {
    let typed = typed.trim();
    let path = match typed.strip_prefix('~') {
        Some("") => home.to_owned(),
        Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ if typed.is_empty() => return Err("type a folder first".to_owned()),
        // Relative to wherever nw was started would be a surprise.
        _ => home.join(typed),
    };
    if path == home || path.parent().is_none() {
        return Err("notes need a folder of their own, such as ~/notes".to_owned());
    }
    if path.exists() && !path.is_dir() {
        return Err("that's a file, not a folder".to_owned());
    }
    Ok(path.components().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_choices() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("nw/settings");
        let mut s = Settings::load(file.clone(), dir.path().to_owned());
        assert_eq!((s.theme, s.digits, s.pemdas, s.grey, s.notes.clone()), (0, 0, false, true, None));
        (s.theme, s.digits, s.pemdas, s.grey, s.notes) = (3, 4, true, false, Some("/tmp/a=b c".into()));
        s.save().unwrap();
        assert_eq!(Settings::load(file.clone(), dir.path().to_owned()), s);
        // By hand, and wrong.
        fs::write(&file, "theme = no such thing\ndigits=99\norder=\nwhat\n=\ngrey answers = off\nnotes=\n").unwrap();
        let s = Settings::load(file, dir.path().to_owned());
        assert_eq!((s.theme, s.digits, s.pemdas, s.grey, s.notes), (0, 0, false, false, None));
    }

    #[test]
    fn finds_the_notes_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let folder = |forced: Option<&str>, chosen: Option<&str>| notes_folder(forced.map(Into::into), chosen.map(Into::into), home);
        assert_eq!(folder(None, None), home.join("notes"));
        fs::create_dir(home.join("Notes")).unwrap();
        assert_eq!(folder(None, None), home.join("Notes"));
        fs::create_dir(home.join("notes")).unwrap();
        assert_eq!(folder(None, None), home.join("notes"));
        assert_eq!(folder(None, Some("/a")), Path::new("/a"));
        assert_eq!(folder(Some("/b"), Some("/a")), Path::new("/b"));
    }

    #[test]
    fn reads_typed_folders() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fs::write(home.join("file"), "").unwrap();
        let typed = |text: &str| typed_folder(text, home);
        assert_eq!(typed(" ~/a/b/ "), Ok(home.join("a/b")));
        assert_eq!(typed("a b"), Ok(home.join("a b")));
        assert_eq!(typed("/somewhere/else"), Ok("/somewhere/else".into()));
        for bad in ["", " ", "~", "~/", "/", "file", "~/file"] {
            assert!(typed(bad).is_err(), "{bad}");
        }
    }
}
