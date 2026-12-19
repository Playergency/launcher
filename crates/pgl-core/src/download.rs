//! The verified downloader: stream to `.part` while hashing, check size and
//! hash, fsync, then atomically rename into place.

use crate::error::{Error, Result};
use crate::net::AllowedHosts;
use crate::os::fs::PermissionsExt;
use futures::StreamExt;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::{
    collections::HashMap,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::io::AsyncWriteExt;

/// Expected digest, as lower-case hex.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hash {
    Sha1(String),
    Sha256(String),
    Sha512(String),
    /// Only where the source publishes nothing stronger (ATLauncher's mods, a CurseForge file without sha1).
    Md5(String),
}

impl Hash {
    fn expected(&self) -> &str {
        match self {
            Hash::Sha1(h) | Hash::Sha256(h) | Hash::Sha512(h) | Hash::Md5(h) => h,
        }
    }

    /// The hex digest of `bytes` in this hash's algorithm.
    pub fn digest(&self, bytes: &[u8]) -> String {
        let mut h = self.hasher();
        h.update(bytes);
        h.finish()
    }

    /// Whether the file at `path` has this hash (read streaming; `false` when it cannot be read).
    pub fn matches_file(&self, path: &Path) -> bool {
        use std::io::Read;
        let Ok(mut f) = std::fs::File::open(path) else {
            return false;
        };
        let mut h = self.hasher();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match f.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => h.update(&buf[..n]),
                Err(_) => return false,
            }
        }
        h.finish().eq_ignore_ascii_case(self.expected())
    }

    fn hasher(&self) -> Hasher {
        match self {
            Hash::Sha1(_) => Hasher::Sha1(Sha1::new()),
            Hash::Sha256(_) => Hasher::Sha256(Sha256::new()),
            Hash::Sha512(_) => Hasher::Sha512(Sha512::new()),
            Hash::Md5(_) => Hasher::Md5(md5::Md5::new()),
        }
    }
}

enum Hasher {
    Sha1(Sha1),
    Sha256(Sha256),
    Sha512(Sha512),
    Md5(md5::Md5),
}

impl Hasher {
    fn update(&mut self, data: &[u8]) {
        match self {
            Hasher::Sha1(h) => h.update(data),
            Hasher::Sha256(h) => h.update(data),
            Hasher::Sha512(h) => h.update(data),
            Hasher::Md5(h) => h.update(data),
        }
    }

    fn finish(self) -> String {
        match self {
            Hasher::Sha1(h) => hex::encode(h.finalize()),
            Hasher::Sha256(h) => hex::encode(h.finalize()),
            Hasher::Sha512(h) => hex::encode(h.finalize()),
            Hasher::Md5(h) => hex::encode(h.finalize()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Download {
    pub url: String,
    pub dest: PathBuf,
    pub hash: Hash,
    pub size: Option<u64>,
    pub executable: bool,
}

/// Which part of an install a [`Progress`] event belongs to, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Version lists, version JSON, Fabric profile, checksums.
    Metadata,
    /// The client jar and the libraries.
    Libraries,
    /// The asset index and asset objects.
    Assets,
    /// The Java runtime.
    Runtime,
    /// Recording the finished install.
    Finishing,
}

/// Progress of one phase: `done` of `total` files, `bytes` now on disk for this phase.
/// Each phase starts with an event where `done` is 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    pub done: usize,
    pub total: usize,
    pub bytes: u64,
}

impl Progress {
    /// A phase event without files (start or end of a step).
    pub fn step(phase: Phase, done: usize, total: usize) -> Self {
        Self {
            phase,
            done,
            total,
            bytes: 0,
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// True when `path` exists and matches `hash`; false when it is missing.
/// Whether `bytes` have the digest `hash` names.
pub fn hash_matches(bytes: &[u8], hash: &Hash) -> bool {
    let mut h = hash.hasher();
    h.update(bytes);
    h.finish().eq_ignore_ascii_case(hash.expected())
}

pub fn verify_file(path: &Path, hash: &Hash) -> Result<bool> {
    use std::io::Read;
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(io_err(path)(e)),
    };
    let mut hasher = hash.hasher();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(io_err(path))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finish().eq_ignore_ascii_case(hash.expected()))
}

/// Removes the `.part` file on drop, so errors and cancelled futures leave nothing behind.
struct PartGuard(PathBuf);

impl Drop for PartGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

static PART_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A temp name unique per process and per call, so writers never share a file.
fn part_path(dest: &Path) -> PathBuf {
    let mut s: OsString = dest.as_os_str().to_owned();
    s.push(format!(
        ".{}.{}.part",
        std::process::id(),
        PART_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(s)
}

/// How old another process's `.part` must be before a download of the same file deletes it as an orphan (a hard
/// kill or a power cut skipped `PartGuard`): no live download of one file takes this long.
const ORPHAN_AGE: Duration = Duration::from_secs(3600);

/// Deletes the orphaned `.part` files of `dest` (`<name>.<pid>.<n>.part` of another process, older than
/// [`ORPHAN_AGE`]): run before `dest` is downloaded again, so the files a crash left are cleared exactly where they
/// would pile up, with no walk of the game folders. Other `.part` names (a manual download, a mod's own) are left
/// alone. Returns how many went.
fn remove_orphan_parts(dest: &Path) -> usize {
    let (Some(dir), Some(name)) = (dest.parent(), dest.file_name().and_then(|n| n.to_str())) else {
        return 0;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let own = std::process::id();
    let mut removed = 0;
    for e in entries.flatten() {
        let file = e.file_name();
        let Some(rest) = file
            .to_str()
            .and_then(|f| f.strip_prefix(name))
            .and_then(|r| r.strip_prefix('.'))
            .and_then(|r| r.strip_suffix(".part"))
        else {
            continue;
        };
        let mut nums = rest.split('.');
        let (Some(pid), Some(n), None) = (nums.next(), nums.next(), nums.next()) else {
            continue;
        };
        let (Ok(pid), Ok(_)) = (pid.parse::<u32>(), n.parse::<u64>()) else {
            continue;
        };
        let old = e
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= ORPHAN_AGE);
        // `remove_file` never follows a link: a planted one loses only itself.
        if pid != own && old && std::fs::remove_file(e.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Failures worth another try: no connection, a timeout, a body cut off or garbled on the
/// way, a server error, "request timeout" (408) and "too many requests" (429). A hash or size
/// mismatch is never retried.
fn is_transient(e: &Error) -> bool {
    match e {
        Error::Http(e) => e.is_connect() || e.is_timeout() || e.is_body() || e.is_decode(),
        Error::Status { status, .. } => *status >= 500 || matches!(status, 408 | 429),
        _ => false,
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, executable: bool) -> Result<()> {
    let mode = if executable { 0o755 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(io_err(path))
}

/// Windows: no executable bit (a program is an `.exe`), and the file inherits its folder's ACL (`crate::os`).
#[cfg(windows)]
fn set_mode(_path: &Path, _executable: bool) -> Result<()> {
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Downloader {
    client: reqwest::Client,
    concurrency: usize,
    retries: u32,
    retry_base: Duration,
    max_size: u64,
    hosts: AllowedHosts,
}

impl Downloader {
    /// A downloader that refuses every URL whose host is not on `hosts` (`Ctx::new` passes
    /// the official download hosts, [`crate::Endpoints::allowed_hosts`]).
    pub fn new(client: reqwest::Client, hosts: AllowedHosts) -> Self {
        Self {
            client,
            concurrency: 16,
            retries: 3,
            retry_base: Duration::from_millis(500),
            max_size: 1 << 30,
            hosts,
        }
    }

    /// The same downloader allowing the hosts of `extra` too (one install's own: `crate::instance::install_as`).
    pub fn with_hosts(mut self, extra: AllowedHosts) -> Self {
        self.hosts = self.hosts.union(extra);
        self
    }

    /// Base delay of the exponential backoff (default 500 ms).
    pub fn with_retry_base(mut self, base: Duration) -> Self {
        self.retry_base = base;
        self
    }

    /// The backoff's base delay ([`Self::with_retry_base`]).
    pub fn retry_base(&self) -> Duration {
        self.retry_base
    }

    /// Hard limit for downloads that declare no size (default 1 GiB).
    pub fn with_max_size(mut self, bytes: u64) -> Self {
        self.max_size = bytes;
        self
    }

    pub fn with_concurrency(mut self, n: usize) -> Self {
        self.concurrency = n.max(1);
        self
    }

    /// Downloads one file unless a valid copy is already in place.
    pub async fn fetch(&self, d: &Download) -> Result<()> {
        self.fetch_inner(d).await.map(|_| ())
    }

    /// Returns the size of the file now at `dest`.
    async fn fetch_inner(&self, d: &Download) -> Result<u64> {
        self.hosts.check(&d.url)?;
        let dest = d.dest.clone();
        let hash = d.hash.clone();
        let valid = tokio::task::spawn_blocking(move || verify_file(&dest, &hash))
            .await
            .map_err(|e| Error::Io {
                path: d.dest.clone(),
                source: io::Error::other(e),
            })??;
        if valid {
            set_mode(&d.dest, d.executable)?;
        } else {
            let mut attempt = 0u32;
            loop {
                match self.attempt(d).await {
                    Ok(()) => break,
                    Err(e) if attempt < self.retries && is_transient(&e) => {
                        tokio::time::sleep(self.retry_base * 2u32.pow(attempt)).await;
                        attempt += 1;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        let meta = tokio::fs::metadata(&d.dest)
            .await
            .map_err(io_err(&d.dest))?;
        Ok(meta.len())
    }

    async fn attempt(&self, d: &Download) -> Result<()> {
        if let Some(parent) = d.dest.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(io_err(parent))?;
        }
        remove_orphan_parts(&d.dest);

        let resp = self.client.get(&d.url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(Error::Status {
                url: d.url.clone(),
                status: status.as_u16(),
            });
        }
        let limit = d.size.unwrap_or(self.max_size);
        if let Some(len) = resp.content_length()
            && (len > limit || d.size.is_some_and(|s| s != len))
        {
            return Err(Error::SizeMismatch {
                url: d.url.clone(),
                expected: limit,
                actual: len,
            });
        }
        // A name nobody has: a file left under this name (an orphan whose pid this process now has) only makes it
        // take the next one.
        let (part, mut file) = {
            let mut tries = 0;
            loop {
                let part = part_path(&d.dest);
                match tokio::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&part)
                    .await
                {
                    Ok(f) => break (part, f),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 8 => tries += 1,
                    Err(e) => return Err(io_err(&part)(e)),
                }
            }
        };
        let _guard = PartGuard(part.clone());
        let mut hasher = d.hash.hasher();
        let mut total = 0u64;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            hasher.update(&chunk);
            total += chunk.len() as u64;
            if total > limit {
                return Err(Error::SizeMismatch {
                    url: d.url.clone(),
                    expected: limit,
                    actual: total,
                });
            }
            file.write_all(&chunk).await.map_err(io_err(&part))?;
        }
        if let Some(expected) = d.size
            && expected != total
        {
            return Err(Error::SizeMismatch {
                url: d.url.clone(),
                expected,
                actual: total,
            });
        }
        let actual = hasher.finish();
        if !actual.eq_ignore_ascii_case(d.hash.expected()) {
            return Err(Error::HashMismatch {
                url: d.url.clone(),
                expected: d.hash.expected().to_string(),
                actual,
            });
        }
        file.flush().await.map_err(io_err(&part))?;
        file.sync_all().await.map_err(io_err(&part))?;
        drop(file);
        set_mode(&part, d.executable)?;
        tokio::fs::rename(&part, &d.dest)
            .await
            .map_err(io_err(&d.dest))?;
        Ok(())
    }

    /// Downloads everything, up to `concurrency` at a time; stops at the first error. Reports
    /// `phase` progress: once at the start, then after every file.
    pub async fn fetch_all(
        &self,
        items: Vec<Download>,
        phase: Phase,
        on_progress: impl Fn(Progress) + Send + Sync,
    ) -> Result<()> {
        // One entry per file; a file listed twice is executable when any entry says so.
        let mut seen: HashMap<PathBuf, usize> = HashMap::new();
        let mut unique: Vec<Download> = Vec::with_capacity(items.len());
        for d in items {
            match seen.get(&d.dest) {
                Some(&i) if unique[i].hash == d.hash => unique[i].executable |= d.executable,
                Some(_) => {
                    return Err(Error::BadData(format!(
                        "{}: listed twice with different hashes",
                        d.dest.display()
                    )));
                }
                None => {
                    seen.insert(d.dest.clone(), unique.len());
                    unique.push(d);
                }
            }
        }
        let items = unique;
        let total = items.len();
        let mut done = 0usize;
        let mut bytes = 0u64;
        on_progress(Progress::step(phase, 0, total));
        let mut stream = futures::stream::iter(items)
            .map(|d| async move { self.fetch_inner(&d).await })
            .buffer_unordered(self.concurrency);
        while let Some(r) = stream.next().await {
            bytes += r?;
            done += 1;
            on_progress(Progress {
                phase,
                done,
                total,
                bytes,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{ClientOpts, http_client};
    use std::sync::Mutex;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    fn sha1_hex(b: &[u8]) -> String {
        hex::encode(Sha1::digest(b))
    }

    /// A downloader for `server`'s host only.
    fn downloader_for(server: &MockServer) -> Downloader {
        downloader_at(&server.uri())
    }

    fn downloader_at(base: &str) -> Downloader {
        Downloader::new(
            crate::net::test_client(base),
            crate::net::Endpoints::all(base).allowed_hosts(),
        )
        .with_retry_base(Duration::from_millis(1))
    }

    fn item(server: &MockServer, dir: &Path, body: &[u8]) -> Download {
        Download {
            url: format!("{}/f", server.uri()),
            dest: dir.join("sub/f.bin"),
            hash: Hash::Sha1(sha1_hex(body)),
            size: Some(body.len() as u64),
            executable: false,
        }
    }

    async fn serve(server: &MockServer, body: &[u8]) {
        Mock::given(method("GET"))
            .and(path("/f"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.to_vec()))
            .mount(server)
            .await;
    }

    fn no_leftovers(d: &Download) {
        assert!(!d.dest.exists(), "dest exists");
        if d.dest.parent().is_some_and(|p| p.exists()) {
            no_parts(d);
        }
    }

    fn no_parts(d: &Download) {
        for e in std::fs::read_dir(d.dest.parent().unwrap()).unwrap() {
            let name = e.unwrap().file_name();
            assert!(!name.to_string_lossy().ends_with(".part"), "{name:?}");
        }
    }

    fn aged(path: &Path, by: Duration) {
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(std::time::SystemTime::now() - by).unwrap();
    }

    /// A hard kill or a power cut skips `PartGuard`: the next download of the same file clears what it left, and a
    /// left part under the name this process would take next never fails the download.
    #[tokio::test]
    async fn a_crashs_parts_are_cleared_by_the_next_download_and_never_block_it() {
        let s = MockServer::start().await;
        let body = b"library bytes";
        serve(&s, body).await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), body);
        let sub = d.dest.parent().unwrap();
        std::fs::create_dir_all(sub).unwrap();
        let own = std::process::id();
        let other = own.wrapping_add(1);
        let orphan = sub.join(format!("f.bin.{other}.7.part"));
        let fresh = sub.join(format!("f.bin.{other}.8.part"));
        let manual = sub.join("f.bin.part");
        let neighbour = sub.join(format!("g.bin.{other}.1.part"));
        for f in [&orphan, &fresh, &manual, &neighbour] {
            std::fs::write(f, b"half").unwrap();
        }
        for f in [&orphan, &manual, &neighbour] {
            aged(f, ORPHAN_AGE * 2);
        }
        // The names this process takes next for this file, as an orphan of an earlier process with the same pid.
        let next = PART_COUNTER.load(Ordering::Relaxed);
        for n in next..next + 4 {
            std::fs::write(sub.join(format!("f.bin.{own}.{n}.part")), b"x").unwrap();
        }
        downloader_for(&s).fetch(&d).await.unwrap();
        assert_eq!(std::fs::read(&d.dest).unwrap(), body);
        assert!(!orphan.exists(), "an old part of another process goes");
        assert!(fresh.exists(), "a recent one may be a live download: kept");
        assert!(
            manual.exists() && neighbour.exists(),
            "other names are not ours"
        );
    }

    #[tokio::test]
    async fn fetches_and_verifies() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        downloader_for(&s).fetch(&d).await.unwrap();
        assert_eq!(std::fs::read(&d.dest).unwrap(), b"hello");
        no_parts(&d);
    }

    #[tokio::test]
    async fn verifies_sha256_and_sha512() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let mut d = item(&s, dir.path(), b"hello");
        d.hash = Hash::Sha256(hex::encode(Sha256::digest(b"hello")));
        downloader_for(&s).fetch(&d).await.unwrap();
        std::fs::remove_file(&d.dest).unwrap();
        d.hash = Hash::Sha512(hex::encode(Sha512::digest(b"hello")));
        downloader_for(&s).fetch(&d).await.unwrap();
        assert!(verify_file(&d.dest, &d.hash).unwrap());
    }

    #[tokio::test]
    async fn skips_existing_valid_file() {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&s)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        std::fs::create_dir_all(d.dest.parent().unwrap()).unwrap();
        std::fs::write(&d.dest, b"hello").unwrap();
        downloader_for(&s).fetch(&d).await.unwrap();
        assert_eq!(std::fs::read(&d.dest).unwrap(), b"hello");
    }

    #[tokio::test]
    async fn replaces_existing_corrupt_file() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        std::fs::create_dir_all(d.dest.parent().unwrap()).unwrap();
        std::fs::write(&d.dest, b"garbage").unwrap();
        downloader_for(&s).fetch(&d).await.unwrap();
        assert_eq!(std::fs::read(&d.dest).unwrap(), b"hello");
    }

    #[tokio::test]
    async fn hash_mismatch_fails_and_leaves_no_file() {
        let s = MockServer::start().await;
        serve(&s, b"hellO").await;
        let dir = tempfile::tempdir().unwrap();
        let mut d = item(&s, dir.path(), b"hello");
        d.size = None;
        let err = downloader_for(&s).fetch(&d).await.unwrap_err();
        assert!(matches!(err, Error::HashMismatch { .. }), "{err:?}");
        no_leftovers(&d);
        // never retried
        assert_eq!(s.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn short_body_fails_and_leaves_no_file() {
        let s = MockServer::start().await;
        serve(&s, b"hel").await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        let err = downloader_for(&s).fetch(&d).await.unwrap_err();
        assert!(matches!(err, Error::SizeMismatch { .. }), "{err:?}");
        no_leftovers(&d);
    }

    #[tokio::test]
    async fn content_length_mismatch_fails_and_leaves_no_file() {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/f"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(b"hel".to_vec())
                    .insert_header("content-length", "5"),
            )
            .mount(&s)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        assert!(downloader_for(&s).fetch(&d).await.is_err());
        no_leftovers(&d);
    }

    #[tokio::test]
    async fn retries_transient_500() {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/f"))
            .respond_with(ResponseTemplate::new(500))
            .up_to_n_times(2)
            .mount(&s)
            .await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        downloader_for(&s).fetch(&d).await.unwrap();
        assert_eq!(s.received_requests().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn retries_408_and_429() {
        for code in [408, 429] {
            let s = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/f"))
                .respond_with(ResponseTemplate::new(code))
                .up_to_n_times(1)
                .mount(&s)
                .await;
            serve(&s, b"hello").await;
            let dir = tempfile::tempdir().unwrap();
            let d = item(&s, dir.path(), b"hello");
            downloader_for(&s).fetch(&d).await.unwrap();
            assert_eq!(s.received_requests().await.unwrap().len(), 2, "{code}");
        }
    }

    /// A plain TCP server: the first connection promises the whole body but sends half and
    /// closes; the second one sends it all.
    #[tokio::test]
    async fn body_cut_mid_stream_is_retried() {
        use std::io::{Read, Write};
        let body: &[u8] = b"0123456789abcdefghij";
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for i in 0..2 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).unwrap();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(head.as_bytes()).unwrap();
                let part = if i == 0 {
                    &body[..body.len() / 2]
                } else {
                    body
                };
                sock.write_all(part).unwrap();
                sock.flush().unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let d = Download {
            url: format!("http://{addr}/f"),
            dest: dir.path().join("f.bin"),
            hash: Hash::Sha1(sha1_hex(body)),
            size: Some(body.len() as u64),
            executable: false,
        };
        downloader_at(&format!("http://{addr}"))
            .fetch(&d)
            .await
            .unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(&d.dest).unwrap(), body);
        no_parts(&d);
    }

    #[tokio::test]
    async fn gives_up_after_retries_and_does_not_retry_404() {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&s)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        let err = downloader_for(&s).fetch(&d).await.unwrap_err();
        assert!(matches!(err, Error::Status { status: 500, .. }), "{err:?}");
        assert_eq!(s.received_requests().await.unwrap().len(), 4);
        no_leftovers(&d);

        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&s)
            .await;
        let d = item(&s, dir.path(), b"hello");
        let err = downloader_for(&s).fetch(&d).await.unwrap_err();
        assert!(matches!(err, Error::Status { status: 404, .. }), "{err:?}");
        assert_eq!(s.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn sets_executable_bit() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let mut d = item(&s, dir.path(), b"hello");
        d.executable = true;
        downloader_for(&s).fetch(&d).await.unwrap();
        let mode = std::fs::metadata(&d.dest).unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0);
    }

    #[tokio::test]
    async fn rejects_plain_http_by_default() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let hosts = crate::net::Endpoints::all(&s.uri()).allowed_hosts();
        let client = http_client(ClientOpts { allow_http: false }, hosts.clone()).unwrap();
        assert!(client.get(format!("{}/f", s.uri())).send().await.is_err());
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        assert!(Downloader::new(client, hosts).fetch(&d).await.is_err());
        no_leftovers(&d);
    }

    #[tokio::test]
    async fn sends_user_agent() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        downloader_for(&s)
            .fetch(&item(&s, dir.path(), b"hello"))
            .await
            .unwrap();
        let reqs = s.received_requests().await.unwrap();
        let ua = reqs[0].headers.get("user-agent").unwrap().to_str().unwrap();
        assert_eq!(ua, crate::net::user_agent());
    }

    #[tokio::test]
    async fn verify_file_missing_is_false() {
        let dir = tempfile::tempdir().unwrap();
        let h = Hash::Sha1(sha1_hex(b""));
        assert!(!verify_file(&dir.path().join("nope"), &h).unwrap());
    }

    #[tokio::test]
    async fn fetch_all_reports_progress() {
        let s = MockServer::start().await;
        for (p, b) in [("/a", "aa"), ("/b", "bbb"), ("/c", "c")] {
            Mock::given(method("GET"))
                .and(path(p))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b))
                .mount(&s)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let items: Vec<Download> = [("a", "aa"), ("b", "bbb"), ("c", "c")]
            .iter()
            .map(|(n, b)| Download {
                url: format!("{}/{n}", s.uri()),
                dest: dir.path().join(n),
                hash: Hash::Sha1(sha1_hex(b.as_bytes())),
                size: Some(b.len() as u64),
                executable: false,
            })
            .collect();
        let seen = Mutex::new(Vec::new());
        downloader_for(&s)
            .fetch_all(items, Phase::Assets, |p| seen.lock().unwrap().push(p))
            .await
            .unwrap();
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[0], Progress::step(Phase::Assets, 0, 3));
        assert_eq!(
            seen[3],
            Progress {
                phase: Phase::Assets,
                done: 3,
                total: 3,
                bytes: 6
            }
        );
    }

    #[tokio::test]
    async fn fetch_all_stops_at_first_error() {
        let s = MockServer::start().await;
        serve(&s, b"hellO").await;
        let dir = tempfile::tempdir().unwrap();
        let items = vec![item(&s, dir.path(), b"hello")];
        let err = downloader_for(&s)
            .fetch_all(items, Phase::Libraries, |_| {})
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            Error::SizeMismatch { .. } | Error::HashMismatch { .. }
        ));
    }

    #[tokio::test]
    async fn rejects_more_bytes_than_declared() {
        let s = MockServer::start().await;
        serve(&s, b"hello world").await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        let err = downloader_for(&s).fetch(&d).await.unwrap_err();
        assert!(matches!(err, Error::SizeMismatch { .. }), "{err:?}");
        no_leftovers(&d);
        assert_eq!(s.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn enforces_limit_when_size_unknown() {
        let s = MockServer::start().await;
        serve(&s, b"hello world").await;
        let dir = tempfile::tempdir().unwrap();
        let mut d = item(&s, dir.path(), b"hello world");
        d.size = None;
        let err = downloader_for(&s)
            .with_max_size(5)
            .fetch(&d)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::SizeMismatch { .. }), "{err:?}");
        no_leftovers(&d);
        downloader_for(&s)
            .with_max_size(11)
            .fetch(&d)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn fetch_all_dedupes_same_dest() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        let seen = Mutex::new(Vec::new());
        downloader_for(&s)
            .fetch_all(
                vec![d.clone(), d.clone(), d.clone()],
                Phase::Libraries,
                |p| seen.lock().unwrap().push(p),
            )
            .await
            .unwrap();
        assert_eq!(s.received_requests().await.unwrap().len(), 1);
        assert_eq!(seen.into_inner().unwrap().len(), 2);
        assert_eq!(std::fs::read(&d.dest).unwrap(), b"hello");
        no_parts(&d);
    }

    /// Two entries for one file, the second executable: the file gets the executable bit.
    #[tokio::test]
    async fn fetch_all_dedupe_keeps_executable() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let plain = item(&s, dir.path(), b"hello");
        let exec = Download {
            executable: true,
            ..plain.clone()
        };
        downloader_for(&s)
            .fetch_all(vec![plain.clone(), exec], Phase::Runtime, |_| {})
            .await
            .unwrap();
        assert_eq!(s.received_requests().await.unwrap().len(), 1);
        crate::testing::assert_mode(&plain.dest, 0o755);
    }

    #[tokio::test]
    async fn fetch_all_rejects_conflicting_hashes_for_one_dest() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let a = item(&s, dir.path(), b"hello");
        let mut b = a.clone();
        b.hash = Hash::Sha1(sha1_hex(b"other"));
        let err = downloader_for(&s)
            .fetch_all(vec![a, b], Phase::Libraries, |_| {})
            .await
            .unwrap_err();
        assert!(matches!(err, Error::BadData(_)), "{err:?}");
        assert_eq!(s.received_requests().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn refuses_hosts_off_the_list() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        let err = downloader_at("http://127.0.0.1:1")
            .fetch(&d)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::BadData(_)), "{err:?}");
        assert_eq!(s.received_requests().await.unwrap().len(), 0);
        downloader_for(&s).fetch(&d).await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn planted_part_symlink_is_never_followed() {
        let s = MockServer::start().await;
        serve(&s, b"hello").await;
        let dir = tempfile::tempdir().unwrap();
        let d = item(&s, dir.path(), b"hello");
        std::fs::create_dir_all(d.dest.parent().unwrap()).unwrap();
        let victim = dir.path().join("victim");
        std::fs::write(&victim, b"keep").unwrap();
        let mut planted = d.dest.as_os_str().to_owned();
        planted.push(".part");
        std::os::unix::fs::symlink(&victim, &planted).unwrap();
        downloader_for(&s).fetch(&d).await.unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        assert_eq!(std::fs::read(&d.dest).unwrap(), b"hello");
    }
}
