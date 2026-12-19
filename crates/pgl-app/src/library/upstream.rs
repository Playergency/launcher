//! What this area keeps locally from upstream (Modrinth) and how long it is trusted („anything
//! kept locally that comes from upstream must be refreshed from time to time – a pack or an icon can change”).
//!
//! - A game's Modrinth modpack icon ([`super::instances::MODRINTH_ICON_PNG`]): compared with the project's icon again
//!   once it is older than [`ICON_RECHECK`] ([`refresh_icon`]), in the background; a changed icon replaces the kept copy
//!   and shows only on a game that wears it (a pick of the player's own is never overridden).
//! - A modpack's version list (`addgame::RealGames`): read again after [`VERSIONS_TTL`]; at most [`VERSIONS_KEPT`]
//!   projects kept.
//! - A modpack's `.mrpack` ([`MrpackCache`]): kept between the preview of its lists and its install (never downloaded
//!   twice), checked against the version's published sha512 on every use, at most [`MRPACK_KEPT`] files, none older
//!   than [`MRPACK_MAX_AGE`], a project's files dropped with its game or when it has a newer version.
//!
//! Offline or on any error the last good copy is used silently: nothing here fails what the player asked for.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pgl_core::modrinth::Modrinth;
use sha2::Digest;

use super::IconPixels;
use super::instances::{self, ModrinthIcon, ModrinthIconMeta};

/// How often a kept Modrinth icon is compared with the project's: a project changes its icon rarely, and a weekly check
/// costs one small API call and one icon (≤ 256 KiB) per game.
pub const ICON_RECHECK: Duration = Duration::from_secs(7 * 24 * 3600);
/// How long a modpack's version list is trusted: a page, its preview and the install a few minutes later share one
/// read, while a version published since shows within the same session.
pub const VERSIONS_TTL: Duration = Duration::from_secs(10 * 60);
/// Modpacks whose version lists are kept in memory at once (the oldest read goes first).
pub const VERSIONS_KEPT: usize = 32;
/// `.mrpack` files kept at once (the least recently used goes first): a few previews looked at, not an archive.
pub const MRPACK_KEPT: usize = 4;
/// A kept `.mrpack` not used for this long is removed: an install comes minutes after its preview, not weeks.
pub const MRPACK_MAX_AGE: Duration = Duration::from_secs(14 * 24 * 3600);

/// The time as Unix seconds (a fake one in tests).
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The system's clock.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    })
}

/// Whether something read at `then` is older than `ttl` at `now` (a time in the future counts as fresh).
pub fn stale(then: u64, now: u64, ttl: Duration) -> bool {
    now.saturating_sub(then) >= ttl.as_secs()
}

/// Modrinth modpack `project`'s icon as a game keeps it, read at `now`: `None` when the project has no icon (or is
/// gone). The bytes come only from Modrinth's file host, capped (`Modrinth::icon`), and are decoded with tight limits
/// (`instances::logo_from_bytes`); only our own redrawn PNG is ever stored.
pub async fn fetch_icon(
    api: &Modrinth,
    project: &str,
    now: u64,
) -> Result<Option<ModrinthIcon>, String> {
    fetch_icon_why(api, project, now).await.map_err(|e| e.text)
}

/// Why an icon could not be had.
struct IconError {
    text: String,
    /// Asking again will not help soon: a picture we do not read (GIF, SVG, …), an icon off Modrinth's file host or
    /// over the cap, a refusal (4xx). A network failure (no connection, a timeout, 5xx, 429) is not lasting.
    lasting: bool,
}

impl From<pgl_core::Error> for IconError {
    fn from(e: pgl_core::Error) -> Self {
        let lasting = matches!(e.kind(), pgl_core::ErrorKind::BadServerData);
        Self {
            text: e.to_string(),
            lasting,
        }
    }
}

/// [`fetch_icon`], telling a lasting failure from a passing one.
async fn fetch_icon_why(
    api: &Modrinth,
    project: &str,
    now: u64,
) -> Result<Option<ModrinthIcon>, IconError> {
    let Some(p) = api.project(project).await? else {
        return Ok(None);
    };
    let Some(url) = p.icon_url.filter(|u| !u.is_empty()) else {
        return Ok(None);
    };
    let bytes = api.icon(&url).await?;
    let img = instances::logo_from_bytes(&bytes).map_err(|text| IconError {
        text,
        lasting: true,
    })?;
    Ok(Some(ModrinthIcon {
        meta: ModrinthIconMeta {
            project: p.id,
            url,
            digest: hex::encode(sha2::Sha256::digest(&bytes)),
            checked: now,
        },
        pixels: IconPixels(Arc::new(img.into_raw())),
    }))
}

/// What [`refresh_icon`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconRefresh {
    /// No Modrinth icon kept in that game.
    NotKept,
    /// Checked less than [`ICON_RECHECK`] ago: nothing asked.
    Fresh,
    /// Asked; the same picture (its check time moved on), or the project has no icon any more (the copy stays).
    Unchanged,
    /// A new picture replaced the kept copy; `worn`: the game shows it now.
    Replaced { worn: bool },
    /// Not reachable or not a picture: the kept copy stays, asked again next time.
    Kept(String),
}

/// Compares game folder `dir`'s kept Modrinth icon with its project's once it is older than [`ICON_RECHECK`]: a
/// changed picture (told by the bytes' digest) replaces the kept copy; a pick of the player's own still wins. Any
/// error keeps the copy as it is.
///
/// `origin`: the Modrinth modpack the game was installed from (`mrpack::Installed::project_id`). A game installed
/// before the icons were kept (any launcher before) has an origin but nothing kept: its icon is fetched
/// once now (local copies get refreshed); a project with no icon is stamped (a record with no address), so it
/// is asked again only after [`ICON_RECHECK`]; an error keeps nothing and is asked again at the next run.
pub async fn refresh_icon(
    api: &Modrinth,
    dir: &Path,
    origin: Option<&str>,
    now: u64,
) -> IconRefresh {
    let Some(meta) = instances::read_modrinth_meta(dir) else {
        return match origin {
            Some(project) => backfill_icon(api, dir, project, now).await,
            None => IconRefresh::NotKept,
        };
    };
    // Another source's picture (ATLauncher's, made with the game): kept as it is, never asked of Modrinth.
    if super::packsrc::split(&meta.project).0 != super::addgame::PackSource::Modrinth {
        return IconRefresh::Fresh;
    }
    let have = instances::read_modrinth_icon(dir);
    // A stamp of „no icon on Modrinth” is as fresh as a kept copy.
    if (have.is_some() || meta.url.is_empty()) && !stale(meta.checked, now, ICON_RECHECK) {
        return IconRefresh::Fresh;
    }
    match fetch_icon(api, &meta.project, now).await {
        Ok(Some(icon)) if have.is_some() && icon.meta.digest == meta.digest => {
            let _ = instances::write_modrinth_meta(
                dir,
                &ModrinthIconMeta {
                    checked: now,
                    ..meta
                },
            );
            IconRefresh::Unchanged
        }
        Ok(Some(icon)) => match instances::write_modrinth_icon(dir, &icon) {
            Ok(()) => IconRefresh::Replaced {
                worn: instances::read_modrinth_icon(dir).is_some_and(|(_, worn)| worn),
            },
            Err(why) => IconRefresh::Kept(why),
        },
        Ok(None) => {
            let _ = instances::write_modrinth_meta(
                dir,
                &ModrinthIconMeta {
                    checked: now,
                    ..meta
                },
            );
            IconRefresh::Unchanged
        }
        Err(why) => IconRefresh::Kept(why),
    }
}

/// The first copy of the icon of Modrinth modpack `project` for a game installed before icons were kept
/// ([`refresh_icon`]). No icon, or one we cannot keep (a GIF, another host, too big), is stamped so it is not
/// downloaded at every start; a network failure stamps nothing.
async fn backfill_icon(api: &Modrinth, dir: &Path, project: &str, now: u64) -> IconRefresh {
    let stamp = || {
        let stamp = ModrinthIconMeta {
            project: project.to_string(),
            url: String::new(),
            digest: String::new(),
            checked: now,
        };
        instances::write_modrinth_meta(dir, &stamp)
    };
    match fetch_icon_why(api, project, now).await {
        Ok(Some(icon)) => match instances::write_modrinth_icon(dir, &icon) {
            Ok(()) => IconRefresh::Replaced {
                worn: instances::read_modrinth_icon(dir).is_some_and(|(_, worn)| worn),
            },
            Err(why) => IconRefresh::Kept(why),
        },
        Ok(None) => match stamp() {
            Ok(()) => IconRefresh::Unchanged,
            Err(why) => IconRefresh::Kept(why),
        },
        Err(e) => {
            if e.lasting {
                let _ = stamp();
            }
            IconRefresh::Kept(e.text)
        }
    }
}

/// The `.mrpack` files kept between a modpack's preview and its install: one file per published
/// hash, `<project>-<sha512>.mrpack` in `cache/modpacks/` of the data folder. The download itself
/// (`mrpack::fetch` → `Downloader::fetch`) checks a file already there against the version's published sha512 and
/// downloads it again when it differs; a download that does not match fails the step.
#[derive(Debug, Clone)]
pub struct MrpackCache {
    dir: PathBuf,
}

impl MrpackCache {
    pub fn new(data_root: &Path) -> Self {
        Self {
            dir: data_root.join("cache").join("modpacks"),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where version `version` of `project` is kept, given its published sha512: `None` when either is not what
    /// Modrinth hands out (an id of letters and digits, 128 hex digits), so nothing from the API names a path.
    pub fn path(&self, project: &str, sha512: &str) -> Option<PathBuf> {
        let id_ok = !project.is_empty()
            && project.len() <= 64
            && project.bytes().all(|b| b.is_ascii_alphanumeric());
        let sha_ok = sha512.len() == 128 && sha512.bytes().all(|b| b.is_ascii_hexdigit());
        (id_ok && sha_ok).then(|| {
            self.dir
                .join(format!("{project}-{}.mrpack", sha512.to_ascii_lowercase()))
        })
    }

    /// After `keep` was fetched or used at `now`: it counts as just used, the project's other files go (a newer
    /// version replaced them), then whatever is past [`MRPACK_MAX_AGE`] or beyond [`MRPACK_KEPT`] (least recently used
    /// first).
    pub fn used(&self, keep: &Path, now: u64) {
        let _ = std::fs::File::options()
            .append(true)
            .open(keep)
            .and_then(|f| f.set_modified(to_time(now)));
        let project = file_project(keep);
        let mut rest: Vec<(u64, PathBuf)> = Vec::new();
        for p in self.files() {
            if p == keep {
                continue;
            }
            if project.is_some() && file_project(&p) == project {
                let _ = std::fs::remove_file(&p);
                continue;
            }
            rest.push((modified(&p), p));
        }
        rest.sort_by_key(|r| std::cmp::Reverse(r.0));
        for (i, (when, p)) in rest.into_iter().enumerate() {
            if i + 1 >= MRPACK_KEPT || stale(when, now, MRPACK_MAX_AGE) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }

    /// Every kept file of `project` removed (its game was deleted, or it was installed).
    pub fn forget(&self, project: &str) {
        for p in self.files() {
            if file_project(&p).as_deref() == Some(project) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }

    /// The kept `.mrpack` files (a half-written `.part` is the downloader's own and left to it).
    pub fn files(&self) -> Vec<PathBuf> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        dir.flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "mrpack"))
            .collect()
    }
}

/// Version `version`'s `.mrpack` through `cache` at `now`: the kept file when it still matches the version's
/// published sha512 (no request), else downloaded again (a download that does not match fails). Versions whose
/// published hash is not a sha512 Modrinth hands out are downloaded beside the cache and never kept.
pub async fn fetch_mrpack(
    api: &Modrinth,
    cache: &MrpackCache,
    version: &pgl_core::modrinth::Version,
    now: u64,
) -> Result<PathBuf, String> {
    let at = pgl_core::modrinth::mrpack::pack_file(version)
        .and_then(|f| cache.path(&version.project_id, &f.hashes.sha512))
        .unwrap_or_else(|| {
            cache
                .dir()
                .join(format!(".pgl-modpack-{}.tmp", std::process::id()))
        });
    pgl_core::modrinth::mrpack::fetch(api, version, &at)
        .await
        .map_err(|e| e.to_string())?;
    cache.used(&at, now);
    Ok(at)
}

/// What a modpack's `.mrpack` puts in a game's folders of kind mods, shader packs and resource packs, as a ready pack's
/// items (the lists before the install): the index's files a client install takes (the same filter
/// as `mrpack::install`), then the overrides. Names from Modrinth (its projects, found by the files' sha512 in one
/// call each) where it answers, else the file's name; an item's id is its Modrinth project, else its path.
pub async fn pack_contents(api: &Modrinth, file: &Path) -> Result<Vec<super::PackItem>, String> {
    let pack = pgl_core::modrinth::mrpack::open(file).map_err(|e| e.to_string())?;
    let mut found: Vec<(String, Option<String>)> = (pack.client_files())
        .map(|f| (f.path.clone(), f.sha512().map(str::to_string)))
        .collect();
    found.extend(pack.override_files().map(|p| (p, None)));
    found.retain(|(p, _)| kind_of(p).is_some());
    // Names: best effort, offline the file names.
    let hashes: Vec<String> = found.iter().filter_map(|(_, h)| h.clone()).collect();
    let by_hash = api.versions_for_hashes(&hashes).await.unwrap_or_default();
    let mut ids: Vec<String> = by_hash.values().map(|v| v.project_id.clone()).collect();
    ids.sort();
    ids.dedup();
    let titles: std::collections::HashMap<String, String> = (api.projects(&ids).await)
        .unwrap_or_default()
        .into_iter()
        .map(|p| (p.id, p.title))
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (path, hash) in found {
        let Some(kind) = kind_of(&path) else {
            continue;
        };
        let project = (hash.as_ref())
            .and_then(|h| by_hash.get(h))
            .map(|v| v.project_id.clone());
        let id = project.clone().unwrap_or_else(|| path.clone());
        if !seen.insert(id.clone()) {
            continue;
        }
        let file_name = path.rsplit('/').next().unwrap_or(&path).to_string();
        let name = (project.as_ref())
            .and_then(|p| titles.get(p).cloned())
            .unwrap_or_else(|| file_name.trim_end_matches(".jar").to_string());
        out.push(super::PackItem {
            id,
            name,
            kind,
            pins: Default::default(),
            beta: false,
            active: None,
            options: Default::default(),
            shader_options: Default::default(),
            settings: Vec::new(),
            remove: Vec::new(),
        });
    }
    Ok(out)
}

/// The kind of what a pack writes at `path` in the game folder (`None`: anything else, a config or an option file).
fn kind_of(path: &str) -> Option<super::ContentKind> {
    let (dir, rest) = path.split_once('/')?;
    if rest.is_empty() || rest.contains('/') {
        return None;
    }
    match dir {
        "mods" if rest.ends_with(".jar") => Some(super::ContentKind::Mod),
        // A pack's zip (a shader's settings `.txt` beside it is no pack of its own).
        "shaderpacks" if rest.ends_with(".zip") => Some(super::ContentKind::Shader),
        "resourcepacks" if rest.ends_with(".zip") => Some(super::ContentKind::ResourcePack),
        _ => None,
    }
}

/// The project a kept file is of (its name up to the first `-`).
fn file_project(p: &Path) -> Option<String> {
    let stem = p.file_stem()?.to_str()?;
    stem.split_once('-').map(|(id, _)| id.to_string())
}

fn modified(p: &Path) -> u64 {
    (std::fs::metadata(p).and_then(|m| m.modified()))
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

fn to_time(secs: u64) -> std::time::SystemTime {
    std::time::UNIX_EPOCH + Duration::from_secs(secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::instances::{ICON_FILE, read_icon, read_modrinth_icon, read_modrinth_meta};
    use crate::library::{ContentKind, PackIcon};
    use pgl_core::{ClientOpts, Endpoints};
    use serde_json::json;
    use std::io::Write;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn api(server: &MockServer) -> Modrinth {
        Modrinth::new(
            &Endpoints::all(&server.uri()),
            ClientOpts { allow_http: true },
        )
        .unwrap()
        .with_rate_max_wait(Duration::from_secs(1))
        .with_retry_base(Duration::from_millis(1))
    }

    fn png(rgb: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbaImage::from_pixel(64, 64, image::Rgba([rgb[0], rgb[1], rgb[2], 255]))
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn pixels(bytes: &[u8]) -> IconPixels {
        IconPixels(Arc::new(
            instances::logo_from_bytes(bytes).unwrap().into_raw(),
        ))
    }

    /// Project `id` with its icon at `file` on the mock's file host.
    async fn serve_icon(server: &MockServer, id: &str, file: &str, bytes: Vec<u8>) {
        let icon = format!("{}/files/{file}", server.uri());
        Mock::given(method("GET"))
            .and(path(format!("/project/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": id, "slug": id, "title": id, "project_type": "modpack", "icon_url": icon
            })))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/files/{file}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(server)
            .await;
    }

    async fn requests(server: &MockServer) -> usize {
        server.received_requests().await.unwrap_or_default().len()
    }

    /// An ATLauncher pack's picture kept as the game's icon is never asked of Modrinth, however old.
    #[tokio::test]
    async fn another_sources_kept_picture_is_never_asked_of_modrinth() {
        let server = MockServer::start().await;
        let api = api(&server);
        let dir = tempfile::tempdir().unwrap();
        let a = png([200, 10, 10]);
        let mut icon = fetch_icon(&api, "pack1", 1).await;
        assert!(icon.is_err() || icon == Ok(None));
        serve_icon(&server, "pack1", "a.png", a).await;
        icon = fetch_icon(&api, "pack1", 1).await;
        let mut icon = icon.unwrap().unwrap();
        icon.meta.project = "atl:Tiny".into();
        instances::write_modrinth_icon(dir.path(), &icon).unwrap();
        server.reset().await;
        assert_eq!(
            refresh_icon(&api, dir.path(), None, 1 + 10 * ICON_RECHECK.as_secs()).await,
            IconRefresh::Fresh
        );
        assert_eq!(requests(&server).await, 0);
    }

    /// The rule for a game's Modrinth icon, on a fake clock: fresh → nothing asked; stale →
    /// asked, the same picture only moves its check time; a changed picture replaces the kept copy and shows on a game
    /// that wears it; on a game with a pick of the player's own the copy is replaced and the pick still shows; a
    /// network error keeps the copy (and asks again next time).
    #[tokio::test]
    async fn a_kept_modrinth_icon_is_refreshed_when_stale_and_only_shown_where_worn() {
        let server = MockServer::start().await;
        let api = api(&server);
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        let a = png([200, 10, 10]);
        let t0 = 1_000_000;
        let first = fetch_icon(&api, "pack1", t0).await;
        assert!(first.is_err() || first == Ok(None), "no project served yet");
        serve_icon(&server, "pack1", "a.png", a.clone()).await;
        let icon = fetch_icon(&api, "pack1", t0).await.unwrap().unwrap();
        assert_eq!(icon.pixels, pixels(&a));
        assert_eq!(icon.meta.checked, t0);
        instances::write_modrinth_icon(game, &icon).unwrap();
        server.reset().await;
        serve_icon(&server, "pack1", "a.png", a.clone()).await;

        // Fresh: no request.
        let week = ICON_RECHECK.as_secs();
        assert_eq!(
            refresh_icon(&api, game, None, t0 + week - 1).await,
            IconRefresh::Fresh
        );
        assert_eq!(requests(&server).await, 0);
        // Stale, the same picture: asked, only the check time moves.
        let t1 = t0 + week;
        assert_eq!(
            refresh_icon(&api, game, None, t1).await,
            IconRefresh::Unchanged
        );
        assert_eq!(requests(&server).await, 2);
        assert_eq!(read_modrinth_meta(game).unwrap().checked, t1);
        assert_eq!(
            refresh_icon(&api, game, None, t1 + 60).await,
            IconRefresh::Fresh
        );
        assert_eq!(requests(&server).await, 2);

        // A changed picture at the same address (told by its bytes): replaced, and worn, so it shows.
        server.reset().await;
        let b = png([10, 200, 10]);
        serve_icon(&server, "pack1", "a.png", b.clone()).await;
        let t2 = t1 + week;
        assert_eq!(
            refresh_icon(&api, game, None, t2).await,
            IconRefresh::Replaced { worn: true }
        );
        assert_eq!(read_icon(game), PackIcon::Custom(pixels(&b)));

        // The player picked a colour: a new picture replaces the kept copy, his pick still shows.
        std::fs::write(game.join(ICON_FILE), "colour:teal").unwrap();
        server.reset().await;
        let c = png([10, 10, 200]);
        serve_icon(&server, "pack1", "c.png", c.clone()).await;
        let t3 = t2 + week;
        assert_eq!(
            refresh_icon(&api, game, None, t3).await,
            IconRefresh::Replaced { worn: false }
        );
        assert_eq!(read_icon(game), PackIcon::Colour("teal"));
        assert_eq!(read_modrinth_icon(game), Some((pixels(&c), false)));

        // Not reachable (the icon's host fails): the copy stays, its check time too (asked again next time).
        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/project/pack1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "pack1", "slug": "pack1", "title": "pack1", "project_type": "modpack",
                "icon_url": format!("{}/files/gone.png", server.uri())
            })))
            .mount(&server)
            .await;
        let t4 = t3 + week;
        assert!(matches!(
            refresh_icon(&api, game, None, t4).await,
            IconRefresh::Kept(_)
        ));
        assert_eq!(read_modrinth_icon(game), Some((pixels(&c), false)));
        assert_eq!(read_modrinth_meta(game).unwrap().checked, t3);
        // The project lost its icon: the last good copy stays.
        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/project/pack1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "pack1", "slug": "pack1", "title": "pack1", "project_type": "modpack", "icon_url": null
            })))
            .mount(&server)
            .await;
        assert_eq!(
            refresh_icon(&api, game, None, t4).await,
            IconRefresh::Unchanged
        );
        assert_eq!(read_modrinth_icon(game), Some((pixels(&c), false)));
        // A game without a kept icon is not asked about.
        let other = tempfile::tempdir().unwrap();
        let before = requests(&server).await;
        assert_eq!(
            refresh_icon(&api, other.path(), None, t4).await,
            IconRefresh::NotKept
        );
        assert_eq!(requests(&server).await, before);
    }

    /// A game installed from a Modrinth modpack before the icons were kept (local copies get
    /// refreshed): its origin and nothing kept. The icon is fetched once and worn where the game has no pick of its
    /// own; a project with no icon, or one we cannot keep (a GIF), is stamped and not asked again until the recheck
    /// time; Modrinth failing keeps nothing, changes nothing and is asked again next run; a game with no origin is
    /// never asked.
    #[tokio::test]
    async fn a_game_installed_before_icons_were_kept_gets_its_packs_icon_once() {
        let server = MockServer::start().await;
        let api = api(&server);
        let week = ICON_RECHECK.as_secs();
        let t0 = 2_000_000;

        // Modrinth failing: nothing kept, nothing stamped, asked again next time.
        let games = tempfile::tempdir().unwrap();
        let game = games.path();
        Mock::given(method("GET"))
            .and(path("/project/old1"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        assert!(matches!(
            refresh_icon(&api, game, Some("old1"), t0).await,
            IconRefresh::Kept(_)
        ));
        assert!(read_modrinth_meta(game).is_none());
        assert_eq!(read_icon(game), PackIcon::Default);
        // Reachable: fetched once and worn (no pick of the player's own).
        server.reset().await;
        let a = png([200, 120, 10]);
        serve_icon(&server, "old1", "a.png", a.clone()).await;
        assert_eq!(
            refresh_icon(&api, game, Some("old1"), t0 + 1).await,
            IconRefresh::Replaced { worn: true }
        );
        assert_eq!(read_icon(game), PackIcon::Custom(pixels(&a)));
        assert_eq!(read_modrinth_meta(game).unwrap().project, "old1");
        let before = requests(&server).await;
        assert_eq!(
            refresh_icon(&api, game, Some("old1"), t0 + 2).await,
            IconRefresh::Fresh
        );
        assert_eq!(requests(&server).await, before);

        // A game with a colour picked: the icon is kept but not worn (his pick still shows).
        let picked = tempfile::tempdir().unwrap();
        std::fs::write(picked.path().join(ICON_FILE), "colour:indigo").unwrap();
        assert_eq!(
            refresh_icon(&api, picked.path(), Some("old1"), t0).await,
            IconRefresh::Replaced { worn: false }
        );
        assert_eq!(read_icon(picked.path()), PackIcon::Colour("indigo"));
        assert_eq!(read_modrinth_icon(picked.path()), Some((pixels(&a), false)));

        // A project with no icon: stamped, not asked again before the recheck time, then asked again.
        let bare = tempfile::tempdir().unwrap();
        Mock::given(method("GET"))
            .and(path("/project/bare1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "bare1", "slug": "bare1", "title": "bare1", "project_type": "modpack", "icon_url": null
            })))
            .mount(&server)
            .await;
        assert_eq!(
            refresh_icon(&api, bare.path(), Some("bare1"), t0).await,
            IconRefresh::Unchanged
        );
        let stamp = read_modrinth_meta(bare.path()).unwrap();
        assert_eq!((stamp.url.as_str(), stamp.checked), ("", t0));
        assert_eq!(read_icon(bare.path()), PackIcon::Default);
        let before = requests(&server).await;
        assert_eq!(
            refresh_icon(&api, bare.path(), Some("bare1"), t0 + week - 1).await,
            IconRefresh::Fresh
        );
        assert_eq!(requests(&server).await, before, "the stamp is fresh");
        // It got an icon meanwhile: the recheck takes it.
        server.reset().await;
        let b = png([30, 160, 90]);
        serve_icon(&server, "bare1", "b.png", b.clone()).await;
        assert_eq!(
            refresh_icon(&api, bare.path(), Some("bare1"), t0 + week).await,
            IconRefresh::Replaced { worn: true }
        );
        assert_eq!(read_icon(bare.path()), PackIcon::Custom(pixels(&b)));

        // An icon we do not read (a GIF): stamped, so the next start downloads nothing.
        let gif = tempfile::tempdir().unwrap();
        serve_icon(
            &server,
            "gif1",
            "g.gif",
            b"GIF89a\x01\x00\x01\x00\x00\x00\x00;".to_vec(),
        )
        .await;
        assert!(matches!(
            refresh_icon(&api, gif.path(), Some("gif1"), t0).await,
            IconRefresh::Kept(_)
        ));
        assert_eq!(read_modrinth_meta(gif.path()).unwrap().url, "");
        assert_eq!(read_icon(gif.path()), PackIcon::Default);
        let before = requests(&server).await;
        assert_eq!(
            refresh_icon(&api, gif.path(), Some("gif1"), t0 + 60).await,
            IconRefresh::Fresh
        );
        assert_eq!(requests(&server).await, before, "not downloaded again");

        // No origin (a game of the player's own): never asked.
        let own = tempfile::tempdir().unwrap();
        let before = requests(&server).await;
        assert_eq!(
            refresh_icon(&api, own.path(), None, t0).await,
            IconRefresh::NotKept
        );
        assert_eq!(requests(&server).await, before);
    }

    fn sha512(b: &[u8]) -> String {
        hex::encode(sha2::Sha512::digest(b))
    }

    /// A `.mrpack`: a mod and a resource pack to download, a server-only mod (not for a client), and overrides (a mod
    /// of its own, a config file).
    fn mrpack(base: &str) -> Vec<u8> {
        let file = |p: &str, env: serde_json::Value| {
            json!({
                "path": p,
                "hashes": {"sha1": "0".repeat(40), "sha512": sha512(p.as_bytes())},
                "downloads": [format!("{base}/files/{}", p.replace('/', "_"))],
                "fileSize": p.len(),
                "env": env,
            })
        };
        let index = json!({
            "formatVersion": 1,
            "game": "minecraft",
            "versionId": "1.0",
            "name": "Test Pack",
            "files": [
                file("mods/sodium.jar", serde_json::Value::Null),
                file("resourcepacks/fresh.zip", serde_json::Value::Null),
                file("mods/server-only.jar", json!({"client": "unsupported", "server": "required"})),
            ],
            "dependencies": {"minecraft": "26.3"},
        });
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in [
            ("modrinth.index.json", index.to_string().into_bytes()),
            ("overrides/mods/own-tweaks.jar", b"jar".to_vec()),
            ("overrides/config/own.toml", b"a = 1".to_vec()),
            (
                "overrides/shaderpacks/Complementary.zip.txt",
                b"x=1".to_vec(),
            ),
        ] {
            zip.start_file(name, opts).unwrap();
            zip.write_all(&body).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn version(base: &str, id: &str, project: &str, body: &[u8]) -> pgl_core::modrinth::Version {
        serde_json::from_value(json!({
            "id": id,
            "project_id": project,
            "name": id,
            "version_number": "1.0",
            "version_type": "release",
            "date_published": "2026-12-01T00:00:00Z",
            "game_versions": ["26.3"],
            "loaders": ["fabric"],
            "files": [{
                "hashes": {"sha512": sha512(body), "sha1": "0".repeat(40)},
                "url": format!("{base}/files/{id}.mrpack"),
                "filename": format!("{id}.mrpack"),
                "primary": true,
                "size": body.len(),
            }],
        }))
        .unwrap()
    }

    async fn pack_downloads(server: &MockServer) -> usize {
        (server.received_requests().await.unwrap_or_default().iter())
            .filter(|r| r.url.path().ends_with(".mrpack"))
            .count()
    }

    /// The rule for a modpack's `.mrpack`: read once for the preview and kept, the install reuses
    /// it (no second download) while it matches the published sha512; a kept file that no longer matches is downloaded
    /// again; a download that does not match the published hash fails and keeps nothing; the preview lists what a
    /// client install takes (names from Modrinth where it answers, file names where not).
    #[tokio::test]
    async fn a_modpacks_file_is_downloaded_once_for_its_preview_and_install() {
        let server = MockServer::start().await;
        let api = api(&server);
        let data = tempfile::tempdir().unwrap();
        let cache = MrpackCache::new(data.path());
        let body = mrpack(&server.uri());
        let v = version(&server.uri(), "v1", "Pack1234", &body);
        Mock::given(method("GET"))
            .and(path("/files/v1.mrpack"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
            .mount(&server)
            .await;
        let now = 2_000_000;
        // The preview: downloaded and kept.
        let file = fetch_mrpack(&api, &cache, &v, now).await.unwrap();
        assert_eq!(pack_downloads(&server).await, 1);
        assert_eq!(file.parent(), Some(cache.dir()));
        // Names offline (Modrinth knows none of the hashes here): the files' names.
        let items = pack_contents(&api, &file).await.unwrap();
        let listed: Vec<(&str, ContentKind)> =
            items.iter().map(|i| (i.name.as_str(), i.kind)).collect();
        assert_eq!(
            listed,
            [
                ("sodium", ContentKind::Mod),
                ("fresh.zip", ContentKind::ResourcePack),
                ("own-tweaks", ContentKind::Mod),
            ],
            "the server-only mod, the config file and a shader's settings are not listed"
        );
        // Names from Modrinth where it answers.
        let sodium = sha512(b"mods/sodium.jar");
        Mock::given(method("POST"))
            .and(path("/version_files"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                sodium.clone(): {
                    "id": "s1", "project_id": "AANobbMI", "name": "s1", "version_number": "0.6",
                    "version_type": "release", "date_published": "2026-12-01T00:00:00Z",
                    "game_versions": ["26.3"], "loaders": ["fabric"], "files": [],
                }
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/projects"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": "AANobbMI", "slug": "sodium", "title": "Sodium", "project_type": "mod"}
            ])))
            .mount(&server)
            .await;
        let items = pack_contents(&api, &file).await.unwrap();
        assert_eq!(
            (items[0].id.as_str(), items[0].name.as_str()),
            ("AANobbMI", "Sodium")
        );
        // The install: the same file, no second download.
        assert_eq!(
            fetch_mrpack(&api, &cache, &v, now + 60).await.unwrap(),
            file
        );
        assert_eq!(pack_downloads(&server).await, 1);
        // A kept file that no longer matches its published hash is downloaded again.
        std::fs::write(&file, b"changed").unwrap();
        assert_eq!(
            fetch_mrpack(&api, &cache, &v, now + 120).await.unwrap(),
            file
        );
        assert_eq!(pack_downloads(&server).await, 2);
        assert_eq!(std::fs::read(&file).unwrap(), body);
        // A version whose published hash does not match what is served: the step fails, nothing is kept for it.
        let mut bad = version(&server.uri(), "v2", "Pack1234", b"something else");
        bad.files[0].size = body.len() as u64;
        Mock::given(method("GET"))
            .and(path("/files/v2.mrpack"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
            .mount(&server)
            .await;
        assert!(fetch_mrpack(&api, &cache, &bad, now + 180).await.is_err());
        let kept_bad = cache.path("Pack1234", &bad.files[0].hashes.sha512).unwrap();
        assert!(!kept_bad.exists());
        assert!(file.exists(), "the good one stays");
    }

    /// The cache stays small: a project's newer file drops its older one, at most `MRPACK_KEPT` files (least recently
    /// used out first), nothing past `MRPACK_MAX_AGE`, a project's files go with its game; paths come only from ids and
    /// hashes Modrinth hands out.
    #[test]
    fn the_modpack_cache_is_bounded_and_cleaned() {
        let data = tempfile::tempdir().unwrap();
        let cache = MrpackCache::new(data.path());
        std::fs::create_dir_all(cache.dir()).unwrap();
        let sha = |c: char| c.to_string().repeat(128);
        assert!(cache.path("../x", &sha('a')).is_none());
        assert!(cache.path("abc", "zz").is_none());
        assert!(cache.path("", &sha('a')).is_none());
        let now = 10_000_000;
        let put = |project: &str, c: char, at: u64| {
            let p = cache.path(project, &sha(c)).unwrap();
            std::fs::write(&p, b"x").unwrap();
            std::fs::File::options()
                .append(true)
                .open(&p)
                .unwrap()
                .set_modified(to_time(at))
                .unwrap();
            p
        };
        let old = put("Old", 'a', now - MRPACK_MAX_AGE.as_secs() - 1);
        let p1 = put("P1", 'b', now - 50);
        let p2 = put("P2", 'c', now - 40);
        let p3 = put("P3", 'd', now - 30);
        let p4 = put("P4", 'e', now - 20);
        let p5 = put("P5", '1', now - 10);
        let p1_newer = put("P1", 'f', now);
        cache.used(&p1_newer, now);
        assert!(!old.exists(), "past its age");
        assert!(!p1.exists(), "replaced by its newer version");
        assert!(!p2.exists(), "least recently used, over the bound");
        assert!(p3.exists() && p4.exists() && p5.exists() && p1_newer.exists());
        assert_eq!(cache.files().len(), MRPACK_KEPT);
        cache.forget("P3");
        assert!(!p3.exists() && p4.exists());
        assert!(stale(0, ICON_RECHECK.as_secs(), ICON_RECHECK));
        assert!(
            !stale(10, 5, VERSIONS_TTL),
            "a time in the future counts as fresh"
        );
    }

    /// The real service on a fake clock: a modpack's version list is read once per
    /// `VERSIONS_TTL` (a page, its preview and the install share it), read again after it, and kept when Modrinth then
    /// fails; the install after the preview takes the kept `.mrpack` – one download for both – and a pack installed is
    /// not kept any more.
    #[test]
    fn the_install_after_a_preview_downloads_nothing_again() {
        use crate::library::addgame::{GameSource, RealGames};
        use crate::library::instances::{GameDirs, GameInstances};
        use crate::library::{LangCell, Outcome, fake::FakeVersions};
        use std::sync::atomic::{AtomicU64, Ordering};
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(MockServer::start());
        let base = server.uri();
        let data = tempfile::tempdir().unwrap();
        let layout = pgl_core::Layout::new(data.path());
        let lang = Arc::new(LangCell::default());
        let store = Arc::new(GameInstances::new(
            GameDirs::core(layout.clone()),
            lang.clone(),
        ));
        let api = Modrinth::new(&Endpoints::all(&base), ClientOpts { allow_http: true })
            .unwrap()
            .with_rate_max_wait(Duration::from_secs(1))
            .with_retry_base(Duration::from_millis(1));
        let now = Arc::new(AtomicU64::new(5_000_000));
        let clock = now.clone();
        let games = RealGames::with_api(
            GameDirs::core(layout.clone()),
            store.clone(),
            Arc::new(FakeVersions::default()),
            lang,
            None,
            api,
        )
        .unwrap()
        .with_clock(Arc::new(move || clock.load(Ordering::SeqCst)));
        let body = mrpack(&base);
        let v = version(&base, "v1", "Pack1234", &body);
        let list = serde_json::json!([{
            "id": v.id, "project_id": v.project_id, "name": v.name, "version_number": "1.0",
            "version_type": "release", "date_published": "2026-12-01T00:00:00Z",
            "game_versions": ["26.3"], "loaders": ["fabric"],
            "files": [{
                "hashes": {"sha512": sha512(&body), "sha1": "0".repeat(40)},
                "url": format!("{base}/files/v1.mrpack"), "filename": "v1.mrpack", "primary": true,
                "size": body.len(),
            }],
        }]);
        rt.block_on(async {
            Mock::given(method("GET"))
                .and(path("/project/Pack1234/version"))
                .respond_with(ResponseTemplate::new(200).set_body_json(list))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/files/v1.mrpack"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
                .mount(&server)
                .await;
            for p in ["mods/sodium.jar", "resourcepacks/fresh.zip"] {
                Mock::given(method("GET"))
                    .and(path(format!("/files/{}", p.replace('/', "_"))))
                    .respond_with(ResponseTemplate::new(200).set_body_bytes(p.as_bytes().to_vec()))
                    .mount(&server)
                    .await;
            }
        });
        let count = |what: &str| {
            let reqs = rt.block_on(server.received_requests()).unwrap_or_default();
            reqs.iter().filter(|r| r.url.path().ends_with(what)).count()
        };
        // The preview: the list and the file read once.
        let items = games.contents("Pack1234", "v1").unwrap();
        assert_eq!(items.len(), 3, "{items:?}");
        assert_eq!((count("/version"), count(".mrpack")), (1, 1));
        // Within the list's time: nothing read again; the install takes the kept file.
        now.fetch_add(VERSIONS_TTL.as_secs() - 1, Ordering::SeqCst);
        let (id, outcome) = games.install("Pack1234", "v1", &|_| {});
        assert_eq!(
            (count("/version"), count(".mrpack")),
            (1, 1),
            "nothing downloaded twice"
        );
        assert!(!matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
        let id = id.expect("the game is made");
        let game = GameDirs::core(layout.clone()).game(&id).unwrap();
        assert_eq!(
            std::fs::read(game.join("mods/sodium.jar")).unwrap(),
            b"mods/sodium.jar"
        );
        assert!(
            MrpackCache::new(layout.root()).files().is_empty(),
            "installed: not kept"
        );
        // After the list's time it is read again; Modrinth failing then keeps the last good list.
        now.fetch_add(VERSIONS_TTL.as_secs(), Ordering::SeqCst);
        assert!(games.contents("Pack1234", "v1").is_ok());
        assert_eq!((count("/version"), count(".mrpack")), (2, 2));
        rt.block_on(server.reset());
        now.fetch_add(VERSIONS_TTL.as_secs(), Ordering::SeqCst);
        rt.block_on(
            Mock::given(method("GET"))
                .and(path("/project/Pack1234/version"))
                .respond_with(ResponseTemplate::new(500))
                .mount(&server),
        );
        assert!(
            games.contents("Pack1234", "v1").is_ok(),
            "the last good list, the kept file"
        );
        // A game installed from Modrinth before icons were kept (this install wore none: `Services` does that) gets
        // its pack's icon once, in the background refresh, and is listed with it; the next run asks nothing.
        use crate::library::instances::InstanceStore as _;
        let worn = |id: &str| {
            (store.instances().unwrap().into_iter())
                .find(|i| i.id == id)
                .unwrap()
                .icon
        };
        assert_eq!(worn(&id), PackIcon::Default);
        let blue = png([20, 40, 220]);
        rt.block_on(serve_icon(&server, "Pack1234", "icon.png", blue.clone()));
        assert!(games.refresh_icons(), "a game now shows a new picture");
        assert_eq!(worn(&id), PackIcon::Custom(pixels(&blue)));
        let asked = count("");
        assert!(!games.refresh_icons());
        assert_eq!(count(""), asked, "kept and fresh: nothing asked");
        // Removing its game drops what is kept for its pack.
        games.forget(&id);
        assert!(MrpackCache::new(layout.root()).files().is_empty());
    }
}
