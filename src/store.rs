//! Loading and saving a note without ever leaving a damaged or lost file.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const BOM: &str = "\u{feff}";

/// A file on disk and what we last knew it to contain.
pub struct Document {
    pub path: PathBuf,
    /// Exact bytes at the last load or save. `None` if the file did not exist.
    known: Option<Vec<u8>>,
    crlf: bool,
    bom: bool,
}

impl Document {
    /// Open `path`, which may not exist yet. Returns the text to edit.
    pub fn open(path: &Path) -> io::Result<(Document, String)> {
        let mut doc = Document { path: path.to_owned(), known: None, crlf: false, bom: false };
        let text = match read_if_exists(path)? {
            Some(bytes) => doc.adopt(bytes)?,
            None => String::new(),
        };
        Ok((doc, text))
    }

    fn adopt(&mut self, bytes: Vec<u8>) -> io::Result<String> {
        let raw = std::str::from_utf8(&bytes)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "this isn't a text file"))?;
        self.bom = raw.starts_with(BOM);
        let raw = raw.strip_prefix(BOM).unwrap_or(raw);
        self.crlf = raw.contains("\r\n");
        let text = raw.replace("\r\n", "\n");
        self.known = Some(bytes);
        Ok(text)
    }

    fn encode(&self, text: &str) -> Vec<u8> {
        let mut out = String::with_capacity(text.len() + 3);
        if self.bom {
            out.push_str(BOM);
        }
        if self.crlf {
            out.push_str(&text.replace('\n', "\r\n"));
        } else {
            out.push_str(text);
        }
        out.into_bytes()
    }

    /// How many bytes `text` takes up in the file.
    pub fn size(&self, text: &str) -> usize {
        let returns = if self.crlf { text.matches('\n').count() } else { 0 };
        text.len() + returns + if self.bom { BOM.len() } else { 0 }
    }

    /// Save `text`. If something else changed the file since we read it, that version
    /// is kept in a second file, whose path is returned.
    pub fn save(&mut self, text: &str) -> io::Result<Option<PathBuf>> {
        let bytes = self.encode(text);
        let on_disk = read_if_exists(&self.path)?;
        if on_disk.as_ref() == Some(&bytes) {
            self.known = Some(bytes);
            return Ok(None);
        }
        let mut kept = None;
        if let Some(theirs) = &on_disk
            && self.known.as_ref() != Some(theirs)
        {
            let copy = unused_path(&self.path, "other version");
            write_atomic(&copy, theirs)?;
            kept = Some(copy);
        }
        write_atomic(&self.path, &bytes)?;
        self.known = Some(bytes);
        Ok(kept)
    }

    /// The new text, if something else has changed the file since we last read it.
    pub fn changed_on_disk(&mut self) -> io::Result<Option<String>> {
        match read_if_exists(&self.path)? {
            Some(bytes) if self.known.as_ref() != Some(&bytes) => self.adopt(bytes).map(Some),
            _ => Ok(None),
        }
    }
}

fn read_if_exists(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Write to a temporary file beside the target, flush it to the disk, then rename it
/// over the target. A power cut leaves either the old file or the new one, never half.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Follow links, so that the file they point to is replaced and not the link.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = dir.join(format!(".{name}.nw-tmp"));
    let result = (|| {
        let mut f = File::create(&temp)?;
        if let Ok(meta) = fs::metadata(&path) {
            // Some filesystems (such as FAT) have no permissions to copy.
            let _ = f.set_permissions(meta.permissions());
        }
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return result;
    }
    // The new file is in place. Not every filesystem can flush a folder, so that's best effort.
    let _ = File::open(dir).and_then(|d| d.sync_all());
    Ok(())
}

/// `dir/name (label).ext`, numbered if that is taken.
pub fn unused_path(path: &Path, label: &str) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (1..)
        .map(|n| match n {
            1 => path.with_file_name(format!("{stem} ({label}){ext}")),
            n => path.with_file_name(format!("{stem} ({label} {n}){ext}")),
        })
        .find(|p| !p.exists())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn creates_folders_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bio/cells.md");
        let (mut doc, text) = Document::open(&path).unwrap();
        assert_eq!(text, "");
        assert!(doc.save("H₂O\n").unwrap().is_none());
        assert_eq!(Document::open(&path).unwrap().1, "H₂O\n");
        // Only the note itself is left behind.
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn keeps_windows_line_endings_and_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "\u{feff}a\r\nb").unwrap();
        let (mut doc, text) = Document::open(&path).unwrap();
        assert_eq!(text, "a\nb");
        doc.save("a\nb\nc").unwrap();
        assert_eq!(fs::read(&path).unwrap(), "\u{feff}a\r\nb\r\nc".as_bytes());
    }

    #[test]
    fn keeps_a_version_changed_by_something_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        let (mut doc, _) = Document::open(&path).unwrap();
        doc.save("mine").unwrap();
        fs::write(&path, "theirs").unwrap();
        let kept = doc.save("mine 2").unwrap().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine 2");
        assert_eq!(fs::read_to_string(&kept).unwrap(), "theirs");
        assert!(doc.save("mine 3").unwrap().is_none());
    }

    #[test]
    fn notices_outside_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        let (mut doc, _) = Document::open(&path).unwrap();
        doc.save("one").unwrap();
        assert_eq!(doc.changed_on_disk().unwrap(), None);
        fs::write(&path, "two").unwrap();
        assert_eq!(doc.changed_on_disk().unwrap().as_deref(), Some("two"));
        assert_eq!(doc.changed_on_disk().unwrap(), None);
    }

    #[test]
    fn keeps_permissions_and_links() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        fs::write(&real, "x").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&real, &link).unwrap();
        let (mut doc, _) = Document::open(&link).unwrap();
        doc.save("y").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "y");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn refuses_files_that_are_not_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(Document::open(&path).is_err());
    }

    #[test]
    fn failed_save_leaves_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        let (mut doc, _) = Document::open(&path).unwrap();
        doc.save("old").unwrap();
        // A folder where the temporary file goes makes writing fail.
        fs::create_dir(dir.path().join(".a.md.nw-tmp")).unwrap();
        assert!(doc.save("new").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    }
}
