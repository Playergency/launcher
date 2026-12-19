//! The HTTPS side: the channel's envelope (one conditional GET) and the resumable download into staging.
//!
//! [`Source::open`] builds the client from the channel's [`UpdateHost`]: rustls, the caller's User-Agent, a redirect
//! followed only to the host's own origin or one of its `redirect_origins` (GitHub's asset host for a GitHub
//! channel). The read token goes only to a private host's origin, never to a public host or a URL elsewhere
//! (reqwest also drops `Authorization` on a hop to another origin).

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::AsyncWriteExt;

use crate::UpdateHost;
use crate::install::write_atomic;
use crate::manifest::{MAX_ENVELOPE, origin_of, same_origin};

/// A read token for a private update host (the update host). Never in `Debug` output.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    pub fn new(value: impl Into<String>) -> Option<Token> {
        let v = value.into().trim().to_string();
        (!v.is_empty() && !v.contains(['\r', '\n'])).then_some(Token(v))
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("the update server answered {0}")]
    Status(u16),
    #[error("network: {0}")]
    Network(String),
    #[error("the download is larger than the manifest says")]
    TooLarge,
    #[error("paused (a game started)")]
    Paused,
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Redirect(String),
}

impl FetchError {
    /// Whether a `.part` this error left is worth resuming: a cut connection, a server's passing trouble, a local
    /// write error (a full disk). A refusal (4xx), a body beyond the manifest's size or a redirect elsewhere is not:
    /// its part is deleted.
    pub fn keeps_part(&self) -> bool {
        match self {
            FetchError::Network(_) | FetchError::Io(_) | FetchError::Paused => true,
            FetchError::Status(s) => *s >= 500 || matches!(s, 408 | 429),
            FetchError::TooLarge | FetchError::Redirect(_) => false,
        }
    }
}

impl From<reqwest::Error> for FetchError {
    fn from(e: reqwest::Error) -> Self {
        // Without the URL: it may name a private host's path; never a token (headers are not in it).
        FetchError::Network(e.without_url().to_string())
    }
}

/// The most redirect hops one request may take.
pub const MAX_REDIRECTS: usize = 10;

/// The update client: rustls (the workspace's reqwest has no other TLS), `user_agent`, timeouts, and redirects only
/// to `origins` (`https://host[:port]`; plain http only with `allow_http`, the tests' local servers). Any other hop is
/// an error and nothing is requested there.
pub fn client(
    user_agent: &str,
    origins: Vec<String>,
    allow_http: bool,
) -> Result<reqwest::Client, FetchError> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        let to = attempt.url().as_str();
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error(FetchError::Redirect("too many redirects".into()))
        } else if origin_of(to).is_some_and(|o| origins.contains(&o)) {
            attempt.follow()
        } else {
            let host = attempt.url().host_str().unwrap_or("").to_string();
            attempt.error(FetchError::Redirect(format!(
                "redirect to {host}: not an update host"
            )))
        }
    });
    Ok(reqwest::Client::builder()
        .redirect(policy)
        .user_agent(user_agent)
        .https_only(!allow_http)
        .connect_timeout(std::time::Duration::from_secs(15))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()?)
}

/// The cached envelope with its validators.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Cached {
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
    body: String,
}

/// Where updates come from.
#[derive(Debug, Clone)]
pub struct Source {
    client: reqwest::Client,
    base: String,
    origin: String,
    token: Option<Token>,
}

impl Source {
    /// `base`: the folder of the channel files (`<base>/<channel>.json`). `None` when it is not an
    /// https URL (plain http only for the tests' local server, when `allow_http`).
    pub fn new(
        client: reqwest::Client,
        base: &str,
        token: Option<Token>,
        allow_http: bool,
    ) -> Option<Source> {
        let base = base.trim().trim_end_matches('/').to_string();
        let origin = origin_of(&base)?;
        if !origin.starts_with("https://") && !allow_http {
            return None;
        }
        Some(Source {
            client,
            base,
            origin,
            token,
        })
    }

    /// The source of one channel's [`UpdateHost`], with its own client ([`client`]): the token only when the host is
    /// private. `None` when the base is not an https URL (http only with `allow_http`).
    pub fn open(
        host: &UpdateHost,
        token: Option<Token>,
        user_agent: &str,
        allow_http: bool,
    ) -> Option<Source> {
        let own = origin_of(host.base.trim())?;
        let mut origins = vec![own];
        origins.extend(host.redirect_origins.iter().filter_map(|o| origin_of(o)));
        let client = client(user_agent, origins, allow_http).ok()?;
        Source::new(
            client,
            &host.base,
            token.filter(|_| host.private),
            allow_http,
        )
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn manifest_url(&self, channel: &str) -> String {
        format!(
            "{}/{}",
            self.base,
            crate::channel_file(channel, crate::TARGET)
        )
    }

    fn get(&self, url: &str) -> reqwest::RequestBuilder {
        let req = self.client.get(url);
        match &self.token {
            Some(t) if same_origin(url, &self.origin) => {
                req.header("Authorization", format!("token {}", t.0))
            }
            _ => req,
        }
    }

    /// The channel's envelope: a conditional GET against the cached copy (`If-None-Match`,
    /// `If-Modified-Since`); a 304 gives the cached body back.
    pub async fn envelope(&self, channel: &str, cache: &Path) -> Result<Vec<u8>, FetchError> {
        let cached: Option<Cached> = std::fs::read(cache)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let mut req = self.get(&self.manifest_url(channel));
        if let Some(c) = &cached {
            if let Some(e) = &c.etag {
                req = req.header("If-None-Match", e);
            }
            if let Some(l) = &c.last_modified {
                req = req.header("If-Modified-Since", l);
            }
        }
        let resp = req.send().await?;
        let status = resp.status().as_u16();
        if status == 304
            && let Some(c) = cached
        {
            return Ok(c.body.into_bytes());
        }
        if status != 200 {
            return Err(FetchError::Status(status));
        }
        let header = |name: &str| {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let (etag, last_modified) = (header("etag"), header("last-modified"));
        let mut body = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            body.extend_from_slice(&chunk?);
            if body.len() > MAX_ENVELOPE {
                return Err(FetchError::TooLarge);
            }
        }
        if let Ok(text) = String::from_utf8(body.clone()) {
            let c = Cached {
                etag,
                last_modified,
                body: text,
            };
            if let Ok(bytes) = serde_json::to_vec(&c) {
                let _ = write_atomic(cache, &bytes);
            }
        }
        Ok(body)
    }

    /// Downloads `url` into `part` (resuming what is there with a Range request), never more than `size`
    /// bytes. `pause` set: stops after the current chunk with [`FetchError::Paused`], keeping the part.
    pub async fn download(
        &self,
        url: &str,
        part: &Path,
        size: u64,
        pause: &AtomicBool,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<(), FetchError> {
        if let Some(dir) = part.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let have = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
        if have >= size {
            // Complete (or too long, which the checksum then refuses): nothing to fetch.
            if have == size {
                return Ok(());
            }
            std::fs::remove_file(part)?;
        }
        let have = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
        let mut req = self.get(url);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let (mut done, append) = match status {
            // Only the range asked for is appended: any other start would splice two files together.
            206 if have > 0 => {
                let starts = resp
                    .headers()
                    .get("content-range")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("bytes "))
                    .and_then(|v| v.split('-').next())
                    .and_then(|v| v.trim().parse::<u64>().ok());
                if starts != Some(have) {
                    std::fs::remove_file(part)?;
                    return Err(FetchError::Network(format!(
                        "the server resumed at {starts:?}, not at byte {have}"
                    )));
                }
                (have, true)
            }
            200 => (0, false),
            other => return Err(FetchError::Status(other)),
        };
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(part)
            .await?;
        progress(done, size);
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    // What arrived stays on disk for the resume.
                    file.flush().await?;
                    return Err(e.into());
                }
            };
            done += chunk.len() as u64;
            if done > size {
                drop(file);
                let _ = std::fs::remove_file(part);
                return Err(FetchError::TooLarge);
            }
            file.write_all(&chunk).await?;
            progress(done, size);
            if pause.load(Ordering::SeqCst) {
                file.flush().await?;
                return Err(FetchError::Paused);
            }
        }
        file.flush().await?;
        file.sync_all().await?;
        if done < size {
            // The body ended early without an error (a chunked answer cut short): resumed next time.
            return Err(FetchError::Network(format!(
                "the download ended at {done} of {size} bytes"
            )));
        }
        Ok(())
    }
}
