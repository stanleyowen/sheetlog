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

impl History {
    /// Marks a copy of a version the way its file was marked when it was saved.
    pub fn mark_copy(&self, version: &Version, copy: &Path) {
        let mark = version.mark.clone().unwrap_or_else(|| {
            // Kept by Sheetlog 0.1.0, which didn't record it. The file itself may still tell.
            match self.file(version.file_id).map(|f| PathBuf::from(f.path)) {
                Ok(path) if path.is_file() => os::read(&path),
                _ => os::UNKNOWN.to_vec(),
            }
        });
        if !mark.is_empty() {
            // Fails on drives that can't hold marks, such as most USB drives. Nothing there has one.
            let _ = os::write(copy, &mark);
        }
    }
}
