//! Everything the interface can ask for. It refers to files and versions by number only,
//! so it has no way to reach a file that isn't already in the history.
use crate::{remote, watch, App};
use serde::Serialize;
use sheetlog_core::{compare_documents, read, Comparison};
use sheetlog_history::{File, Folder, Kind, Usage, Version};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::ipc::Response;
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type Reply<T> = Result<T, String>;
const REMEMBER: usize = 12;
const REMEMBER_SIZE: usize = 8 << 20;

pub struct DataDir(pub PathBuf);

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Everything {
    folders: Vec<Folder>,
    files: Vec<File>,
    status: watch::Status,
    usage: Usage,
    autostart: bool,
    kinds: Vec<Kind>,
    /// False if this person started with Sheetlog 0.1.0 and hasn't been asked yet.
    kinds_chosen: bool,
    panel: Option<remote::Info>,
}

#[tauri::command(async)]
pub fn state(app: AppHandle, s: State<App>) -> Reply<Everything> {
    let status = s.status().clone();
    let h = s.history();
    Ok(Everything {
        folders: h.folders().map_err(text)?,
        files: h.files().map_err(text)?,
        usage: h.usage().map_err(text)?,
        kinds: h.kinds().map_err(text)?,
        kinds_chosen: h.kinds_chosen().map_err(text)?,
        status,
        panel: remote::info(&app),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
    })
}

/// Which kinds of files to keep, from now on. Versions that were already kept stay.
#[tauri::command(async)]
pub fn set_kinds(app: AppHandle, s: State<App>, kinds: Vec<String>) -> Reply<()> {
    let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|k| kinds.iter().any(|x| x == k.key())).collect();
    if kinds.is_empty() {
        return Err("Choose at least one kind of file.".into());
    }
    s.history().set_kinds(&kinds).map_err(text)?;
    s.status().ready = false;
    let _ = s.wake.send(());
    watch::changed(&app);
    Ok(())
}

/// Returns false if the person cancelled.
#[tauri::command(async)]
pub fn choose_folder(app: AppHandle, s: State<App>) -> Reply<bool> {
    let Some(picked) = app.dialog().file().set_title("Choose a folder with Office files").blocking_pick_folder() else {
        return Ok(false);
    };
    s.history().add_folder(&picked.into_path().map_err(text)?).map_err(text)?;
    s.status().ready = false;
    let _ = s.wake.send(());
    watch::changed(&app);
    Ok(true)
}

#[tauri::command(async)]
pub fn remove_folder(app: AppHandle, s: State<App>, dir: State<DataDir>, id: i64, forget: bool) -> Reply<()> {
    s.history().remove_folder(id, forget).map_err(text)?;
    if forget {
        forget_comparisons(&s);
        clear_opened(&dir.0);
    }
    watch::changed(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn timeline(s: State<App>, file: i64) -> Reply<Vec<Version>> {
    s.history().timeline(file).map_err(text)
}

/// Reads and compares away from the history lock, so nothing else has to wait.
pub fn work(s: &App, old: Option<i64>, new: i64, stop: &dyn Fn() -> bool) -> Reply<String> {
    let load = |id: i64| {
        let h = s.history();
        let v = h.version(id).map_err(text)?;
        let kind = Kind::of(&v.file_name).ok_or("This kind of file can’t be shown.")?;
        Ok::<_, String>((h.contents(&v).map_err(text)?, v.hash, kind))
    };
    let (new, new_hash, kind) = load(new)?;
    let old = old.map(load).transpose()?;
    if old.as_ref().is_some_and(|o| o.2 != kind) {
        return Err("Only files of the same type can be compared.".into());
    }
    let key = format!("{}:{new_hash}", old.as_ref().map_or("", |o| &o.1));
    let mut memory = s.compared.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = memory.iter().position(|m| m.0 == key) {
        let hit = memory.remove(i);
        memory.push(hit.clone());
        return Ok(hit.1);
    }
    drop(memory);
    let run = || -> Reply<Comparison> {
        let b = read(&new, kind).map_err(text)?;
        if stop() {
            return Err("cancelled".into());
        }
        let a = old.as_ref().map(|o| read(&o.0, kind)).transpose().map_err(text)?;
        compare_documents(a.as_ref(), &b, stop).map_err(|_| "cancelled".into())
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .unwrap_or_else(|_| Err("Sheetlog couldn’t compare these versions. You can still restore them.".into()))?;
    let json = serde_json::to_string(&result).map_err(text)?;
    // Only small results are kept, so a few large ones can't fill the memory.
    if json.len() <= REMEMBER_SIZE {
        let mut memory = s.compared.lock().unwrap_or_else(|e| e.into_inner());
        memory.push((key, json.clone()));
        if memory.len() > REMEMBER {
            memory.remove(0);
        }
    }
    Ok(json)
}

/// For the window, where only the latest comparison matters.
fn work_latest(s: &App, old: Option<i64>, new: i64) -> Reply<Response> {
    let turn = s.latest_compare.fetch_add(1, Ordering::Relaxed) + 1;
    work(s, old, new, &|| s.latest_compare.load(Ordering::Relaxed) != turn).map(Response::new)
}

#[tauri::command(async)]
pub fn compare(s: State<App>, old: i64, new: i64) -> Reply<Response> {
    work_latest(&s, Some(old), new)
}

#[tauri::command(async)]
pub fn view(s: State<App>, version: i64) -> Reply<Response> {
    work_latest(&s, None, version)
}

/// Returns the new file's name.
#[tauri::command(async)]
pub fn restore_copy(app: AppHandle, s: State<App>, file: i64, version: i64) -> Reply<String> {
    let path = s.history().restore_copy(file, version).map_err(text)?;
    let _ = app.opener().reveal_item_in_dir(&path);
    let _ = s.wake.send(());
    Ok(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

#[tauri::command(async)]
pub fn restore_replace(app: AppHandle, s: State<App>, file: i64, version: i64) -> Reply<()> {
    let done = s.history().restore_replace(file, version).map_err(text);
    watch::changed(&app);
    done
}

fn opened(dir: &Path) -> PathBuf {
    dir.join("opened")
}

/// Copies made by "Open" are only for looking at, so they go when the app starts again.
pub fn clear_opened(dir: &Path) {
    let _ = std::fs::remove_dir_all(opened(dir));
}

#[tauri::command(async)]
pub fn open_version(app: AppHandle, s: State<App>, dir: State<DataDir>, version: i64) -> Reply<()> {
    let h = s.history();
    let v = h.version(version).map_err(text)?;
    let data = h.contents(&v).map_err(text)?;
    let name = Path::new(&v.file_name);
    let (stem, ext) = (name.file_stem().unwrap_or_default().to_string_lossy(), name.extension().unwrap_or_default().to_string_lossy());
    let dir = opened(&dir.0);
    std::fs::create_dir_all(&dir).map_err(text)?;
    let path = dir.join(format!("{stem} - old version {}.{ext}", v.id));
    if !path.exists() {
        std::fs::write(&path, data).map_err(text)?;
        if let Err(e) = h.mark_copy(&v, &path) {
            let _ = std::fs::remove_file(&path);
            return Err(text(e));
        }
        // Read-only, so nobody types into a copy that is about to disappear.
        let mut p = std::fs::metadata(&path).map_err(text)?.permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&path, p).map_err(text)?;
    }
    drop(h);
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(text)
}

#[tauri::command(async)]
pub fn reveal(app: AppHandle, s: State<App>, file: i64) -> Reply<()> {
    let f = s.history().file(file).map_err(text)?;
    app.opener().reveal_item_in_dir(f.path).map_err(|_| "This file can’t be found right now.".into())
}

#[tauri::command(async)]
pub fn name_version(s: State<App>, version: i64, name: String) -> Reply<()> {
    s.history().set_label(version, &name).map_err(text)
}

#[tauri::command(async)]
pub fn suggestions(s: State<App>, file: i64) -> Reply<Vec<File>> {
    s.history().suggestions(file).map_err(text)
}

#[tauri::command(async)]
pub fn link(s: State<App>, file: i64, source: i64) -> Reply<()> {
    s.history().link(file, source).map_err(text)
}

#[tauri::command(async)]
pub fn unlink(s: State<App>, file: i64, source: i64) -> Reply<()> {
    s.history().unlink(file, source).map_err(text)
}

fn forget_comparisons(s: &App) {
    s.compared.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[tauri::command(async)]
pub fn forget_file(app: AppHandle, s: State<App>, dir: State<DataDir>, file: i64) -> Reply<()> {
    s.history().forget_file(file).map_err(text)?;
    forget_comparisons(&s);
    clear_opened(&dir.0);
    watch::changed(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn forget_everything(app: AppHandle, s: State<App>, dir: State<DataDir>) -> Reply<()> {
    remote::disconnect(&app, &s)?;
    s.history().forget_everything().map_err(text)?;
    forget_comparisons(&s);
    clear_opened(&dir.0);
    watch::changed(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn set_autostart(app: AppHandle, on: bool) -> Reply<()> {
    let a = app.autolaunch();
    if on { a.enable() } else { a.disable() }.map_err(text)
}

#[tauri::command(async)]
pub fn set_paused(app: AppHandle, s: State<App>, paused: bool) -> Reply<()> {
    s.set_paused(&app, paused);
    Ok(())
}
