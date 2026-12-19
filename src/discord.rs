//! Discord Rich Presence: shows only the software name and its logo.
//!
//! Runs on a background thread that (re)connects to the local Discord client
//! whenever it is available, so starting Discord after Wavesmith works too.
//! No project names, file names or activity details are ever sent.
//!
//! Discord's replies are read and checked: the IPC handshake answers with a
//! `READY` event, or closes the connection with an error such as
//! "Invalid Client ID" — which is reported to the UI instead of being ignored.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use parking_lot::Mutex;

/// Wavesmith's Discord application ID (built in — no user configuration).
/// The application is named "Wavesmith" on the Discord developer portal and
/// has `assets/logo.png` uploaded as the art asset [`LOGO_ASSET`].
/// A build can override it with `WAVESMITH_DISCORD_APP_ID=<id> cargo build`.
pub const APP_ID: &str = match option_env!("WAVESMITH_DISCORD_APP_ID") {
    Some(id) => id,
    None => "1583571872413516056",
};

/// Whether a usable application ID is compiled in (Discord IDs are numeric snowflakes).
pub fn app_id() -> Option<&'static str> {
    let id = APP_ID.trim();
    (id.len() >= 15 && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// Starts presence automatically if it is compiled in and not switched off.
pub fn start_if_enabled(enabled: bool) -> Option<Presence> {
    if enabled { app_id().map(Presence::start) } else { None }
}

/// Name of the Rich Presence art asset holding `assets/logo.png`.
pub const LOGO_ASSET: &str = "logo";
pub const NAME: &str = "Wavesmith";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Trying to reach the Discord desktop app.
    Connecting,
    /// No Discord desktop app found (not running, or sandboxed without IPC).
    DiscordNotFound,
    /// Presence is visible.
    Connected,
    /// Discord refused the application ID or the activity.
    Rejected(String),
}

impl Status {
    pub fn describe(&self) -> String {
        match self {
            Status::Connecting => "Connecting to Discord...".into(),
            Status::DiscordNotFound => "Discord desktop app not found — retrying".into(),
            Status::Connected => "Connected — showing \"Wavesmith\" and its logo".into(),
            Status::Rejected(m) => format!("Rejected by Discord: {m}"),
        }
    }
}

pub struct Presence {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}

impl Presence {
    pub fn start(app_id: &str) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status::Connecting));
        let (s, st, id) = (stop.clone(), status.clone(), app_id.to_string());
        let _ = std::thread::Builder::new().name("discord-presence".into()).spawn(move || run(id, s, st));
        Self { stop, status }
    }

    pub fn status(&self) -> Status {
        self.status.lock().clone()
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn presence<'a>() -> activity::Activity<'a> {
    activity::Activity::new().assets(activity::Assets::new().large_image(LOGO_ASSET).large_text(NAME))
}

/// Sleeps in small steps; returns false when asked to stop.
fn wait(stop: &AtomicBool, d: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    !stop.load(Ordering::Relaxed)
}

/// Reads one reply. `Ok(())` for a normal response, `Err(message)` when
/// Discord closed the connection (opcode 2) or answered with an ERROR event.
fn check_reply(client: &mut DiscordIpcClient) -> Result<(), String> {
    let (op, data) = client.recv().map_err(|e| format!("connection lost ({e})"))?;
    let message = || data.get("message").and_then(|m| m.as_str()).unwrap_or("unknown error").to_string();
    if op == 2 {
        return Err(message());
    }
    if data.get("evt").and_then(|e| e.as_str()) == Some("ERROR") {
        let m = data
            .get("data")
            .and_then(|d| d.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("unknown error")
            .to_string();
        return Err(m);
    }
    Ok(())
}

/// One session: handshake, publish, refresh. Returns the reason it ended.
fn session(client: &mut DiscordIpcClient, app_id: &str, stop: &AtomicBool, status: &Mutex<Status>) -> Result<(), Status> {
    // Manual handshake: the crate's `connect()` reads and discards the reply, so a
    // rejected application ID would go unnoticed. The reply is READY, or a close
    // frame such as "Invalid Client ID".
    client.send(serde_json::json!({ "v": 1, "client_id": app_id }), 0).map_err(|_| Status::Connecting)?;
    check_reply(client).map_err(Status::Rejected)?;
    client.set_activity(presence()).map_err(|_| Status::Connecting)?;
    check_reply(client).map_err(Status::Rejected)?;
    *status.lock() = Status::Connected;
    loop {
        if !wait(stop, Duration::from_secs(15)) {
            let _ = client.clear_activity();
            return Ok(());
        }
        client.set_activity(presence()).map_err(|_| Status::Connecting)?;
        check_reply(client).map_err(|_| Status::Connecting)?;
    }
}

fn run(app_id: String, stop: Arc<AtomicBool>, status: Arc<Mutex<Status>>) {
    while !stop.load(Ordering::Relaxed) {
        let mut client = DiscordIpcClient::new(&app_id);
        let retry = match client.connect_ipc() {
            Err(_) => {
                *status.lock() = Status::DiscordNotFound;
                Duration::from_secs(10)
            }
            Ok(()) => match session(&mut client, &app_id, &stop, &status) {
                Ok(()) => {
                    let _ = client.close();
                    return;
                }
                Err(Status::Rejected(m)) => {
                    eprintln!("Discord Rich Presence rejected: {m}");
                    *status.lock() = Status::Rejected(m);
                    // A wrong ID will not fix itself; retry slowly (Apply in Settings restarts us).
                    Duration::from_secs(60)
                }
                Err(other) => {
                    *status.lock() = other;
                    Duration::from_secs(5)
                }
            },
        };
        let _ = client.close();
        if !wait(&stop, retry) {
            return;
        }
    }
}
