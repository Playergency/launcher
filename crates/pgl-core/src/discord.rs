//! Discord Rich Presence over the local Discord client's IPC socket: what the launcher and the game it runs show on
//! the player's Discord profile. Only the local client is ever reached (a Unix socket or a Windows named pipe), never
//! a network host.
//!
//! The protocol is small and written here rather than taken from a crate: a frame is a little-endian `u32` opcode, a
//! little-endian `u32` length and that many bytes of JSON. The client sends HANDSHAKE (`{"v":1,"client_id":…}`) and
//! Discord answers with a FRAME holding the READY event; after that every command is a FRAME (`SET_ACTIVITY` here),
//! each answered by a FRAME with the same nonce. Discord may send PING (answered by PONG with the same payload) and
//! CLOSE. The peer is another program: every frame it sends is length-capped and parsed as untrusted JSON.
//!
//! [`run`] is the whole client: it holds the connection while presence is wanted, reconnects with backoff when
//! Discord is not running or goes away, and closes the socket when presence is switched off. It never logs a failed
//! attempt (no Discord is the normal case), only a connection made and lost.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::{mpsc, watch};

use crate::layout::Layout;
use crate::os::ipc;

/// The Discord application „Playergency Launcher”: a public ID, not a secret. It names the activity ("Gra w
/// Playergency Launcher") and owns the pictures the activity names (`logo`, `badge`, `split`, `pad`, `vr`, `lan`).
pub const DEFAULT_APP_ID: &str = "1581932258493726902";
/// Overrides the application ID (as `PGL_CLIENT_ID` does Microsoft's).
pub const APP_ID_ENV: &str = "PGL_DISCORD_APP_ID";
/// One socket path that replaces the search (the tests' and the rig's fake Discord).
pub const IPC_ENV: &str = "PGL_DISCORD_IPC";

/// The picture keys the application holds (uploaded to it in Discord's developer portal).
pub mod image {
    pub const LOGO: &str = "logo";
    pub const BADGE: &str = "badge";
    pub const SPLIT: &str = "split";
    pub const PAD: &str = "pad";
    pub const VR: &str = "vr";
    pub const LAN: &str = "lan";
}

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

/// The longest frame read from Discord; a longer one ends the connection (Discord's own replies are a few KiB).
pub const MAX_FRAME: usize = 64 * 1024;
/// How long one connection with its handshake may take before the next socket is tried.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long one write may take: Discord stuck longer is treated as gone.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// The wait after a failed or lost connection, doubled each time up to [`BACKOFF_MAX`].
pub const BACKOFF_MIN: Duration = Duration::from_secs(2);
pub const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// Discord's bounds on a text of the activity (details, state, the pictures' hover texts), in characters.
const TEXT_MIN: usize = 2;
const TEXT_MAX: usize = 128;
/// A button's label, in characters.
const LABEL_MAX: usize = 32;
/// A button's address, in bytes, and how many buttons Discord shows.
const URL_MAX: usize = 512;
const BUTTONS_MAX: usize = 2;

/// The application ID: [`APP_ID_ENV`], else `discord_app_id` in `config.toml`, else [`DEFAULT_APP_ID`]. A blank
/// override falls through to the next.
pub fn app_id(layout: &Layout) -> String {
    app_id_from(std::env::var(APP_ID_ENV).ok(), layout)
}

/// [`app_id`] with the environment's value passed in (for tests).
pub fn app_id_from(env: Option<String>, layout: &Layout) -> String {
    let blank = |s: String| {
        let s = s.trim().to_string();
        (!s.is_empty()).then_some(s)
    };
    env.and_then(blank)
        .or_else(|| {
            let text = std::fs::read_to_string(layout.config_file()).ok()?;
            let table: toml::Table = text.parse().ok()?;
            blank(table.get("discord_app_id")?.as_str()?.to_string())
        })
        .unwrap_or_else(|| DEFAULT_APP_ID.to_string())
}

/// Where Discord's socket may be, in the order tried: [`IPC_ENV`] alone when set; else on unix `discord-ipc-0..9` in
/// `$XDG_RUNTIME_DIR`, `$TMPDIR`, `$TMP`, `$TEMP` and `/tmp` (each once), each also under the Flatpak Discord's
/// folders and the Snap's; on Windows the pipes `\\.\pipe\discord-ipc-0..9`.
pub fn candidates(env: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    if let Some(one) = env(IPC_ENV).filter(|s| !s.trim().is_empty()) {
        return vec![PathBuf::from(one)];
    }
    if cfg!(windows) {
        return (0..10)
            .map(|n| PathBuf::from(format!(r"\\.\pipe\discord-ipc-{n}")))
            .collect();
    }
    unix_candidates(env)
}

/// The unix half of [`candidates`] (also tested on Windows: it is only paths).
fn unix_candidates(env: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = Vec::new();
    let named = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .filter_map(&env)
        .filter(|s| !s.trim().is_empty());
    for base in named.chain(["/tmp".to_string()]) {
        let base = PathBuf::from(base.trim_end_matches('/'));
        if !base.as_os_str().is_empty() && !bases.contains(&base) {
            bases.push(base);
        }
    }
    const SUBS: [&str; 4] = [
        "",
        "app/com.discordapp.Discord",
        ".flatpak/com.discordapp.Discord/xdg-run",
        "snap.discord",
    ];
    let mut out = Vec::new();
    for base in &bases {
        for sub in SUBS {
            for n in 0..10 {
                out.push(base.join(sub).join(format!("discord-ipc-{n}")));
            }
        }
    }
    out
}

/// What the player's Discord profile shows. Every text is clamped to Discord's bounds when sent ([`Self::to_json`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Activity {
    /// The first line under the application's name.
    pub details: Option<String>,
    /// The second line.
    pub state: Option<String>,
    /// When the game started (Unix milliseconds): Discord counts the time played from it.
    pub start_ms: Option<u64>,
    pub large_image: Option<&'static str>,
    pub large_text: Option<String>,
    pub small_image: Option<&'static str>,
    pub small_text: Option<String>,
    /// The buttons (Discord shows two at most): each its label and the address it opens.
    pub buttons: Vec<(String, String)>,
    /// A party: its id (no player's, no address) and its size as (here, at most), shown as „2 z 4”.
    pub party: Option<(String, u32, u32)>,
}

/// `text` within Discord's bounds: no-break spaces as plain ones (the launcher's Polish keeps one-letter words on
/// their line; Discord wraps by itself), trimmed, cut to [`TEXT_MAX`] characters (an ellipsis at the cut), a text shorter
/// than [`TEXT_MIN`] (a one-letter game name) quoted so Discord does not refuse the whole activity; empty: `None`.
fn clamp(text: &str) -> Option<String> {
    let text = text.replace('\u{a0}', " ");
    let text = text.trim();
    let n = text.chars().count();
    if n == 0 {
        None
    } else if n < TEXT_MIN {
        Some(format!("„{text}”"))
    } else if n > TEXT_MAX {
        Some(text.chars().take(TEXT_MAX - 1).chain(['…']).collect())
    } else {
        Some(text.to_string())
    }
}

impl Activity {
    /// The activity as `SET_ACTIVITY`'s `activity` argument.
    pub fn to_json(&self) -> Value {
        let mut a = serde_json::Map::new();
        // Playing.
        a.insert("type".into(), json!(0));
        if let Some(d) = self.details.as_deref().and_then(clamp) {
            a.insert("details".into(), json!(d));
        }
        if let Some(s) = self.state.as_deref().and_then(clamp) {
            a.insert("state".into(), json!(s));
        }
        if let Some(start) = self.start_ms {
            a.insert("timestamps".into(), json!({ "start": start }));
        }
        let mut assets = serde_json::Map::new();
        let mut asset = |key: &str, image: Option<&str>, text: &Option<String>| {
            if let Some(image) = image {
                assets.insert(format!("{key}_image"), json!(image));
                if let Some(t) = text.as_deref().and_then(clamp) {
                    assets.insert(format!("{key}_text"), json!(t));
                }
            }
        };
        asset("large", self.large_image, &self.large_text);
        asset("small", self.small_image, &self.small_text);
        if !assets.is_empty() {
            a.insert("assets".into(), Value::Object(assets));
        }
        let buttons: Vec<Value> = (self.buttons.iter())
            .filter_map(|(label, url)| {
                let label: String = label.trim().chars().take(LABEL_MAX).collect();
                (!label.is_empty() && url.starts_with("https://") && url.len() <= URL_MAX)
                    .then(|| json!({ "label": label, "url": url }))
            })
            .take(BUTTONS_MAX)
            .collect();
        if !buttons.is_empty() {
            a.insert("buttons".into(), Value::Array(buttons));
        }
        if let Some((id, size, max)) = &self.party
            && (1..=*max).contains(size)
            && clamp(id).is_some()
        {
            a.insert("party".into(), json!({ "id": id, "size": [size, max] }));
        }
        Value::Object(a)
    }
}

/// The `SET_ACTIVITY` command for this process; `None` clears the activity.
pub fn set_activity(pid: u32, activity: Option<&Activity>, nonce: &str) -> Value {
    let mut args = serde_json::Map::new();
    args.insert("pid".into(), json!(pid));
    if let Some(a) = activity {
        args.insert("activity".into(), a.to_json());
    }
    json!({ "cmd": "SET_ACTIVITY", "args": args, "nonce": nonce })
}

/// One frame's bytes.
pub fn encode(op: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// Reads one frame: its opcode and payload. A frame longer than [`MAX_FRAME`] is an error (the connection is then
/// dropped); the end of the stream is `UnexpectedEof`.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<(u32, Vec<u8>)> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head).await?;
    let op = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if len > MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("discord frame of {len} bytes"),
        ));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    Ok((op, body))
}

/// What came from Discord on an open connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// A command's answer or an event: nothing to do.
    Reply,
    /// A command was refused; Discord's message (its own words, never ours to show).
    Refused(String),
    /// PING: to be answered with PONG and this payload.
    Ping(Vec<u8>),
    /// CLOSE, the end of the stream or a broken frame: the connection is gone.
    Closed,
}

/// What a FRAME's JSON says: an `ERROR` event is a refusal, anything else a reply.
fn classify(body: &[u8]) -> Incoming {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return Incoming::Reply;
    };
    if v.get("evt").and_then(Value::as_str) == Some("ERROR") {
        let msg = (v.pointer("/data/message").and_then(Value::as_str))
            .unwrap_or("")
            .chars()
            .take(200)
            .collect();
        return Incoming::Refused(msg);
    }
    Incoming::Reply
}

/// An open connection after a successful handshake. The reading half runs as its own task (a read is never cut
/// halfway by a write), whose frames come through [`Conn::next`]. Dropping it closes the socket, which clears the
/// activity on Discord's side.
pub struct Conn {
    write: Box<dyn AsyncWrite + Unpin + Send>,
    incoming: mpsc::Receiver<Incoming>,
    reader: tokio::task::JoinHandle<()>,
    nonce: u64,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Conn {
    /// The first of `paths` that accepts the handshake for `app_id`, each given [`CONNECT_TIMEOUT`].
    pub async fn open(paths: &[PathBuf], app_id: &str) -> std::io::Result<Conn> {
        let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, "no discord socket");
        for path in paths {
            match tokio::time::timeout(CONNECT_TIMEOUT, Self::open_one(path, app_id)).await {
                Ok(Ok(conn)) => return Ok(conn),
                Ok(Err(e)) => last = e,
                Err(_) => {
                    last = std::io::Error::new(std::io::ErrorKind::TimedOut, "discord handshake")
                }
            }
        }
        Err(last)
    }

    async fn open_one(path: &Path, app_id: &str) -> std::io::Result<Conn> {
        let stream = ipc::connect(path).await?;
        Self::handshake(stream, app_id).await
    }

    /// The handshake on any stream (the tests' in-memory one too): HANDSHAKE, then frames until READY.
    pub async fn handshake<S>(stream: S, app_id: &str) -> std::io::Result<Conn>
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (mut read, mut write) = tokio::io::split(stream);
        let hello = json!({ "v": 1, "client_id": app_id }).to_string();
        write
            .write_all(&encode(OP_HANDSHAKE, hello.as_bytes()))
            .await?;
        loop {
            let (op, body) = read_frame(&mut read).await?;
            match op {
                OP_FRAME => {
                    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    if v.get("evt").and_then(Value::as_str) == Some("READY") {
                        break;
                    }
                }
                OP_PING => write.write_all(&encode(OP_PONG, &body)).await?,
                _ => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::ConnectionRefused,
                        "discord refused the handshake",
                    ));
                }
            }
        }
        let (tx, incoming) = mpsc::channel(16);
        let reader = tokio::spawn(async move {
            loop {
                let next = match read_frame(&mut read).await {
                    Ok((OP_FRAME, body)) => classify(&body),
                    Ok((OP_PING, body)) => Incoming::Ping(body),
                    Ok((OP_PONG, _)) => continue,
                    Ok((OP_CLOSE, _)) => Incoming::Closed,
                    Ok(_) | Err(_) => Incoming::Closed,
                };
                let closed = next == Incoming::Closed;
                if tx.send(next).await.is_err() || closed {
                    return;
                }
            }
        });
        Ok(Conn {
            write: Box::new(write),
            incoming,
            reader,
            nonce: 0,
        })
    }

    /// The next thing Discord sent; [`Incoming::Closed`] once the connection is gone. Safe to cancel.
    pub async fn next(&mut self) -> Incoming {
        self.incoming.recv().await.unwrap_or(Incoming::Closed)
    }

    async fn send(&mut self, op: u32, payload: &[u8]) -> std::io::Result<()> {
        let frame = encode(op, payload);
        match tokio::time::timeout(WRITE_TIMEOUT, self.write.write_all(&frame)).await {
            Ok(r) => r,
            Err(_) => Err(std::io::ErrorKind::TimedOut.into()),
        }
    }

    /// Sets (or with `None` clears) this process's activity.
    pub async fn set(&mut self, activity: Option<&Activity>) -> std::io::Result<()> {
        self.nonce += 1;
        let cmd = set_activity(std::process::id(), activity, &self.nonce.to_string());
        self.send(OP_FRAME, cmd.to_string().as_bytes()).await
    }

    /// Answers a PING.
    pub async fn pong(&mut self, payload: &[u8]) -> std::io::Result<()> {
        self.send(OP_PONG, payload).await
    }
}

/// Runs the presence: while `wanted` holds an activity it is shown (connecting, and again after Discord went away,
/// with backoff); `None` closes the connection and nothing is tried until an activity is wanted again. Ends when the
/// sender is dropped. `log` gets one line per connection made or lost, never one per failed attempt.
pub async fn run(
    mut wanted: watch::Receiver<Option<Activity>>,
    paths: Vec<PathBuf>,
    app_id: String,
    log: impl Fn(&str),
) {
    let mut backoff = BACKOFF_MIN;
    loop {
        if wanted.borrow_and_update().is_none() {
            if wanted.changed().await.is_err() {
                return;
            }
            backoff = BACKOFF_MIN;
            continue;
        }
        match Conn::open(&paths, &app_id).await {
            Ok(conn) => {
                log("discord: connected");
                backoff = BACKOFF_MIN;
                match serve(conn, &mut wanted, &log).await {
                    Served::SenderGone => return,
                    Served::Off => {
                        log("discord: off, connection closed");
                        continue;
                    }
                    Served::Lost => log("discord: connection lost"),
                }
            }
            Err(_) if paths.is_empty() => {
                // Nowhere to look: wait for the next switch instead of a loop of nothing.
                if wanted.changed().await.is_err() {
                    return;
                }
                continue;
            }
            Err(_) => {}
        }
        // Wait out the backoff; switched off meanwhile: back to waiting for "on" (which starts a fresh backoff).
        let sleep = tokio::time::sleep(backoff);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                changed = wanted.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if wanted.borrow().is_none() {
                        break;
                    }
                }
            }
        }
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

enum Served {
    SenderGone,
    Off,
    Lost,
}

async fn serve(
    mut conn: Conn,
    wanted: &mut watch::Receiver<Option<Activity>>,
    log: &impl Fn(&str),
) -> Served {
    let first = wanted.borrow_and_update().clone();
    let Some(first) = first else {
        return Served::Off;
    };
    if conn.set(Some(&first)).await.is_err() {
        return Served::Lost;
    }
    // One refusal is logged per connection (an activity Discord does not take is refused the same way each time).
    let mut refusal_told = false;
    loop {
        tokio::select! {
            incoming = conn.next() => match incoming {
                Incoming::Reply => {}
                Incoming::Refused(msg) => {
                    if !refusal_told {
                        refusal_told = true;
                        // The peer is any local process: its text without control characters (no forged log line).
                        let msg: String = msg.chars().filter(|c| !c.is_control()).collect();
                        log(&format!("discord: activity refused: {msg}"));
                    }
                }
                Incoming::Ping(p) => {
                    if conn.pong(&p).await.is_err() {
                        return Served::Lost;
                    }
                }
                Incoming::Closed => return Served::Lost,
            },
            changed = wanted.changed() => {
                if changed.is_err() {
                    return Served::SenderGone;
                }
                let next = wanted.borrow_and_update().clone();
                match next {
                    None => return Served::Off,
                    Some(a) => {
                        if conn.set(Some(&a)).await.is_err() {
                            return Served::Lost;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
