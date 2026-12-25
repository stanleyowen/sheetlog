//! Keeps Sheetlog connected to the server and answers the Office panels.
use crate::crypto::{Code, Session, HELLO, REFUSED, SEALED, WELCOME};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, value::RawValue, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::{protocol::WebSocketConfig, Message};

const MAX_REQUEST: usize = 64 * 1024;
const MAX_REPLY: usize = 16 * 1024 * 1024;
/// Per panel. Comparing is real work, so a panel can't pile it up.
const MAX_BUSY: usize = 4;
/// The server allows this many too, but it isn't trusted to.
const MAX_PANELS: usize = 16;
/// The server could hold a request back and deliver it much later. Both ends run on the same
/// computer, so their clocks agree.
const MAX_AGE: Duration = Duration::from_secs(60);
/// The server checks in every 30 seconds.
const SILENCE: Duration = Duration::from_secs(75);

/// The files one panel has opened since it connected. It may not ask about any others.
#[derive(Clone, Default)]
pub struct Opened(Arc<Mutex<HashSet<i64>>>);

impl Opened {
    pub fn add(&self, file: i64) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(file);
    }

    pub fn all(&self) -> Vec<i64> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect()
    }
}

/// Answers a request with JSON text, or a message for the person using the panel.
pub type Handler = Arc<dyn Fn(&Opened, &str, Value) -> Result<String, String> + Send + Sync>;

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
    /// When it was sent, in milliseconds since 1970. Panels made for 0.2.0 and earlier don't say.
    at: Option<f64>,
}

impl Request {
    fn is_late(&self) -> bool {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64);
        // Written so that anything that isn't a sensible number counts as late.
        self.at.is_some_and(|at| !((now - at).abs() <= MAX_AGE.as_millis() as f64))
    }
}

struct Panel {
    /// Changes when a panel starts over, so late answers to its old connection are dropped.
    turn: u64,
    session: Session,
    proven: bool,
    busy: usize,
    opened: Opened,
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
                            if panels.len() >= MAX_PANELS && !panels.contains_key(&id) {
                                continue;
                            }
                            let Ok(theirs) = <[u8; 16]>::try_from(&frame[1..]) else { continue };
                            let mut ours = [0; 16];
                            getrandom::fill(&mut ours).ok()?;
                            turns += 1;
                            panels.insert(id, Panel { turn: turns, session: Session::new(code, &theirs, &ours, true), proven: false, busy: 0, opened: Opened::default() });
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
                            let quick = if r.is_late() {
                                Some(Err("This request took too long to arrive. Try again.".to_string()))
                            } else if r.method == "hello" {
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
                            let (handler, done, turn, opened) = (handler.clone(), done.clone(), p.turn, p.opened.clone());
                            tokio::task::spawn_blocking(move || {
                                let run = std::panic::AssertUnwindSafe(|| handler(&opened, &r.method, r.params));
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

    /// Plays the server, so it can do things the real one wouldn't.
    #[tokio::test]
    async fn panels_are_limited_and_kept_apart() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let code = Code::generate().unwrap();
        let handler: Handler = Arc::new(|opened, method, params| {
            if method == "open" {
                opened.add(params.as_i64().unwrap());
            }
            Ok(json!(opened.all()).to_string())
        });
        let _link = connect(&address, code.clone(), handler, || {});
        let mut ws = tokio_tungstenite::accept_async(server.accept().await.unwrap().0).await.unwrap();
        assert!(matches!(ws.next().await, Some(Ok(Message::Text(_)))));

        let ours = [7; 16];
        let mut sessions = Vec::new();
        for id in 0..40u32 {
            ws.send(Message::binary([id.to_be_bytes().as_slice(), &[HELLO], &ours].concat())).await.unwrap();
        }
        while let Ok(Some(Ok(Message::Binary(b)))) = timeout(Duration::from_millis(500), ws.next()).await {
            assert_eq!(b[4], WELCOME);
            sessions.push(Session::new(&code, &ours, &b[5..].try_into().unwrap(), false));
        }
        assert_eq!(sessions.len(), MAX_PANELS);

        for (id, method, params, want) in [(0u32, "open", 5, json!([5])), (1, "look", 0, json!([])), (0, "look", 0, json!([5]))] {
            let request = json!({ "id": 1, "method": method, "params": params }).to_string();
            for f in sessions[id as usize].seal(request.as_bytes()) {
                ws.send(Message::binary([id.to_be_bytes().as_slice(), &f].concat())).await.unwrap();
            }
            let Some(Ok(Message::Binary(b))) = ws.next().await else { panic!("no answer") };
            let reply = sessions[id as usize].open(&b[4..], 1000).unwrap().unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["ok"], want, "panel {id}: {method}");
        }

        // A request that was held back must not be carried out. An old one opens file 9 here.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as f64;
        for (at, done) in [(now, true), (now - 90_000.0, false), (now + 90_000.0, false)] {
            let request = json!({ "id": 2, "method": "open", "params": if done { 6 } else { 9 }, "at": at }).to_string();
            for f in sessions[2].seal(request.as_bytes()) {
                ws.send(Message::binary([2u32.to_be_bytes().as_slice(), &f].concat())).await.unwrap();
            }
            let Some(Ok(Message::Binary(b))) = ws.next().await else { panic!("no answer") };
            let reply: Value = serde_json::from_slice(&sessions[2].open(&b[4..], 1000).unwrap().unwrap()).unwrap();
            assert_eq!(reply["ok"], if done { json!([6]) } else { Value::Null }, "{reply}");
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
