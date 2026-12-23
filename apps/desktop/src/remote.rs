//! What the Excel panel may ask for, and turning its connection on and off.
//! It is off until someone connects it in Settings.
use crate::{commands, show, watch, App};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sheetlog_link::{check_address, connect, Code, Handler, Link};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

type Reply<T> = Result<T, String>;
/// The panel can't cancel, so a slow comparison would hold up Sheetlog.
const COMPARE_LIMIT: Duration = Duration::from_secs(30);

struct Connected {
    link: Link,
    address: String,
    code: Code,
}

#[derive(Default)]
pub struct Remote(Mutex<Option<Connected>>);

impl Remote {
    fn get(&self) -> MutexGuard<'_, Option<Connected>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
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
        Arc::new(move |method, params| answer(&app, method, params))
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
    serde_json::from_value(params).map_err(|_| "Sheetlog and its Excel panel don’t match. Update Sheetlog.".into())
}

/// The panel can look at versions, name them and save copies. It can't replace files,
/// delete history, change folders, or read anything Sheetlog hasn't kept.
fn answer(app: &AppHandle, method: &str, params: Value) -> Reply<String> {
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
            let path = s.history().restore_copy(p.file, p.version).map_err(text)?;
            let _ = s.wake.send(());
            json(json!(path.file_name().unwrap_or_default().to_string_lossy()))
        }
        "name" => {
            let p: Named = read(params)?;
            s.history().set_label(p.version, &p.name).map_err(text)?;
            watch::changed(app);
            json(Value::Null)
        }
        "show" => {
            #[derive(Deserialize)]
            struct P {
                file: Option<i64>,
            }
            let p: P = read(params)?;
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
