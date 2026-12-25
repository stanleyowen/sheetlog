#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The desktop shell: window, tray, background watching, and the commands the interface may call.
mod commands;
mod remote;
mod watch;

use sheetlog_history::History;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, WindowEvent};
use tauri_plugin_notification::NotificationExt;

pub struct App {
    history: Mutex<History>,
    status: Mutex<watch::Status>,
    paused: AtomicBool,
    /// Nudges the watcher to look right away.
    wake: mpsc::Sender<()>,
    /// Increases with every comparison, so older ones know to give up.
    latest_compare: AtomicU64,
    /// Recent comparisons, newest last.
    compared: Mutex<Vec<(String, String)>>,
}

impl App {
    fn history(&self) -> MutexGuard<'_, History> {
        // A panic elsewhere can't leave the history half-changed: SQLite rolls it back.
        self.history.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn status(&self) -> MutexGuard<'_, watch::Status> {
        self.status.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn set_paused(&self, app: &AppHandle, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
        self.status().paused = paused;
        let _ = app.state::<PauseItem>().0.set_checked(paused);
        let _ = self.wake.send(());
        watch::changed(app);
    }
}

/// The tray's tick mark, kept in step with the button in the window.
struct PauseItem(CheckMenuItem<tauri::Wry>);

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Sheetlog", true, None::<&str>)?;
    let pause = CheckMenuItem::with_id(app, "pause", "Pause", true, false, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit (stops keeping versions)", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &pause, &PredefinedMenuItem::separator(app)?, &quit])?;
    app.manage(PauseItem(pause.clone()));
    let mut icon = TrayIconBuilder::with_id("main").menu(&menu).tooltip("Sheetlog").on_menu_event(move |app, e| match e.id().as_ref() {
        "open" => show(app),
        "pause" => app.state::<App>().set_paused(app, pause.is_checked().unwrap_or(false)),
        "quit" => app.exit(0),
        _ => {}
    });
    if let Some(i) = app.default_window_icon() {
        icon = icon.icon(i.clone());
    }
    icon.build(app)?;
    Ok(())
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::Builder::new().args(["--hidden"]).build())
        .invoke_handler(tauri::generate_handler![
            commands::state,
            commands::choose_folder,
            commands::set_kinds,
            commands::remove_folder,
            commands::timeline,
            commands::compare,
            commands::view,
            commands::restore_copy,
            commands::restore_replace,
            commands::open_version,
            commands::reveal,
            commands::name_version,
            commands::suggestions,
            commands::link,
            commands::unlink,
            commands::forget_file,
            commands::forget_everything,
            commands::set_autostart,
            commands::set_paused,
            remote::connect_panel,
            remote::disconnect_panel,
        ])
        .setup(|app| {
            // SHEETLOG_DATA keeps test runs away from the real history.
            let dir = match std::env::var_os("SHEETLOG_DATA") {
                Some(d) if cfg!(debug_assertions) => d.into(),
                _ => app.path().app_local_data_dir()?,
            };
            let history = History::open(&dir)?;
            commands::clear_opened(&dir);
            let (wake, woken) = mpsc::channel();
            app.manage(App {
                history: Mutex::new(history),
                status: Mutex::default(),
                paused: AtomicBool::new(false),
                wake,
                latest_compare: AtomicU64::new(0),
                compared: Mutex::default(),
            });
            app.manage(commands::DataDir(dir.clone()));
            app.manage(remote::Remote::default());
            remote::resume(app.handle());
            tray(app.handle())?;
            watch::start(app.handle().clone(), History::open(&dir)?, woken);
            if !std::env::args().any(|a| a == "--hidden") {
                show(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps watching; quitting is in the tray menu.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                let app = window.app_handle();
                let state = app.state::<App>();
                let h = state.history();
                if h.setting("explained_close").ok().flatten().is_none() {
                    let _ = h.set_setting("explained_close", "1");
                    notify(app, "Sheetlog is still running", "It keeps saving versions in the background. To stop it, use its icon in the menu bar or taskbar.");
                }
            }
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show(_app);
            }
        }),
        Err(e) => {
            eprintln!("Sheetlog could not start: {e}");
            std::process::exit(1);
        }
    }
}
