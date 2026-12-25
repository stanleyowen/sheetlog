//! Windows and macOS mark files that came from the internet, so that Office is careful with them:
//! on Windows it opens them in Protected View and blocks their macros. The mark is kept with each
//! version, so that restoring one never makes an untrusted file look like a trusted one.
use crate::store::{History, Version};
use std::path::{Path, PathBuf};

/// Far more than a real mark needs. Anyone may write to it, so its size can't be trusted.
#[cfg(any(windows, target_os = "macos"))]
const MAX_MARK: usize = 4096;

#[cfg(windows)]
mod os {
    use super::*;
    use std::io::Read;

    pub const UNKNOWN: &[u8] = b"[ZoneTransfer]\r\nZoneId=3\r\n";

    fn stream(p: &Path) -> PathBuf {
        let mut s = p.as_os_str().to_owned();
        s.push(":Zone.Identifier");
        s.into()
    }

    pub fn read(p: &Path) -> Vec<u8> {
        let mut out = Vec::new();
        if let Ok(f) = std::fs::File::open(stream(p)) {
            let _ = f.take(MAX_MARK as u64).read_to_end(&mut out);
        }
        out
    }

    pub fn write(p: &Path, mark: &[u8]) -> std::io::Result<()> {
        std::fs::write(stream(p), mark)
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::*;

    const NAME: &str = "com.apple.quarantine";
    pub const UNKNOWN: &[u8] = b"0081;00000000;Sheetlog;";

    pub fn read(p: &Path) -> Vec<u8> {
        let mut mark = xattr::get(p, NAME).ok().flatten().unwrap_or_default();
        mark.truncate(MAX_MARK);
        mark
    }

    pub fn write(p: &Path, mark: &[u8]) -> std::io::Result<()> {
        xattr::set(p, NAME, mark)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod os {
    use super::*;

    pub const UNKNOWN: &[u8] = b"";

    pub fn read(_: &Path) -> Vec<u8> {
        Vec::new()
    }

    pub fn write(_: &Path, _: &[u8]) -> std::io::Result<()> {
        Ok(())
    }
}

/// The file's mark. Empty if it has none.
pub(crate) fn read(p: &Path) -> Vec<u8> {
    os::read(p)
}

/// Gives a file this mark. Only fails if the file could have been marked but wasn't.
pub(crate) fn write(p: &Path, mark: &[u8]) -> std::io::Result<()> {
    if mark.is_empty() {
        return Ok(());
    }
    match os::write(p, mark) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(e),
        // Some drives, such as most USB drives, can't hold marks. Nothing on them has one.
        _ => Ok(()),
    }
}

impl History {
    /// The mark a copy of this version should get.
    pub(crate) fn mark_of(&self, version: &Version) -> Vec<u8> {
        if let Some(mark) = version.mark.as_ref().filter(|m| !m.is_empty()) {
            return mark.clone();
        }
        let path = self.file(version.file_id).map(|f| PathBuf::from(f.path)).ok().filter(|p| p.is_file());
        let now = path.as_deref().map(read).unwrap_or_default();
        // The file itself may tell, if it still is what this version was. Browsers sometimes mark
        // a file just after Sheetlog has kept it.
        let same = || {
            let data = crate::scan::open_plain(path.as_deref()?).ok().and_then(|(mut f, _)| {
                let mut hash = blake3::Hasher::new();
                std::io::copy(&mut f, &mut hash).ok()?;
                Some(hash.finalize())
            });
            Some(data?.to_hex().as_str() == version.hash)
        };
        match (&version.mark, now.is_empty()) {
            (Some(_), true) => Vec::new(),
            (Some(_), false) => if same() == Some(true) { now } else { Vec::new() },
            // Kept by Sheetlog 0.1.0, which didn't record marks.
            (None, false) => now,
            (None, true) => if same() == Some(true) { Vec::new() } else { os::UNKNOWN.to_vec() },
        }
    }

    /// Marks a copy of a version the way its file was marked when it was saved.
    pub fn mark_copy(&self, version: &Version, copy: &Path) -> crate::Result<()> {
        Ok(write(copy, &self.mark_of(version))?)
    }
}
