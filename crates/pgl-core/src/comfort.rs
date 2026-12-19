//! Comfortable first settings of a new game (packs v2): every new game of a pack (ready or the
//! player's own) gets a few `options.txt` keys suited to how it will be played – the **pad** profile (the
//! „Wsparcie pada” switch on and a Steam Deck or Steam's gaming mode, the sofa) or the **PC** profile (keyboard and
//! mouse at a desk). Written when the game is made, and the pad part again when the switch is turned on; never over
//! a value the player changed: a key is written only where it is missing or still at vanilla's default (an
//! `options.txt` cannot tell "chose the default" from "never changed it", so a default stays ours to set).
//!
//! The keys and why:
//! - `autoJump:true` – both (on in every pack).
//! - `onboardAccessibility:false` – both: the first-start accessibility screen once more in every new game is noise.
//! - `tutorialStep:none` – pad: vanilla's tutorial toasts teach WASD and the mouse, wrong on a pad.
//! - `guiScale:3` – pad on the Deck: the largest scale that fits 1280×800 (vanilla's auto picks the same, written so a
//!   window size never changes it); on a TV and on a PC auto (0) stays – vanilla picks the largest scale that fits the
//!   screen, which is what "suited to the screen" means and needs no guess at the resolution.
//! - `renderDistance` / `simulationDistance` – the Deck 8/6 (its APU and 16 GB shared); elsewhere by RAM: 16 GB or
//!   more 12/10, 8 GB or more 10/8, less 8/6 (the GPU's tier is not detected: RAM is the one number every host
//!   gives, and Sodium's frame rate at 10–12 is rarely the limit on a PC that has the RAM).
//! - `fov:0.25` – PC: 80° (vanilla 70°, stored as (fov − 70) / 40) at a desk's viewing distance; the pad keeps 70°,
//!   seen from a sofa a wider view makes everything small.
//! - Mouse sensitivity, keys, sound: vanilla's (sensitivity left vanilla).

use std::path::Path;

/// How the game will be played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// A pad on the Steam Deck.
    PadDeck,
    /// A pad on a TV (Steam's gaming mode on another PC).
    PadTv,
    /// Keyboard and mouse at a desk.
    Pc,
}

/// The profile for a machine: the pad ones only with the pad switch on (`pad`) and on a Deck or in gaming mode.
pub fn select(pad: bool, is_steam_deck: bool, gaming_mode: bool) -> Profile {
    match (pad, is_steam_deck, gaming_mode) {
        (true, true, _) => Profile::PadDeck,
        (true, false, true) => Profile::PadTv,
        _ => Profile::Pc,
    }
}

/// Vanilla's default of each key this module writes (Minecraft 26.3's `Options`).
const VANILLA: &[(&str, &str)] = &[
    ("autoJump", "false"),
    ("onboardAccessibility", "true"),
    ("tutorialStep", "movement"),
    ("guiScale", "0"),
    ("renderDistance", "12"),
    ("simulationDistance", "12"),
    ("fov", "0.0"),
];

/// The keys of `profile` on a machine with `ram_mb` of RAM, in a stable order.
pub fn defaults(profile: Profile, ram_mb: u64) -> Vec<(&'static str, String)> {
    let mut out = vec![
        ("autoJump", "true".to_string()),
        ("onboardAccessibility", "false".to_string()),
    ];
    let (render, sim) = match (profile, ram_mb) {
        (Profile::PadDeck, _) => (8, 6),
        (_, r) if r >= 15_000 => (12, 10),
        (_, r) if r >= 7_500 => (10, 8),
        _ => (8, 6),
    };
    match profile {
        Profile::PadDeck | Profile::PadTv => out.push(("tutorialStep", "none".into())),
        Profile::Pc => out.push(("fov", "0.25".into())),
    }
    if profile == Profile::PadDeck {
        out.push(("guiScale", "3".into()));
    }
    out.push(("renderDistance", render.to_string()));
    out.push(("simulationDistance", sim.to_string()));
    out
}

/// The pad part of `profile`: what turning the pad switch on writes into an existing game.
pub fn pad_part(profile: Profile) -> Vec<(&'static str, String)> {
    match profile {
        Profile::Pc => Vec::new(),
        p => (defaults(p, 0).into_iter())
            .filter(|(k, _)| matches!(*k, "autoJump" | "tutorialStep" | "guiScale"))
            .collect(),
    }
}

/// `text` (an `options.txt`) with each pair set where its key is missing or at vanilla's default; every other line
/// as it was.
pub fn merge(text: &str, pairs: &[(&str, String)]) -> String {
    let vanilla = |k: &str| VANILLA.iter().find(|(v, _)| *v == k).map(|(_, d)| *d);
    let mut out: Vec<String> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for line in text.lines() {
        let (k, v) = line.split_once(':').unwrap_or((line, ""));
        match pairs.iter().find(|(p, _)| *p == k) {
            Some((p, ours)) if !seen.contains(p) => {
                seen.push(p);
                if vanilla(k) == Some(v.trim()) {
                    out.push(format!("{k}:{ours}"));
                } else {
                    out.push(line.to_string());
                }
            }
            _ => out.push(line.to_string()),
        }
    }
    for (k, v) in pairs {
        if !seen.contains(k) {
            out.push(format!("{k}:{v}"));
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// The marker of [`uncap_frames`] in a game folder: done once, a later change is the player's.
pub const FRAMES_MARKER: &str = ".pgl-frames-uncapped";

/// The frame keys for an existing `options.txt` (never a fixed frame cap on any device – the
/// display, the compositor or Steam's limiter paces): `maxFps` to Minecraft's "Unlimited" where it is missing or still
/// a value the launcher or vanilla wrote – vanilla's 120, and on a Steam Deck the panel's rate that the launcher wrote
/// until then (`deck_hz`: 60 or 90); `enableVsync:false` in gaming mode where it is missing or vanilla's `true`
/// (gamescope composites without tearing; vsync there only adds a cap and latency). A desktop keeps vanilla's vsync,
/// which paces to the monitor's own refresh. Every other value is the player's and stays.
pub fn uncap_frames_text(text: &str, gaming_mode: bool, deck_hz: Option<u32>) -> String {
    let unlimited = crate::host::UNLIMITED_FPS.to_string();
    let ours_fps = |v: &str| v == "120" || deck_hz.is_some_and(|hz| v == hz.to_string());
    let mut out: Vec<String> = Vec::new();
    let (mut fps, mut vsync) = (false, false);
    for line in text.lines() {
        match line.split_once(':') {
            Some(("maxFps", v)) if !fps => {
                fps = true;
                out.push(if ours_fps(v.trim()) {
                    format!("maxFps:{unlimited}")
                } else {
                    line.to_string()
                });
            }
            Some(("enableVsync", v)) if !vsync => {
                vsync = true;
                out.push(if gaming_mode && v.trim() == "true" {
                    "enableVsync:false".to_string()
                } else {
                    line.to_string()
                });
            }
            _ => out.push(line.to_string()),
        }
    }
    if !fps {
        out.push(format!("maxFps:{unlimited}"));
    }
    if !vsync && gaming_mode {
        out.push("enableVsync:false".to_string());
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// [`uncap_frames_text`] on `game_dir/options.txt`, once per game folder ([`FRAMES_MARKER`]); made when missing (a
/// new game's first start then begins uncapped too). True when it wrote.
pub fn uncap_frames(
    game_dir: &Path,
    gaming_mode: bool,
    deck_hz: Option<u32>,
) -> std::io::Result<bool> {
    let marker = game_dir.join(FRAMES_MARKER);
    if marker.exists() {
        return Ok(false);
    }
    let path = game_dir.join("options.txt");
    let old = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let new = uncap_frames_text(&old, gaming_mode, deck_hz);
    std::fs::create_dir_all(game_dir)?;
    if new != old {
        crate::write_atomic(&path, new.as_bytes(), 0o644).map_err(std::io::Error::other)?;
    }
    crate::write_atomic(&marker, b"maxFps unlimited, written once\n", 0o644)
        .map_err(std::io::Error::other)?;
    Ok(new != old)
}

/// [`merge`] on `game_dir/options.txt` (made when missing), written atomically only when it changes.
pub fn write(game_dir: &Path, pairs: &[(&str, String)]) -> std::io::Result<bool> {
    let path = game_dir.join("options.txt");
    let old = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let new = merge(&old, pairs);
    if new == old {
        return Ok(false);
    }
    std::fs::create_dir_all(game_dir)?;
    crate::write_atomic(&path, new.as_bytes(), 0o644).map_err(std::io::Error::other)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_follows_the_pad_switch_and_the_device() {
        assert_eq!(select(true, true, true), Profile::PadDeck);
        assert_eq!(select(true, true, false), Profile::PadDeck);
        assert_eq!(select(true, false, true), Profile::PadTv);
        assert_eq!(select(true, false, false), Profile::Pc);
        // Pad support off: keyboard and mouse everywhere, the Deck too.
        assert_eq!(select(false, true, true), Profile::Pc);
        assert_eq!(select(false, false, true), Profile::Pc);
    }

    #[test]
    fn each_profile_has_its_keys() {
        let get = |p, ram| -> Vec<String> {
            defaults(p, ram)
                .into_iter()
                .map(|(k, v)| format!("{k}:{v}"))
                .collect()
        };
        assert_eq!(
            get(Profile::PadDeck, 16_000),
            [
                "autoJump:true",
                "onboardAccessibility:false",
                "tutorialStep:none",
                "guiScale:3",
                "renderDistance:8",
                "simulationDistance:6"
            ]
        );
        assert_eq!(
            get(Profile::PadTv, 32_000),
            [
                "autoJump:true",
                "onboardAccessibility:false",
                "tutorialStep:none",
                "renderDistance:12",
                "simulationDistance:10"
            ]
        );
        assert_eq!(
            get(Profile::Pc, 8_000),
            [
                "autoJump:true",
                "onboardAccessibility:false",
                "fov:0.25",
                "renderDistance:10",
                "simulationDistance:8"
            ]
        );
        assert!(get(Profile::Pc, 4_000).contains(&"renderDistance:8".to_string()));
        // Every key written has its vanilla default listed (else a player's value could never be told apart).
        for p in [Profile::PadDeck, Profile::PadTv, Profile::Pc] {
            for (k, _) in defaults(p, 0) {
                assert!(VANILLA.iter().any(|(v, _)| *v == k), "{k}");
            }
        }
        assert!(pad_part(Profile::Pc).is_empty());
        assert_eq!(pad_part(Profile::PadDeck).len(), 3);
    }

    #[test]
    fn a_players_own_value_is_never_overwritten() {
        let player =
            "version:4671\nautoJump:false\nrenderDistance:16\nfov:0.0\nlang:pl_pl\nguiScale:2\n";
        let out = merge(player, &defaults(Profile::PadDeck, 16_000));
        // At vanilla's default: ours. Changed (16, GUI 2): the player's. Missing: added. Other lines kept.
        assert_eq!(
            out,
            "version:4671\nautoJump:true\nrenderDistance:16\nfov:0.0\nlang:pl_pl\nguiScale:2\n\
             onboardAccessibility:false\ntutorialStep:none\nsimulationDistance:6\n"
        );
        // Twice is once.
        assert_eq!(merge(&out, &defaults(Profile::PadDeck, 16_000)), out);
    }

    /// No fixed frame cap: vanilla's 120 and the Deck panel rate the launcher wrote become
    /// "Unlimited", vsync goes off in gaming mode; a player's own cap and a desktop's vsync stay; once per folder.
    #[test]
    fn frames_are_uncapped_once_and_a_players_cap_stays() {
        assert_eq!(
            uncap_frames_text("version:1\nmaxFps:120\nenableVsync:true\n", true, None),
            "version:1\nmaxFps:260\nenableVsync:false\n"
        );
        assert_eq!(
            uncap_frames_text("maxFps:120\nenableVsync:true\n", false, None),
            "maxFps:260\nenableVsync:true\n"
        );
        assert_eq!(
            uncap_frames_text("enableVsync:false\nmaxFps:90\n", true, Some(90)),
            "enableVsync:false\nmaxFps:260\n"
        );
        // A cap the player chose (75; 90 off an OLED Deck) stays.
        assert_eq!(uncap_frames_text("maxFps:75\n", false, None), "maxFps:75\n");
        assert_eq!(
            uncap_frames_text("maxFps:90\n", true, Some(60)),
            "maxFps:90\nenableVsync:false\n"
        );
        assert_eq!(
            uncap_frames_text("", true, None),
            "maxFps:260\nenableVsync:false\n"
        );
        assert_eq!(uncap_frames_text("", false, None), "maxFps:260\n");
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("g");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("options.txt"), "maxFps:120\n").unwrap();
        assert!(uncap_frames(&game, false, None).unwrap());
        std::fs::write(game.join("options.txt"), "maxFps:120\n").unwrap();
        assert!(
            !uncap_frames(&game, false, None).unwrap(),
            "once: the player's later 120 stays"
        );
        assert_eq!(
            std::fs::read_to_string(game.join("options.txt")).unwrap(),
            "maxFps:120\n"
        );
    }

    #[test]
    fn written_into_a_game_folder_only_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("g");
        assert!(write(&game, &defaults(Profile::Pc, 16_000)).unwrap());
        let text = std::fs::read_to_string(game.join("options.txt")).unwrap();
        assert!(text.contains("autoJump:true\n") && text.contains("fov:0.25\n"));
        assert!(!write(&game, &defaults(Profile::Pc, 16_000)).unwrap());
    }
}
