//! Finds saved Office files by looking at folders regularly. File events would be quicker,
//! but they are unreliable on network and USB drives, which is where this matters most.
use crate::objects::{split, Objects};
use crate::store::{plain_path, History};
use crate::{Error, Result};
use sheetlog_core::Kind;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_FILE: u64 = 500 * 1024 * 1024;
/// A file that still can't be read after this many looks is left alone until it changes.
const MAX_TRIES: u32 = 5;

#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    pub path: String,
    pub why: String,
}

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub new_versions: usize,
    /// Anything the interface should refresh for: versions, renames, files gone or back.
    pub changed: bool,
    pub offline: Vec<i64>,
    pub problems: Vec<Problem>,
}

#[derive(Default)]
pub struct Scanner {
    failed: HashMap<PathBuf, (Stamp, u32, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Stamp {
    size: i64,
    mtime: i64,
}

pub(crate) fn stamp(m: &fs::Metadata) -> Stamp {
    let mtime = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i64);
    Stamp { size: m.len() as i64, mtime }
}

fn is_wanted(name: &str, kinds: &[Kind]) -> bool {
    // `~$Budget.xlsx` is Office's note that Budget.xlsx is open.
    !name.starts_with("~$") && !name.starts_with('.') && Kind::of(name).is_some_and(|k| kinds.contains(&k))
}

fn skip_dir(name: &str) -> bool {
    name.starts_with('.') || ["node_modules", "$RECYCLE.BIN", "System Volume Information", "Library"].contains(&name)
}

/// Lists files of these kinds. Returns false if some subfolder couldn't be read.
fn list(root: &Path, skip: &Path, kinds: &[Kind], out: &mut Vec<(PathBuf, Stamp)>) -> std::io::Result<bool> {
    let mut complete = true;
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if dir == root => return Err(e),
            Err(_) => {
                complete = false;
                continue;
            }
        };
        for e in entries {
            let Ok(e) = e else {
                complete = false;
                continue;
            };
            let name = e.file_name();
            let name = name.to_string_lossy();
            // Links are not followed: they could lead out of the folder or round in circles.
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() && !skip_dir(&name) && e.path() != skip {
                dirs.push(e.path());
            } else if kind.is_file() && is_wanted(&name, kinds) {
                match e.metadata() {
                    Ok(m) => out.push((e.path(), stamp(&m))),
                    Err(_) => complete = false,
                }
            }
        }
    }
    Ok(complete)
}

struct Known {
    id: i64,
    stamp: Stamp,
    missing: bool,
}

impl Scanner {
    /// Looks at every watched folder once.
    pub fn scan(&mut self, h: &mut History) -> Result<ScanReport> {
        let mut report = ScanReport::default();
        let kinds = h.kinds()?;
        for folder in h.folders()?.into_iter().filter(|f| f.watching) {
            let mut found = Vec::new();
            // Not reachable, for example an unplugged drive. Its files are not gone.
            let Ok(complete) = list(Path::new(&folder.path), &plain_path(h.dir.clone()), &kinds, &mut found) else {
                report.offline.push(folder.id);
                continue;
            };
            self.scan_folder(h, folder.id, &kinds, found, complete, &mut report)?;
        }
        Ok(report)
    }

    fn scan_folder(&mut self, h: &mut History, folder: i64, kinds: &[Kind], found: Vec<(PathBuf, Stamp)>, complete: bool, report: &mut ScanReport) -> Result<()> {
        let mut known: HashMap<String, Known> = h
            .db
            .prepare_cached("SELECT path, id, disk_size, disk_mtime, missing FROM files WHERE folder_id = ?1")?
            .query_map([folder], |r| {
                Ok((r.get(0)?, Known { id: r.get(1)?, stamp: Stamp { size: r.get(2)?, mtime: r.get(3)? }, missing: r.get(4)? }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let present: HashSet<&Path> = found.iter().map(|f| f.0.as_path()).collect();
        for (path, now) in &found {
            let Some(text) = path.to_str() else {
                report.problems.push(Problem { path: path.to_string_lossy().into(), why: "The file name can’t be read.".into() });
                continue;
            };
            let old = known.remove(text);
            if let Some(k) = &old {
                if k.missing {
                    h.db.execute("UPDATE files SET missing = 0 WHERE id = ?1", [k.id])?;
                    report.changed = true;
                }
                if k.stamp == *now {
                    self.failed.remove(path);
                    continue;
                }
            }
            if let Some((at, tries, why)) = self.failed.get(path) {
                if at == now && *tries >= MAX_TRIES {
                    report.problems.push(Problem { path: text.into(), why: why.clone() });
                    continue;
                }
            }
            match capture(h, folder, path, &present) {
                Ok((new, _)) => {
                    self.failed.remove(path);
                    report.new_versions += usize::from(new);
                    report.changed = true;
                }
                Err(e) => {
                    // Often just a save in progress, so only mention it if it keeps happening.
                    let entry = self.failed.entry(path.clone()).or_insert((*now, 0, String::new()));
                    if entry.0 != *now {
                        *entry = (*now, 0, String::new());
                    }
                    entry.1 += 1;
                    entry.2 = e.to_string();
                    let serious = matches!(&e, Error::Io(e) if e.kind() == std::io::ErrorKind::StorageFull) || matches!(e, Error::Db(_));
                    if entry.1 >= MAX_TRIES || serious {
                        report.problems.push(Problem { path: text.into(), why: e.to_string() });
                    }
                }
            }
        }
        if complete {
            // Files of a kind that is switched off weren't looked for, so they aren't gone.
            for (path, k) in known.iter().filter(|(p, k)| !k.missing && Kind::of(p).is_some_and(|k| kinds.contains(&k))) {
                // The path is checked too: a file that was just recognised as renamed has a new one.
                report.changed |= h.db.execute("UPDATE files SET missing = 1 WHERE id = ?1 AND path = ?2", params![k.id, path])? > 0;
            }
        }
        self.failed.retain(|p, _| present.contains(p.as_path()) || p.exists());
        Ok(())
    }
}

/// Opens a file for reading only if it is an ordinary file, not a link or a pipe. The check is
/// made on the open file, so the file can't be swapped for something else in between.
pub(crate) fn open_plain(path: &Path) -> Result<(fs::File, fs::Metadata)> {
    let mut o = fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Not waiting also means a named pipe can't hold up every folder's scan.
        o.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    // Making links on Windows needs special rights, and its no-follow flag would also stop
    // cloud folders from downloading files, so it is only checked beforehand there.
    #[cfg(windows)]
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return crate::told("This is a link to another file, so it was skipped.");
    }
    let f = match o.open(path) {
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return crate::told("This is a link to another file, so it was skipped."),
        r => r?,
    };
    let m = f.metadata()?;
    if !m.is_file() {
        return crate::told("This isn’t an ordinary file, so it was skipped.");
    }
    Ok((f, m))
}

/// Reads a file only if it is complete and nobody changed it meanwhile.
fn read_stable(path: &Path) -> Result<(Vec<u8>, Stamp, sheetlog_core::Meta)> {
    let Some(kind) = path.to_str().and_then(Kind::of) else { return crate::told("This isn’t a kind of file Sheetlog keeps.") };
    let (f, before) = open_plain(path)?;
    if before.len() > MAX_FILE {
        return crate::told("This file is larger than 500 MB, so its versions aren’t kept.");
    }
    let mut data = Vec::with_capacity(before.len() as usize);
    (&f).take(MAX_FILE + 1).read_to_end(&mut data)?;
    let after = stamp(&f.metadata()?);
    if stamp(&before) != after || after.size != data.len() as i64 {
        return crate::told("The file was still being saved.");
    }
    // A bug in the reader must never stop other files from being kept.
    match std::panic::catch_unwind(|| sheetlog_core::read_meta(&data, kind)) {
        Ok(Ok(meta)) => Ok((data, after, meta)),
        _ => crate::told(format!("This doesn’t look like a complete {} file.", kind.app())),
    }
}

/// Stores a file's contents, large ones in pieces.
fn store(tx: &Transaction, objects: &Objects, hash: &str, data: &[u8]) -> Result<()> {
    let pieces = split(data);
    if pieces.is_empty() {
        return objects.put(hash, data);
    }
    // Every piece is looked at even if this file was stored before: some may be gone after a crash.
    tx.execute("DELETE FROM pieces WHERE whole = ?1", [hash])?;
    let mut add = tx.prepare_cached("INSERT INTO pieces (whole, n, hash, size) VALUES (?1, ?2, ?3, ?4)")?;
    for (n, piece) in pieces.into_iter().enumerate() {
        let name = blake3::hash(piece).to_hex().to_string();
        objects.put(&name, piece)?;
        add.execute(params![hash, n as i64, name, piece.len() as i64])?;
    }
    Ok(())
}

/// Records the file's current contents. Returns false if they were already the latest version,
/// and the size and time of what was read.
pub(crate) fn capture(h: &mut History, folder: i64, path: &Path, present: &HashSet<&Path>) -> Result<(bool, Stamp)> {
    let (data, at, meta) = read_stable(path)?;
    let Some(text) = path.to_str() else { return crate::told("The file name can’t be read.") };
    let hash = blake3::hash(&data).to_hex().to_string();
    let mark = crate::mark::read(path);
    // The write lock is taken before storing the contents, so a clean-up can't remove them in between.
    let tx = h.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut id: Option<i64> = tx.query_row("SELECT id FROM files WHERE path = ?1", [text], |r| r.get(0)).optional()?;
    if id.is_none() {
        // A new path with the contents of a file that just disappeared is a rename or a move.
        let candidates: Vec<(i64, String, i64)> = tx
            .prepare_cached(
                "SELECT f.id, f.path, f.folder_id FROM versions v JOIN files f ON f.id = v.file_id
                 WHERE v.hash = ?1 AND v.id = (SELECT max(id) FROM versions WHERE file_id = f.id)",
            )?
            .query_map([&hash], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        id = candidates
            .into_iter()
            .find(|(_, p, f)| {
                if Kind::of(p) != Kind::of(text) {
                    return false;
                }
                let p = Path::new(p);
                // The parent must be reachable: files on an unplugged drive haven't moved.
                if *f == folder { !present.contains(p) } else { !p.exists() && p.parent().is_some_and(Path::is_dir) }
            })
            .map(|c| c.0);
        if let Some(id) = id {
            tx.execute("UPDATE files SET path = ?2, folder_id = ?3, missing = 0 WHERE id = ?1", params![id, text, folder])?;
        }
    }
    let id = match id {
        Some(id) => {
            tx.execute(
                "UPDATE files SET disk_size = ?2, disk_mtime = ?3, missing = 0, folder_id = ?4 WHERE id = ?1",
                params![id, at.size, at.mtime, folder],
            )?;
            id
        }
        None => {
            tx.execute("INSERT INTO files (folder_id, path, disk_size, disk_mtime) VALUES (?1, ?2, ?3, ?4)", params![folder, text, at.size, at.mtime])?;
            tx.last_insert_rowid()
        }
    };
    let last: Option<(String, i64)> =
        tx.query_row("SELECT hash, saved_at FROM versions WHERE file_id = ?1 ORDER BY id DESC LIMIT 1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let new = last.as_ref().is_none_or(|l| l.0 != hash);
    if new {
        store(&tx, &h.objects, &hash, &data)?;
        // Copying an old file over a new one keeps its old date. The timeline shows when it happened.
        let now = jiff::Timestamp::now().as_millisecond();
        let saved = at.mtime / 1_000_000;
        let saved = if last.is_some_and(|l| saved <= l.1) || saved > now { now } else { saved };
        tx.execute(
            "INSERT INTO versions (file_id, hash, size, saved_at, author, encrypted, mark) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, hash, at.size, saved, meta.author, meta.encrypted, mark],
        )?;
    }
    tx.commit()?;
    Ok((new, at))
}
