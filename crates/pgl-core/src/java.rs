//! The Java runtime, installed from Mojang's runtime manifest.
//!
//! Layout: `runtimes/<component>/<manifest sha1>/` holds one complete runtime, and
//! `runtimes/<component>/current` names the one in use. A runtime is downloaded into a fresh
//! staging folder next to it and renamed into place only after every file is verified and the
//! completion marker is written inside it, so a failed or cancelled download never touches a
//! runtime that instances already use. Versions nothing uses any more are removed by
//! [`sweep_unused`], which the shell calls.

use crate::download::{Download, Downloader, Hash, Phase, Progress};
use crate::error::{Error, Result};
use crate::fsutil::{blocking, write_atomic};
use crate::layout::{Layout, safe_join, safe_segment};
use crate::mojang::version::JavaReq;
use crate::net::{AllowedHosts, Endpoints, JSON_MAX, get_bytes};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const ALL_JSON: &str =
    "v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

/// Inside a versioned runtime folder: written last, holds the manifest sha1.
const COMPLETE: &str = ".pgl-complete";
/// Inside `runtimes/<component>/`: the sha1 of the runtime in use.
const CURRENT: &str = "current";
const STAGING_PREFIX: &str = ".staging-";

#[derive(Deserialize)]
struct Blob {
    url: String,
    sha1: String,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Deserialize)]
struct Entry {
    manifest: Blob,
}

#[derive(Deserialize)]
struct All {
    #[serde(default)]
    linux: HashMap<String, Vec<Entry>>,
    /// Windows x86_64; Mojang's key is `windows-x64`.
    #[serde(default, rename = "windows-x64")]
    windows: HashMap<String, Vec<Entry>>,
}

impl All {
    /// The runtimes for this host's platform.
    fn host(&self) -> &HashMap<String, Vec<Entry>> {
        if cfg!(windows) {
            &self.windows
        } else {
            &self.linux
        }
    }
}

/// The Java program inside a runtime folder: `bin/javaw.exe` on Windows (no console window of its own),
/// `bin/java` elsewhere.
pub const JAVA_BIN: &str = if cfg!(windows) {
    "bin/javaw.exe"
} else {
    "bin/java"
};

#[derive(Deserialize)]
struct Downloads {
    raw: Blob,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum FileEntry {
    Directory,
    File {
        downloads: Downloads,
        #[serde(default)]
        executable: bool,
    },
    Link {
        target: String,
    },
}

#[derive(Deserialize)]
struct RuntimeManifest {
    files: BTreeMap<String, FileEntry>,
}

fn io_err(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(body).map_err(|source| Error::Parse {
        what: what.into(),
        source,
    })
}

fn verify_body(url: &str, body: &[u8], sha1: &str, size: Option<u64>) -> Result<()> {
    if let Some(expected) = size
        && body.len() as u64 != expected
    {
        return Err(Error::SizeMismatch {
            url: url.into(),
            expected,
            actual: body.len() as u64,
        });
    }
    let actual = hex::encode(Sha1::digest(body));
    if !actual.eq_ignore_ascii_case(sha1) {
        return Err(Error::HashMismatch {
            url: url.into(),
            expected: sha1.into(),
            actual,
        });
    }
    Ok(())
}

fn is_sha1_hex(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Resolves a link target lexically against the link's parent directory (relative to the
/// runtime root). Never touches the disk. Returns the target relative to the root.
///
/// Because the kernel follows symlinks before it applies `..`, a target may not pass through
/// another link of the same manifest (`link_names`) except as its final segment.
fn resolve_link(link: &str, target: &str, link_names: &HashSet<&str>) -> Result<PathBuf> {
    let bad = |why: &str| Error::BadData(format!("runtime link {link}: target {target:?} {why}"));
    if target.is_empty() || target.contains('\0') || target.contains('\\') {
        return Err(bad("is not a valid path"));
    }
    if target.starts_with('/') {
        return Err(bad("is absolute"));
    }
    let mut parts: Vec<&str> = link.split('/').collect();
    parts.pop();
    plain_segments("link target", target)?;
    let segs: Vec<&str> = target.split('/').collect();
    for (i, seg) in segs.iter().enumerate() {
        match *seg {
            ".." => {
                if parts.pop().is_none() {
                    return Err(bad("escapes the runtime folder"));
                }
            }
            s => {
                parts.push(s);
                if i + 1 < segs.len() && link_names.contains(parts.join("/").as_str()) {
                    return Err(bad("passes through another link"));
                }
            }
        }
    }
    Ok(parts.iter().collect())
}

/// Manifest names and link targets must be plain: no empty and no `.` segments (real manifests
/// have none), so that raw names and the joined paths always agree.
fn plain_segments(what: &str, name: &str) -> Result<()> {
    if name.split('/').any(|s| s.is_empty() || s == ".") {
        return Err(Error::BadData(format!(
            "runtime {what} {name:?} has an empty or \".\" segment"
        )));
    }
    Ok(())
}

/// Files, folders and links of a checked manifest, relative to the runtime root.
struct Plan {
    dirs: Vec<String>,
    files: Vec<(String, Blob, bool)>,
    links: Vec<(String, String)>,
}

/// Validates every name, link and URL of the manifest before anything is written.
fn check_manifest(manifest: RuntimeManifest, hosts: &AllowedHosts) -> Result<Plan> {
    let link_names: HashSet<String> = manifest
        .files
        .iter()
        .filter(|(_, e)| matches!(e, FileEntry::Link { .. }))
        .map(|(n, _)| n.clone())
        .collect();
    let link_refs: HashSet<&str> = link_names.iter().map(String::as_str).collect();
    let mut plan = Plan {
        dirs: Vec::new(),
        files: Vec::new(),
        links: Vec::new(),
    };
    for (name, entry) in manifest.files {
        safe_join(Path::new("r"), &name)?;
        plain_segments("entry", &name)?;
        let segs: Vec<&str> = name.split('/').collect();
        if segs[0].starts_with(".pgl") {
            return Err(Error::BadData(format!(
                "runtime entry {name} uses a name the launcher reserves"
            )));
        }
        // No entry may live below a link of this manifest: creating it would follow the link.
        let mut prefix = String::new();
        for seg in &segs[..segs.len() - 1] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            if link_refs.contains(prefix.as_str()) {
                return Err(Error::BadData(format!(
                    "runtime entry {name} lies below the link {prefix}"
                )));
            }
        }
        match entry {
            FileEntry::Directory => plan.dirs.push(name),
            FileEntry::File {
                downloads,
                executable,
            } => {
                hosts.check(&downloads.raw.url)?;
                plan.files.push((name, downloads.raw, executable));
            }
            FileEntry::Link { target } => {
                resolve_link(&name, &target, &link_refs)?;
                plan.links.push((name, target));
            }
        }
    }
    Ok(plan)
}

/// A manifest's link at `dest` to `target` (relative, `/`-separated, checked by [`resolve_link`]): a symlink
/// on unix; on Windows a copy of the file it names, because a symlink there needs Developer Mode or an
/// administrator, and a `/`-separated target does not resolve through one (error 123).
fn link_or_copy(target: &str, dest: &Path) -> Result<()> {
    if cfg!(windows) {
        let from = dest
            .parent()
            .unwrap_or(Path::new("."))
            .join(target.replace('/', "\\"));
        std::fs::copy(&from, dest).map_err(|e| io_err(&from, e))?;
        return Ok(());
    }
    crate::os::fs::symlink(target, dest).map_err(|e| io_err(dest, e))
}

fn refuse_symlink(path: &Path) -> Result<()> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Error::Config(format!(
            "{}: a runtime folder is a symbolic link",
            path.display()
        )));
    }
    Ok(())
}

/// The relative `bin/java` path of `<component>/<sha>` when that folder holds a complete
/// runtime: a real directory whose marker names `sha` and whose `bin/java` is a regular file.
fn complete_runtime(comp_dir: &Path, component: &str, sha: &str) -> Option<String> {
    let dir = comp_dir.join(sha);
    let md = std::fs::symlink_metadata(&dir).ok()?;
    if !md.is_dir() {
        return None;
    }
    let marker = std::fs::read_to_string(dir.join(COMPLETE)).ok()?;
    if !marker.trim().eq_ignore_ascii_case(sha) {
        return None;
    }
    let bin = std::fs::symlink_metadata(dir.join("bin")).ok()?;
    let java = std::fs::symlink_metadata(dir.join(JAVA_BIN)).ok()?;
    (bin.is_dir() && java.is_file()).then(|| format!("{component}/{sha}/{JAVA_BIN}"))
}

/// The runtime `current` names, if it is complete.
fn current_runtime(comp_dir: &Path, component: &str) -> Result<Option<String>> {
    refuse_symlink(comp_dir)?;
    let Ok(text) = std::fs::read_to_string(comp_dir.join(CURRENT)) else {
        return Ok(None);
    };
    let sha = text.trim().to_ascii_lowercase();
    if !is_sha1_hex(&sha) {
        return Ok(None);
    }
    Ok(complete_runtime(comp_dir, component, &sha))
}

/// Removes staging folders left by a process that no longer runs.
fn sweep_staging(comp_dir: &Path) {
    let Ok(rd) = std::fs::read_dir(comp_dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(n) = name.to_str() else {
            continue;
        };
        if n.starts_with(STAGING_PREFIX) && !staging_alive(n) {
            // Best effort: a staging leftover is retried on the next install.
            let _ = remove_entry(&e.path());
        }
    }
}

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Removes the staging folder on drop unless disarmed, so errors and dropped futures leave
/// nothing behind.
struct StagingGuard(Option<PathBuf>);

impl Drop for StagingGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            match tokio::runtime::Handle::try_current() {
                Ok(h) => {
                    h.spawn_blocking(move || std::fs::remove_dir_all(&p));
                }
                Err(_) => {
                    let _ = std::fs::remove_dir_all(&p);
                }
            }
        }
    }
}

/// Makes sure the runtime named by `req` is installed and returns the path of its `bin/java`
/// relative to `layout.runtimes` (join it with `safe_join`). An installed runtime is used
/// as it is, without any network request; otherwise Mojang's current one is installed.
pub async fn ensure_runtime(
    client: &reqwest::Client,
    ep: &Endpoints,
    layout: &Layout,
    dl: &Downloader,
    req: &JavaReq,
    on_progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<String> {
    install_runtime(client, ep, layout, dl, req, on_progress, false).await
}

/// Installs Mojang's current runtime for `req` even when an older one is installed, and makes
/// it the one in use. On failure the runtime in use stays as it was.
pub async fn update_runtime(
    client: &reqwest::Client,
    ep: &Endpoints,
    layout: &Layout,
    dl: &Downloader,
    req: &JavaReq,
    on_progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<String> {
    install_runtime(client, ep, layout, dl, req, on_progress, true).await
}

async fn install_runtime(
    client: &reqwest::Client,
    ep: &Endpoints,
    layout: &Layout,
    dl: &Downloader,
    req: &JavaReq,
    on_progress: &(dyn Fn(Progress) + Send + Sync),
    update: bool,
) -> Result<String> {
    // The component becomes a directory name: exactly one safe segment.
    let component = safe_segment(&req.component)?.to_string();
    let runtimes = layout.runtimes();
    let comp_dir = runtimes.join(&component);

    if !update {
        let (d, c) = (comp_dir.clone(), component.clone());
        if let Some(rel) = blocking(&comp_dir, move || current_runtime(&d, &c)).await? {
            return Ok(rel);
        }
    }

    // (Not in unit tests: those drive Mojang's runtime path against a mock, on any CPU; Temurin has its own tests.)
    if crate::arm64::ACTIVE && !cfg!(test) {
        // Mojang ships no linux-arm64 Java: Temurin, pinned (crate::arm64).
        return install_temurin(ep, layout, dl, req, on_progress).await;
    }

    let hosts = ep.allowed_hosts();
    let all_url = format!("{}/{ALL_JSON}", ep.piston_meta);
    let all: All = parse(
        &get_bytes(client, &all_url, JSON_MAX).await?,
        "java runtime index",
    )?;
    let mf = all
        .host()
        .get(&component)
        .and_then(|v| v.first())
        .map(|e| &e.manifest)
        .ok_or_else(|| {
            Error::Unsupported(format!(
                "no {} java runtime named {component} in Mojang's runtime index",
                if cfg!(windows) {
                    "windows-x64"
                } else {
                    "linux"
                }
            ))
        })?;
    let sha = mf.sha1.to_ascii_lowercase();
    if !is_sha1_hex(&sha) {
        return Err(Error::BadData(format!(
            "java runtime {component}: manifest sha1 {:?} is not 40 hex characters",
            mf.sha1
        )));
    }

    // Already downloaded (only `current` was missing or pointed elsewhere): just switch.
    let (d, c, s) = (comp_dir.clone(), component.clone(), sha.clone());
    let existing = blocking(&comp_dir, move || {
        refuse_symlink(&d)?;
        Ok(complete_runtime(&d, &c, &s))
    })
    .await?;
    if let Some(rel) = existing {
        write_current(&comp_dir, &sha).await?;
        return Ok(rel);
    }

    hosts.check(&mf.url)?;
    let body = get_bytes(client, &mf.url, JSON_MAX).await?;
    verify_body(&mf.url, &body, &mf.sha1, mf.size)?;
    let manifest: RuntimeManifest = parse(&body, "java runtime manifest")?;
    let plan = check_manifest(manifest, &hosts)?;

    // Staging folder, created fresh; leftovers of dead processes are swept first.
    let staging = comp_dir.join(format!(
        "{STAGING_PREFIX}{}-{}",
        std::process::id(),
        STAGING_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let (d, st) = (comp_dir.clone(), staging.clone());
    let dirs = plan.dirs.clone();
    let parents: Vec<String> = plan.files.iter().map(|(n, _, _)| n.clone()).collect();
    // Armed before the folder exists: a failure or a dropped future from here on removes it.
    let mut guard = StagingGuard(Some(staging.clone()));
    blocking(&comp_dir, move || {
        std::fs::create_dir_all(&d).map_err(|e| io_err(&d, e))?;
        refuse_symlink(&d)?;
        sweep_staging(&d);
        std::fs::create_dir(&st).map_err(|e| io_err(&st, e))?;
        for name in &dirs {
            let p = safe_join(&st, name)?;
            std::fs::create_dir_all(&p).map_err(|e| io_err(&p, e))?;
        }
        for name in &parents {
            if let Some(parent) = safe_join(&st, name)?.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
            }
        }
        Ok(())
    })
    .await?;

    let mut downloads = Vec::with_capacity(plan.files.len());
    for (name, raw, executable) in plan.files {
        downloads.push(Download {
            url: raw.url,
            dest: safe_join(&staging, &name)?,
            hash: Hash::Sha1(raw.sha1.to_ascii_lowercase()),
            size: raw.size,
            executable,
        });
    }
    dl.fetch_all(downloads, Phase::Runtime, on_progress).await?;

    // Links only after every file is in place and verified; then the marker; then the rename.
    let (d, st, s, c) = (
        comp_dir.clone(),
        staging.clone(),
        sha.clone(),
        component.clone(),
    );
    let links = plan.links;
    let rel = blocking(&comp_dir, move || {
        for (name, target) in &links {
            let dest = safe_join(&st, name)?;
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
            }
            link_or_copy(target, &dest)?;
        }
        let java = st.join(JAVA_BIN);
        if !std::fs::symlink_metadata(&java).is_ok_and(|m| m.is_file()) {
            return Err(Error::BadData(format!("java runtime {c} has no bin/java")));
        }
        write_atomic(&st.join(COMPLETE), s.as_bytes(), 0o644)?;
        place_runtime(&d, &st, &c, &s)
    })
    .await?;
    if std::fs::symlink_metadata(&staging).is_err() {
        guard.0 = None;
    }
    drop(guard);
    write_current(&comp_dir, &sha).await?;
    Ok(rel)
}

/// Linux ARM64: installs the pinned Temurin JRE for `req.major_version` under `req`'s component name and makes it
/// the one in use. The tarball is checked against its pinned sha256 before it is unpacked (with the system `tar`,
/// which refuses `..` and absolute names by default); the runtime folder is a 40-hex id of that hash.
async fn install_temurin(
    ep: &Endpoints,
    layout: &Layout,
    dl: &Downloader,
    req: &JavaReq,
    on_progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<String> {
    let component = safe_segment(&req.component)?.to_string();
    let t = crate::arm64::temurin_for(req.major_version).ok_or_else(|| {
        Error::Unsupported(format!(
            "no Temurin build pinned for Java {} on Linux ARM64",
            req.major_version
        ))
    })?;
    let comp_dir = layout.runtimes().join(&component);
    let sha = t.folder_id();
    let (d, c, s) = (comp_dir.clone(), component.clone(), sha.clone());
    let existing = blocking(&comp_dir, move || {
        refuse_symlink(&d)?;
        Ok(complete_runtime(&d, &c, &s))
    })
    .await?;
    if let Some(rel) = existing {
        write_current(&comp_dir, &sha).await?;
        return Ok(rel);
    }

    ep.allowed_hosts().check(t.url)?;
    let staging = comp_dir.join(format!(
        "{STAGING_PREFIX}{}-{}",
        std::process::id(),
        STAGING_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let (d, st) = (comp_dir.clone(), staging.clone());
    let mut guard = StagingGuard(Some(staging.clone()));
    blocking(&comp_dir, move || {
        std::fs::create_dir_all(&d).map_err(|e| io_err(&d, e))?;
        refuse_symlink(&d)?;
        sweep_staging(&d);
        std::fs::create_dir(&st).map_err(|e| io_err(&st, e))?;
        Ok(())
    })
    .await?;

    let tarball = staging.join(".pgl-jre.tar.gz");
    dl.fetch_all(
        vec![Download {
            url: t.url.to_string(),
            dest: tarball.clone(),
            hash: Hash::Sha256(t.sha256.to_string()),
            size: Some(t.size),
            executable: false,
        }],
        Phase::Runtime,
        on_progress,
    )
    .await?;

    let (d, st, s, c) = (
        comp_dir.clone(),
        staging.clone(),
        sha.clone(),
        component.clone(),
    );
    let rel = blocking(&comp_dir, move || {
        let status = std::process::Command::new("tar")
            .arg("-xzf")
            .arg(&tarball)
            .arg("--strip-components=1")
            .arg("-C")
            .arg(&st)
            .status()
            .map_err(|e| io_err(&st, e))?;
        if !status.success() {
            return Err(Error::BadData(format!(
                "tar could not unpack the Java runtime ({status})"
            )));
        }
        std::fs::remove_file(&tarball).map_err(|e| io_err(&tarball, e))?;
        let java = st.join(JAVA_BIN);
        if !std::fs::symlink_metadata(&java).is_ok_and(|m| m.is_file()) {
            return Err(Error::BadData(format!("java runtime {c} has no bin/java")));
        }
        write_atomic(&st.join(COMPLETE), s.as_bytes(), 0o644)?;
        place_runtime(&d, &st, &c, &s)
    })
    .await?;
    if std::fs::symlink_metadata(&staging).is_err() {
        guard.0 = None;
    }
    drop(guard);
    write_current(&comp_dir, &sha).await?;
    Ok(rel)
}

/// Moves a finished staging folder onto `<comp_dir>/<sha>` and returns the `bin/java` path
/// relative to `runtimes/`. The rename comes first: it fails safely when the target exists and
/// is not empty. Then a complete target (another install of the same version finished first)
/// is reused and the staging folder removed; anything else there is moved aside under a
/// staging name (swept after a crash), replaced, and removed without following its links.
fn place_runtime(comp_dir: &Path, staging: &Path, component: &str, sha: &str) -> Result<String> {
    let target = comp_dir.join(sha);
    let first = match std::fs::rename(staging, &target) {
        Ok(()) => return Ok(format!("{component}/{sha}/{JAVA_BIN}")),
        Err(e) => e,
    };
    if std::fs::symlink_metadata(&target).is_err() {
        return Err(io_err(&target, first));
    }
    if let Some(rel) = complete_runtime(comp_dir, component, sha) {
        // A leftover is removed by the caller's guard.
        let _ = std::fs::remove_dir_all(staging);
        return Ok(rel);
    }
    let aside = aside_path(comp_dir);
    std::fs::rename(&target, &aside).map_err(|e| io_err(&target, e))?;
    std::fs::rename(staging, &target).map_err(|e| io_err(&target, e))?;
    // Best effort: the new runtime is in place; a leftover is swept by a later install.
    let _ = remove_entry(&aside);
    Ok(format!("{component}/{sha}/{JAVA_BIN}"))
}

/// Removes a folder (never following links inside it) or a file or link.
fn remove_entry(path: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path)?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// A fresh name in `comp_dir` for something being removed: a staging name of this process, so
/// a removal cut short is swept later and never looks like a version folder.
fn aside_path(comp_dir: &Path) -> PathBuf {
    comp_dir.join(format!(
        "{STAGING_PREFIX}{}-{}-old",
        std::process::id(),
        STAGING_COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// True when `java` (relative to `runtimes/`, as in `.installed.json`) is exactly the
/// `bin/java` of a complete `<component>/<sha>/` runtime folder.
pub(crate) fn java_is_complete(layout: &Layout, java: &str) -> bool {
    let mut parts = java.split('/');
    let (Some(component), Some(sha)) = (parts.next(), parts.next()) else {
        return false;
    };
    if safe_segment(component).is_err() || !is_sha1_hex(sha) {
        return false;
    }
    let comp_dir = layout.runtimes().join(component);
    complete_runtime(&comp_dir, component, sha).as_deref() == Some(java)
}

/// `(component, sha)` of every runtime an instance's `.installed.json` names, read from the raw
/// `java` field (also for markers made for an older config). A marker that cannot be read
/// (other than missing), does not parse or has no `java` (truncated, or written by a newer
/// launcher after a downgrade) is an error, so the sweep removes nothing it might still
/// need. A `java` that names no versioned runtime (the absolute path of markers from before
/// versioned runtimes) references nothing: such an instance counts as not installed anyway.
fn referenced_runtimes(layout: &Layout) -> Result<HashSet<(String, String)>> {
    #[derive(Deserialize)]
    struct JavaOnly {
        java: String,
    }
    let mut out = HashSet::new();
    let dir = layout.instances();
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(io_err(&dir, e)),
    };
    for entry in entries {
        let entry = entry.map_err(|e| io_err(&dir, e))?;
        let path = entry.path().join(crate::instance::MARKER_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                continue;
            }
            Err(e) => return Err(io_err(&path, e)),
        };
        let m = serde_json::from_slice::<JavaOnly>(&bytes).map_err(|e| {
            Error::BadData(format!(
                "{}: install record unreadable: {e}",
                path.display()
            ))
        })?;
        let mut parts = m.java.split('/');
        if let (Some(c), Some(sha)) = (parts.next(), parts.next())
            && safe_segment(c).is_ok()
            && is_sha1_hex(sha)
        {
            out.insert((c.to_string(), sha.to_ascii_lowercase()));
        }
    }
    Ok(out)
}

/// True for a staging folder name whose process still runs (or is this one).
fn staging_alive(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(STAGING_PREFIX) else {
        return false;
    };
    let pid = rest.split('-').next().unwrap_or("");
    let alive = !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && Path::new("/proc").join(pid).exists();
    alive || pid == std::process::id().to_string()
}

/// Removes runtime folders nothing uses: in every `runtimes/<component>/`, each `<sha>/`
/// folder named neither by `current` nor by any instance's `.installed.json`, and anything else
/// that is not `current` or a staging folder of a live process (the unversioned runtime files
/// of early dev builds, staging left by a crash). Returns how many entries were removed. A
/// symlinked component folder is left alone. The caller holds the data folder's lock
/// (`Layout::lock`) and runs no install meanwhile; this function never takes the lock.
pub fn sweep_unused(layout: &Layout) -> Result<u32> {
    let runtimes = layout.runtimes();
    let components = match std::fs::read_dir(&runtimes) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(io_err(&runtimes, e)),
    };
    // Every reference (markers and each component's `current`) is read before anything is
    // removed; a read error other than "missing" aborts with nothing removed.
    let referenced = referenced_runtimes(layout)?;
    let mut comps: Vec<(String, PathBuf, Option<String>)> = Vec::new();
    for comp in components {
        let comp = comp.map_err(|e| io_err(&runtimes, e))?;
        let comp_dir = comp.path();
        let is_dir = std::fs::symlink_metadata(&comp_dir).is_ok_and(|m| m.is_dir());
        let Some(component) = comp.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !is_dir {
            continue;
        }
        let cur_path = comp_dir.join(CURRENT);
        let current = match std::fs::read_to_string(&cur_path) {
            Ok(t) => Some(t.trim().to_ascii_lowercase()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(io_err(&cur_path, e)),
        };
        comps.push((component, comp_dir, current));
    }
    let mut removed = 0u32;
    for (component, comp_dir, current) in comps {
        let entries = std::fs::read_dir(&comp_dir).map_err(|e| io_err(&comp_dir, e))?;
        for e in entries {
            let e = e.map_err(|e| io_err(&comp_dir, e))?;
            let name = e.file_name().to_string_lossy().into_owned();
            // References are lower case; so is every name compared with them.
            let sha = name.to_ascii_lowercase();
            let keep = name == CURRENT
                || staging_alive(&name)
                || (is_sha1_hex(&sha)
                    && (current.as_deref() == Some(sha.as_str())
                        || referenced.contains(&(component.clone(), sha.clone()))));
            if keep {
                continue;
            }
            // Renamed first: a removal cut short (killed, an unremovable file) leaves only a
            // staging folder, never a half-deleted version folder `complete_runtime` accepts.
            let path = e.path();
            let aside = aside_path(&comp_dir);
            std::fs::rename(&path, &aside).map_err(|e| io_err(&path, e))?;
            remove_entry(&aside).map_err(|e| io_err(&aside, e))?;
            removed += 1;
        }
    }
    Ok(removed)
}

async fn write_current(comp_dir: &Path, sha: &str) -> Result<()> {
    let path = comp_dir.join(CURRENT);
    let sha = sha.to_string();
    blocking(comp_dir, move || write_atomic(&path, sha.as_bytes(), 0o644)).await
}

// ---- A Java the player chose (Zaawansowane, „Java”: batch B) ----

/// A Java found on this system ([`system_javas`]): its `java` binary (canonical) and major version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemJava {
    pub path: PathBuf,
    pub major: u32,
}

/// How long `java -version` may take before the Java counts as broken.
pub const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The major version in `java -version`'s first line (`openjdk version "21.0.5" …`, `java version "1.8.0_392"`).
pub fn parse_major(version_text: &str) -> Option<u32> {
    let line = version_text.lines().find(|l| l.contains("version \""))?;
    let v = line.split('"').nth(1)?;
    let mut parts = v.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    match first {
        1 => parts.next()?.parse().ok(),
        n => Some(n),
    }
}

/// Runs `java -version` (no shell, no input, killed after [`PROBE_TIMEOUT`]) and returns its major version. An
/// error says why in plain English (for the log): not a file, not executable, no answer, an answer without one.
pub fn probe(java: &Path) -> std::result::Result<u32, String> {
    use crate::os::fs::PermissionsExt as _;
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    let meta = std::fs::metadata(java).map_err(|e| format!("{}: {e}", java.display()))?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err(format!("{} is not a program", java.display()));
    }
    // A program just written (a test's script, a fresh runtime) may still be open for writing in a forked child of
    // another thread for a moment (ETXTBSY): tried again, as every start of ours is (fsutil).
    let mut child = crate::fsutil::spawn_retrying_busy(|| {
        Command::new(java)
            .arg("-version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
    })
    .map_err(|e| format!("{}: {e}", java.display()))?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < PROBE_TIMEOUT => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} -version did not answer", java.display()));
            }
        }
    }
    let mut text = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = (&mut err).take(64 * 1024).read_to_string(&mut text);
    }
    parse_major(&text).ok_or_else(|| format!("{} -version names no version", java.display()))
}

/// Whether a Java of major version `major` can run a game that asks for `required` (Mojang's `majorVersion`): the
/// same or newer, except that games made for Java 8 (Minecraft before 1.17, with old LWJGL) want exactly 8.
pub fn fits(major: u32, required: u32) -> bool {
    match required {
        0..=8 => major == 8,
        r => major >= r,
    }
}

/// Where Javas are usually installed: `$JAVA_HOME`, `java` on `PATH`, the distributions' `/usr/lib/jvm/*`,
/// `/usr/lib64/jvm/*`, `/opt/*`, SDKMAN's candidates. Each found `bin/java` is probed; a duplicate (the same file
/// by canonical path) and a Java that does not answer are left out. Sorted by major version, newest first.
pub fn system_javas() -> Vec<SystemJava> {
    // Windows: `java.exe`, and the vendors' folders under Program Files.
    let (bin_java, exe) = if cfg!(windows) {
        ("bin/java.exe", "java.exe")
    } else {
        ("bin/java", "java")
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("JAVA_HOME") {
        candidates.push(PathBuf::from(home).join(bin_java));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
    }
    let mut roots = if cfg!(windows) {
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from);
        ["Java", "Eclipse Adoptium", "Microsoft", "Zulu", "BellSoft"]
            .iter()
            .filter_map(|v| pf.as_ref().map(|p| p.join(v)))
            .collect()
    } else {
        vec![
            PathBuf::from("/usr/lib/jvm"),
            PathBuf::from("/usr/lib64/jvm"),
            PathBuf::from("/opt"),
        ]
    };
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".sdkman/candidates/java"));
    }
    for root in roots {
        for e in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            candidates.push(e.path().join(bin_java));
        }
    }
    let mut seen = HashSet::new();
    let mut out: Vec<SystemJava> = candidates
        .into_iter()
        .filter_map(|c| std::fs::canonicalize(&c).ok())
        .filter(|c| c.is_file() && seen.insert(c.clone()))
        .filter_map(|path| probe(&path).ok().map(|major| SystemJava { path, major }))
        .collect();
    out.sort_by(|a, b| b.major.cmp(&a.major).then(a.path.cmp(&b.path)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{ClientOpts, http_client};
    use crate::os::fs::PermissionsExt;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    fn sha1_hex(b: &[u8]) -> String {
        hex::encode(Sha1::digest(b))
    }

    const JAVA: &[u8] = b"#!/bin/sh\necho java\n";
    const COMP: &str = "java-runtime-epsilon";
    /// This host's key in Mojang's runtime index (the fixtures were Linux's only).
    const KEY: &str = if cfg!(windows) {
        "windows-x64"
    } else {
        "linux"
    };

    async fn serve(server: &MockServer, manifest: &str) {
        serve_with(server, manifest, &server.uri()).await;
    }

    /// `manifest_host` is where all.json says the manifest lives.
    async fn serve_with(server: &MockServer, manifest: &str, manifest_host: &str) {
        let all = format!(
            r#"{{"{KEY}":{{"{COMP}":[{{"manifest":{{"url":"{manifest_host}/manifest.json","sha1":"{h}","size":{s}}}}}]}}}}"#,
            h = sha1_hex(manifest.as_bytes()),
            s = manifest.len()
        );
        Mock::given(method("GET"))
            .and(path(format!("/{ALL_JSON}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(all.into_bytes()))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/manifest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(manifest.as_bytes().to_vec()))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/java"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(JAVA.to_vec()))
            .mount(server)
            .await;
    }

    fn manifest(server: &MockServer, link_target: &str) -> String {
        // The link names the runtime's java, `javaw.exe` on Windows.
        let link_target = if cfg!(windows) {
            link_target.replace("java", "javaw.exe")
        } else {
            link_target.to_string()
        };
        format!(
            r#"{{"files":{{
"bin":{{"type":"directory"}},
"{JAVA_BIN}":{{"type":"file","executable":true,"downloads":{{"raw":{{"url":"{u}/java","sha1":"{h}","size":{s}}}}}}},
"bin/j":{{"type":"link","target":"{link_target}"}}
}}}}"#,
            u = server.uri(),
            h = sha1_hex(JAVA),
            s = JAVA.len()
        )
    }

    fn req() -> JavaReq {
        JavaReq {
            component: COMP.into(),
            major_version: 25,
        }
    }

    async fn run_req(
        server: &MockServer,
        layout: &Layout,
        r: &JavaReq,
        update: bool,
    ) -> Result<String> {
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let ep = Endpoints::all(&server.uri());
        let dl = Downloader::new(client.clone(), ep.allowed_hosts());
        if update {
            update_runtime(&client, &ep, layout, &dl, r, &|_| {}).await
        } else {
            ensure_runtime(&client, &ep, layout, &dl, r, &|_| {}).await
        }
    }

    async fn run(server: &MockServer, layout: &Layout) -> Result<String> {
        run_req(server, layout, &req(), false).await
    }

    fn abs(layout: &Layout, rel: &str) -> PathBuf {
        safe_join(&layout.runtimes(), rel).unwrap()
    }

    fn no_staging(layout: &Layout) {
        let d = layout.runtimes().join(COMP);
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd {
                let n = e.unwrap().file_name();
                assert!(!n.to_string_lossy().starts_with(STAGING_PREFIX), "{n:?}");
            }
        }
    }

    #[tokio::test]
    async fn installs_runtime_from_manifest() {
        let server = MockServer::start().await;
        let m = manifest(&server, "java");
        serve(&server, &m).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let seen = std::sync::Mutex::new(Vec::new());
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let ep = Endpoints::all(&server.uri());
        let dl = Downloader::new(client.clone(), ep.allowed_hosts());
        let rel = ensure_runtime(&client, &ep, &layout, &dl, &req(), &|p| {
            seen.lock().unwrap().push(p)
        })
        .await
        .unwrap();
        let sha = sha1_hex(m.as_bytes());
        assert_eq!(rel, format!("{COMP}/{sha}/{JAVA_BIN}"));
        let java = abs(&layout, &rel);
        assert_eq!(std::fs::read(&java).unwrap(), JAVA);
        assert_ne!(
            std::fs::metadata(&java).unwrap().permissions().mode() & 0o111,
            0
        );
        let root = layout.runtimes().join(COMP).join(&sha);
        // A link on unix; Windows copies the file (`link_or_copy`).
        if cfg!(unix) {
            assert_eq!(
                std::fs::read_link(root.join("bin/j")).unwrap(),
                Path::new("java")
            );
        }
        assert_eq!(std::fs::read(root.join("bin/j")).unwrap(), JAVA);
        assert_eq!(std::fs::read_to_string(root.join(COMPLETE)).unwrap(), sha);
        assert_eq!(
            std::fs::read_to_string(layout.runtimes().join(COMP).join(CURRENT)).unwrap(),
            sha
        );
        let seen = seen.into_inner().unwrap();
        assert!(seen.iter().all(|p| p.phase == Phase::Runtime));
        assert_eq!(seen.last().map(|p| (p.done, p.total)), Some((1, 1)));
        no_staging(&layout);
    }

    #[tokio::test]
    async fn rejects_link_outside_runtime() {
        for target in ["../../../etc/passwd", "/etc/passwd", "../../x", "../.."] {
            let server = MockServer::start().await;
            serve(&server, &manifest(&server, target)).await;
            let dir = tempfile::tempdir().unwrap();
            let layout = Layout::new(dir.path());
            let err = run(&server, &layout).await.unwrap_err();
            assert!(matches!(err, Error::BadData(_)), "{target}: {err}");
            assert!(!layout.runtimes().join(COMP).exists());
        }
    }

    #[tokio::test]
    async fn allows_link_up_inside_runtime() {
        let server = MockServer::start().await;
        serve(&server, &manifest(&server, "../bin/java")).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        run(&server, &layout).await.unwrap();
    }

    #[tokio::test]
    async fn installed_runtime_needs_no_network() {
        let server = MockServer::start().await;
        serve(&server, &manifest(&server, "java")).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let first = run(&server, &layout).await.unwrap();
        server.reset().await;
        let second = run(&server, &layout).await.unwrap();
        assert_eq!(first, second);
        assert_eq!(server.received_requests().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn missing_current_reuses_the_complete_folder() {
        let server = MockServer::start().await;
        serve(&server, &manifest(&server, "java")).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        run(&server, &layout).await.unwrap();
        let current = layout.runtimes().join(COMP).join(CURRENT);
        std::fs::remove_file(&current).unwrap();
        let before = server.received_requests().await.unwrap().len();
        run(&server, &layout).await.unwrap();
        assert!(current.is_file());
        let after = server.received_requests().await.unwrap();
        assert_eq!(after.len(), before + 1, "only all.json is read again");
    }

    #[tokio::test]
    async fn failed_runtime_bump_keeps_the_runtime_in_use() {
        let server = MockServer::start().await;
        let m1 = manifest(&server, "java");
        serve(&server, &m1).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let old = run(&server, &layout).await.unwrap();

        // Mojang publishes a new runtime whose java file is served corrupt.
        server.reset().await;
        let m2 = manifest(&server, "java").replace("\"bin/j\"", "\"bin/k\"");
        let all = format!(
            r#"{{"{KEY}":{{"{COMP}":[{{"manifest":{{"url":"{}/manifest.json","sha1":"{}","size":{}}}}}]}}}}"#,
            server.uri(),
            sha1_hex(m2.as_bytes()),
            m2.len()
        );
        for (p, body) in [
            (format!("/{ALL_JSON}"), all.into_bytes()),
            ("/manifest.json".to_string(), m2.clone().into_bytes()),
            ("/java".to_string(), b"#!/bin/sh\necho jAva\n".to_vec()),
        ] {
            Mock::given(method("GET"))
                .and(path(p))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
                .mount(&server)
                .await;
        }
        let err = run_req(&server, &layout, &req(), true).await.unwrap_err();
        assert!(matches!(err, Error::HashMismatch { .. }), "{err:?}");
        // The old runtime is untouched and still the one in use; nothing half-done is left.
        assert_eq!(std::fs::read(abs(&layout, &old)).unwrap(), JAVA);
        assert!(
            !layout
                .runtimes()
                .join(COMP)
                .join(sha1_hex(m2.as_bytes()))
                .exists()
        );
        server.reset().await;
        assert_eq!(run(&server, &layout).await.unwrap(), old);
        assert_eq!(server.received_requests().await.unwrap().len(), 0);
        // The staging folder is removed by the guard (on a blocking thread).
        for _ in 0..100 {
            let left = std::fs::read_dir(layout.runtimes().join(COMP))
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with(STAGING_PREFIX));
            if !left {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("staging folder left behind");
    }

    #[tokio::test]
    async fn successful_bump_switches_and_keeps_the_old_folder() {
        let server = MockServer::start().await;
        serve(&server, &manifest(&server, "java")).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let old = run(&server, &layout).await.unwrap();
        server.reset().await;
        let m2 = manifest(&server, "java").replace("\"bin/j\"", "\"bin/k\"");
        serve(&server, &m2).await;
        let new = run_req(&server, &layout, &req(), true).await.unwrap();
        assert_ne!(old, new);
        assert!(
            abs(&layout, &old).is_file(),
            "other instances may still use it"
        );
        assert!(abs(&layout, &new).is_file());
        server.reset().await;
        assert_eq!(run(&server, &layout).await.unwrap(), new);
    }

    #[tokio::test]
    async fn unknown_component_names_it() {
        let server = MockServer::start().await;
        serve(&server, &manifest(&server, "java")).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let r = JavaReq {
            component: "java-runtime-zeta".into(),
            major_version: 99,
        };
        let err = run_req(&server, &layout, &r, false).await.unwrap_err();
        assert!(matches!(&err, Error::Unsupported(m) if m.contains("java-runtime-zeta")));
    }

    #[tokio::test]
    async fn rejects_bad_component_and_paths() {
        let server = MockServer::start().await;
        serve(&server, &manifest(&server, "java")).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        for c in ["../x", "a/b", ".", "", "-x", "a:b"] {
            let r = JavaReq {
                component: c.into(),
                major_version: 1,
            };
            assert!(run_req(&server, &layout, &r, false).await.is_err(), "{c}");
        }

        let server2 = MockServer::start().await;
        let evil = format!(
            r#"{{"files":{{"../evil":{{"type":"file","downloads":{{"raw":{{"url":"{}/java","sha1":"{}","size":1}}}}}}}}}}"#,
            server2.uri(),
            sha1_hex(JAVA)
        );
        serve(&server2, &evil).await;
        assert!(run(&server2, &layout).await.is_err());
    }

    #[tokio::test]
    async fn rejects_reserved_names() {
        for name in [COMPLETE, ".pgl-x", ".pgl-complete/x"] {
            let server = MockServer::start().await;
            let m = with_java(
                &server.uri(),
                &format!(r#","{name}":{{"type":"link","target":"bin/java"}}"#),
            );
            serve(&server, &m).await;
            let dir = tempfile::tempdir().unwrap();
            let layout = Layout::new(dir.path());
            let err = run(&server, &layout).await.unwrap_err();
            assert!(matches!(err, Error::BadData(_)), "{name}: {err:?}");
        }
    }

    #[tokio::test]
    async fn rejects_foreign_manifest_or_file_host() {
        // The manifest URL points off the list.
        let server = MockServer::start().await;
        serve_with(&server, &manifest(&server, "java"), "http://127.0.0.1:1").await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let err = run(&server, &layout).await.unwrap_err();
        assert!(matches!(err, Error::BadData(_)), "{err:?}");
        // A file URL points off the list.
        let server = MockServer::start().await;
        let m = manifest(&server, "java")
            .replace(&format!("{}/java", server.uri()), "http://127.0.0.1:1/java");
        serve(&server, &m).await;
        let err = run(&server, &layout).await.unwrap_err();
        assert!(matches!(err, Error::BadData(_)), "{err:?}");
        assert!(!layout.runtimes().join(COMP).exists());
    }

    #[tokio::test]
    async fn rejects_tampered_manifest() {
        let server = MockServer::start().await;
        let m = manifest(&server, "java");
        let all = format!(
            r#"{{"{KEY}":{{"{COMP}":[{{"manifest":{{"url":"{}/manifest.json","sha1":"{}"}}}}]}}}}"#,
            server.uri(),
            "0".repeat(40)
        );
        Mock::given(method("GET"))
            .and(path(format!("/{ALL_JSON}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(all.into_bytes()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/manifest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(m.into_bytes()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let err = run(&server, &layout).await.unwrap_err();
        assert!(matches!(err, Error::HashMismatch { .. }));
    }

    #[tokio::test]
    async fn rejects_manifest_sha1_that_is_not_hex() {
        let server = MockServer::start().await;
        let all = format!(
            r#"{{"{KEY}":{{"{COMP}":[{{"manifest":{{"url":"{}/manifest.json","sha1":"../../x"}}}}]}}}}"#,
            server.uri()
        );
        Mock::given(method("GET"))
            .and(path(format!("/{ALL_JSON}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(all.into_bytes()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let err = run(&server, &layout).await.unwrap_err();
        assert!(matches!(err, Error::BadData(_)), "{err:?}");
    }

    fn with_java(server_uri: &str, extra: &str) -> String {
        format!(
            r#"{{"files":{{"bin":{{"type":"directory"}},"{JAVA_BIN}":{{"type":"file","downloads":{{"raw":{{"url":"{server_uri}/java","sha1":"{}","size":{}}}}}}}{extra}}}}}"#,
            sha1_hex(JAVA),
            JAVA.len()
        )
    }

    #[tokio::test]
    async fn rejects_chained_links_example_a_and_b() {
        let cases = [
            r#","d1/d2/r":{"type":"link","target":"../.."},"e":{"type":"link","target":"d1/d2/r/../.."}"#,
            r#","a/b/l":{"type":"link","target":"../.."},"a/b/l/x":{"type":"link","target":"../../../out"}"#,
            r#","a/b/l":{"type":"link","target":"../.."},"a/b/l/f":{"type":"directory"}"#,
        ];
        for extra in cases {
            let server = MockServer::start().await;
            let m = with_java(&server.uri(), extra);
            serve(&server, &m).await;
            let dir = tempfile::tempdir().unwrap();
            let layout = Layout::new(dir.path().join("data"));
            assert!(run(&server, &layout).await.is_err(), "{extra}");
            assert!(!layout.runtimes().join(COMP).exists());
            assert!(!dir.path().join("data/out").exists());
            assert!(!dir.path().join("out").exists());
        }
    }

    #[tokio::test]
    async fn accepts_sibling_links_like_mojang() {
        let server = MockServer::start().await;
        let extra = r#","legal":{"type":"directory"},"legal/java.base":{"type":"directory"},"legal/java.base/LICENSE":{"type":"file","downloads":{"raw":{"url":"@U@/java","sha1":"@H@","size":@S@}}},"legal/java.desktop":{"type":"directory"},"legal/java.desktop/LICENSE":{"type":"link","target":"../java.base/LICENSE"}"#
            .replace("@U@", &server.uri())
            .replace("@H@", &sha1_hex(JAVA))
            .replace("@S@", &JAVA.len().to_string());
        let m = with_java(&server.uri(), &extra);
        serve(&server, &m).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let rel = run(&server, &layout).await.unwrap();
        let root = abs(&layout, &rel);
        let l = root
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join("legal/java.desktop/LICENSE");
        assert_eq!(std::fs::read(l).unwrap(), JAVA);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn replaces_a_broken_version_folder_without_following_its_links() {
        let server = MockServer::start().await;
        let m = with_java(&server.uri(), "");
        serve(&server, &m).await;
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("keep"), b"k").unwrap();
        let layout = Layout::new(dir.path().join("data"));
        // A folder for this version without a marker, with a planted link to the outside.
        let broken = layout.runtimes().join(COMP).join(sha1_hex(m.as_bytes()));
        std::fs::create_dir_all(&broken).unwrap();
        std::os::unix::fs::symlink(&outside, broken.join("bin")).unwrap();
        let rel = run(&server, &layout).await.unwrap();
        let java = abs(&layout, &rel);
        assert!(
            !std::fs::symlink_metadata(java.parent().unwrap())
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
        assert_eq!(std::fs::read(outside.join("keep")).unwrap(), b"k");
    }

    #[tokio::test]
    async fn sweeps_staging_left_by_a_dead_process() {
        let server = MockServer::start().await;
        serve(&server, &with_java(&server.uri(), "")).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let comp = layout.runtimes().join(COMP);
        // pid 0 never names a running process in /proc.
        let stale = comp.join(format!("{STAGING_PREFIX}0-7"));
        std::fs::create_dir_all(stale.join("bin")).unwrap();
        run(&server, &layout).await.unwrap();
        assert!(!stale.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refuses_a_symlinked_component_folder() {
        let server = MockServer::start().await;
        serve(&server, &with_java(&server.uri(), "")).await;
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let layout = Layout::new(dir.path().join("data"));
        std::fs::create_dir_all(layout.runtimes()).unwrap();
        std::os::unix::fs::symlink(&outside, layout.runtimes().join(COMP)).unwrap();
        assert!(run(&server, &layout).await.is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    /// A finished staging folder for `sha` under `comp`, holding `bin/java` and the marker.
    fn staged(comp: &Path, name: &str, sha: &str) -> PathBuf {
        let st = comp.join(name);
        std::fs::create_dir_all(st.join("bin")).unwrap();
        std::fs::write(st.join(JAVA_BIN), JAVA).unwrap();
        std::fs::write(st.join(COMPLETE), sha).unwrap();
        st
    }

    #[test]
    fn install_reuses_complete_target() {
        let dir = tempfile::tempdir().unwrap();
        let comp = dir.path().join(COMP);
        let sha = "a".repeat(40);
        // Another install of the same version finished first: its folder is kept as it is.
        let done = staged(&comp, &sha, &sha);
        std::fs::write(done.join("theirs"), b"t").unwrap();
        let st = staged(
            &comp,
            &format!("{STAGING_PREFIX}{}-1", std::process::id()),
            &sha,
        );
        let rel = place_runtime(&comp, &st, COMP, &sha).unwrap();
        assert_eq!(rel, format!("{COMP}/{sha}/{JAVA_BIN}"));
        assert!(!st.exists(), "staging removed");
        assert_eq!(std::fs::read(done.join("theirs")).unwrap(), b"t");
    }

    #[cfg(unix)]
    #[test]
    fn install_replaces_incomplete_target_without_following_links() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("keep"), b"k").unwrap();
        let comp = dir.path().join("rt").join(COMP);
        let sha = "b".repeat(40);
        // No marker, a planted link inside, and a stray file.
        let broken = comp.join(&sha);
        std::fs::create_dir_all(&broken).unwrap();
        std::os::unix::fs::symlink(&outside, broken.join("bin")).unwrap();
        std::fs::write(broken.join("stray"), b"s").unwrap();
        let st = staged(
            &comp,
            &format!("{STAGING_PREFIX}{}-2", std::process::id()),
            &sha,
        );
        let rel = place_runtime(&comp, &st, COMP, &sha).unwrap();
        assert_eq!(complete_runtime(&comp, COMP, &sha), Some(rel));
        assert!(!st.exists());
        assert!(!broken.join("stray").exists());
        assert_eq!(std::fs::read(outside.join("keep")).unwrap(), b"k");
        // Nothing moved aside is left behind.
        let names: Vec<String> = std::fs::read_dir(&comp)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![sha.clone()]);

        // A plain file where the folder should be is replaced too.
        let sha2 = "c".repeat(40);
        std::fs::write(comp.join(&sha2), b"file").unwrap();
        let st = staged(
            &comp,
            &format!("{STAGING_PREFIX}{}-3", std::process::id()),
            &sha2,
        );
        place_runtime(&comp, &st, COMP, &sha2).unwrap();
        assert!(complete_runtime(&comp, COMP, &sha2).is_some());
    }

    #[test]
    fn install_places_into_a_free_slot() {
        let dir = tempfile::tempdir().unwrap();
        let comp = dir.path().join(COMP);
        let sha = "d".repeat(40);
        let st = staged(
            &comp,
            &format!("{STAGING_PREFIX}{}-4", std::process::id()),
            &sha,
        );
        let rel = place_runtime(&comp, &st, COMP, &sha).unwrap();
        assert_eq!(complete_runtime(&comp, COMP, &sha), Some(rel));
        assert!(!st.exists());
    }

    /// Two installs of one component at once in this process: both succeed with one folder.
    #[tokio::test]
    async fn concurrent_installs_share_one_folder() {
        let server = MockServer::start().await;
        serve(&server, &manifest(&server, "java")).await;
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let (a, b) = tokio::join!(run(&server, &layout), run(&server, &layout));
        assert_eq!(a.unwrap(), b.unwrap());
        for _ in 0..100 {
            let names: Vec<String> = std::fs::read_dir(layout.runtimes().join(COMP))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            if names.len() == 2 {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("more than the runtime folder and current are left");
    }

    /// A marker for instance `name` naming `java` (only the field the sweep reads matters).
    fn instance_marker(layout: &Layout, name: &str, java: &str) {
        let d = layout.instances().join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join(".installed.json"),
            format!(r#"{{"minecraft":"26.3","java":"{java}"}}"#),
        )
        .unwrap();
    }

    #[test]
    fn sweep_keeps_current_and_referenced() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let _lock = layout.lock().unwrap();
        let comp = layout.runtimes().join(COMP);
        let (cur, used, orphan) = ("1".repeat(40), "2".repeat(40), "3".repeat(40));
        for sha in [&cur, &used, &orphan] {
            staged(&comp, sha, sha);
        }
        std::fs::write(comp.join(CURRENT), &cur).unwrap();
        instance_marker(&layout, "main", &format!("{COMP}/{used}/{JAVA_BIN}"));
        // The unversioned runtime of an early dev build.
        std::fs::create_dir_all(comp.join("bin")).unwrap();
        std::fs::write(comp.join(JAVA_BIN), JAVA).unwrap();
        // A staging folder of this live process stays.
        let live = comp.join(format!("{STAGING_PREFIX}{}-9", std::process::id()));
        std::fs::create_dir_all(&live).unwrap();

        assert_eq!(sweep_unused(&layout).unwrap(), 2);
        assert!(comp.join(&cur).is_dir());
        assert!(comp.join(&used).is_dir());
        assert!(!comp.join(&orphan).exists());
        assert!(!comp.join("bin").exists());
        assert!(comp.join(CURRENT).is_file());
        assert!(live.is_dir());
        // Nothing left to remove.
        assert_eq!(sweep_unused(&layout).unwrap(), 0);
    }

    #[cfg(unix)]
    /// A removal that fails half-way never leaves a version folder under its sha name, where
    /// `complete_runtime` could accept what is left of it; the error is returned.
    #[test]
    fn sweep_moves_a_folder_aside_before_removing_it() {
        use crate::os::fs::PermissionsExt;
        if !crate::testing::permissions_enforced() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let comp = layout.runtimes().join(COMP);
        let orphan = "6".repeat(40);
        let folder = staged(&comp, &orphan, &orphan);
        // A sub-folder whose file cannot be removed (no write permission on the sub-folder).
        let stuck = folder.join("lib");
        std::fs::create_dir_all(&stuck).unwrap();
        std::fs::write(stuck.join("x"), b"x").unwrap();
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = sweep_unused(&layout);
        let aside: Vec<PathBuf> = std::fs::read_dir(&comp)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(STAGING_PREFIX)
            })
            .collect();
        for a in &aside {
            let _ = std::fs::set_permissions(a.join("lib"), std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755));
        assert!(r.is_err(), "{r:?}");
        assert!(!comp.join(&orphan).exists());
        assert!(complete_runtime(&comp, COMP, &orphan).is_none());
        assert_eq!(aside.len(), 1, "{aside:?}");
    }

    #[test]
    fn sweep_compares_folder_names_in_lower_case() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let comp = layout.runtimes().join(COMP);
        let (cur, used) = ("a".repeat(40), "b".repeat(40));
        staged(&comp, &cur.to_ascii_uppercase(), &cur);
        staged(&comp, &used.to_ascii_uppercase(), &used);
        std::fs::write(comp.join(CURRENT), &cur).unwrap();
        instance_marker(&layout, "main", &format!("{COMP}/{used}/{JAVA_BIN}"));
        assert_eq!(sweep_unused(&layout).unwrap(), 0);
        assert!(comp.join(cur.to_ascii_uppercase()).is_dir());
        assert!(comp.join(used.to_ascii_uppercase()).is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn sweep_never_follows_links_and_needs_no_runtimes() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().join("data"));
        assert_eq!(sweep_unused(&layout).unwrap(), 0);
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(outside.join("1".repeat(40))).unwrap();
        std::fs::write(outside.join("legacy"), b"x").unwrap();
        std::fs::create_dir_all(layout.runtimes()).unwrap();
        // A symlinked component folder is left alone, and so is what it points at.
        std::os::unix::fs::symlink(&outside, layout.runtimes().join("linked")).unwrap();
        // A symlink inside a component folder is removed as a link, its target kept.
        let comp = layout.runtimes().join(COMP);
        std::fs::create_dir_all(&comp).unwrap();
        std::os::unix::fs::symlink(&outside, comp.join("4".repeat(40))).unwrap();
        assert_eq!(sweep_unused(&layout).unwrap(), 1);
        assert!(outside.join("legacy").is_file());
        assert!(outside.join("1".repeat(40)).is_dir());
        assert!(layout.runtimes().join("linked").exists());

        // A marker that does not parse, or has no `java`, aborts with nothing removed.
        let inst = layout.instances().join("broken");
        std::fs::create_dir_all(&inst).unwrap();
        let orphan = comp.join("6".repeat(40));
        std::fs::create_dir_all(&orphan).unwrap();
        for text in ["{\"java\": \"x", "{\"minecraft\": \"26.3\"}"] {
            std::fs::write(inst.join(crate::instance::MARKER_FILE), text).unwrap();
            assert!(sweep_unused(&layout).is_err(), "{text}");
            assert!(orphan.is_dir(), "{text}");
        }
        std::fs::remove_dir_all(&inst).unwrap();
        std::fs::remove_dir_all(&orphan).unwrap();

        // An unreadable `current` (here a folder in its place) aborts with nothing removed.
        let orphan = comp.join("5".repeat(40));
        std::fs::create_dir_all(&orphan).unwrap();
        std::fs::create_dir_all(comp.join(CURRENT)).unwrap();
        assert!(sweep_unused(&layout).is_err());
        assert!(orphan.is_dir());
    }

    #[tokio::test]
    async fn rejects_dot_segments() {
        let cases = [
            r#","./x":{"type":"link","target":".."}"#,
            r#","./././x":{"type":"link","target":"../../.."}"#,
            r#","a/./l":{"type":"link","target":"../bin/java"}"#,
            r#","a//l":{"type":"directory"}"#,
            r#","l":{"type":"link","target":"./bin/java"}"#,
            r#","l":{"type":"link","target":"bin//java"}"#,
            r#","l":{"type":"link","target":"bin/java/"}"#,
        ];
        for extra in cases {
            let server = MockServer::start().await;
            let m = with_java(&server.uri(), extra);
            serve(&server, &m).await;
            let dir = tempfile::tempdir().unwrap();
            let layout = Layout::new(dir.path().join("data"));
            assert!(run(&server, &layout).await.is_err(), "{extra}");
            assert!(!layout.runtimes().join(COMP).exists());
            assert!(!layout.runtimes().join("x").exists());
        }
    }

    #[test]
    fn java_version_lines_parse() {
        let cases = [
            (
                "openjdk version \"21.0.5\" 2024-10-15\nOpenJDK Runtime",
                Some(21),
            ),
            ("java version \"1.8.0_392\"\nJava(TM) SE", Some(8)),
            ("openjdk version \"17\" 2021-09-14", Some(17)),
            (
                "Picked up _JAVA_OPTIONS: -Dx\nopenjdk version \"25-ea\" 2025",
                Some(25),
            ),
            ("no java here", None),
        ];
        for (text, want) in cases {
            assert_eq!(parse_major(text), want, "{text}");
        }
        assert!(fits(21, 21) && fits(25, 21) && !fits(17, 21));
        assert!(fits(8, 8) && !fits(17, 8));
    }

    #[cfg(unix)]
    /// A probed "java" (a script standing in): its answer's major version; a program that hangs is killed after
    /// the timeout, and a file that is not a program is refused without running it.
    #[test]
    fn probe_runs_java_version_without_a_shell() {
        use crate::os::fs::PermissionsExt as _;
        let d = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let p = d.path().join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let ok = script("java", "echo 'openjdk version \"21.0.2\" 2024' >&2");
        assert_eq!(probe(&ok), Ok(21));
        let quiet = script("quiet", "exit 0");
        assert!(probe(&quiet).is_err());
        let plain = d.path().join("plain");
        std::fs::write(&plain, "x").unwrap();
        assert!(probe(&plain).unwrap_err().contains("not a program"));
        assert!(probe(&d.path().join("missing")).is_err());
    }
}
