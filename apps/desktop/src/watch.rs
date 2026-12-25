//! Looks for saved files in the background.
use crate::{notify, remote, App};
use serde::Serialize;
use sheetlog_history::{History, Problem, Scanner};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

const LOW_DISK: u64 = 1 << 30;

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub paused: bool,
    /// False until every folder has been looked at once.
    pub ready: bool,
    pub offline: Vec<i64>,
    pub problems: Vec<Problem>,
    pub low_disk: bool,
    /// Versions are not being kept at all.
    pub stopped: Option<String>,
}

pub fn changed(app: &AppHandle) {
    let _ = app.emit("changed", ());
    remote::announce(app);
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub fn start(app: AppHandle, mut history: History, woken: Receiver<()>) {
    std::thread::spawn(move || {
        let mut scanner = Scanner::default();
        let mut cleaned: Option<Instant> = None;
        loop {
            let state = app.state::<App>();
            let started = Instant::now();
            if !state.paused.load(Ordering::Relaxed) {
                let mut next = Status { ready: true, ..Status::default() };
                let mut fresh = false;
                match scanner.scan(&mut history) {
                    Ok(r) => {
                        fresh = r.changed;
                        next.offline = r.offline;
                        next.problems = r.problems;
                    }
                    Err(e) => next.stopped = Some(e.to_string()),
                }
                next.low_disk = history.free_space().is_ok_and(|free| free < LOW_DISK);
                let news = {
                    let mut s = state.status();
                    next.paused = s.paused;
                    let differs = fresh
                        || !s.ready
                        || s.offline != next.offline
                        || s.low_disk != next.low_disk
                        || s.stopped != next.stopped
                        || s.problems.iter().map(|p| (&p.path, &p.why)).ne(next.problems.iter().map(|p| (&p.path, &p.why)));
                    // Only interrupt people when their files have stopped being protected.
                    if next.stopped.is_some() && s.stopped.is_none() {
                        notify(&app, "Sheetlog has stopped keeping versions", next.stopped.as_deref().unwrap_or_default());
                    } else if next.low_disk && !s.low_disk {
                        notify(&app, "The disk is almost full", "Sheetlog may soon be unable to keep new versions.");
                    }
                    *s = next;
                    differs
                };
                if news {
                    changed(&app);
                }
                if cleaned.is_none_or(|t| t.elapsed() > Duration::from_secs(86_400)) {
                    cleaned = Some(Instant::now());
                    if history.clean_up(now()).is_ok_and(|n| n > 0) {
                        changed(&app);
                    }
                }
            }
            // Large or slow folders are looked at less often, to stay out of the way.
            let pause = (started.elapsed() * 50).clamp(Duration::from_secs(3), Duration::from_secs(60));
            if let Err(std::sync::mpsc::RecvTimeoutError::Disconnected) = woken.recv_timeout(pause) {
                return;
            }
        }
    });
}
