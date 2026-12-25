use crate::objects::write_synced;
use crate::scan::{capture, open_plain, stamp};
use crate::store::History;
use crate::{told, Kind, Result};
use chrono::{Local, TimeZone};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

impl History {
    /// Puts a version next to the file under a new name. Never overwrites anything.
    pub fn restore_copy(&self, file_id: i64, version_id: i64) -> Result<PathBuf> {
        let file = self.file(file_id)?;
        let version = self.version_of(file_id, version_id)?;
        let data = self.contents(&version)?;
        let path = Path::new(&file.path);
        let Some(dir) = path.parent().filter(|d| d.is_dir()) else {
            return told("The folder this file was in can’t be reached. If it’s on a USB or network drive, connect it and try again.");
        };
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let ext = Path::new(&version.file_name).extension().unwrap_or_default().to_string_lossy();
        let when = Local.timestamp_millis_opt(version.saved_at).single().map(|t| t.format("%Y-%m-%d %H.%M").to_string()).unwrap_or_default();
        // The copy is as private as the file it came from.
        let like = fs::symlink_metadata(path).ok().filter(fs::Metadata::is_file).map(|m| m.permissions());
        for n in 1..100 {
            let extra = if n == 1 { String::new() } else { format!(" ({n})") };
            let to = dir.join(format!("{stem} - version {when}{extra}.{ext}"));
            match write_synced(&to, &data, like.as_ref()) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
                Ok(_) => {
                    self.mark_copy(&version, &to);
                    return Ok(to);
                }
            }
        }
        told("There are already many copies of this version in the folder.")
    }

    /// Replaces the file with a version, after making sure its current contents are kept.
    pub fn restore_replace(&mut self, file_id: i64, version_id: i64) -> Result<()> {
        let file = self.file(file_id)?;
        let version = self.version_of(file_id, version_id)?;
        let data = self.contents(&version)?;
        let path = Path::new(&file.path);
        let Some(dir) = path.parent().filter(|d| d.is_dir()) else {
            return told("The folder this file was in can’t be reached. If it’s on a USB or network drive, connect it and try again.");
        };
        if is_open(dir, &file.name) {
            return told(format!("“{}” is open in {}. Close it and try again, or save this version as a copy.", file.name, file.kind.app()));
        }
        if path.extension().map(|e| e.to_ascii_lowercase()) != Path::new(&version.file_name).extension().map(|e| e.to_ascii_lowercase()) {
            return told("This version is a different type of file. Save it as a copy instead.");
        }
        // What is there now is kept first. Its size and time say whether it changed since.
        let current = match fs::symlink_metadata(path) {
            Ok(_) => Some(capture(self, file.folder_id, path, &HashSet::from([path]))?.1),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let like = match current {
            Some(_) => Some(open_plain(path)?.1.permissions()),
            None => None,
        };
        let tmp = dir.join(format!(".sheetlog-{}.tmp", random_name()?));
        let ours = write_synced(&tmp, &data, like.as_ref())?;
        let swap = (|| {
            if current.is_some_and(|at| fs::symlink_metadata(path).map(|m| stamp(&m)).ok() != Some(at)) {
                return told("The file was saved again just now, so it was left alone. Please try again.");
            }
            if !same_file(&ours, &tmp) {
                return told("Something else changed the folder meanwhile, so the file was left alone. Please try again.");
            }
            self.mark_copy(&version, &tmp);
            Ok(fs::rename(&tmp, path)?)
        })();
        if swap.is_err() && same_file(&ours, &tmp) {
            let _ = fs::remove_file(&tmp);
        }
        swap?;
        capture(self, file.folder_id, path, &HashSet::from([path]))?;
        Ok(())
    }
}

/// Office puts a small `~$` file next to a file while it is open. Excel and PowerPoint add `~$` in
/// front of the name. Word instead replaces the first one or two letters, if the name is long enough.
fn is_open(dir: &Path, name: &str) -> bool {
    let skip = if Kind::of(name) == Some(Kind::Word) { 0..=2 } else { 0..=0 };
    skip.into_iter().any(|n| {
        let rest: String = name.chars().skip(n).collect();
        dir.join(format!("~${rest}")).exists()
    })
}

/// Hard to guess, so nobody can put something in the way of a temporary file.
fn random_name() -> std::io::Result<String> {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Whether `path` is still the file that was written through `f`.
fn same_file(f: &fs::File, path: &Path) -> bool {
    let (Ok(a), Ok(b)) = (f.metadata(), fs::symlink_metadata(path)) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino()
    }
    #[cfg(not(unix))]
    {
        b.is_file() && a.len() == b.len() && a.modified().ok() == b.modified().ok()
    }
}
