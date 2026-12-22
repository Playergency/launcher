//! What the launcher needs to know about the machine it runs on.

use crate::os::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInfo {
    /// Running inside a gamescope session (Steam's gaming mode).
    pub gaming_mode: bool,
    pub gamemoderun: Option<PathBuf>,
    /// MangoHud's wrapper script (the „MangoHud” row; absent is never an error).
    pub mangohud: Option<PathBuf>,
    pub gamescope: Option<PathBuf>,
    pub is_steam_deck: bool,
    pub total_ram_mb: u64,
}

pub(crate) const BOARD_NAME: &str = "/sys/devices/virtual/dmi/id/board_name";
const MEMINFO: &str = "/proc/meminfo";

impl HostInfo {
    /// Reads the real environment, files and `PATH`.
    pub fn detect() -> HostInfo {
        let path = std::env::var_os("PATH");
        let host = Self::from_sources(
            |k| std::env::var(k).ok(),
            |p| std::fs::read_to_string(p).ok(),
            |bin| search_path(path.as_deref(), bin),
        );
        // Windows has no /proc/meminfo: the system says it.
        #[cfg(windows)]
        let host = HostInfo {
            total_ram_mb: winsafe::GlobalMemoryStatusEx().map_or(0, |m| m.ullTotalPhys >> 20),
            ..host
        };
        host
    }

    /// Same as `detect` with every source injected (for tests).
    pub fn from_sources(
        env: impl Fn(&str) -> Option<String>,
        read_file: impl Fn(&Path) -> Option<String>,
        which: impl Fn(&str) -> Option<PathBuf>,
    ) -> HostInfo {
        let desktop_is_gamescope = env("XDG_CURRENT_DESKTOP").is_some_and(|d| {
            d.split(':')
                .any(|part| part.trim().eq_ignore_ascii_case("gamescope"))
        });
        let board = read_file(Path::new(BOARD_NAME)).unwrap_or_default();
        HostInfo {
            gaming_mode: desktop_is_gamescope || env("SteamGamepadUI").is_some(),
            gamemoderun: which("gamemoderun"),
            mangohud: which("mangohud"),
            gamescope: which("gamescope"),
            is_steam_deck: matches!(board.trim(), "Jupiter" | "Galileo"),
            total_ram_mb: read_file(Path::new(MEMINFO))
                .as_deref()
                .and_then(mem_total_mb)
                .unwrap_or(0),
        }
    }

    /// Default Java heap: 4 GiB on a Deck, 8 GiB with 15 000 MB of RAM or more, otherwise a
    /// third of the RAM (at least 2 GiB), rounded down to 512 MB.
    pub fn recommended_heap_mb(&self) -> u32 {
        if self.is_steam_deck {
            return 4096;
        }
        if self.total_ram_mb >= 15_000 {
            return 8192;
        }
        // Below 15 000 MB a third is under 5 000, so it always fits in u32.
        let third = u32::try_from(self.total_ram_mb / 3).unwrap_or(u32::MAX);
        third.max(2048) / 512 * 512
    }

    /// [`Self::recommended_heap_mb`] for a game whose pack asks for at least `floor` MB (`packs.toml`
    /// `heap_floor_mb`: Najlepsza grafika, shaders with 64x textures and Voxy's far view): the floor counts only on a
    /// machine with [`HEAP_FLOOR_RAM_MB`] or more (12 GB as the kernel reports it), never
    /// on a Deck; elsewhere the default stands. A heap the player set is never changed (the caller's).
    pub fn heap_for(&self, floor: Option<u32>) -> u32 {
        let heap = self.recommended_heap_mb();
        match floor {
            Some(f) if !self.is_steam_deck && self.total_ram_mb >= HEAP_FLOOR_RAM_MB => heap.max(f),
            _ => heap,
        }
    }
}

/// The RAM (MemTotal, MB) from which a pack's heap floor counts ([`HostInfo::heap_for`]): 12 GB. A 12 GB machine reports about 11 700 (less where an iGPU takes a share), 8 GB about 7 600;
/// below this the pack's card recommends 16 GB instead (pgl-app `packs::short_of_ram`).
pub const HEAP_FLOOR_RAM_MB: u64 = 11_000;

/// The built-in panel's refresh rate of a Steam Deck, by its board (`board_name`): the OLED
/// (Galileo) runs at 90 Hz, the LCD (Jupiter) at 60 Hz; `None` for anything else.
pub fn deck_panel_hz(board: &str) -> Option<u32> {
    match board.trim() {
        "Galileo" => Some(90),
        "Jupiter" => Some(60),
        _ => None,
    }
}

/// The Steam Deck's defaults for an instance's first `options.txt`: no vsync (gamescope composites without
/// tearing) and no frame cap of the game's own – `maxFps:260` is Minecraft's "Unlimited" (the
/// player sets the refresh and frame limit in Steam's quick access menu, 40–90 Hz, and gamescope paces frames; until
/// then the cap was the panel's 60 or 90, [`deck_panel_hz`]). `None` off a Deck. Minecraft fills in every other option
/// with its default and keeps these two as the player's from then on.
pub fn deck_first_options(board: &str) -> Option<String> {
    deck_panel_hz(board)?;
    Some(format!("enableVsync:false\nmaxFps:{UNLIMITED_FPS}\n"))
}

/// Minecraft's "Unlimited" frame rate in `options.txt` (`maxFps`, the slider's last step since 1.8).
pub const UNLIMITED_FPS: u32 = 260;

/// Whether a Minecraft version reads `autoJump` from `options.txt`: Java Edition 1.11 and later
/// (26.3 still does: the key is in its `Options`), by the version id and type the launcher
/// resolved. Pre-releases count by their base (`1.11-pre1`); snapshots from 2017 (`17w06a`) on;
/// the year-numbered releases (`26.3`) all do. Alpha and beta, older releases, 2016 snapshots and
/// any id it cannot read get nothing, so an option the game does not know is never written.
pub fn has_auto_jump(minecraft: &str, kind: &str) -> bool {
    if kind.starts_with("old_") {
        return false;
    }
    let id = minecraft.trim();
    let b = id.as_bytes();
    if b.len() == 6 && b[2] == b'w' && b[5].is_ascii_lowercase() {
        // A weekly snapshot, `YYwWWx`.
        return id[..2].parse::<u32>().is_ok_and(|y| y >= 17)
            && id[3..5].bytes().all(|c| c.is_ascii_digit());
    }
    let base = id.split(['-', ' ']).next().unwrap_or("");
    let mut parts = base.split('.').map(|p| p.parse::<u32>());
    match (parts.next(), parts.next()) {
        (Some(Ok(1)), Some(Ok(minor))) => minor >= 11,
        (Some(Ok(major)), Some(Ok(_))) => major >= 2,
        _ => false,
    }
}

/// An instance's first `options.txt`: `autoJump:true` wherever the version has it (the launcher is pad- and sofa-first, on every device), plus the Deck's frame defaults
/// ([`deck_first_options`]) on a Deck (`deck_board`). `None` when there is nothing to write.
pub fn first_options(deck_board: Option<&str>, auto_jump: bool) -> Option<String> {
    let mut text = deck_board.and_then(deck_first_options).unwrap_or_default();
    if auto_jump {
        text.push_str("autoJump:true\n");
    }
    (!text.is_empty()).then_some(text)
}

/// Writes `text` to `game_dir/options.txt` when there is none yet (a new instance), never over a
/// player's own file. True when written.
pub fn write_first_options(game_dir: &Path, text: &str) -> std::io::Result<bool> {
    use std::io::Write as _;
    let path = game_dir.join("options.txt");
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut f) => {
            f.write_all(text.as_bytes())?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// `MemTotal` of `/proc/meminfo`, in MB.
fn mem_total_mb(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// The first executable file named `bin` in an absolute directory of `path`.
pub(crate) fn search_path(path: Option<&std::ffi::OsStr>, bin: &str) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(bin))
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// Whether this process runs inside a Flatpak (`/.flatpak-info`, or `FLATPAK_ID` set): the same test as the
/// updater's install kind (`pgl_update::channel`).
pub fn in_flatpak() -> bool {
    std::path::Path::new("/.flatpak-info").exists()
        || std::env::var_os("FLATPAK_ID").is_some_and(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn deck_first_options_by_panel_and_never_over_a_players_file() {
        assert_eq!(super::deck_panel_hz("Galileo\n"), Some(90));
        assert_eq!(super::deck_panel_hz("Jupiter"), Some(60));
        assert_eq!(super::deck_first_options("X570 AORUS"), None);
        assert_eq!(
            super::deck_first_options("Galileo").as_deref(),
            Some("enableVsync:false\nmaxFps:260\n")
        );
        let dir = tempfile::tempdir().unwrap();
        let deck = super::first_options(Some("Jupiter"), true).unwrap();
        assert!(super::write_first_options(dir.path(), &deck).unwrap());
        let p = dir.path().join("options.txt");
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "enableVsync:false\nmaxFps:260\nautoJump:true\n"
        );
        std::fs::write(&p, "enableVsync:true\nmaxFps:120\n").unwrap();
        assert!(!super::write_first_options(dir.path(), "autoJump:true\n").unwrap());
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "enableVsync:true\nmaxFps:120\n"
        );
        assert_eq!(super::first_options(Some("desktop"), false), None);
        assert_eq!(
            super::first_options(None, true).as_deref(),
            Some("autoJump:true\n")
        );
    }

    #[test]
    fn auto_jump_only_where_the_version_has_it() {
        for (id, kind) in [
            ("26.3", "release"),
            ("1.21.4", "release"),
            ("1.11", "release"),
            ("1.11.2", "release"),
            ("1.11-pre1", "snapshot"),
            ("1.20.5-rc1", "snapshot"),
            ("17w06a", "snapshot"),
            ("24w14a", "snapshot"),
        ] {
            assert!(super::has_auto_jump(id, kind), "{id}");
        }
        for (id, kind) in [
            ("1.10.2", "release"),
            ("1.8.9", "release"),
            ("1.7.10", "release"),
            ("16w44a", "snapshot"),
            ("b1.7.3", "old_beta"),
            ("a1.2.6", "old_alpha"),
            ("rd-132211", "old_alpha"),
            ("", "release"),
            ("weird", "release"),
            ("1", "release"),
        ] {
            assert!(!super::has_auto_jump(id, kind), "{id}");
        }
    }

    use super::*;
    use std::collections::HashMap;

    fn host(deck: bool, ram: u64) -> HostInfo {
        HostInfo {
            gaming_mode: false,
            gamemoderun: None,
            mangohud: None,
            gamescope: None,
            is_steam_deck: deck,
            total_ram_mb: ram,
        }
    }

    /// The real machine's RAM on every system we ship for (Windows has no /proc/meminfo).
    #[test]
    fn this_machines_ram_is_read() {
        let h = HostInfo::detect();
        println!(
            "RAM: {} MB, heap {}",
            h.total_ram_mb,
            h.recommended_heap_mb()
        );
        assert!(h.total_ram_mb >= 1024, "{} MB", h.total_ram_mb);
    }

    #[test]
    fn heap_recommendations() {
        assert_eq!(host(true, 15_000).recommended_heap_mb(), 4096);
        assert_eq!(host(false, 32_768).recommended_heap_mb(), 8192);
        assert_eq!(host(false, 16_384).recommended_heap_mb(), 8192);
        // 16 GB as the kernel reports it (some memory is reserved).
        assert_eq!(host(false, 15_600).recommended_heap_mb(), 8192);
        assert_eq!(host(false, 8_192).recommended_heap_mb(), 2560);
        assert_eq!(host(false, 4_096).recommended_heap_mb(), 2048);
        assert_eq!(host(false, 0).recommended_heap_mb(), 2048);
        assert_eq!(host(false, 14_999).recommended_heap_mb(), 4608);
    }

    #[test]
    fn a_packs_heap_floor_counts_from_12_gb() {
        let four = Some(4096);
        // 12 GB as reported (a third would be 3.5–3.8 GB): lifted to the floor.
        for ram in [11_000, 11_700, 12_000] {
            assert_eq!(host(false, ram).heap_for(four), 4096, "{ram}");
            assert!(host(false, ram).recommended_heap_mb() < 4096, "{ram}");
        }
        // 16 GB (as reported) and 32 GB: at least the floor, never less than the default.
        for ram in [14_999, 15_600, 16_384, 32_768] {
            assert!(host(false, ram).heap_for(four) >= 4096, "{ram}");
            assert_eq!(
                host(false, ram).heap_for(four),
                host(false, ram).recommended_heap_mb()
            );
            assert_eq!(host(false, ram).heap_for(Some(12_288)), 12_288, "{ram}");
        }
        // Below 12 GB the default stands (the card recommends 16 GB), the Deck keeps its 4 GB,
        // a pack without a floor the default.
        assert_eq!(host(false, 10_999).heap_for(four), 3584);
        assert_eq!(host(false, 8_192).heap_for(four), 2560);
        assert_eq!(host(true, 16_384).heap_for(Some(12_288)), 4096);
        assert_eq!(host(false, 32_768).heap_for(None), 8192);
        assert_eq!(host(false, 11_700).heap_for(None), 3584);
    }

    fn detect_with(vars: &[(&str, &str)], files: &[(&str, &str)], bins: &[&str]) -> HostInfo {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let files: HashMap<PathBuf, String> = files
            .iter()
            .map(|(k, v)| (PathBuf::from(k), v.to_string()))
            .collect();
        let bins: Vec<String> = bins.iter().map(|b| b.to_string()).collect();
        HostInfo::from_sources(
            |k| vars.get(k).cloned(),
            |p| files.get(p).cloned(),
            |b| {
                bins.iter()
                    .any(|x| x == b)
                    .then(|| PathBuf::from("/usr/bin").join(b))
            },
        )
    }

    #[test]
    fn detects_steam_deck_in_gaming_mode() {
        let h = detect_with(
            &[("XDG_CURRENT_DESKTOP", "gamescope")],
            &[
                (BOARD_NAME, "Jupiter\n"),
                (
                    MEMINFO,
                    "MemTotal:       15966836 kB\nMemFree:          123456 kB\n",
                ),
            ],
            &["gamescope", "gamemoderun"],
        );
        assert_eq!(
            h,
            HostInfo {
                gaming_mode: true,
                gamemoderun: Some(PathBuf::from("/usr/bin/gamemoderun")),
                mangohud: None,
                gamescope: Some(PathBuf::from("/usr/bin/gamescope")),
                is_steam_deck: true,
                total_ram_mb: 15_592,
            }
        );
        assert_eq!(h.recommended_heap_mb(), 4096);
    }

    #[test]
    fn detects_oled_deck_and_steam_gamepad_ui() {
        let h = detect_with(
            &[("SteamGamepadUI", "1"), ("XDG_CURRENT_DESKTOP", "KDE")],
            &[(BOARD_NAME, "Galileo")],
            &[],
        );
        assert!(h.gaming_mode);
        assert!(h.is_steam_deck);
        assert_eq!(h.total_ram_mb, 0);
    }

    #[test]
    fn plain_desktop() {
        let h = detect_with(
            &[("XDG_CURRENT_DESKTOP", "Hyprland")],
            &[
                (BOARD_NAME, "PRIME X670E-PRO WIFI\n"),
                (MEMINFO, "MemTotal:       65536000 kB\n"),
            ],
            &["gamemoderun"],
        );
        assert!(!h.gaming_mode);
        assert!(!h.is_steam_deck);
        assert!(h.gamescope.is_none());
        assert_eq!(
            h.gamemoderun.as_deref(),
            Some(Path::new("/usr/bin/gamemoderun"))
        );
        assert_eq!(h.total_ram_mb, 64_000);
        assert_eq!(h.recommended_heap_mb(), 8192);
    }

    #[cfg(unix)]
    #[test]
    fn search_path_finds_only_executables_in_absolute_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let plain = dir.path().join("plain");
        std::fs::write(&plain, "x").unwrap();
        let path = std::env::join_paths(["relative/dir", dir.path().to_str().unwrap()]).unwrap();
        assert_eq!(search_path(Some(&path), "tool"), Some(exe));
        assert_eq!(search_path(Some(&path), "plain"), None);
        assert_eq!(search_path(Some(&path), "missing"), None);
        assert_eq!(search_path(None, "tool"), None);
    }
}
