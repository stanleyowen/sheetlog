//! The index of folders, files and versions.
use crate::objects::Objects;
use crate::{told, Kind, Result};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Open one per thread: SQLite coordinates between them.
pub struct History {
    pub(crate) dir: PathBuf,
    pub(crate) db: Connection,
    pub(crate) objects: Objects,
}

#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub watching: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub id: i64,
    pub folder_id: i64,
    pub path: String,
    pub name: String,
    pub kind: Kind,
    /// The file is no longer where it was. Its history is still here.
    pub missing: bool,
    pub versions: i64,
    pub last_saved: i64,
    pub latest_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: i64,
    pub file_id: i64,
    pub file_name: String,
    #[serde(skip)]
    pub hash: String,
    pub size: i64,
    /// Milliseconds since 1970.
    pub saved_at: i64,
    pub author: Option<String>,
    pub encrypted: bool,
    pub label: Option<String>,
    /// How the system marked the file: empty if it didn't, `None` if that wasn't recorded.
    #[serde(skip)]
    pub(crate) mark: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub versions: i64,
    pub bytes: i64,
    pub free: u64,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS folders (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, watching INTEGER NOT NULL DEFAULT 1);
CREATE TABLE IF NOT EXISTS files (
  id INTEGER PRIMARY KEY, folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  path TEXT NOT NULL UNIQUE, missing INTEGER NOT NULL DEFAULT 0,
  disk_size INTEGER NOT NULL, disk_mtime INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS versions (
  id INTEGER PRIMARY KEY AUTOINCREMENT, file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  hash TEXT NOT NULL, size INTEGER NOT NULL, saved_at INTEGER NOT NULL,
  author TEXT, encrypted INTEGER NOT NULL DEFAULT 0, label TEXT, mark BLOB);
CREATE INDEX IF NOT EXISTS versions_file ON versions(file_id, id);
CREATE INDEX IF NOT EXISTS versions_hash ON versions(hash);
CREATE TABLE IF NOT EXISTS links (
  file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  source_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE, PRIMARY KEY (file_id, source_id));
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS pieces (
  whole TEXT NOT NULL, n INTEGER NOT NULL, hash TEXT NOT NULL, size INTEGER NOT NULL, PRIMARY KEY (whole, n)) WITHOUT ROWID;
";

/// Raised whenever the tables change. Older histories are brought up to date when opened.
const CURRENT: i64 = 2;
const FROM_1: &str = "
ALTER TABLE versions ADD COLUMN mark BLOB;
CREATE TABLE IF NOT EXISTS pieces (
  whole TEXT NOT NULL, n INTEGER NOT NULL, hash TEXT NOT NULL, size INTEGER NOT NULL, PRIMARY KEY (whole, n)) WITHOUT ROWID;
";

pub(crate) fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

const VERSION: &str = "SELECT v.id, v.file_id, f.path, v.hash, v.size, v.saved_at, v.author, v.encrypted, v.label, v.mark
  FROM versions v JOIN files f ON f.id = v.file_id";

fn to_version(r: &Row) -> rusqlite::Result<Version> {
    Ok(Version {
        id: r.get(0)?,
        file_id: r.get(1)?,
        file_name: file_name(&r.get::<_, String>(2)?),
        hash: r.get(3)?,
        size: r.get(4)?,
        saved_at: r.get(5)?,
        author: r.get(6)?,
        encrypted: r.get(7)?,
        label: r.get(8)?,
        mark: r.get(9)?,
    })
}

const FILE: &str = "SELECT f.id, f.folder_id, f.path, f.missing,
  (SELECT count(*) FROM versions v WHERE v.file_id = f.id),
  (SELECT v.saved_at FROM versions v WHERE v.file_id = f.id ORDER BY v.id DESC LIMIT 1),
  (SELECT max(v.id) FROM versions v WHERE v.file_id = f.id) FROM files f";

fn to_file(r: &Row) -> rusqlite::Result<File> {
    let path: String = r.get(2)?;
    Ok(File {
        id: r.get(0)?,
        folder_id: r.get(1)?,
        name: file_name(&path),
        // Only files of a known kind are ever added.
        kind: Kind::of(&path).unwrap_or(Kind::Excel),
        path,
        missing: r.get(3)?,
        versions: r.get(4)?,
        last_saved: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
        latest_id: r.get(6)?,
    })
}

impl History {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let dir = dir.canonicalize()?;
        let mut db = Connection::open(dir.join("history.db"))?;
        db.busy_timeout(Duration::from_secs(15))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        // Deleted history should not linger inside the database file.
        db.pragma_update(None, "secure_delete", true)?;
        // All or nothing, so an interrupted update starts over instead of leaving half of it.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? {
            0 => tx.execute_batch(SCHEMA)?,
            1 => tx.execute_batch(FROM_1)?,
            CURRENT => {}
            _ => return told("This history was made by a newer version of Sheetlog. Please update the app."),
        }
        tx.pragma_update(None, "user_version", CURRENT)?;
        tx.commit()?;
        let objects = Objects::open(dir.join("objects"))?;
        Ok(Self { dir, db, objects })
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut q = self.db.prepare_cached("SELECT id, path, watching FROM folders ORDER BY path")?;
        let rows = q.query_map([], |r| Ok(Folder { id: r.get(0)?, path: r.get(1)?, watching: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_folder(&mut self, path: &Path) -> Result<i64> {
        let path = plain_path(path.canonicalize()?);
        if !path.is_dir() {
            return told("That isn’t a folder.");
        }
        if path.parent().is_none() && !cfg!(windows) {
            return told("Please choose a folder rather than the whole disk.");
        }
        if path.starts_with(plain_path(self.dir.clone())) {
            return told("That’s where Sheetlog keeps its own files. Please choose another folder.");
        }
        let Some(text) = path.to_str() else { return told("That folder’s name can’t be read.") };
        let others = self.folders()?;
        if let Some(f) = others.iter().find(|f| f.watching && path.starts_with(&f.path)) {
            return told(if Path::new(&f.path) == path { "You’re already watching this folder.".into() } else { format!("This is already covered by “{}”.", file_name(&f.path)) });
        }
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO folders (path) VALUES (?1) ON CONFLICT (path) DO UPDATE SET watching = 1", [text])?;
        let id = tx.query_row("SELECT id FROM folders WHERE path = ?1", [text], |r| r.get(0))?;
        // A folder that contains watched ones takes them over, history included.
        for f in others.iter().filter(|f| f.id != id && Path::new(&f.path).starts_with(&path)) {
            tx.execute("UPDATE files SET folder_id = ?1 WHERE folder_id = ?2", [id, f.id])?;
            tx.execute("DELETE FROM folders WHERE id = ?1", [f.id])?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Stops watching. History stays unless `forget` is set.
    pub fn remove_folder(&mut self, id: i64, forget: bool) -> Result<()> {
        if forget {
            self.db.execute("DELETE FROM folders WHERE id = ?1", [id])?;
            return self.sweep_all();
        }
        self.db.execute("UPDATE folders SET watching = 0 WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The kinds of files to keep. Sheetlog 0.1.0 only knew Excel files, and nobody who chose
    /// folders for those has agreed to copies of their other documents.
    pub fn kinds(&self) -> Result<Vec<Kind>> {
        Ok(match self.setting("kinds")? {
            Some(s) => s.split(',').filter_map(Kind::from_key).collect(),
            None => vec![Kind::Excel],
        })
    }

    pub fn set_kinds(&self, kinds: &[Kind]) -> Result<()> {
        self.set_setting("kinds", &kinds.iter().map(|k| k.key()).collect::<Vec<_>>().join(","))
    }

    /// Whether someone has said which kinds to keep.
    pub fn kinds_chosen(&self) -> Result<bool> {
        Ok(self.setting("kinds")?.is_some())
    }

    pub fn files(&self) -> Result<Vec<File>> {
        let mut q = self.db.prepare_cached(&format!("{FILE} ORDER BY f.path"))?;
        let rows = q.query_map([], to_file)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn file(&self, id: i64) -> Result<File> {
        match self.db.query_row(&format!("{FILE} WHERE f.id = ?1"), [id], to_file).optional()? {
            Some(f) => Ok(f),
            None => told("That file’s history no longer exists."),
        }
    }

    /// Finds a file by its path as another program writes it, for example `file:///C:/My%20Files/a.xlsx`.
    pub fn find(&self, written: &str) -> Result<Option<File>> {
        let get = |p: &str| self.db.query_row(&format!("{FILE} WHERE f.path = ?1"), [p], to_file).optional();
        let watched: Vec<String> = self.folders()?.into_iter().map(|f| f.path).collect();
        let bare = written.strip_prefix("file://").map(|p| if p.as_bytes().get(2) == Some(&b':') { &p[1..] } else { p });
        for p in [Some(written.to_string()), bare.map(decode)].into_iter().flatten() {
            if let Some(f) = get(&p)? {
                return Ok(Some(f));
            }
            // The same file under another spelling: different capitals, or through a link.
            // This touches the disk with a path that another program chose, so only some may.
            if !may_look_up(&p, cfg!(windows), &watched) {
                continue;
            }
            if let Some(real) = Path::new(&p).canonicalize().ok().map(plain_path) {
                if let Some(f) = real.to_str().map(get).transpose()?.flatten() {
                    return Ok(Some(f));
                }
            }
        }
        Ok(None)
    }

    /// Newest first, including versions of any older copies added to this file.
    pub fn timeline(&self, file_id: i64) -> Result<Vec<Version>> {
        let mut q = self.db.prepare_cached(&format!(
            "{VERSION} WHERE v.file_id = ?1 OR v.file_id IN (SELECT source_id FROM links WHERE file_id = ?1) ORDER BY v.saved_at DESC, v.id DESC"
        ))?;
        let rows = q.query_map([file_id], to_version)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn version(&self, id: i64) -> Result<Version> {
        match self.db.query_row(&format!("{VERSION} WHERE v.id = ?1"), [id], to_version).optional()? {
            Some(v) => Ok(v),
            None => told("That version no longer exists."),
        }
    }

    /// Whether a version is shown in a file's timeline: its own, or an older copy's added to it.
    pub fn in_timeline(&self, file_id: i64, version_id: i64) -> Result<bool> {
        Ok(self.db.prepare_cached(
            "SELECT 1 FROM versions v WHERE v.id = ?2 AND (v.file_id = ?1 OR v.file_id IN (SELECT source_id FROM links WHERE file_id = ?1))",
        )?.exists([file_id, version_id])?)
    }

    /// A version, only if it belongs to this file's timeline.
    pub(crate) fn version_of(&self, file_id: i64, version_id: i64) -> Result<Version> {
        if !self.in_timeline(file_id, version_id)? {
            return told("That version isn’t part of this file’s history.");
        }
        self.version(version_id)
    }

    pub fn latest(&self, file_id: i64) -> Result<Option<Version>> {
        Ok(self.db.query_row(&format!("{VERSION} WHERE v.file_id = ?1 ORDER BY v.id DESC LIMIT 1"), [file_id], to_version).optional()?)
    }

    pub fn contents(&self, v: &Version) -> Result<Vec<u8>> {
        let mut q = self.db.prepare_cached("SELECT hash FROM pieces WHERE whole = ?1 ORDER BY n")?;
        let pieces = q.query_map([&v.hash], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        self.objects.get(&v.hash, &pieces)
    }

    /// Named versions are never cleaned up.
    pub fn set_label(&self, version_id: i64, label: &str) -> Result<()> {
        let label: String = label.trim().chars().take(100).collect();
        self.db.execute("UPDATE versions SET label = ?2 WHERE id = ?1", params![version_id, (!label.is_empty()).then_some(label)])?;
        Ok(())
    }

    /// Shows the versions of an older copy (such as `final_v2`) in this file's timeline.
    pub fn link(&self, file_id: i64, source_id: i64) -> Result<()> {
        if file_id == source_id {
            return told("A file can’t be added to itself.");
        }
        if self.file(file_id)?.kind != self.file(source_id)?.kind {
            return told("Only files of the same type can share a timeline.");
        }
        self.db.execute("INSERT OR IGNORE INTO links (file_id, source_id) VALUES (?1, ?2)", [file_id, source_id])?;
        Ok(())
    }

    pub fn unlink(&self, file_id: i64, source_id: i64) -> Result<()> {
        self.db.execute("DELETE FROM links WHERE file_id = ?1 AND source_id = ?2", [file_id, source_id])?;
        Ok(())
    }

    /// Files in the same folder whose names look like versions of this one.
    pub fn suggestions(&self, file_id: i64) -> Result<Vec<File>> {
        let me = self.file(file_id)?;
        let stem = family(&me.name);
        let linked: Vec<i64> = self
            .db
            .prepare_cached("SELECT source_id FROM links WHERE file_id = ?1")?
            .query_map([file_id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let dir = |p: &str| Path::new(p).parent().map(Path::to_path_buf);
        let mut all = self.files()?;
        all.retain(|f| f.id != me.id && f.kind == me.kind && !linked.contains(&f.id) && !stem.is_empty() && dir(&f.path) == dir(&me.path) && family(&f.name) == stem);
        Ok(all)
    }

    pub fn forget_file(&mut self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM versions WHERE file_id = ?1", [id])?;
        // Keep a watched file's row, so the next scan doesn't bring the same version straight back.
        self.db.execute(
            "DELETE FROM files WHERE id = ?1 AND (missing = 1 OR folder_id IN (SELECT id FROM folders WHERE watching = 0))",
            [id],
        )?;
        self.sweep_all()
    }

    /// After deleting history: also clears it out of the database's journal.
    fn sweep_all(&mut self) -> Result<()> {
        self.sweep()?;
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    pub fn forget_everything(&mut self) -> Result<()> {
        self.db.execute_batch("BEGIN IMMEDIATE; DELETE FROM folders; DELETE FROM settings; COMMIT;")?;
        self.sweep()?;
        self.db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    /// Removes saved contents that no version uses any more.
    pub(crate) fn sweep(&mut self) -> Result<()> {
        // Holding the write lock keeps a capture on another thread from being swept away.
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM pieces WHERE whole NOT IN (SELECT hash FROM versions)", [])?;
        let used = tx.prepare("SELECT hash FROM versions UNION SELECT hash FROM pieces")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        self.objects.sweep(&used)?;
        tx.commit()?;
        Ok(())
    }

    pub fn usage(&self) -> Result<Usage> {
        let versions = self.db.query_row("SELECT count(*) FROM versions", [], |r| r.get(0))?;
        // What is really on the disk: shared pieces count once.
        let bytes = self.db.query_row(
            "SELECT (SELECT coalesce(sum(size), 0) FROM (SELECT size FROM versions WHERE hash NOT IN (SELECT whole FROM pieces) GROUP BY hash))
                  + (SELECT coalesce(sum(size), 0) FROM (SELECT size FROM pieces GROUP BY hash))",
            [],
            |r| r.get(0),
        )?;
        Ok(Usage { versions, bytes, free: self.free_space()? })
    }

    pub fn free_space(&self) -> Result<u64> {
        Ok(fs4::available_space(&self.dir)?)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    /// Replaces a secret, and clears the old one out of the database's journal too.
    pub fn set_secret(&self, key: &str, value: &str) -> Result<()> {
        self.set_setting(key, value)?;
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute("INSERT INTO settings VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2", [key, value])?;
        Ok(())
    }
}

/// Whether it is safe to ask the system about a path written by another program. Merely asking
/// Windows about `\\server\share` makes it sign in to that server, which tells the server who is
/// asking and gives it something to guess their password from. So only ordinary local paths are
/// allowed, and servers that already hold a watched folder.
fn may_look_up(path: &str, windows: bool, watched: &[String]) -> bool {
    let is_slash = |c: char| c == '/' || windows && c == '\\';
    if path.contains('\0') || path.split(is_slash).any(|part| part == "..") {
        return false;
    }
    if !windows {
        // Looking inside /net connects to the server named there.
        return path.starts_with('/') && path.split('/').find(|part| !part.is_empty() && *part != ".").is_some_and(|first| !first.eq_ignore_ascii_case("net"));
    }
    if let [drive, b':', b'\\' | b'/', ..] = path.as_bytes() {
        return drive.is_ascii_alphabetic();
    }
    let share = |p: &str| {
        let mut parts = p.strip_prefix(is_slash)?.strip_prefix(is_slash)?.split(is_slash);
        let (server, share) = (parts.next()?, parts.next()?);
        // `\\?\` and `\\.\` are other ways to reach anything at all.
        (!matches!(server, "" | "?" | ".") && !share.is_empty()).then(|| (server.to_lowercase(), share.to_lowercase()))
    };
    share(path).is_some_and(|s| watched.iter().any(|w| share(w).as_ref() == Some(&s)))
}

/// `%20` and the like.
fn decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Windows' `\\?\C:\x` form confuses people and some programs.
pub(crate) fn plain_path(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(s) => s.strip_prefix(r"UNC\").map_or_else(|| PathBuf::from(s), |s| PathBuf::from(format!(r"\\{s}"))),
        None => p,
    }
}

/// "Budget_final_v3 (2) REAL.xlsx" -> "budget"
fn family(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |x| x.0).to_lowercase();
    stem.split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            let version = w.strip_prefix(['v', 'r']).unwrap_or(w);
            !version.chars().all(|c| c.is_ascii_digit())
                && !matches!(*w, "final" | "finals" | "copy" | "of" | "real" | "new" | "old" | "latest" | "rev" | "draft" | "revised" | "version" | "revisi" | "baru" | "fix" | "backup")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_that_are_versions_of_each_other() {
        for n in ["Budget.xlsx", "budget_final_v3.xlsx", "Budget (2).xlsx", "Copy of Budget REAL.xlsm", "Budget-2026-01-04.xlsx"] {
            assert_eq!(super::family(n), "budget", "{n}");
        }
        assert_ne!(super::family("Budget Jakarta.xlsx"), "budget");
        assert_eq!(super::family("2026.xlsx"), "");
    }

    #[test]
    fn only_harmless_paths_are_looked_up() {
        let watched = [r"C:\Finance".to_string(), r"\\NAS\Office\Budgets".to_string()];
        let windows = |p: &str| super::may_look_up(p, true, &watched);
        for ok in [r"C:\finance\A.xlsx", "d:/x.xlsx", r"\\nas\office\Budgets\a.xlsx", "//NAS/OFFICE/a.xlsx"] {
            assert!(windows(ok), "{ok}");
        }
        for bad in [
            r"\\evil.example\share\a.xlsx", "//evil.example/share/a.xlsx", r"\/evil.example\share\a.xlsx", r"\\nas\other\a.xlsx", r"\\nas@SSL\office\a.xlsx",
            r"\\?\UNC\evil.example\share\a.xlsx", r"\\.\UNC\evil.example\share\a", r"\??\UNC\evil.example\share\a", r"\\.\pipe\x", r"\\?\C:\a.xlsx",
            r"\\nas\office\..\..\evil\a.xlsx", r"C:\..\a.xlsx", "C:a.xlsx", "a.xlsx", r"\a.xlsx", r"\\nas", r"\\\nas\office", "", "C:\\a\0.xlsx",
        ] {
            assert!(!windows(bad), "{bad}");
        }
        let unix = |p: &str| super::may_look_up(p, false, &watched);
        assert!(unix("/Users/dewi/./a.xlsx") && unix("/Volumes/USB/network/a.xlsx"));
        for bad in ["/net/evil.example/a.xlsx", "//net/evil/a", "/./Net/evil/a", "/Users/../net/evil/a", "a.xlsx", ""] {
            assert!(!unix(bad), "{bad}");
        }
    }
}
