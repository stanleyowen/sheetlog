//! Saved file contents, named by their hash. Identical saves are stored once, and so are the
//! pictures and videos that stay the same from one save of a large file to the next.
use crate::{told, Result};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Smaller files are stored whole. Splitting them would save little and make more files.
const SPLIT_ABOVE: usize = 4 << 20;
const PIECE: (usize, usize, usize) = (256 << 10, 1 << 20, 4 << 20);

/// Cuts a large file into pieces, or returns nothing if it should be stored whole. Where to cut
/// depends only on the contents nearby, so a change in one place leaves the other pieces alone.
pub fn split(data: &[u8]) -> Vec<&[u8]> {
    if data.len() <= SPLIT_ABOVE {
        return Vec::new();
    }
    let (min, usual, max) = PIECE;
    fastcdc::v2020::FastCDC::new(data, min, usual, max).map(|c| &data[c.offset..c.offset + c.length]).collect()
}

pub struct Objects {
    dir: PathBuf,
}

/// Writes a new file and makes sure it has reached the disk. It is private to this account
/// unless `like` gives other permissions, which are set on the open file, never through a path.
/// `mark` runs before that, as a read-only file can't be marked any more.
pub fn write_synced(path: &Path, data: &[u8], like: Option<&fs::Permissions>, mark: impl FnOnce() -> std::io::Result<()>) -> std::io::Result<fs::File> {
    let result = (|| {
        let mut o = fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(path)?;
        f.write_all(data)?;
        mark()?;
        if let Some(p) = like {
            f.set_permissions(p.clone())?;
        }
        f.sync_all()?;
        Ok(f)
    })();
    if result.as_ref().is_err_and(|e: &std::io::Error| e.kind() != std::io::ErrorKind::AlreadyExists) {
        let _ = fs::remove_file(path);
    }
    result
}

impl Objects {
    pub fn open(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(dir.join("tmp"))?;
        Ok(Self { dir })
    }

    fn path(&self, hash: &str) -> PathBuf {
        self.dir.join(&hash[..2]).join(hash)
    }

    /// A crash part-way leaves only a temporary file, never a broken version.
    pub fn put(&self, hash: &str, data: &[u8]) -> Result<()> {
        let to = self.path(hash);
        if fs::metadata(&to).is_ok_and(|m| m.len() == data.len() as u64) {
            return Ok(());
        }
        fs::create_dir_all(self.dir.join(&hash[..2]))?;
        let tmp = self.dir.join("tmp").join(hash);
        let _ = fs::remove_file(&tmp);
        write_synced(&tmp, data, None, || Ok(()))?;
        fs::rename(&tmp, &to)?;
        Ok(())
    }

    /// Reads a version back, checking that it is exactly what was saved. `pieces` is empty if it
    /// was stored whole.
    pub fn get(&self, hash: &str, pieces: &[String]) -> Result<Vec<u8>> {
        let whole = [hash.to_string()];
        let mut data = Vec::new();
        for name in if pieces.is_empty() { &whole } else { pieces } {
            match fs::File::open(self.path(name)).and_then(|mut f| f.read_to_end(&mut data)) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return told("This saved version is missing from Sheetlog’s storage."),
                Err(e) => return Err(e.into()),
            }
        }
        if blake3::hash(&data).to_hex().as_str() != hash {
            return told("This saved version is damaged, so it can’t be used.");
        }
        Ok(data)
    }

    /// Deletes everything not in `used`.
    pub fn sweep(&self, used: &HashSet<String>) -> Result<()> {
        for dir in fs::read_dir(&self.dir)?.flatten() {
            let Ok(entries) = fs::read_dir(dir.path()) else { continue };
            for f in entries.flatten() {
                if dir.file_name() == "tmp" || f.file_name().to_str().is_some_and(|n| !used.contains(n)) {
                    fs::remove_file(f.path())?;
                }
            }
        }
        Ok(())
    }
}
