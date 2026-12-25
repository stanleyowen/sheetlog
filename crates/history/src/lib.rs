//! Keeps a private copy of every saved version of the Office files in chosen folders.
mod mark;
mod objects;
mod restore;
mod retention;
mod scan;
mod store;

pub use sheetlog_core::Kind;
pub use scan::{Problem, ScanReport, Scanner};
pub use store::{File, Folder, History, Usage, Version};

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Db(rusqlite::Error),
    /// Something the user can act on, already in plain words.
    Told(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A time in milliseconds since 1970, written the way this computer's clock shows it.
pub(crate) fn local_time(ms: i64, format: &str) -> Option<String> {
    let t = jiff::Timestamp::from_millisecond(ms).ok()?.to_zoned(jiff::tz::TimeZone::system());
    jiff::fmt::strtime::format(format, &t).ok()
}

pub(crate) fn told<T>(s: impl Into<String>) -> Result<T> {
    Err(Error::Told(s.into()))
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) if e.kind() == std::io::ErrorKind::StorageFull => write!(f, "The disk is full."),
            Self::Io(e) if e.kind() == std::io::ErrorKind::PermissionDenied => write!(f, "Sheetlog doesn’t have permission to do that. The file may be open in another program."),
            Self::Io(e) => write!(f, "{e}"),
            Self::Db(e) => write!(f, "The history could not be read or updated ({e})."),
            Self::Told(s) => f.write_str(s),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_follow_this_computers_clock() {
        // Compared with the system's own answer, whatever zone the test runs in.
        #[cfg(unix)]
        {
            let flag = if cfg!(target_os = "macos") { ["-r", "1700000000"] } else { ["-d", "@1700000000"] };
            let out = std::process::Command::new("date").args(flag).arg("+%Y-%m-%d %H.%M").output().unwrap();
            assert_eq!(super::local_time(1_700_000_000_000, "%Y-%m-%d %H.%M").unwrap(), String::from_utf8(out.stdout).unwrap().trim());
        }
        assert_eq!(super::local_time(1_700_000_000_000, "%Y-%m").unwrap(), "2023-11");
        assert_eq!(super::local_time(i64::MAX, "%Y"), None);
    }
}
