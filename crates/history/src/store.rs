//! The index of folders, files and versions.
use crate::objects::Objects;
use crate::{told, Result};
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
  author TEXT, encrypted INTEGER NOT NULL DEFAULT 0, label TEXT);
CREATE INDEX IF NOT EXISTS versions_file ON versions(file_id, id);
CREATE INDEX IF NOT EXISTS versions_hash ON versions(hash);
CREATE TABLE IF NOT EXISTS links (
  file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  source_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE, PRIMARY KEY (file_id, source_id));
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
PRAGMA user_version = 1;
";

pub(crate) fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

const VERSION: &str = "SELECT v.id, v.file_id, f.path, v.hash, v.size, v.saved_at, v.author, v.encrypted, v.label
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
        let db = Connection::open(dir.join("history.db"))?;
        db.busy_timeout(Duration::from_secs(15))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        // Deleted history should not linger inside the database file.
        db.pragma_update(None, "secure_delete", true)?;
        if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? > 1 {
            return told("This history was made by a newer version of Sheetlog. Please update the app.");
        }
        db.execute_batch(SCHEMA)?;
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
        let bare = written.strip_prefix("file://").map(|p| if p.as_bytes().get(2) == Some(&b':') { &p[1..] } else { p });
        for p in [Some(written.to_string()), bare.map(decode)].into_iter().flatten() {
            if let Some(f) = get(&p)? {
                return Ok(Some(f));
            }
            // The same file under another spelling: different capitals, or through a link.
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

    pub fn latest(&self, file_id: i64) -> Result<Option<Version>> {
        Ok(self.db.query_row(&format!("{VERSION} WHERE v.file_id = ?1 ORDER BY v.id DESC LIMIT 1"), [file_id], to_version).optional()?)
    }

    pub fn contents(&self, v: &Version) -> Result<Vec<u8>> {
        self.objects.get(&v.hash)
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
        all.retain(|f| f.id != me.id && !linked.contains(&f.id) && !stem.is_empty() && dir(&f.path) == dir(&me.path) && family(&f.name) == stem);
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

    /// Marks a copy of a version the way its file is marked, or as unknown if the file is gone.
    pub fn mark_copy(&self, version: &Version, copy: &Path) {
        match self.file(version.file_id).map(|f| PathBuf::from(f.path)) {
            Ok(path) if path.is_file() => crate::carry_mark(&path, copy),
            _ => crate::mark_untrusted(copy),
        }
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
        let used = tx.prepare("SELECT DISTINCT hash FROM versions")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        self.objects.sweep(&used)?;
        tx.commit()?;
        Ok(())
    }

    pub fn usage(&self) -> Result<Usage> {
        let versions = self.db.query_row("SELECT count(*) FROM versions", [], |r| r.get(0))?;
        let bytes = self.db.query_row("SELECT coalesce(sum(size), 0) FROM (SELECT size FROM versions GROUP BY hash)", [], |r| r.get(0))?;
        Ok(Usage { versions, bytes, free: fs4::available_space(&self.dir)? })
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute("INSERT INTO settings VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2", [key, value])?;
        Ok(())
    }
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
}
