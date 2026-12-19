//! The recommended packs' clips on screen.
//!
//! The shell owns one [`Clips`]. A card asks it for its picture ([`Clips::picture`]); after the frame is built the shell
//! calls [`Clips::after_render`], which starts, pauses or drops each clip's player and frees the GPU images no longer
//! shown, and [`Clips::tick`] on the window's frame clock takes the frame each player has due. GPUI keeps every image
//! in its sprite atlas until `drop_image` (no eviction), so every image this module hands out is dropped by it: the
//! frame before last when a newer one comes, everything of a clip when its card is gone.
//!
//! What a card shows, best first: the clip's current frame (motion allowed, decoding works); its first frame (until
//! the first frame is due, so the change to motion is invisible); the pack's still (reduced motion, the game running,
//! a clip that fails); nothing (today's text card: no clip for the pack, files missing).
//!
//! The files ship with the launcher: data files in a `media` folder beside the program (Linux
//! own install `<data>/bin/media`, the Windows install folder and portable zip, a package's
//! `/usr/share/playergency-launcher/media`, the Flatpak's `/app/share/playergency-launcher/media`); [`media_dir`]
//! finds them, `PGL_MEDIA_DIR` overrides it (the rig, tests). The launcher never downloads them for display: they come
//! with a release (the self-updater fetches the ones a new version adds).

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use gpui::RenderImage;
use pgl_video::{Frame, Player, PlayerOpts, Source, Status};

use crate::library::packs::{ClipFile, PackClip};

/// The card loop's size: the still is scaled to it (a 1600x900 still per card would hold 5.8 MB of GPU memory each).
const TILE: (u32, u32) = (640, 360);

/// The clips' folder beside the program (release artifacts).
pub const MEDIA_DIR: &str = "media";
/// Overrides where the clips are: the rig, tests, a developer's build with the files at hand.
pub const MEDIA_ENV: &str = "PGL_MEDIA_DIR";
/// The Flatpak's clips (`flatpak/com.playergency.Launcher.yml` installs them there).
pub const FLATPAK_MEDIA: &str = "/app/share/playergency-launcher/media";

/// Where the launcher's own clip files may be, best first: the override alone when set; in a Flatpak its `/app`
/// share; else `media` beside the program (Linux own install, Windows install folder, portable zip, a Linux archive)
/// and, for a program in a `bin` folder, `<prefix>/share/playergency-launcher/media` (a package's `/usr/bin` →
/// `/usr/share`).
pub fn media_candidates(
    override_dir: Option<&OsStr>,
    flatpak: bool,
    exe: Option<&Path>,
) -> Vec<PathBuf> {
    if let Some(dir) = override_dir.filter(|d| !d.is_empty()) {
        return vec![PathBuf::from(dir)];
    }
    if flatpak {
        return vec![PathBuf::from(FLATPAK_MEDIA)];
    }
    let Some(dir) = exe.and_then(Path::parent) else {
        return Vec::new();
    };
    let mut out = vec![dir.join(MEDIA_DIR)];
    if dir.file_name() == Some(OsStr::new("bin"))
        && let Some(prefix) = dir.parent()
    {
        out.push(
            prefix
                .join("share")
                .join("playergency-launcher")
                .join(MEDIA_DIR),
        );
    }
    out
}

/// The first of [`media_candidates`] that is a folder (else the first: its files are then missing and every card
/// keeps its still or text, never a broken picture); `None` when the program's path is unknown.
pub fn media_dir() -> Option<PathBuf> {
    let candidates = media_candidates(
        std::env::var_os(MEDIA_ENV).as_deref(),
        pgl_core::host::in_flatpak(),
        std::env::current_exe().ok().as_deref(),
    );
    (candidates.iter().find(|d| d.is_dir()).cloned()).or_else(|| candidates.into_iter().next())
}

/// Bumped when the media folder gained files while the launcher runs (the updater's self-completion placed what this
/// version ships): each [`Clips`] then looks again for the files it found missing.
static MEDIA_GENERATION: AtomicU64 = AtomicU64::new(0);

/// The media folder gained files: the cards that had none look again at their next frame.
pub fn media_changed() {
    MEDIA_GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// [`MEDIA_GENERATION`] (fixed in unit tests: another test's worker must not drop this test's items).
fn media_generation() -> u64 {
    if cfg!(test) {
        0
    } else {
        MEDIA_GENERATION.load(Ordering::SeqCst)
    }
}

/// A clip's files once checked, made by the preparing thread.
#[derive(Default)]
struct Prepared {
    still: Option<Frame>,
    first: Option<Frame>,
    tile: Option<Arc<[u8]>>,
}

struct Item {
    /// Filled by the preparing thread; taken by [`Clips::tick`].
    prepared: Arc<Mutex<Option<Prepared>>>,
    ready: bool,
    still: Option<Arc<RenderImage>>,
    first: Option<Arc<RenderImage>>,
    /// The card loop's checked bytes (played from memory: the bytes played are the bytes checked).
    tile: Option<Arc<[u8]>>,
    player: Option<Player>,
    current: Option<Arc<RenderImage>>,
    previous: Option<Arc<RenderImage>>,
    /// The playback failed this run: the still stays (logged once).
    failed: bool,
    /// The render generation it was last asked for in.
    shown: u64,
    /// The picture handed out last: a poster no longer handed out leaves the atlas (it is uploaded again if it comes
    /// back), so a playing clip holds only its two frames there.
    given: Option<Arc<RenderImage>>,
}

/// Every clip on screen, owned by the shell.
pub struct Clips {
    /// Where the clips' files are ([`media_dir`]); `None`: no clips at all (tests, shots, a demo).
    dir: Option<PathBuf>,
    /// Where failures are logged (the launcher's log; `None`: stderr).
    layout: Option<pgl_core::Layout>,
    lookup: fn(&str) -> Option<PackClip>,
    items: HashMap<String, Item>,
    /// Cards asked for that have no clip (looked up once: `media.toml` is parsed per lookup).
    no_clip: HashSet<String>,
    generation: u64,
    /// GPU images to drop at the next [`Clips::after_render`].
    retired: Vec<Arc<RenderImage>>,
    /// A frame-clock callback is pending.
    pub(crate) armed: bool,
    /// Motion is allowed in the frame being built ([`Clips::begin`]).
    motion: bool,
    /// The [`media_generation`] last seen.
    media_seen: u64,
    opts: PlayerOpts,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A BGRA frame as a GPUI image (the buffer is moved, not copied).
fn image(frame: Frame) -> Option<Arc<RenderImage>> {
    let rgba = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)?;
    Some(Arc::new(RenderImage::new(smallvec::smallvec![
        image::Frame::new(rgba)
    ])))
}

/// The shipped copy of `file` in `dir`, read into memory, when its size and sha256 match `media.toml`.
fn checked(dir: &Path, file: &ClipFile) -> Option<Arc<[u8]>> {
    // A content-addressed name from our own media.toml; never a path.
    if file.file.contains(['/', '\\']) || file.file.starts_with('.') {
        return None;
    }
    pgl_video::media::read_verified(&dir.join(&file.file), &file.sha256, file.bytes)
        .ok()
        .flatten()
        .map(Arc::from)
}

/// The still PNG scaled to the card loop's size, as BGRA.
fn still_frame(png: &[u8]) -> Option<Frame> {
    let picture = image::load_from_memory(png).ok()?.to_rgba8();
    let mut small = image::imageops::resize(
        &picture,
        TILE.0,
        TILE.1,
        image::imageops::FilterType::Triangle,
    );
    for px in small.pixels_mut() {
        px.0.swap(0, 2);
    }
    let (width, height) = small.dimensions();
    Some(Frame {
        seq: 0,
        width,
        height,
        bgra: small.into_raw(),
    })
}

/// A clip's failure, once, in the launcher's log (the diagnostics report carries it).
fn note(layout: Option<&pgl_core::Layout>, text: &str) {
    match layout {
        Some(l) => crate::diag::launcher_log_line(l, text),
        None => eprintln!("{text}"),
    }
}

/// Checks a clip's files and decodes its posters (off the UI thread: hashing 2 MB and decoding a PNG take tens of
/// milliseconds).
fn prepare(dir: &Path, clip: &PackClip, layout: Option<&pgl_core::Layout>) -> Prepared {
    let still = checked(dir, &clip.still).and_then(|p| still_frame(&p));
    let tile = checked(dir, &clip.tile);
    let first = tile.as_ref().and_then(|bytes| {
        pgl_video::first_frame(&Source::Bytes(bytes.clone()))
            .map_err(|e| {
                note(
                    layout,
                    &format!("pack clip {}: {e}; the still stays", clip.pack),
                )
            })
            .ok()
    });
    Prepared {
        still,
        // A clip whose first frame does not decode is not played at all.
        tile: tile.filter(|_| first.is_some()),
        first,
    }
}

impl Clips {
    /// Clips from the launcher's own [`media_dir`] (`layout` `None`: none at all), as `media.toml` lists them; failures
    /// go to the launcher's log.
    pub fn new(layout: Option<pgl_core::Layout>) -> Self {
        let mut clips = Self::with_lookup(
            layout.as_ref().and_then(|_| media_dir()),
            crate::library::packs::clip,
        );
        clips.layout = layout;
        clips
    }

    pub fn with_lookup(dir: Option<PathBuf>, lookup: fn(&str) -> Option<PackClip>) -> Self {
        Self {
            dir,
            layout: None,
            lookup,
            items: HashMap::new(),
            no_clip: HashSet::new(),
            generation: 0,
            retired: Vec::new(),
            armed: false,
            motion: false,
            media_seen: media_generation(),
            opts: PlayerOpts::TILE,
        }
    }

    /// Before a frame is built: whether clips may move in it (the window active, no reduced motion, no game running).
    pub fn begin(&mut self, motion: bool) {
        self.motion = motion;
        let seen = media_generation();
        if seen != self.media_seen {
            self.media_seen = seen;
            self.recheck_missing();
        }
    }

    /// Forgets the clips whose files were all missing (nothing of theirs is on screen or in the atlas), so the next
    /// frame checks their files again.
    fn recheck_missing(&mut self) {
        self.items.retain(|_, i| {
            !(i.ready
                && i.still.is_none()
                && i.first.is_none()
                && i.tile.is_none()
                && i.player.is_none()
                && i.given.is_none())
        });
    }

    /// The picture for pack `key`'s card now; `None` keeps today's text card. Marks the clip as shown in this
    /// render and, the first time, starts checking its files.
    pub fn picture(&mut self, key: &str) -> Option<Arc<RenderImage>> {
        let motion = self.motion;
        let generation = self.generation;
        if key.is_empty() || self.no_clip.contains(key) {
            return None;
        }
        if !self.items.contains_key(key) {
            let dir = self.dir.clone()?;
            let Some(clip) = (self.lookup)(key) else {
                self.no_clip.insert(key.to_string());
                return None;
            };
            let prepared: Arc<Mutex<Option<Prepared>>> = Arc::default();
            let out = prepared.clone();
            let layout = self.layout.clone();
            let spawned = std::thread::Builder::new()
                .name("pgl-clip-prepare".into())
                .spawn(move || *lock(&out) = Some(prepare(&dir, &clip, layout.as_ref())));
            if spawned.is_err() {
                *lock(&prepared) = Some(Prepared::default());
            }
            self.items.insert(
                key.to_string(),
                Item {
                    prepared,
                    ready: false,
                    still: None,
                    first: None,
                    tile: None,
                    player: None,
                    current: None,
                    previous: None,
                    failed: false,
                    shown: generation,
                    given: None,
                },
            );
        }
        let item = self.items.get_mut(key)?;
        item.shown = generation;
        let pic = if motion && !item.failed {
            (item.current.clone())
                .or_else(|| item.first.clone())
                .or_else(|| item.still.clone())
        } else {
            (item.still.clone()).or_else(|| item.first.clone())
        };
        if let Some(old) = item.given.take()
            && pic.as_ref() != Some(&old)
            && item.current.as_ref() != Some(&old)
            && item.previous.as_ref() != Some(&old)
        {
            // A poster replaced (the frames before the current one are retired by `tick`).
            self.retired.push(old);
        }
        item.given = pic.clone();
        pic
    }

    /// After a frame is built: plays the clips shown in it (when `motion`), pauses them otherwise, drops the players
    /// and images of clips not shown, and frees retired GPU images through `drop_image`. Returns whether the frame
    /// clock is needed ([`Clips::tick`]).
    pub fn after_render(
        &mut self,
        now: Instant,
        drop_image: &mut dyn FnMut(Arc<RenderImage>),
    ) -> bool {
        let motion = self.motion;
        let generation = self.generation;
        self.generation += 1;
        let mut needs_clock = false;
        let opts = self.opts;
        let retired = &mut self.retired;
        self.items.retain(|_, item| {
            if item.shown != generation {
                // Gone from the screen: everything of it goes (an image no longer drawn is safe to drop now), the
                // posters too; it starts over from its first frame when it comes back.
                retired.extend(
                    [
                        item.current.take(),
                        item.previous.take(),
                        item.first.take(),
                        item.still.take(),
                    ]
                    .into_iter()
                    .flatten(),
                );
                return false;
            }
            if !item.ready {
                needs_clock = true;
                return true;
            }
            match (&item.tile, motion && !item.failed) {
                (Some(tile), true) => {
                    let player = item
                        .player
                        .get_or_insert_with(|| Player::open(Source::Bytes(tile.clone()), opts));
                    player.set_playing(true, now);
                    needs_clock = true;
                }
                _ => {
                    if let Some(p) = item.player.as_mut() {
                        p.set_playing(false, now);
                    }
                }
            }
            true
        });
        for image in self.retired.drain(..) {
            drop_image(image);
        }
        needs_clock
    }

    /// On the frame clock: takes each player's due frame and the preparing threads' results. Returns whether anything
    /// on screen changed (the caller redraws).
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for (key, item) in &mut self.items {
            if !item.ready {
                let Some(p) = lock(&item.prepared).take() else {
                    continue;
                };
                item.ready = true;
                item.still = p.still.and_then(image);
                item.first = p.first.and_then(image);
                item.tile = p.tile;
                changed = true;
            }
            let Some(player) = item.player.as_mut() else {
                continue;
            };
            if let Status::Failed(why) = player.status() {
                note(
                    self.layout.as_ref(),
                    &format!("pack clip {key}: {why}; the still stays"),
                );
                item.failed = true;
                item.player = None;
                self.retired.extend(
                    [item.current.take(), item.previous.take()]
                        .into_iter()
                        .flatten(),
                );
                changed = true;
                continue;
            }
            if let Some(frame) = player.poll(now).and_then(image) {
                // Keep the frame on screen and the one before it (it may still be in the frame being presented);
                // the one before that goes.
                self.retired.extend(item.previous.take());
                item.previous = item.current.replace(frame);
                changed = true;
            }
        }
        changed
    }

    /// Whether any clip is still preparing or playing (the frame clock keeps running).
    pub fn busy(&self) -> bool {
        (self.items.values()).any(|i| !i.ready || i.player.as_ref().is_some_and(Player::playing))
    }

    /// Every GPU image this holds (tests: what the atlas may contain).
    #[cfg(test)]
    fn images(&self) -> Vec<Arc<RenderImage>> {
        (self.items.values())
            .flat_map(|i| [&i.current, &i.previous, &i.first, &i.still])
            .flatten()
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::packs::{ClipFile, PackClip};
    use sha2::Digest;
    use std::sync::OnceLock;
    use std::time::Duration;

    const INDEX12: &[u8] = include_bytes!("../../pgl-video/tests/fixtures/index12.webm");

    fn file(name: &str, bytes: &[u8]) -> ClipFile {
        ClipFile {
            file: name.into(),
            sha256: hex::encode(sha2::Sha256::digest(bytes)),
            bytes: bytes.len() as u64,
        }
    }

    fn still_png() -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(32, 18, image::Rgba([200, 10, 10, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    /// The test packs: `ok` has a good clip, `broken` a tile that is not AV1, `missing` files not in the folder,
    /// `tampered` a tile whose bytes differ from its sha256 (same size) and a still too, `garbled` a still that is not
    /// a PNG (its sha256 matches) and a good tile.
    fn lookup(key: &str) -> Option<PackClip> {
        static PNG: OnceLock<Vec<u8>> = OnceLock::new();
        let png = PNG.get_or_init(still_png);
        let clip = |tile: ClipFile| PackClip {
            pack: key.into(),
            minecraft: "26.3".into(),
            seed: "1".into(),
            still: file("still.png", png),
            hero: tile.clone(),
            tile,
        };
        match key {
            "ok" => Some(clip(file("tile.webm", INDEX12))),
            "broken" => Some(clip(file("broken.webm", b"not a clip"))),
            "missing" => Some(PackClip {
                still: file("absent.png", b"x"),
                ..clip(file("absent.webm", b"y"))
            }),
            "tampered" => Some(PackClip {
                still: ClipFile {
                    file: "tampered.png".into(),
                    ..file("", png)
                },
                ..clip(ClipFile {
                    file: "tampered.webm".into(),
                    ..file("", INDEX12)
                })
            }),
            "garbled" => Some(PackClip {
                still: file("garbled.png", b"PNG? no"),
                ..clip(file("tile.webm", INDEX12))
            }),
            _ => None,
        }
    }

    fn cache() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tile.webm"), INDEX12).unwrap();
        std::fs::write(dir.path().join("broken.webm"), b"not a clip").unwrap();
        std::fs::write(dir.path().join("still.png"), still_png()).unwrap();
        // One byte changed, the size kept: only the sha256 tells.
        let mut tile = INDEX12.to_vec();
        tile[INDEX12.len() / 2] ^= 0x40;
        std::fs::write(dir.path().join("tampered.webm"), tile).unwrap();
        let mut png = still_png();
        let last = png.len() - 1;
        png[last] ^= 0x01;
        std::fs::write(dir.path().join("tampered.png"), png).unwrap();
        std::fs::write(dir.path().join("garbled.png"), b"PNG? no").unwrap();
        dir
    }

    #[test]
    fn the_media_folder_per_layout() {
        let exe = |p: &str| Some(PathBuf::from(p));
        let at = |o: Option<&str>, flatpak: bool, e: Option<PathBuf>| {
            media_candidates(o.map(OsStr::new), flatpak, e.as_deref())
        };
        // Linux own install: <data>/bin/playergency-launcher.
        assert_eq!(
            at(
                None,
                false,
                exe("/home/p/.local/share/playergency-launcher/bin/playergency-launcher")
            ),
            [
                PathBuf::from("/home/p/.local/share/playergency-launcher/bin/media"),
                PathBuf::from(
                    "/home/p/.local/share/playergency-launcher/share/playergency-launcher/media"
                ),
            ]
        );
        // A package (AUR): /usr/bin → /usr/share.
        assert_eq!(
            at(None, false, exe("/usr/bin/playergency-launcher"))[1],
            PathBuf::from("/usr/share/playergency-launcher/media")
        );
        // A Linux archive unpacked anywhere: beside the program only.
        assert_eq!(
            at(None, false, exe("/opt/pgl/playergency-launcher")),
            [PathBuf::from("/opt/pgl/media")]
        );
        // Windows: the install folder (and the portable zip's folder).
        let win = Path::new("C:/Users/p/AppData/Local/Programs/Playergency Launcher");
        assert_eq!(
            at(None, false, Some(win.join("playergency-launcher.exe"))),
            [win.join("media")]
        );
        // Flatpak: /app/share, whatever the program's path.
        assert_eq!(
            at(None, true, exe("/app/bin/playergency-launcher")),
            [PathBuf::from(FLATPAK_MEDIA)]
        );
        // The override wins over everything; an empty one is no override.
        assert_eq!(
            at(Some("/rig/media"), true, exe("/usr/bin/x")),
            [PathBuf::from("/rig/media")]
        );
        assert_eq!(
            at(Some(""), false, exe("/opt/pgl/playergency-launcher")),
            [PathBuf::from("/opt/pgl/media")]
        );
        assert!(at(None, false, None).is_empty());
    }

    #[test]
    fn a_file_that_differs_from_its_sha256_is_never_used() {
        let dir = cache();
        let mut clips = Clips::with_lookup(Some(dir.path().into()), lookup);
        let mut dropped = Vec::new();
        let t0 = Instant::now();
        frame(&mut clips, &["tampered"], true, t0, &mut dropped);
        settle(&mut clips, &["tampered"], true, t0, &mut dropped);
        assert!(
            frame(&mut clips, &["tampered"], true, t0, &mut dropped)[0].is_none(),
            "neither the tile nor the still: today's text card"
        );
        assert!(clips.items["tampered"].player.is_none() && !clips.busy());
    }

    #[test]
    fn a_garbled_still_leaves_the_clip_playing_and_no_poster_without_motion() {
        let dir = cache();
        let mut clips = Clips::with_lookup(Some(dir.path().into()), lookup);
        let mut dropped = Vec::new();
        let t0 = Instant::now();
        frame(&mut clips, &["garbled"], true, t0, &mut dropped);
        settle(&mut clips, &["garbled"], true, t0, &mut dropped);
        assert!(clips.items["garbled"].still.is_none());
        let first = frame(&mut clips, &["garbled"], true, t0, &mut dropped)[0].clone();
        assert!(first.is_some(), "the clip's own first frame");
        // Without motion the first frame stands in for the still: never a broken picture.
        assert!(frame(&mut clips, &["garbled"], false, t0, &mut dropped)[0].is_some());
    }

    /// One frame of the shell: the cards ask, then after_render; the dropped images are collected.
    fn frame(
        clips: &mut Clips,
        keys: &[&str],
        motion: bool,
        now: Instant,
        dropped: &mut Vec<Arc<RenderImage>>,
    ) -> Vec<Option<Arc<RenderImage>>> {
        clips.begin(motion);
        let pics = keys.iter().map(|k| clips.picture(k)).collect();
        clips.after_render(now, &mut |i| dropped.push(i));
        pics
    }

    fn settle(
        clips: &mut Clips,
        keys: &[&str],
        motion: bool,
        now: Instant,
        dropped: &mut Vec<Arc<RenderImage>>,
    ) {
        let give_up = Instant::now() + Duration::from_secs(10);
        while clips.items.values().any(|i| !i.ready) {
            assert!(Instant::now() < give_up, "the files were never checked");
            std::thread::sleep(Duration::from_millis(2));
            clips.tick(now);
            frame(clips, keys, motion, now, dropped);
        }
    }

    #[test]
    fn without_a_cache_or_a_clip_the_card_stays_as_it_is() {
        let mut none = Clips::with_lookup(None, lookup);
        none.begin(true);
        assert!(none.picture("ok").is_none());
        let dir = cache();
        let mut clips = Clips::with_lookup(Some(dir.path().into()), lookup);
        clips.begin(true);
        assert!(clips.picture("no-such-pack").is_none());
        assert!(
            clips.picture("").is_none(),
            "a game of the player's own has no key"
        );
        assert!(clips.items.is_empty());
        assert!(clips.no_clip.contains("no-such-pack"), "looked up once");
        // Files not in the cache: never a broken or blank picture, the text card.
        let mut dropped = Vec::new();
        let now = Instant::now();
        frame(&mut clips, &["missing"], true, now, &mut dropped);
        settle(&mut clips, &["missing"], true, now, &mut dropped);
        assert!(frame(&mut clips, &["missing"], true, now, &mut dropped)[0].is_none());
        assert!(!clips.busy());
    }

    /// Files placed while the launcher runs (self-completion): the card that found none looks again and shows them;
    /// a clip already shown is left as it is.
    #[test]
    fn files_that_arrive_later_are_found_after_a_media_change() {
        static PNG: OnceLock<Vec<u8>> = OnceLock::new();
        fn late(key: &str) -> Option<PackClip> {
            let png = PNG.get_or_init(still_png);
            (key == "late" || key == "ok").then(|| PackClip {
                pack: key.into(),
                minecraft: "26.3".into(),
                seed: "1".into(),
                still: file("late.png", png),
                hero: file("tile.webm", INDEX12),
                tile: file("tile.webm", INDEX12),
            })
        }
        let dir = tempfile::tempdir().unwrap();
        let mut clips = Clips::with_lookup(Some(dir.path().into()), late);
        let mut dropped = Vec::new();
        let now = Instant::now();
        frame(&mut clips, &["late"], false, now, &mut dropped);
        settle(&mut clips, &["late"], false, now, &mut dropped);
        assert!(frame(&mut clips, &["late"], false, now, &mut dropped)[0].is_none());
        std::fs::write(dir.path().join("late.png"), still_png()).unwrap();
        std::fs::write(dir.path().join("tile.webm"), INDEX12).unwrap();
        // Without the change nothing looks again.
        assert!(frame(&mut clips, &["late"], false, now, &mut dropped)[0].is_none());
        clips.recheck_missing();
        frame(&mut clips, &["late"], false, now, &mut dropped);
        settle(&mut clips, &["late"], false, now, &mut dropped);
        assert!(
            frame(&mut clips, &["late"], false, now, &mut dropped)[0].is_some(),
            "the still once its files are there"
        );
        clips.recheck_missing();
        assert!(clips.items.contains_key("late"), "a shown clip stays");
    }

    #[test]
    fn a_clip_plays_from_its_first_frame_and_holds_at_most_two_frames_of_gpu_memory() {
        let dir = cache();
        let mut clips = Clips::with_lookup(Some(dir.path().into()), lookup);
        let mut dropped = Vec::new();
        let t0 = Instant::now();
        frame(&mut clips, &["ok"], true, t0, &mut dropped);
        settle(&mut clips, &["ok"], true, t0, &mut dropped);
        // Before the first due frame: the clip's own first frame (64x64), not the still (scaled to 640x360).
        let first = frame(&mut clips, &["ok"], true, t0, &mut dropped)[0]
            .clone()
            .unwrap();
        assert_eq!(first.size(0).width.0, 64);
        assert!(clips.busy(), "playing: the frame clock runs");
        let step = Duration::from_nanos(16_666_666);
        let mut shown = Vec::new();
        let give_up = Instant::now() + Duration::from_secs(20);
        let mut k = 0u32;
        while shown.len() < 40 {
            assert!(Instant::now() < give_up);
            let now = t0 + step * k;
            if clips.tick(now) {
                let pic = frame(&mut clips, &["ok"], true, now, &mut dropped)[0]
                    .clone()
                    .unwrap();
                shown.push(pic.id);
                k += 1;
                let frames = [&clips.items["ok"].current, &clips.items["ok"].previous];
                assert!(frames.iter().filter(|f| f.is_some()).count() <= 2);
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let distinct: std::collections::HashSet<_> = shown.iter().collect();
        assert_eq!(distinct.len(), shown.len(), "a new image per frame");
        // Every frame image but the last two was dropped from the atlas.
        let frame_drops = dropped.iter().filter(|d| shown.contains(&d.id)).count();
        assert_eq!(frame_drops, shown.len() - 2);
        // The card goes: everything it held is dropped.
        let held: Vec<_> = clips.images().iter().map(|i| i.id).collect();
        frame(&mut clips, &[], true, t0 + step * k, &mut dropped);
        assert!(held.iter().all(|id| dropped.iter().any(|d| d.id == *id)));
        assert!(clips.images().is_empty() && !clips.busy());
    }

    #[test]
    fn without_motion_the_still_shows_and_the_player_pauses() {
        let dir = cache();
        let mut clips = Clips::with_lookup(Some(dir.path().into()), lookup);
        let mut dropped = Vec::new();
        let t0 = Instant::now();
        frame(&mut clips, &["ok"], false, t0, &mut dropped);
        settle(&mut clips, &["ok"], false, t0, &mut dropped);
        let still = frame(&mut clips, &["ok"], false, t0, &mut dropped)[0]
            .clone()
            .unwrap();
        assert_eq!(
            still.size(0).width.0,
            640,
            "the still, scaled to the card loop"
        );
        assert!(
            clips.items["ok"].player.is_none(),
            "no decoding without motion"
        );
        assert!(!clips.busy(), "no frame clock");
        // Motion comes (window active again), then goes: the player pauses and the clock stops.
        frame(&mut clips, &["ok"], true, t0, &mut dropped);
        assert!(clips.busy());
        frame(&mut clips, &["ok"], false, t0, &mut dropped);
        assert!(!clips.busy());
        assert!(clips.items["ok"].player.is_some(), "paused, kept");
    }

    #[test]
    fn a_tile_that_does_not_decode_shows_the_still_and_never_plays() {
        let dir = cache();
        let mut clips = Clips::with_lookup(Some(dir.path().into()), lookup);
        let mut dropped = Vec::new();
        let t0 = Instant::now();
        frame(&mut clips, &["broken"], true, t0, &mut dropped);
        settle(&mut clips, &["broken"], true, t0, &mut dropped);
        let pic = frame(&mut clips, &["broken"], true, t0, &mut dropped)[0]
            .clone()
            .unwrap();
        assert_eq!(pic.size(0).width.0, 640, "the still");
        assert!(clips.items["broken"].player.is_none() && !clips.busy());
    }

    /// A window that shows the given packs' cards the way the shell does (begin, picture, after_render with the
    /// window's `drop_image`).
    struct Cards {
        clips: Clips,
        keys: Vec<&'static str>,
        painted: Vec<Arc<RenderImage>>,
    }

    impl gpui::Render for Cards {
        fn render(
            &mut self,
            window: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::{ParentElement as _, Styled as _};
            self.clips.begin(true);
            let pics: Vec<_> = (self.keys.iter())
                .filter_map(|k| self.clips.picture(k))
                .collect();
            self.clips.after_render(Instant::now(), &mut |i| {
                let _ = window.drop_image(i);
            });
            self.painted.extend(pics.iter().cloned());
            gpui::div().size_full().children(
                pics.into_iter()
                    .map(|p| gpui::img(p).w(gpui::px(64.)).h(gpui::px(64.))),
            )
        }
    }

    /// The atlas itself (GPUI's test platform): while a clip plays at most its two frames are in it, and nothing of
    /// it once its card is gone (GPUI never evicts an image by itself).
    #[gpui::test]
    fn the_atlas_holds_two_frames_while_playing_and_nothing_after(cx: &mut gpui::TestAppContext) {
        let dir = cache();
        let (view, cx) = cx.add_window_view(|_, _| Cards {
            clips: Clips::with_lookup(Some(dir.path().into()), lookup),
            keys: vec!["ok"],
            painted: Vec::new(),
        });
        let draw =
            |cx: &mut gpui::VisualTestContext| cx.update(|window, cx| window.draw(cx).clear(cx));
        let live = |cx: &mut gpui::VisualTestContext, view: &gpui::Entity<Cards>| {
            let painted = view.read_with(cx, |v, _| v.painted.clone());
            cx.update(|window, _| {
                (painted.iter())
                    .filter(|i| window.has_image_atlas_entry(i))
                    .count()
            })
        };
        draw(cx);
        let give_up = Instant::now() + Duration::from_secs(20);
        let mut frames = 0;
        while frames < 30 {
            assert!(Instant::now() < give_up, "only {frames} frames");
            if view.update(cx, |v, _| v.clips.tick(Instant::now())) {
                draw(cx);
                frames += 1;
                assert!(
                    live(cx, &view) <= 2,
                    "frame {frames}: {} images in the atlas",
                    live(cx, &view)
                );
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        assert!(view.read_with(cx, |v, _| v.painted.len()) >= 30);
        view.update(cx, |v, _| v.keys.clear());
        draw(cx);
        assert_eq!(
            live(cx, &view),
            0,
            "the card is gone: nothing of it in the atlas"
        );
        assert!(!view.read_with(cx, |v, _| v.clips.busy()));
    }
}
