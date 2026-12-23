//! Windows marks files that came from the internet, so Office opens them in Protected View
//! and blocks their macros. Copies that Sheetlog writes must not lose that mark.
use std::path::Path;

#[cfg(windows)]
fn stream(p: &Path) -> std::path::PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    s.into()
}

/// Gives `to` the same mark as `from`, if it has one.
pub fn carry_mark(from: &Path, to: &Path) {
    #[cfg(windows)]
    {
        if let Ok(mark) = std::fs::read(stream(from)) {
            let _ = std::fs::write(stream(to), mark);
        }
    }
    #[cfg(not(windows))]
    let _ = (from, to);
}

/// Marks a copy as coming from somewhere unknown.
pub fn mark_untrusted(to: &Path) {
    #[cfg(windows)]
    let _ = std::fs::write(stream(to), "[ZoneTransfer]\r\nZoneId=3\r\n");
    #[cfg(not(windows))]
    let _ = to;
}
