//! Keeps a private copy of every saved version of the spreadsheets in chosen folders.
mod mark;
mod objects;
mod restore;
mod retention;
mod scan;
mod store;

pub use mark::{carry_mark, mark_untrusted};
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
