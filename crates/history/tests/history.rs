use sheetlog_history::*;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

struct World {
    _tmp: TempDir,
    dir: PathBuf,
    data: PathBuf,
    h: History,
    s: Scanner,
}

/// A minimal workbook whose contents depend on `n`.
fn book(n: u32) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("xl/workbook.xml", o).unwrap();
    write!(z, "<workbook><!-- {n} --></workbook>").unwrap();
    z.start_file("docProps/core.xml", o).unwrap();
    write!(z, "<p><lastModifiedBy>Dewi</lastModifiedBy></p>").unwrap();
    z.finish().unwrap().into_inner()
}

impl World {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (dir, data) = (root.join("docs"), root.join("data"));
        fs::create_dir(&dir).unwrap();
        let mut h = History::open(&data).unwrap();
        h.add_folder(&dir).unwrap();
        Self { _tmp: tmp, dir, data, h, s: Scanner::default() }
    }
    fn save(&self, name: &str, n: u32) -> PathBuf {
        let p = self.dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, book(n)).unwrap();
        p
    }
    fn scan(&mut self) -> ScanReport {
        self.s.scan(&mut self.h).unwrap()
    }
    fn only(&self) -> File {
        let f = self.h.files().unwrap();
        assert_eq!(f.len(), 1, "{f:?}");
        f[0].clone()
    }
    fn stored(&self) -> usize {
        fs::read_dir(self.data.join("objects")).unwrap().flatten().map(|d| fs::read_dir(d.path()).unwrap().count()).sum()
    }
}

#[test]
fn keeps_each_save_once() {
    let mut w = World::new();
    w.save("a.xlsx", 1);
    assert_eq!(w.scan().new_versions, 1);
    assert_eq!(w.scan().new_versions, 0);
    w.save("a.xlsx", 2);
    assert_eq!(w.scan().new_versions, 1);
    let v = w.h.timeline(w.only().id).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].author.as_deref(), Some("Dewi"));
    assert_eq!(w.h.contents(&v[0]).unwrap(), book(2));
    assert_eq!(w.h.contents(&v[1]).unwrap(), book(1));
}

#[test]
fn history_survives_a_restart() {
    let mut w = World::new();
    w.save("a.xlsx", 1);
    w.scan();
    w.h = History::open(&w.data).unwrap();
    w.s = Scanner::default();
    assert!(!w.scan().changed);
    assert_eq!(w.only().versions, 1);
}

#[test]
fn ignores_lock_files_other_files_and_hidden_folders() {
    let mut w = World::new();
    for n in ["~$a.xlsx", "notes.txt", ".hidden/b.xlsx", "old.xls"] {
        w.save(n, 1);
    }
    w.save("sub/deep/OK.XLSX", 1);
    w.scan();
    assert_eq!(w.only().name, "OK.XLSX");
}

#[cfg(unix)]
#[test]
fn does_not_follow_links_out_of_the_folder() {
    let mut w = World::new();
    let outside = w.data.join("../outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.xlsx"), book(1)).unwrap();
    std::os::unix::fs::symlink(&outside, w.dir.join("link")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.xlsx"), w.dir.join("s.xlsx")).unwrap();
    w.scan();
    assert!(w.h.files().unwrap().is_empty());
}

#[test]
fn half_written_file_is_retried_until_complete() {
    let mut w = World::new();
    let p = w.dir.join("a.xlsx");
    fs::write(&p, &book(1)[..100]).unwrap();
    let r = w.scan();
    assert_eq!((r.new_versions, r.problems.len()), (0, 0));
    fs::write(&p, book(1)).unwrap();
    assert_eq!(w.scan().new_versions, 1);
}

#[test]
fn broken_file_is_reported_and_does_not_block_others() {
    let mut w = World::new();
    fs::write(w.dir.join("bad.xlsx"), "nope").unwrap();
    w.save("good.xlsx", 1);
    assert_eq!(w.scan().new_versions, 1);
    for _ in 0..6 {
        w.scan();
    }
    assert_eq!(w.scan().problems.len(), 1);
}

#[test]
fn unplugged_drive_is_offline_not_deleted() {
    let mut w = World::new();
    w.save("a.xlsx", 1);
    w.scan();
    let away = w.dir.with_file_name("away");
    fs::rename(&w.dir, &away).unwrap();
    assert_eq!(w.scan().offline.len(), 1);
    assert!(!w.only().missing);
    fs::rename(&away, &w.dir).unwrap();
    let r = w.scan();
    assert_eq!((r.offline.len(), r.changed), (0, false));
}

#[test]
fn renamed_and_moved_files_keep_their_history() {
    let mut w = World::new();
    let p = w.save("a.xlsx", 1);
    w.scan();
    fs::create_dir(w.dir.join("sub")).unwrap();
    fs::rename(p, w.dir.join("sub/b.xlsx")).unwrap();
    assert_eq!(w.scan().new_versions, 0);
    let f = w.only();
    assert_eq!((f.name.as_str(), f.missing, f.versions), ("b.xlsx", false, 1));
}

#[test]
fn a_copy_is_a_separate_file_stored_once() {
    let mut w = World::new();
    w.save("a.xlsx", 1);
    w.save("b.xlsx", 1);
    w.scan();
    assert_eq!(w.h.files().unwrap().len(), 2);
    assert_eq!(w.stored(), 1);
}

#[test]
fn deleted_file_keeps_history_and_can_come_back() {
    let mut w = World::new();
    let p = w.save("a.xlsx", 1);
    w.scan();
    fs::remove_file(&p).unwrap();
    w.scan();
    let f = w.only();
    assert!(f.missing);
    let v = w.h.latest(f.id).unwrap().unwrap();
    w.h.restore_replace(f.id, v.id).unwrap();
    assert_eq!(fs::read(&p).unwrap(), book(1));
    assert!(!w.only().missing);
}

#[test]
fn restore_copy_never_overwrites() {
    let mut w = World::new();
    let p = w.save("a.xlsx", 1);
    w.scan();
    let f = w.only();
    let v = w.h.latest(f.id).unwrap().unwrap();
    let (one, two) = (w.h.restore_copy(f.id, v.id).unwrap(), w.h.restore_copy(f.id, v.id).unwrap());
    assert!(one != two && one != p);
    assert_eq!(fs::read(two).unwrap(), book(1));
}

#[test]
fn replace_keeps_unsaved_history_of_the_current_file() {
    let mut w = World::new();
    let p = w.save("a.xlsx", 1);
    w.scan();
    let f = w.only();
    let first = w.h.latest(f.id).unwrap().unwrap();
    w.save("a.xlsx", 2); // not scanned yet
    w.h.restore_replace(f.id, first.id).unwrap();
    assert_eq!(fs::read(&p).unwrap(), book(1));
    let all: Vec<_> = w.h.timeline(f.id).unwrap().iter().map(|v| w.h.contents(v).unwrap()).collect();
    assert_eq!(all, [book(1), book(2), book(1)]);
    assert_eq!(w.scan().new_versions, 0);
    assert_eq!(fs::read_dir(&w.dir).unwrap().count(), 1, "no temporary files left");
}

#[test]
fn replace_refuses_when_open_or_when_the_current_file_cannot_be_kept() {
    let mut w = World::new();
    let p = w.save("a.xlsx", 1);
    w.scan();
    let f = w.only();
    let v = w.h.latest(f.id).unwrap().unwrap();
    let lock = w.save("~$a.xlsx", 9);
    assert!(w.h.restore_replace(f.id, v.id).unwrap_err().to_string().contains("open in Excel"));
    fs::remove_file(lock).unwrap();
    fs::write(&p, "damaged").unwrap();
    assert!(w.h.restore_replace(f.id, v.id).is_err());
    assert_eq!(fs::read(&p).unwrap(), b"damaged");
}

/// Stands in for a full disk or a crash: contents can't be stored, so nothing may be recorded.
#[cfg(unix)]
#[test]
fn failing_storage_records_nothing_and_recovers() {
    use std::os::unix::fs::PermissionsExt;
    let mut w = World::new();
    let tmp = w.data.join("objects/tmp");
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o500)).unwrap();
    w.save("a.xlsx", 1);
    assert_eq!(w.scan().new_versions, 0);
    assert!(w.h.files().unwrap().is_empty());
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(w.scan().new_versions, 1);
}

#[test]
fn damaged_storage_is_noticed() {
    let mut w = World::new();
    w.save("a.xlsx", 1);
    w.scan();
    let v = w.h.latest(w.only().id).unwrap().unwrap();
    fs::write(w.data.join("objects").join(&v.hash[..2]).join(&v.hash), "x").unwrap();
    assert!(w.h.contents(&v).unwrap_err().to_string().contains("damaged"));
}

#[test]
fn clean_up_thins_old_versions_but_keeps_named_and_latest() {
    let mut w = World::new();
    for n in 1..=6 {
        w.save("a.xlsx", n);
        w.scan();
    }
    let id = w.only().id;
    let v = w.h.timeline(id).unwrap();
    w.h.set_label(v[5].id, "Sent to tax office").unwrap();
    let now = v[0].saved_at;
    assert_eq!(w.h.clean_up(now + 29 * 86_400_000).unwrap(), 0);
    w.h.clean_up(now + 800 * 86_400_000).unwrap();
    let left: Vec<i64> = w.h.timeline(id).unwrap().iter().map(|v| v.id).collect();
    assert_eq!(left, [v[0].id, v[5].id]);
    assert_eq!(w.stored(), 2);
}

#[test]
fn links_and_suggestions() {
    let mut w = World::new();
    w.save("Budget_final_v2.xlsx", 1);
    w.save("Budget_final_v3_REAL.xlsx", 2);
    w.save("Payroll.xlsx", 3);
    w.scan();
    let files = w.h.files().unwrap();
    let id = |n: &str| files.iter().find(|f| f.name.contains(n)).unwrap().id;
    let s = w.h.suggestions(id("v3")).unwrap();
    assert_eq!(s.iter().map(|f| f.id).collect::<Vec<_>>(), [id("v2")]);
    w.h.link(id("v3"), id("v2")).unwrap();
    assert_eq!(w.h.timeline(id("v3")).unwrap().len(), 2);
    assert!(w.h.suggestions(id("v3")).unwrap().is_empty());
}

#[test]
fn folders_inside_each_other() {
    let mut w = World::new();
    w.save("sub/a.xlsx", 1);
    w.scan();
    assert!(w.h.add_folder(&w.dir.join("sub")).is_err());
    assert!(w.h.add_folder(&w.data).is_err());
    // On Windows a whole drive is allowed, as that is how USB drives appear.
    if !cfg!(windows) {
        assert!(w.h.add_folder(Path::new("/")).is_err());
    }
    let parent = w.dir.parent().unwrap().to_path_buf();
    w.h.add_folder(&parent).unwrap();
    assert_eq!(w.h.folders().unwrap().len(), 1);
    assert_eq!(w.scan().new_versions, 0);
    assert_eq!(w.only().versions, 1);
}

#[test]
fn forgetting_really_deletes() {
    let mut w = World::new();
    w.save("a.xlsx", 1);
    w.save("b.xlsx", 2);
    w.scan();
    let id = w.h.files().unwrap()[0].id;
    w.h.forget_file(id).unwrap();
    assert_eq!(w.stored(), 1);
    assert_eq!(w.scan().new_versions, 0, "must not come straight back");
    w.save("a.xlsx", 3);
    assert_eq!(w.scan().new_versions, 1);
    w.h.forget_everything().unwrap();
    assert_eq!((w.stored(), w.h.files().unwrap().len()), (0, 0));
}

#[cfg(unix)]
#[test]
fn storage_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new();
    assert_eq!(fs::metadata(&w.data).unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn finds_files_the_way_excel_writes_them() {
    let mut w = World::new();
    let p = w.save("My Budget 紙.xlsx", 1);
    w.scan();
    // Excel writes C:\x or file:///C:/x, never the \\?\C:\x form that canonicalize gives.
    let plain = p.to_str().unwrap().trim_start_matches(r"\\?\");
    let root = if cfg!(windows) { "/" } else { "" };
    let url = format!("file://{root}{}", plain.replace('\\', "/").replace(' ', "%20").replace('紙', "%E7%B4%99"));
    let dotted = plain.replace("My Budget", "./My Budget");
    for written in [plain, url.as_str(), dotted.as_str()] {
        assert!(w.h.find(written).unwrap().is_some(), "{written}");
    }
    for other in ["", "/etc/hosts", "https://example.com/a.xlsx", "file://%", "%zz"] {
        assert!(w.h.find(other).unwrap().is_none(), "{other}");
    }
}

#[cfg(unix)]
#[test]
fn restoring_keeps_files_private_and_never_follows_links() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let mut w = World::new();
    let p = w.save("salaries.xlsx", 1);
    fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
    w.scan();
    let f = w.only();
    let v = w.h.latest(f.id).unwrap().unwrap();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&w.h.restore_copy(f.id, v.id).unwrap()), 0o600, "a copy is as private as its file");
    w.save("salaries.xlsx", 2);
    w.h.restore_replace(f.id, v.id).unwrap();
    assert_eq!(mode(&p), 0o600, "replacing keeps the file's permissions");

    // Someone swaps the file for a link to a file outside the folder.
    let outside = w.data.parent().unwrap().join("outside.xlsx");
    fs::write(&outside, book(9)).unwrap();
    fs::remove_file(&p).unwrap();
    symlink(&outside, &p).unwrap();
    let before = w.h.timeline(f.id).unwrap().len();
    let e = w.h.restore_replace(f.id, v.id).unwrap_err().to_string();
    assert!(e.contains("link"), "{e}");
    assert_eq!(w.h.timeline(f.id).unwrap().len(), before, "nothing from outside was kept");
    assert_eq!(fs::read(&outside).unwrap(), book(9));
}

#[cfg(unix)]
#[test]
fn a_named_pipe_does_not_hold_up_the_scan() {
    let mut w = World::new();
    w.save("a.xlsx", 1);
    let pipe = w.dir.join("b.xlsx");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let r = w.scan();
        let _ = done.send(r.new_versions);
    });
    assert_eq!(wait.recv_timeout(std::time::Duration::from_secs(10)), Ok(1));
}
