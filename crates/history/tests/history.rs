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
    office("xl/workbook.xml", n)
}

fn office(main: &str, n: u32) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file(main, o).unwrap();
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

/// A version may only go next to a file whose timeline shows it. Otherwise a private
/// spreadsheet could be written into someone else's shared folder.
#[test]
fn versions_of_other_files_are_not_restored() {
    let mut w = World::new();
    let shared = w.save("shared/list.xlsx", 1);
    w.save("private/salaries.xlsx", 2);
    w.scan();
    let files = w.h.files().unwrap();
    let id = |n: &str| files.iter().find(|f| f.name == n).unwrap().id;
    let secret = w.h.latest(id("salaries.xlsx")).unwrap().unwrap().id;
    assert!(w.h.restore_copy(id("list.xlsx"), secret).is_err());
    assert!(w.h.restore_replace(id("list.xlsx"), secret).is_err());
    assert_eq!(fs::read(&shared).unwrap(), book(1));
    assert_eq!(fs::read_dir(shared.parent().unwrap()).unwrap().count(), 1);
    // Once it is part of the timeline, it may.
    w.h.link(id("list.xlsx"), id("salaries.xlsx")).unwrap();
    assert!(w.h.restore_copy(id("list.xlsx"), secret).is_ok());
}

/// Sets and reads the system's mark for files from the internet.
#[cfg(any(windows, target_os = "macos"))]
mod mark {
    use std::path::Path;
    #[cfg(windows)]
    pub const WEB: &str = "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://example.com/\r\n";
    #[cfg(target_os = "macos")]
    pub const WEB: &str = "0083;65a00000;Safari;11111111-2222-3333-4444-555555555555";

    pub fn set(p: &Path) {
        #[cfg(windows)]
        std::fs::write(format!("{}:Zone.Identifier", p.display()), WEB).unwrap();
        #[cfg(target_os = "macos")]
        xattr::set(p, "com.apple.quarantine", WEB.as_bytes()).unwrap();
    }
    pub fn get(p: &Path) -> Option<String> {
        #[cfg(windows)]
        return std::fs::read_to_string(format!("{}:Zone.Identifier", p.display())).ok();
        #[cfg(target_os = "macos")]
        return xattr::get(p, "com.apple.quarantine").unwrap().map(|m| String::from_utf8(m).unwrap());
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn restored_versions_are_as_untrusted_as_they_were() {
    let mut w = World::new();
    let web = w.save("Budget v1.xlsm", 1);
    mark::set(&web);
    let own = w.save("Budget v2.xlsm", 2);
    w.scan();
    let files = w.h.files().unwrap();
    let id = |n: &str| files.iter().find(|f| f.name.contains(n)).unwrap().id;
    let (from_web, trusted) = (w.h.latest(id("v1")).unwrap().unwrap().id, w.h.latest(id("v2")).unwrap().unwrap().id);
    w.h.link(id("v2"), id("v1")).unwrap();

    // Shown in the timeline of a file that isn't marked, which must not make it trusted.
    let copy = w.h.restore_copy(id("v2"), from_web).unwrap();
    assert_eq!(mark::get(&copy).as_deref(), Some(mark::WEB));
    assert_eq!(mark::get(&w.h.restore_copy(id("v2"), trusted).unwrap()), None);
    w.h.restore_replace(id("v2"), from_web).unwrap();
    assert_eq!(mark::get(&own).as_deref(), Some(mark::WEB));

    // The original is gone, so there is nothing left to take the mark from.
    fs::remove_file(&web).unwrap();
    assert!(mark::get(&w.h.restore_copy(id("v1"), from_web).unwrap()).is_some());
}

/// The tables as Sheetlog 0.1.0 made them.
const V1: &str = "
CREATE TABLE folders (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, watching INTEGER NOT NULL DEFAULT 1);
CREATE TABLE files (
  id INTEGER PRIMARY KEY, folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  path TEXT NOT NULL UNIQUE, missing INTEGER NOT NULL DEFAULT 0,
  disk_size INTEGER NOT NULL, disk_mtime INTEGER NOT NULL);
CREATE TABLE versions (
  id INTEGER PRIMARY KEY AUTOINCREMENT, file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  hash TEXT NOT NULL, size INTEGER NOT NULL, saved_at INTEGER NOT NULL,
  author TEXT, encrypted INTEGER NOT NULL DEFAULT 0, label TEXT);
CREATE INDEX versions_file ON versions(file_id, id);
CREATE INDEX versions_hash ON versions(hash);
CREATE TABLE links (
  file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  source_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE, PRIMARY KEY (file_id, source_id));
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
PRAGMA user_version = 1;";

#[test]
fn a_history_from_0_1_0_still_works() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (dir, data) = (root.join("docs"), root.join("data"));
    fs::create_dir(&dir).unwrap();
    let hash = blake3::hash(&book(1)).to_hex().to_string();
    fs::create_dir_all(data.join("objects").join(&hash[..2])).unwrap();
    fs::write(data.join("objects").join(&hash[..2]).join(&hash), book(1)).unwrap();
    let db = rusqlite::Connection::open(data.join("history.db")).unwrap();
    db.execute_batch(V1).unwrap();
    let path = |p: &Path| p.to_str().unwrap().trim_start_matches(r"\\?\").to_string();
    db.execute("INSERT INTO folders VALUES (1, ?1, 1)", [path(&dir)]).unwrap();
    db.execute("INSERT INTO files VALUES (1, 1, ?1, 0, 0, 0)", [path(&dir.join("gone.xlsm"))]).unwrap();
    db.execute("INSERT INTO versions VALUES (7, 1, ?1, 5, 1700000000000, 'Dewi', 0, 'Sent')", [&hash]).unwrap();
    db.execute("INSERT INTO settings VALUES ('panel_code', 'x')", []).unwrap();
    drop(db);

    let mut h = History::open(&data).unwrap();
    // Another file has taken its place, which says nothing about where this version came from.
    #[cfg(any(windows, target_os = "macos"))]
    {
        fs::write(dir.join("gone.xlsm"), book(2)).unwrap();
        let copy = h.restore_copy(1, 7).unwrap();
        assert!(mark::get(&copy).is_some());
        fs::remove_file(copy).unwrap();
        fs::remove_file(dir.join("gone.xlsm")).unwrap();
    }
    let v = h.timeline(1).unwrap();
    assert_eq!((v.len(), v[0].id, v[0].label.as_deref()), (1, 7, Some("Sent")));
    let copy = h.restore_copy(1, 7).unwrap();
    assert_eq!(fs::read(&copy).unwrap(), book(1));
    // Nobody knows where it came from, so it isn't trusted.
    #[cfg(any(windows, target_os = "macos"))]
    assert!(mark::get(&copy).is_some());
    assert_eq!(h.setting("panel_code").unwrap().as_deref(), Some("x"));
    Scanner::default().scan(&mut h).unwrap();
    // Opening it again must not try to update it a second time.
    drop(h);
    // The copy stands in for the file that was gone, as if it had been renamed.
    assert_eq!(History::open(&data).unwrap().files().unwrap().len(), 1);
}

#[test]
fn word_and_powerpoint_files_are_kept_only_when_asked_for() {
    let mut w = World::new();
    w.save("a.xlsx", 1);
    fs::write(w.dir.join("a.docx"), office("word/document2.xml", 1)).unwrap();
    fs::write(w.dir.join("a.pptx"), office("ppt/presentation.xml", 1)).unwrap();
    assert!(!w.h.kinds_chosen().unwrap());
    assert_eq!(w.scan().new_versions, 1, "only Excel until someone chooses");
    w.h.set_kinds(&Kind::ALL).unwrap();
    assert!(w.h.kinds_chosen().unwrap());
    assert_eq!(w.scan().new_versions, 2);

    let files = w.h.files().unwrap();
    assert_eq!(files.iter().map(|f| f.kind).collect::<Vec<_>>(), [Kind::Word, Kind::PowerPoint, Kind::Excel]);
    // Budget.docx is not an older copy of Budget.xlsx.
    assert!(w.h.suggestions(files[2].id).unwrap().is_empty());
    assert!(w.h.link(files[2].id, files[0].id).is_err());

    w.h.set_kinds(&[Kind::Excel]).unwrap();
    assert!(!w.scan().changed);
    assert!(w.h.files().unwrap().iter().all(|f| !f.missing), "switched off is not deleted");
}

#[test]
fn a_file_must_be_what_its_name_says() {
    let mut w = World::new();
    w.h.set_kinds(&Kind::ALL).unwrap();
    w.save("really a workbook.docx", 1);
    assert_eq!(w.scan().new_versions, 0);
}

/// Word shortens the name of the file that says a document is open.
#[test]
fn replace_refuses_when_open_in_word() {
    let mut w = World::new();
    w.h.set_kinds(&[Kind::Word]).unwrap();
    for (name, lock) in [("Letter.docx", "~$Letter.docx"), ("Letters.docx", "~$etters.docx"), ("Contract.docx", "~$ntract.docx"), ("合約書二零二六年版.docx", "~$書二零二六年版.docx")] {
        let p = w.dir.join(name);
        fs::write(&p, office("word/document.xml", 1)).unwrap();
        w.scan();
        let f = w.h.files().unwrap().into_iter().find(|f| f.name == name).unwrap();
        fs::write(w.dir.join(lock), "x").unwrap();
        let e = w.h.restore_replace(f.id, f.latest_id.unwrap()).unwrap_err().to_string();
        assert!(e.contains("open in Word"), "{name}: {e}");
        fs::remove_file(w.dir.join(lock)).unwrap();
        w.h.restore_replace(f.id, f.latest_id.unwrap()).unwrap();
    }
}

/// A presentation with a large video that never changes and a little text that does.
fn deck(n: u32) -> Vec<u8> {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let video: Vec<u8> = std::iter::repeat_with(|| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()
    })
    .take(9 << 17)
    .flatten()
    .collect();
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    z.start_file("ppt/presentation.xml", o).unwrap();
    write!(z, "<p>{}</p>", "text ".repeat(n as usize * 10)).unwrap();
    z.start_file("ppt/media/media1.mp4", o).unwrap();
    z.write_all(&video).unwrap();
    z.finish().unwrap().into_inner()
}

#[test]
fn unchanged_parts_of_large_files_are_stored_once() {
    let mut w = World::new();
    w.h.set_kinds(&Kind::ALL).unwrap();
    let p = w.dir.join("a.pptx");
    for n in 1..=4 {
        fs::write(&p, deck(n)).unwrap();
        assert_eq!(w.scan().new_versions, 1);
    }
    let f = w.only();
    let v = w.h.timeline(f.id).unwrap();
    for (v, n) in v.iter().zip([4, 3, 2, 1]) {
        assert!(w.h.contents(v).unwrap() == deck(n), "version {n} comes back exactly");
    }
    let on_disk = |w: &World| -> u64 {
        fs::read_dir(w.data.join("objects")).unwrap().flatten().flat_map(|d| fs::read_dir(d.path()).unwrap().flatten()).map(|f| f.metadata().unwrap().len()).sum()
    };
    let one = deck(1).len() as u64;
    assert!(on_disk(&w) < one * 2, "four versions take {} for a file of {one}", on_disk(&w));
    assert_eq!(w.h.usage().unwrap().bytes as u64, on_disk(&w));

    // Cleaning up must not take pieces that other versions still need.
    w.h.clean_up(v[0].saved_at + 800 * 86_400_000).unwrap();
    let left = w.h.timeline(f.id).unwrap();
    assert_eq!(left.len(), 1);
    assert!(w.h.contents(&left[0]).unwrap() == deck(4));
    assert_eq!(on_disk(&w), deck(4).len() as u64, "nothing is left behind");

    // A lost piece is noticed, and stored again with the next save of the same contents.
    let big = fs::read_dir(w.data.join("objects")).unwrap().flatten().flat_map(|d| fs::read_dir(d.path()).unwrap().flatten()).next().unwrap().path();
    fs::remove_file(big).unwrap();
    assert!(w.h.contents(&left[0]).unwrap_err().to_string().contains("missing"));
    fs::write(w.dir.join("copy.pptx"), deck(4)).unwrap();
    w.scan();
    assert!(w.h.contents(&left[0]).unwrap() == deck(4));

    w.h.forget_everything().unwrap();
    assert_eq!(on_disk(&w), 0);
}

/// A read-only file can't be marked any more, so the mark has to come before the permissions.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn read_only_files_keep_their_mark() {
    let mut w = World::new();
    let p = w.save("Invoice.xlsm", 1);
    mark::set(&p);
    let mut only_read = fs::metadata(&p).unwrap().permissions();
    only_read.set_readonly(true);
    fs::set_permissions(&p, only_read).unwrap();
    w.scan();
    let f = w.only();
    let copy = w.h.restore_copy(f.id, f.latest_id.unwrap()).unwrap();
    assert_eq!(mark::get(&copy).as_deref(), Some(mark::WEB));
    assert!(fs::metadata(&copy).unwrap().permissions().readonly());
}

/// Some browsers mark a file just after saving it, when Sheetlog may already have kept it.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_mark_that_came_late_still_counts() {
    let mut w = World::new();
    let p = w.save("a.xlsm", 1);
    w.scan();
    mark::set(&p);
    let f = w.only();
    assert_eq!(mark::get(&w.h.restore_copy(f.id, f.latest_id.unwrap()).unwrap()).as_deref(), Some(mark::WEB));
}

#[test]
fn a_replaced_secret_is_gone_from_the_disk() {
    let w = World::new();
    let found = |secret: &str| {
        ["history.db", "history.db-wal"].iter().any(|f| fs::read(w.data.join(f)).is_ok_and(|d| d.windows(secret.len()).any(|x| x == secret.as_bytes())))
    };
    w.h.set_secret("panel_code", "0123-4567-89ab").unwrap();
    assert!(found("0123-4567-89ab"));
    w.h.set_secret("panel_code", "").unwrap();
    assert!(!found("0123-4567-89ab"));
}
