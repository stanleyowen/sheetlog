//! Keeps Sheetlog connected to the server and answers the Excel panels.
use crate::crypto::{Code, Session, HELLO, REFUSED, SEALED, WELCOME};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, value::RawValue, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::{protocol::WebSocketConfig, Message};

const MAX_REQUEST: usize = 64 * 1024;
const MAX_REPLY: usize = 16 * 1024 * 1024;
/// Per panel. Comparing is real work, so a panel can't pile it up.
const MAX_BUSY: usize = 4;
/// The server checks in every 30 seconds.
const SILENCE: Duration = Duration::from_secs(75);

/// Answers a request with JSON text, or a message for the person using the panel.
pub type Handler = Arc<dyn Fn(&str, Value) -> Result<String, String> + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state", content = "panels")]
pub enum State {
    #[default]
    Connecting,
    /// Connected to the server, with this many panels open.
    Online(usize),
}

/// Disconnects when dropped.
pub struct Link {
    stop: watch::Sender<bool>,
    events: broadcast::Sender<String>,
    state: Arc<Mutex<State>>,
}

impl Link {
    pub fn state(&self) -> State {
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tells every open panel that something happened.
    pub fn announce(&self, event: &str) {
        let _ = self.events.send(json!({ "event": event }).to_string());
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}

/// Turns what someone typed into a server address, or explains what's wrong with it.
pub fn check_address(typed: &str) -> Result<String, String> {
    let s = typed.trim().trim_end_matches('/');
    let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let (scheme, host) = s.split_once("://").unwrap_or_default();
    let name = host.split(':').next().unwrap_or_default();
    let local = name == "localhost" || name == "127.0.0.1";
    if name.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b)) {
        return Err("That doesn’t look like a server address. It should be like sheetlog.example.com.".into());
    }
    if !(scheme == "https" || scheme == "http" && local) {
        return Err("The server address must start with https://.".into());
    }
    Ok(format!("{scheme}://{}", host.to_ascii_lowercase()))
}

/// Connects and stays connected until the returned `Link` is dropped. Must be called within Tokio.
pub fn connect(address: &str, code: Code, handler: Handler, changed: impl Fn() + Send + Sync + 'static) -> Link {
    let (stop, mut stopped) = watch::channel(false);
    let (events, _) = broadcast::channel(16);
    let state = Arc::new(Mutex::new(State::Connecting));
    let link = Link { stop, events: events.clone(), state: state.clone() };
    let url = format!("{}/ws", address.replacen("http", "ws", 1));
    let set = move |s: State| {
        let old = std::mem::replace(&mut *state.lock().unwrap_or_else(|e| e.into_inner()), s);
        if old != s {
            changed();
        }
    };
    // Fails only if one was already chosen, which is fine.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tokio::spawn(async move {
        let mut wait = Duration::from_secs(1);
        loop {
            let began = tokio::time::Instant::now();
            tokio::select! {
                _ = stopped.changed() => return,
                _ = converse(&url, &code, &handler, &events, &set) => {}
            }
            set(State::Connecting);
            if began.elapsed() > Duration::from_secs(60) {
                wait = Duration::from_secs(1);
            }
            let mut jitter = [0];
            let _ = getrandom::fill(&mut jitter);
            tokio::select! {
                _ = stopped.changed() => return,
                _ = sleep(wait + wait * u32::from(jitter[0]) / 512) => {}
            }
            wait = (wait * 2).min(Duration::from_secs(60));
        }
    });
    link
}

#[derive(Deserialize)]
struct Request {
    id: u64,
    method: String,
    #[serde(default)]
    params: Value,
}

struct Panel {
    /// Changes when a panel starts over, so late answers to its old connection are dropped.
    turn: u64,
    session: Session,
    proven: bool,
    busy: usize,
}

fn answer(id: u64, result: Result<String, String>) -> String {
    let too_long = || Err("There are too many changes to show here. Open Sheetlog to see them.".to_string());
    let result = if result.as_ref().is_ok_and(|r| r.len() > MAX_REPLY) { too_long() } else { result };
    match result.map(RawValue::from_string) {
        Ok(Ok(raw)) => format!(r#"{{"id":{id},"ok":{}}}"#, raw.get()),
        Ok(Err(_)) => json!({ "id": id, "error": "Something went wrong in Sheetlog." }).to_string(),
        Err(e) => json!({ "id": id, "error": e }).to_string(),
    }
}

/// One connection, from joining until it ends for any reason.
async fn converse(url: &str, code: &Code, handler: &Handler, events: &broadcast::Sender<String>, set: &impl Fn(State)) -> Option<()> {
    let config = WebSocketConfig::default().max_message_size(Some(512 * 1024)).max_frame_size(Some(512 * 1024));
    let connecting = tokio_tungstenite::connect_async_with_config(url, Some(config), true);
    let (socket, _) = timeout(Duration::from_secs(20), connecting).await.ok()?.ok()?;
    let (mut out, mut incoming) = socket.split();
    out.send(Message::text(json!({ "t": "join", "role": "desktop", "room": code.room() }).to_string())).await.ok()?;
    set(State::Online(0));

    let mut events = events.subscribe();
    let (done, mut finished) = mpsc::unbounded_channel::<(u32, u64, String)>();
    let mut panels: HashMap<u32, Panel> = HashMap::new();
    let mut turns = 0;
    let address = |id: u32, body: &[u8]| Message::binary([id.to_be_bytes().as_slice(), body].concat());
    loop {
        tokio::select! {
            message = timeout(SILENCE, incoming.next()) => match message.ok()??.ok()? {
                Message::Binary(b) => {
                    let (id, frame) = b.split_at_checked(4)?;
                    let id = u32::from_be_bytes(id.try_into().ok()?);
                    match frame.first() {
                        Some(&HELLO) => {
                            let Ok(theirs) = <[u8; 16]>::try_from(&frame[1..]) else { continue };
                            let mut ours = [0; 16];
                            getrandom::fill(&mut ours).ok()?;
                            turns += 1;
                            panels.insert(id, Panel { turn: turns, session: Session::new(code, &theirs, &ours, true), proven: false, busy: 0 });
                            out.send(address(id, &[[WELCOME].as_slice(), &ours].concat())).await.ok()?;
                        }
                        Some(&SEALED) => {
                            let Some(p) = panels.get_mut(&id) else { continue };
                            let Ok(message) = p.session.open(frame, MAX_REQUEST) else {
                                // A wrong code, or something altered on the way.
                                panels.remove(&id);
                                out.send(address(id, &[REFUSED])).await.ok()?;
                                continue;
                            };
                            let Some(message) = message else { continue };
                            p.proven = true;
                            let Ok(r) = serde_json::from_slice::<Request>(&message) else { continue };
                            // The panel's first message only checks that both have the same code.
                            let quick = if r.method == "hello" {
                                Some(Ok("true".to_string()))
                            } else if p.busy >= MAX_BUSY {
                                Some(Err("Sheetlog is busy. Try again in a moment.".to_string()))
                            } else {
                                None
                            };
                            if let Some(quick) = quick {
                                for f in p.session.seal(answer(r.id, quick).as_bytes()) {
                                    out.send(address(id, &f)).await.ok()?;
                                }
                                set(State::Online(panels.values().filter(|p| p.proven).count()));
                                continue;
                            }
                            p.busy += 1;
                            let (handler, done, turn) = (handler.clone(), done.clone(), p.turn);
                            tokio::task::spawn_blocking(move || {
                                let run = std::panic::AssertUnwindSafe(|| handler(&r.method, r.params));
                                let result = std::panic::catch_unwind(run).unwrap_or_else(|_| Err("Something went wrong in Sheetlog.".into()));
                                let _ = done.send((id, turn, answer(r.id, result)));
                            });
                        }
                        _ => {}
                    }
                }
                Message::Text(t) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or_default();
                    if let Some(id) = v["panel"].as_u64().filter(|_| v["t"] == "left") {
                        panels.remove(&(id as u32));
                        set(State::Online(panels.values().filter(|p| p.proven).count()));
                    }
                }
                Message::Ping(_) => out.flush().await.ok()?,
                Message::Close(_) => return None,
                _ => {}
            },
            Some((id, turn, reply)) = finished.recv() => {
                if let Some(p) = panels.get_mut(&id).filter(|p| p.turn == turn) {
                    p.busy -= 1;
                    for f in p.session.seal(reply.as_bytes()) {
                        out.send(address(id, &f)).await.ok()?;
                    }
                }
            }
            event = events.recv() => if let Ok(event) = event {
                for (id, p) in panels.iter_mut().filter(|(_, p)| p.proven) {
                    for f in p.session.seal(event.as_bytes()) {
                        out.send(address(*id, &f)).await.ok()?;
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(check_address(" Sheetlog.example.com/ ").unwrap(), "https://sheetlog.example.com");
        assert_eq!(check_address("http://localhost:8788").unwrap(), "http://localhost:8788");
        for bad in ["", "http://sheetlog.example.com", "https://a b", "https://x/y", "ftp://x", "https://user@x"] {
            assert!(check_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn answers_are_json() {
        for (r, want) in [
            (Ok("[1]".into()), json!({ "id": 5, "ok": [1] })),
            (Err("a \"b\"".into()), json!({ "id": 5, "error": "a \"b\"" })),
            (Ok("not json".into()), json!({ "id": 5, "error": "Something went wrong in Sheetlog." })),
        ] {
            assert_eq!(serde_json::from_str::<Value>(&answer(5, r)).unwrap(), want);
        }
        assert!(answer(1, Ok(format!("\"{}\"", "x".repeat(MAX_REPLY)))).contains("too many changes"));
    }
}
