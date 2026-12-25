//! What the Office panel may ask for, and turning its connection on and off.
//! It is off until someone connects it in Settings.
use crate::{commands, show, watch, App};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sheetlog_history::History;
use sheetlog_link::{check_address, connect, Code, Handler, Link, Opened};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

type Reply<T> = Result<T, String>;
/// The panel can't cancel, so a slow comparison would hold up Sheetlog.
const COMPARE_LIMIT: Duration = Duration::from_secs(30);
/// For all panels together. Each comparison may need a lot of memory, so the rest wait their turn.
const MAX_COMPARING: usize = 2;
const BUSY: &str = "Sheetlog is busy. Try again in a moment.";

/// Lets a few in at a time.
#[derive(Default)]
struct Turns {
    taken: Mutex<usize>,
    freed: Condvar,
}

struct Turn<'a>(&'a Turns);

impl Turns {
    fn wait(&self, longest: Duration) -> Option<Turn<'_>> {
        let taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        let (mut taken, _) = self.freed.wait_timeout_while(taken, longest, |n| *n >= MAX_COMPARING).unwrap_or_else(|e| e.into_inner());
        if *taken >= MAX_COMPARING {
            return None;
        }
        *taken += 1;
        Some(Turn(self))
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.taken.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0.freed.notify_one();
    }
}

struct Connected {
    link: Link,
    address: String,
    code: Code,
}

#[derive(Default)]
pub struct Remote {
    connected: Mutex<Option<Connected>>,
    comparing: Turns,
}

impl Remote {
    fn get(&self) -> MutexGuard<'_, Option<Connected>> {
        self.connected.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Serialize)]
pub struct Info {
    address: String,
    code: String,
    link: sheetlog_link::State,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn info(app: &AppHandle) -> Option<Info> {
    app.state::<Remote>().get().as_ref().map(|c| Info { address: c.address.clone(), code: c.code.to_string(), link: c.link.state() })
}

/// Tells open panels to look again.
pub fn announce(app: &AppHandle) {
    if let Some(remote) = app.try_state::<Remote>() {
        if let Some(c) = remote.get().as_ref() {
            c.link.announce("changed");
        }
    }
}

fn start(app: &AppHandle, address: String, code: Code) {
    let handler: Handler = {
        let app = app.clone();
        Arc::new(move |opened, method, params| answer(&app, opened, method, params))
    };
    let notify = app.clone();
    let runtime = tauri::async_runtime::handle();
    let _inside = runtime.inner().enter();
    let link = connect(&address, code.clone(), handler, move || {
        let _ = notify.emit("changed", ());
    });
    *app.state::<Remote>().get() = Some(Connected { link, address, code });
}

/// Reconnects after a restart, if it was on.
pub fn resume(app: &AppHandle) {
    let s = app.state::<App>();
    let (address, code) = {
        let h = s.history();
        (h.setting("panel_address").ok().flatten(), h.setting("panel_code").ok().flatten())
    };
    if let (Some(address), Some(code)) = (address, code.as_deref().and_then(Code::parse)) {
        start(app, address, code);
    }
}

/// Every connection gets a new code, so an old one stops working.
#[tauri::command(async)]
pub fn connect_panel(app: AppHandle, s: State<App>, address: String) -> Reply<()> {
    let address = check_address(&address)?;
    let code = Code::generate().map_err(text)?;
    {
        let h = s.history();
        h.set_setting("panel_address", &address).map_err(text)?;
        h.set_setting("panel_code", &code.to_string()).map_err(text)?;
    }
    start(&app, address, code);
    watch::changed(&app);
    Ok(())
}

pub fn disconnect(app: &AppHandle, s: &App) -> Reply<()> {
    s.history().set_setting("panel_code", "").map_err(text)?;
    *app.state::<Remote>().get() = None;
    Ok(())
}

#[tauri::command(async)]
pub fn disconnect_panel(app: AppHandle, s: State<App>) -> Reply<()> {
    disconnect(&app, &s)?;
    watch::changed(&app);
    Ok(())
}

#[derive(Deserialize)]
struct Named {
    version: i64,
    name: String,
}

fn read<T: serde::de::DeserializeOwned>(params: Value) -> Reply<T> {
    serde_json::from_value(params).map_err(|_| "Sheetlog and its Office panel don’t match. Update Sheetlog.".into())
}

/// Files and versions are numbered in order, so a panel could simply try them all. It may only
/// use files it opened by their path, and the versions in their timelines.
fn check_file(opened: &Opened, file: i64) -> Reply<()> {
    if opened.all().contains(&file) { Ok(()) } else { Err(NOT_OPEN.into()) }
}

fn check_version(h: &History, opened: &Opened, version: i64) -> Reply<()> {
    for file in opened.all() {
        if h.in_timeline(file, version).map_err(text)? {
            return Ok(());
        }
    }
    Err(NOT_OPEN.into())
}

const NOT_OPEN: &str = "That version isn’t part of the open file’s history.";

/// The panel can look at versions of the files it has opened, name them and save copies. It
/// can't replace files, delete history, change folders, or read anything Sheetlog hasn't kept.
fn answer(app: &AppHandle, opened: &Opened, method: &str, params: Value) -> Reply<String> {
    let s = app.state::<App>();
    let json = |v: Value| Ok(v.to_string());
    match method {
        "file" => {
            #[derive(Deserialize)]
            struct P {
                path: String,
            }
            let paused = s.status().paused;
            let h = s.history();
            let file = h.find(&read::<P>(params)?.path).map_err(text)?;
            if let Some(f) = &file {
                opened.add(f.id);
            }
            let versions = file.as_ref().map_or(Ok(Vec::new()), |f| h.timeline(f.id)).map_err(text)?;
            json(json!({ "file": file, "versions": versions, "paused": paused }))
        }
        "compare" => {
            #[derive(Deserialize)]
            struct P {
                old: Option<i64>,
                new: i64,
            }
            let p: P = read(params)?;
            {
                let h = s.history();
                for v in p.old.into_iter().chain([p.new]) {
                    check_version(&h, opened, v)?;
                }
            }
            let remote = app.state::<Remote>();
            let _turn = remote.comparing.wait(COMPARE_LIMIT / 2).ok_or(BUSY)?;
            let started = Instant::now();
            commands::work(&s, p.old, p.new, &|| started.elapsed() > COMPARE_LIMIT)
                .map_err(|e| if e == "cancelled" { "These versions take too long to compare here. Open them in Sheetlog instead.".into() } else { e })
        }
        "copy" => {
            #[derive(Deserialize)]
            struct P {
                file: i64,
                version: i64,
            }
            let p: P = read(params)?;
            check_file(opened, p.file)?;
            let path = s.history().restore_copy(p.file, p.version).map_err(text)?;
            let _ = s.wake.send(());
            json(json!(path.file_name().unwrap_or_default().to_string_lossy()))
        }
        "name" => {
            let p: Named = read(params)?;
            {
                let h = s.history();
                check_version(&h, opened, p.version)?;
                h.set_label(p.version, &p.name).map_err(text)?;
            }
            watch::changed(app);
            json(Value::Null)
        }
        "show" => {
            #[derive(Deserialize)]
            struct P {
                file: Option<i64>,
            }
            let p: P = read(params)?;
            if let Some(file) = p.file {
                check_file(opened, file)?;
            }
            let window = app.clone();
            app.run_on_main_thread(move || show(&window)).map_err(text)?;
            if let Some(file) = p.file {
                let _ = app.emit("open", file);
            }
            json(Value::Null)
        }
        _ => read::<()>(json!("unknown")).map(|()| String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheetlog_history::Scanner;

    #[test]
    fn a_panel_only_reaches_what_it_opened() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        std::fs::create_dir(&docs).unwrap();
        let book = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/sorted/a.xlsx")).unwrap();
        let other = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/sorted/b.xlsx")).unwrap();
        std::fs::write(docs.join("open.xlsx"), book).unwrap();
        std::fs::write(docs.join("salaries.xlsx"), other).unwrap();
        let mut h = History::open(&tmp.path().join("data")).unwrap();
        h.add_folder(&docs).unwrap();
        Scanner::default().scan(&mut h).unwrap();
        let find = |n: &str| h.files().unwrap().into_iter().find(|f| f.name == n).unwrap();
        let (open, secret) = (find("open.xlsx"), find("salaries.xlsx"));

        let opened = Opened::default();
        assert!(check_version(&h, &opened, open.latest_id.unwrap()).is_err(), "nothing is open yet");
        opened.add(open.id);
        assert!(check_version(&h, &opened, open.latest_id.unwrap()).is_ok());
        assert!(check_version(&h, &opened, secret.latest_id.unwrap()).is_err());
        assert!(check_file(&opened, open.id).is_ok());
        assert!(check_file(&opened, secret.id).is_err());
        h.link(open.id, secret.id).unwrap();
        assert!(check_version(&h, &opened, secret.latest_id.unwrap()).is_ok(), "part of the timeline now");
    }

    #[test]
    fn comparisons_take_turns() {
        let turns = Turns::default();
        let moment = Duration::from_millis(20);
        let (a, _b) = (turns.wait(moment).unwrap(), turns.wait(moment).unwrap());
        assert!(turns.wait(moment).is_none());
        std::thread::scope(|s| {
            let waiting = s.spawn(|| turns.wait(Duration::from_secs(10)).is_some());
            drop(a);
            assert!(waiting.join().unwrap());
        });
        assert!(turns.wait(moment).is_some(), "every turn is given back");
    }
}
