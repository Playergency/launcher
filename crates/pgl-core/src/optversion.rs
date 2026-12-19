//! The `version:` line of a launcher-made `options.txt`: the game's own data version, so the game reads the file
//! as one of its own from the very first start.
//!
//! The game writes `version:<data version>` into every `options.txt` it saves and runs its options fixes for
//! everything older on load. A file without the line counts as data version 0: every fix since 1.13 runs over it,
//! and `OptionsKeyLwjgl3Fix` parses each `key_` value as an LWJGL 2 key code, so a modern key name there
//! (`key.keyboard.j`) throws and the game drops the whole file for its defaults (the NVIDIA test machine: "Failed to
//! load options … NumberFormatException"). The launcher's writers (first options, comfort, language, the pack's
//! activation, the split overrides) can all make the file, some long before a jar is on disk (a new instance, a
//! pack sync), so the stamp is put in at one place: [`ensure`], from every start's `prepare_game_dir`, after the
//! first options and before the map key (`modkeys`) and everything that follows on a split start.
//!
//! What the launcher writes is in the format of the version it starts, so the real data version (`world_version`
//! in the client jar's `version.json`) is the true one and switches off no fix the file needs. A file that has
//! `key_` lines but no `version:` is an old game's own (before 1.9 the game wrote no `version:`; the launcher writes
//! keys only into a stamped file) and is left to the game's fixes. Versions whose jar has no `version.json` or no
//! `world_version` (1.12.2, Beta, Alpha; it came with 1.14) get nothing, and `modkeys` keeps waiting for the
//! game's own file there.
//!
//! Two fixes the launcher's file relied on, both setting a key on every older file whatever it held, so the stamp
//! puts them in where the file lacks the key (a value the launcher wrote stays):
//! - `OptionsSetGraphicsPresetToCustomFix` (data version 4651): `graphicsPreset:"custom"`. Without it 26.3 takes its
//!   default preset („fancy”) and the preset's values replace the launcher's: render distance 16 over the pack's,
//!   the split's and the comfort profile's (the NVIDIA test machine, the first smoke with the bare stamp).
//! - `OptionsAccessibilityOnboardFix` (3319): `onboardAccessibility:false`. Without it a folder the comfort profile
//!   never wrote (the rig's player 1) opens on the accessibility onboarding screen instead of the title screen: both
//!   `split-smoke.sh` setup cases failed „player 1 not ready (Title)” with the bare stamp. The comfort profile sets
//!   the same value itself (`comfort`), so this only keeps what every launcher file had before the stamp.
//!
//! The other options fixes up to 26.3 change values the launcher never writes, or old spellings it does not use
//! (key codes, language case, `ao`, resource pack names), or set what is the default anyway (the graphics API).

use std::io;
use std::path::Path;

/// Largest `version.json` read out of a client jar (26.3's is under 1 KiB).
const MAX_VERSION_JSON: usize = 64 << 10;

/// The data version (`world_version` of `version.json`) in the client jar `jar`: `Ok(None)` when the jar has no
/// such entry or field (versions before 1.14) or is not a zip, `Err` only when it cannot be read.
pub fn data_version(jar: &Path) -> io::Result<Option<u32>> {
    let mut f = std::fs::File::open(jar)?;
    let Some(json) = crate::pad::zip_entry(&mut f, "version.json", MAX_VERSION_JSON)? else {
        return Ok(None);
    };
    Ok(data_version_in(&json))
}

fn data_version_in(json: &[u8]) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    u32::try_from(v.get("world_version")?.as_u64()?).ok()
}

/// Whether `text` (an `options.txt`) has a numeric `version:` line, the one the game writes.
pub fn has_version(text: &str) -> bool {
    text.lines().any(|l| {
        l.split_once(':')
            .is_some_and(|(k, v)| k == "version" && v.trim().parse::<u32>().is_ok())
    })
}

/// The keys the game's own fixes set on every file older than their data version and that the launcher's file relied
/// on (the module's doc): (data version, key, value).
pub const FIXED_KEYS: [(u32, &str, &str); 2] = [
    (3319, "onboardAccessibility", "false"),
    (4651, "graphicsPreset", "\"custom\""),
];

/// `text` with `version:<data_version>` as its first line, then each of [`FIXED_KEYS`] the version has and `text`
/// lacks (also in a file made empty here, which the launcher's later writers of the same start fill); `None` when it
/// has a `version:` line already or any `key_` line (an old game's own file, which needs the game's fixes).
pub fn stamped(text: &str, data_version: u32) -> Option<String> {
    if has_version(text) || text.lines().any(|l| l.starts_with("key_")) {
        return None;
    }
    let mut out = format!("version:{data_version}\n");
    for (since, key, value) in FIXED_KEYS {
        let named = text
            .lines()
            .any(|l| l.split_once(':').is_some_and(|(k, _)| k == key));
        if data_version >= since && !named {
            out.push_str(&format!("{key}:{value}\n"));
        }
    }
    out.push_str(text);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// `game_dir/options.txt` stamped with `data_version` ([`stamped`]); made with only the line when missing. Nothing
/// when `data_version` is `None`. True when it wrote.
pub fn ensure(game_dir: &Path, data_version: Option<u32>) -> io::Result<bool> {
    let Some(v) = data_version else {
        return Ok(false);
    };
    let path = game_dir.join("options.txt");
    let old = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let Some(new) = stamped(&old, v) else {
        return Ok(false);
    };
    std::fs::create_dir_all(game_dir)?;
    crate::write_atomic(&path, new.as_bytes(), 0o644).map_err(io::Error::other)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored zip with the given entries.
    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = Vec::new();
        let mut cd = Vec::new();
        let le16 = |z: &mut Vec<u8>, v: u16| z.extend_from_slice(&v.to_le_bytes());
        let le32 = |z: &mut Vec<u8>, v: u32| z.extend_from_slice(&v.to_le_bytes());
        for (name, body) in entries {
            let crc = crc32fast::hash(body);
            let local = z.len() as u32;
            z.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
            le16(&mut z, 20);
            le16(&mut z, 0);
            le16(&mut z, 0);
            le32(&mut z, 0);
            le32(&mut z, crc);
            le32(&mut z, body.len() as u32);
            le32(&mut z, body.len() as u32);
            le16(&mut z, name.len() as u16);
            le16(&mut z, 0);
            z.extend_from_slice(name.as_bytes());
            z.extend_from_slice(body);
            cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
            le16(&mut cd, 20);
            le16(&mut cd, 20);
            le16(&mut cd, 0);
            le16(&mut cd, 0);
            le32(&mut cd, 0);
            le32(&mut cd, crc);
            le32(&mut cd, body.len() as u32);
            le32(&mut cd, body.len() as u32);
            le16(&mut cd, name.len() as u16);
            le16(&mut cd, 0);
            le16(&mut cd, 0);
            le16(&mut cd, 0);
            le16(&mut cd, 0);
            le32(&mut cd, 0);
            le32(&mut cd, local);
            cd.extend_from_slice(name.as_bytes());
        }
        let at = z.len() as u32;
        z.extend_from_slice(&cd);
        z.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        le16(&mut z, 0);
        le16(&mut z, 0);
        le16(&mut z, entries.len() as u16);
        le16(&mut z, entries.len() as u16);
        le32(&mut z, cd.len() as u32);
        le32(&mut z, at);
        le16(&mut z, 0);
        z
    }

    fn jar(dir: &Path, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
        let p = dir.join("client.jar");
        std::fs::write(&p, zip(entries)).unwrap();
        p
    }

    #[test]
    fn the_data_version_comes_from_the_jars_version_json() {
        let d = tempfile::tempdir().unwrap();
        // 26.3's own version.json, shortened.
        let new = br#"{"id": "26.3", "name": "26.3", "world_version": 5023, "series_id": "main", "protocol_version": 777}"#;
        let p = jar(d.path(), &[("a.class", b"x"), ("version.json", new)]);
        assert_eq!(data_version(&p).unwrap(), Some(5023));
        // 1.12.2, Beta: no version.json.
        let p = jar(d.path(), &[("a.class", b"x")]);
        assert_eq!(data_version(&p).unwrap(), None);
        // A version.json without the field, or not JSON.
        let p = jar(d.path(), &[("version.json", br#"{"id": "x"}"#)]);
        assert_eq!(data_version(&p).unwrap(), None);
        let p = jar(d.path(), &[("version.json", b"nope")]);
        assert_eq!(data_version(&p).unwrap(), None);
        std::fs::write(&p, b"not a zip").unwrap();
        assert_eq!(data_version(&p).unwrap(), None);
        assert!(data_version(&d.path().join("missing.jar")).is_err());
    }

    #[test]
    fn a_launcher_file_gets_the_line_first_and_only_once() {
        assert_eq!(
            stamped("autoJump:true\nlang:pl_pl", 5023).unwrap(),
            "version:5023\nonboardAccessibility:false\ngraphicsPreset:\"custom\"\nautoJump:true\nlang:pl_pl\n"
        );
        // Before presets (1.21.x): only the version.
        assert_eq!(
            stamped("autoJump:true\n", 3465).unwrap(),
            "version:3465\nonboardAccessibility:false\nautoJump:true\n"
        );
        // Before the onboarding screen (1.19.x): only the version.
        assert_eq!(
            stamped("autoJump:true\n", 3120).unwrap(),
            "version:3120\nautoJump:true\n"
        );
        // A value the launcher's file has stays.
        assert_eq!(
            stamped("graphicsPreset:\"fast\"\nonboardAccessibility:true\n", 5023).unwrap(),
            "version:5023\ngraphicsPreset:\"fast\"\nonboardAccessibility:true\n"
        );
        assert_eq!(
            stamped("", 5023).unwrap(),
            "version:5023\nonboardAccessibility:false\ngraphicsPreset:\"custom\"\n"
        );
        assert!(stamped("version:5023\nautoJump:true\n", 5023).is_none());
        // A file of another version keeps its own line (the game upgrades it).
        assert!(stamped("autoJump:true\nversion:3465\n", 5023).is_none());
    }

    /// Before 1.9 the game wrote no `version:`; its keys are LWJGL 2 codes the game's fixes must convert.
    #[test]
    fn an_old_games_own_file_is_left_to_the_games_fixes() {
        assert!(stamped("music:1.0\nkey_key.attack:-100\nkey_key.forward:17\n", 5023).is_none());
    }

    #[test]
    fn ensure_makes_or_stamps_the_file_and_leaves_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join(".minecraft");
        let read = || std::fs::read_to_string(game.join("options.txt")).unwrap();
        // No data version known (an old jar): nothing, not even a file.
        assert!(!ensure(&game, None).unwrap());
        assert!(!game.join("options.txt").exists());
        // A new folder: a file with only the line and the fixed keys.
        assert!(ensure(&game, Some(5023)).unwrap());
        assert_eq!(
            read(),
            "version:5023\nonboardAccessibility:false\ngraphicsPreset:\"custom\"\n"
        );
        assert!(!ensure(&game, Some(5023)).unwrap());
        // The launcher's first options.
        std::fs::write(game.join("options.txt"), "autoJump:true\n").unwrap();
        assert!(ensure(&game, Some(5023)).unwrap());
        assert_eq!(
            read(),
            "version:5023\nonboardAccessibility:false\ngraphicsPreset:\"custom\"\nautoJump:true\n"
        );
        // A file the game wrote: untouched.
        std::fs::write(game.join("options.txt"), "version:4671\nfov:0.5\n").unwrap();
        assert!(!ensure(&game, Some(5023)).unwrap());
        assert_eq!(read(), "version:4671\nfov:0.5\n");
    }

    /// Every later launcher writer of a start keeps the line (they edit their own keys only).
    #[test]
    fn the_launchers_other_writers_keep_the_line() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join(".minecraft");
        assert!(ensure(&game, Some(5023)).unwrap());
        let read = || std::fs::read_to_string(game.join("options.txt")).unwrap();
        crate::comfort::write(
            &game,
            &[("autoJump", "true".into()), ("renderDistance", "8".into())],
        )
        .unwrap();
        crate::gamelang::write(&game, "pl_pl", "26.3").unwrap();
        let act = crate::packact::Activation {
            resource_packs: vec!["a.zip".into()],
            options: vec![("simulationDistance".into(), "6".into())],
            ..Default::default()
        };
        let key = crate::packact::key("p", &act);
        crate::packact::apply(&game, d.path(), &key, &act).unwrap();
        let o = crate::split::overrides(crate::split::Device::Ram16, 2);
        crate::split::apply_overrides(&game, &o, 2).unwrap();
        let text = read();
        assert!(text.contains("guiScale:0\n"), "{text}");
        crate::split::restore_overrides(&game).unwrap();
        let text = read();
        assert!(text.starts_with("version:5023\n"), "{text}");
        assert_eq!(text.matches("version:").count(), 1, "{text}");
        assert!(text.contains("graphicsPreset:\"custom\"\n"), "{text}");
        for line in ["lang:pl_pl\n", "autoJump:true\n", "simulationDistance:6\n"] {
            assert!(text.contains(line), "{line} in {text}");
        }
        assert!(text.contains("file/a.zip"), "{text}");
    }
}
