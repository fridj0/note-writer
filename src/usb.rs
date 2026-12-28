//! Copies the notes to a USB stick.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::store::{unused_path, write_atomic};

#[derive(Clone, Debug, PartialEq)]
pub struct Stick {
    device: String,
    pub name: String,
    mounted_at: Option<PathBuf>,
}

pub fn find() -> Result<Vec<Stick>, String> {
    let out = Command::new("lsblk")
        .args(["-P", "-o", "PATH,FSTYPE,LABEL,MOUNTPOINT,HOTPLUG,SIZE,PARTTYPENAME"])
        .output()
        .map_err(|_| "lsblk isn't installed".to_owned())?;
    Ok(parse(&String::from_utf8_lossy(&out.stdout)))
}

fn parse(listing: &str) -> Vec<Stick> {
    let mut sticks = Vec::new();
    for line in listing.lines() {
        let get = |key: &str| {
            let from = line.find(&format!("{key}=\""))? + key.len() + 2;
            line[from..].split('"').next()
        };
        let (Some(device), Some(fs), Some("1")) = (get("PATH"), get("FSTYPE"), get("HOTPLUG"))
        else {
            continue;
        };
        let known = ["vfat", "exfat", "ntfs", "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs"];
        if !known.contains(&fs) || get("PARTTYPENAME") == Some("EFI System") {
            continue;
        }
        let mount = get("MOUNTPOINT").filter(|m| !m.is_empty());
        // A removable drive mounted anywhere else is part of the system.
        if mount.is_some_and(|m| !["/run/media/", "/media/", "/mnt"].iter().any(|p| m.starts_with(p))) {
            continue;
        }
        let label = get("LABEL").filter(|l| !l.is_empty()).unwrap_or("USB stick");
        sticks.push(Stick {
            device: device.to_owned(),
            name: format!("{} ({})", label.replace("\\x20", " "), get("SIZE").unwrap_or("?")),
            mounted_at: mount.map(|m| m.replace("\\x20", " ").into()),
        });
    }
    sticks
}

fn udisks(action: &str, device: &str) -> Result<String, String> {
    let out = Command::new("udisksctl")
        .args([action, "--no-user-interaction", "-b", device])
        .output()
        .map_err(|_| "udisks2 isn't installed".to_owned())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// Copy the notes folder into a "notes" folder on the stick.
pub fn copy_to(stick: &Stick, root: &Path) -> Result<String, String> {
    let (mount, ours) = match &stick.mounted_at {
        Some(m) => (m.clone(), false),
        None => {
            // Prints "Mounted /dev/sdb1 at /run/media/me/STICK", with a full stop in old versions.
            let said = udisks("mount", &stick.device)?;
            let at = said.split_once(" at ").ok_or("couldn't tell where the stick was mounted")?.1;
            (PathBuf::from(at.trim_end_matches('.')), true)
        }
    };
    let copied = copy_tree(root, &mount.join("notes"));
    // Unmount even if copying failed, so the stick is always safe to pull out.
    let unmounted = if ours { udisks("unmount", &stick.device).map(drop) } else { Ok(()) };
    let n = copied.map_err(|e| format!("Couldn't copy to {}: {e}", stick.name))?;
    unmounted.map_err(|e| format!("Copied, but don't unplug yet: {e}"))?;
    let what = match n {
        0 => "Already up to date".to_owned(),
        1 => "Copied 1 file".to_owned(),
        n => format!("Copied {n} files"),
    };
    let after = if ours { "Safe to unplug" } else { "Unmount it before unplugging" };
    Ok(format!("{what} on {}. {after}", stick.name))
}

/// Copy new and changed files. Nothing on the stick is ever deleted, and a file that
/// was edited on the stick is kept beside the copy.
fn copy_tree(from: &Path, to: &Path) -> io::Result<usize> {
    fs::create_dir_all(to)?;
    let mut copied = 0;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let (src, dst) = (entry.path(), to.join(&name));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copied += copy_tree(&src, &dst)?;
        } else if kind.is_file() {
            let bytes = fs::read(&src)?;
            let modified = fs::metadata(&src)?.modified()?;
            if let Ok(old) = fs::read(&dst) {
                if old == bytes {
                    continue;
                }
                // FAT only stores times to the nearest two seconds.
                if fs::metadata(&dst)?.modified()? > modified + Duration::from_secs(2) {
                    fs::rename(&dst, unused_path(&dst, "from USB"))?;
                }
            }
            write_atomic(&dst, &bytes)?;
            fs::File::options().write(true).open(&dst)?.set_modified(modified)?;
            copied += 1;
        }
    }
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn picks_out_usb_sticks() {
        let listing = r#"PATH="/dev/sda" FSTYPE="" LABEL="" MOUNTPOINT="" HOTPLUG="1" SIZE="29G" PARTTYPENAME=""
PATH="/dev/sda1" FSTYPE="vfat" LABEL="MY\x20STICK" MOUNTPOINT="" HOTPLUG="1" SIZE="29G" PARTTYPENAME="W95 FAT32"
PATH="/dev/sdb1" FSTYPE="exfat" LABEL="" MOUNTPOINT="/run/media/me/A\x20B" HOTPLUG="1" SIZE="8G" PARTTYPENAME=""
PATH="/dev/sdc1" FSTYPE="vfat" LABEL="ARCH" MOUNTPOINT="/boot" HOTPLUG="1" SIZE="1G" PARTTYPENAME=""
PATH="/dev/nvme0n1p2" FSTYPE="ext4" LABEL="root" MOUNTPOINT="/" HOTPLUG="0" SIZE="900G" PARTTYPENAME=""
"#;
        let sticks = parse(listing);
        assert_eq!(sticks.len(), 2);
        assert_eq!(sticks[0].name, "MY STICK (29G)");
        assert_eq!(sticks[0].mounted_at, None);
        assert_eq!(sticks[1].mounted_at, Some("/run/media/me/A B".into()));
    }

    #[test]
    fn copies_only_changes_and_keeps_edits_made_on_the_stick() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("notes"), dir.path().join("stick"));
        fs::create_dir_all(a.join("bio")).unwrap();
        fs::create_dir_all(a.join(".git")).unwrap();
        fs::write(a.join("bio/x.md"), "one").unwrap();
        fs::write(a.join(".git/config"), "no").unwrap();
        assert_eq!(copy_tree(&a, &b).unwrap(), 1);
        assert_eq!(copy_tree(&a, &b).unwrap(), 0);
        assert!(!b.join(".git").exists());

        fs::write(a.join("bio/x.md"), "two").unwrap();
        assert_eq!(copy_tree(&a, &b).unwrap(), 1);
        assert_eq!(fs::read_dir(b.join("bio")).unwrap().count(), 1);

        fs::write(b.join("bio/x.md"), "edited at school").unwrap();
        let later = SystemTime::now() + Duration::from_secs(60);
        fs::File::options().write(true).open(b.join("bio/x.md")).unwrap().set_modified(later).unwrap();
        copy_tree(&a, &b).unwrap();
        assert_eq!(fs::read_to_string(b.join("bio/x.md")).unwrap(), "two");
        assert_eq!(fs::read_to_string(b.join("bio/x (from USB).md")).unwrap(), "edited at school");
    }
}
