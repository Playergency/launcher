//! Default keys the launcher moves once per instance where two mods of our packs want the same key: Xaero's World Map opens its map with M, Simple Voice Chat mutes with M, and SVC is in every pack. The map
//! goes to J, the only letter no mod of any pack, SVC or vanilla 26.3 binds (key scan of the packs' jars). Xaero registers through Fabric API's `KeyMappingHelper`, so
//! `options.txt`'s `key_gui.xaero_open_map` line is read like a vanilla key's.
//!
//! Once per instance (a marker in the instance folder): the line is changed only while it still says M, added when the
//! game's file lacks it, and never touched again, so a player who sets the map back to M keeps it.
//!
//! Only in an `options.txt` the game has written (it has a `version:` line). A file without one is read by the game
//! as data version 0 and run through every options fix since 1.13; `OptionsKeyLwjgl3Fix` parses each `key_` value as
//! an old LWJGL 2 key code, so a `key.keyboard.j` there throws and the game drops the whole file for its defaults –
//! every first option the launcher wrote (language, the pack's distances, the comfort options) was lost on a new
//! game's first start (the NVIDIA test machine: "Failed to load options … NumberFormatException: For input string:
//! \"key.keyboard.j\""). Every start stamps the launcher's own file with the game's data version first
//! (`optversion::ensure`, from the client jar's `version.json`), so the map is on J from a new game's first start.
//! Where the jar has no data version (before 1.14) the file stays without the line: no move and no marker, and the
//! start after the game first wrote its file moves it.

use std::path::Path;

use crate::Result;

/// One default key moved.
pub struct Move {
    /// The mod whose key it is (Fabric mod id).
    pub mod_id: &'static str,
    /// The `options.txt` key, without the value.
    pub option: &'static str,
    pub from: &'static str,
    pub to: &'static str,
    /// In the instance folder once done.
    pub marker: &'static str,
}

/// Xaero's World Map: M (Simple Voice Chat's mute) → J.
pub const XAERO_MAP: Move = Move {
    mod_id: "xaeroworldmap",
    option: "key_gui.xaero_open_map",
    from: "key.keyboard.m",
    to: "key.keyboard.j",
    marker: ".pgl-key-xaero-map",
};

/// Whether `mods_dir` holds an enabled (`*.jar`) mod with id `id`.
pub fn mod_present(mods_dir: &Path, id: &str) -> bool {
    let Ok(rd) = std::fs::read_dir(mods_dir) else {
        return false;
    };
    rd.flatten().any(|e| {
        let p = e.path();
        p.extension().is_some_and(|x| x == "jar")
            && crate::pad::fabric_mod_id(&p).is_ok_and(|got| got.as_deref() == Some(id))
    })
}

/// Applies `m` to `game_dir/options.txt` once for `instance_dir`; true when it acted this time.
pub fn apply(m: &Move, instance_dir: &Path, game_dir: &Path) -> Result<bool> {
    apply_at(
        m,
        &instance_dir.join(m.marker),
        &game_dir.join("mods"),
        game_dir,
    )
}

/// [`apply`] for a split player's own folder (`<instance>/players/<uuid>`): its own marker there, the mod looked
/// for in the instance's `mods/` (the player's is only a mount point outside the game's sandbox).
pub fn apply_for_player(m: &Move, instance_dir: &Path, player_dir: &Path) -> Result<bool> {
    let mods = instance_dir.join(".minecraft").join("mods");
    apply_at(m, &player_dir.join(m.marker), &mods, player_dir)
}

fn apply_at(m: &Move, marker: &Path, mods: &Path, game_dir: &Path) -> Result<bool> {
    if marker.exists() || !mod_present(mods, m.mod_id) {
        return Ok(false);
    }
    let path = game_dir.join("options.txt");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(crate::fsutil::io_err(&path)(e)),
    };
    if !crate::optversion::has_version(&text) {
        return Ok(false);
    }
    if let Some(new) = moved(m, &text) {
        crate::fsutil::write_atomic(&path, new.as_bytes(), 0o644)?;
    }
    crate::fsutil::write_atomic(marker, b"", 0o644)?;
    Ok(true)
}

/// `text` with `m` applied: the line changed while it says `from`, added when missing; `None` when the player chose
/// another key.
fn moved(m: &Move, text: &str) -> Option<String> {
    let mut found = false;
    let mut changed = false;
    let mut out = String::with_capacity(text.len() + 48);
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if let Some((k, v)) = body.split_once(':')
            && k == m.option
        {
            found = true;
            if v.trim() == m.from {
                out.push_str(&format!("{}:{}", m.option, m.to));
                out.push_str(&line[body.len()..]);
                changed = true;
                continue;
            }
        }
        out.push_str(line);
    }
    if !found {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("{}:{}\n", m.option, m.to));
        changed = true;
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join(".minecraft");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(
            game.join("mods").join("xaeroworldmap.jar"),
            crate::pad::tests::jar_with_id("xaeroworldmap", true),
        )
        .unwrap();
        (d, game)
    }

    fn options(game: &Path) -> String {
        std::fs::read_to_string(game.join("options.txt")).unwrap()
    }

    /// A split player's own folder (S6.7 audit: player 2 had the map on M): its own marker, the mod
    /// found in the instance's `mods/`, once.
    #[test]
    fn a_split_players_folder_gets_the_move_once() {
        let (d, _game) = setup();
        let p2 = d.path().join("players/u2");
        std::fs::create_dir_all(&p2).unwrap();
        std::fs::write(
            p2.join("options.txt"),
            "version:5023\nkey_gui.xaero_open_map:key.keyboard.m\n",
        )
        .unwrap();
        assert!(apply_for_player(&XAERO_MAP, d.path(), &p2).unwrap());
        assert_eq!(
            options(&p2),
            "version:5023\nkey_gui.xaero_open_map:key.keyboard.j\n"
        );
        assert!(p2.join(XAERO_MAP.marker).exists());
        assert!(
            !d.path().join(XAERO_MAP.marker).exists(),
            "the instance's own stays to do"
        );
        std::fs::write(
            p2.join("options.txt"),
            "version:5023\nkey_gui.xaero_open_map:key.keyboard.m\n",
        )
        .unwrap();
        assert!(!apply_for_player(&XAERO_MAP, d.path(), &p2).unwrap());
    }

    #[test]
    fn m_moves_to_j_once_and_the_rest_stays() {
        let (d, game) = setup();
        std::fs::write(
            game.join("options.txt"),
            "version:5023\r\nautoJump:true\r\nkey_gui.xaero_open_map:key.keyboard.m\r\nkey_key.mute_microphone:key.keyboard.m\r\n",
        )
        .unwrap();
        assert!(apply(&XAERO_MAP, d.path(), &game).unwrap());
        assert_eq!(
            options(&game),
            "version:5023\r\nautoJump:true\r\nkey_gui.xaero_open_map:key.keyboard.j\r\nkey_key.mute_microphone:key.keyboard.m\r\n"
        );
        // The player sets the map back to M: never moved again.
        std::fs::write(
            game.join("options.txt"),
            "version:5023\nkey_gui.xaero_open_map:key.keyboard.m\n",
        )
        .unwrap();
        assert!(!apply(&XAERO_MAP, d.path(), &game).unwrap());
        assert_eq!(
            options(&game),
            "version:5023\nkey_gui.xaero_open_map:key.keyboard.m\n"
        );
    }

    #[test]
    fn added_when_the_games_file_lacks_it() {
        let (d, game) = setup();
        std::fs::write(game.join("options.txt"), "version:5023\nautoJump:true").unwrap();
        apply(&XAERO_MAP, d.path(), &game).unwrap();
        assert_eq!(
            options(&game),
            "version:5023\nautoJump:true\nkey_gui.xaero_open_map:key.keyboard.j\n"
        );
    }

    /// The launcher's own first options (no `version:` line, the NVIDIA test machine: a key name there made the game's
    /// options fixes throw and drop the file): untouched, no marker; the start after the game wrote its file moves it.
    #[test]
    fn a_file_the_game_has_not_written_waits_for_the_games_own() {
        let (d, game) = setup();
        assert!(!apply(&XAERO_MAP, d.path(), &game).unwrap());
        assert!(!game.join("options.txt").exists());
        std::fs::write(game.join("options.txt"), "autoJump:true\nlang:pl_pl\n").unwrap();
        assert!(!apply(&XAERO_MAP, d.path(), &game).unwrap());
        assert_eq!(options(&game), "autoJump:true\nlang:pl_pl\n");
        assert!(!d.path().join(XAERO_MAP.marker).exists());
        std::fs::write(
            game.join("options.txt"),
            "version:5023\nautoJump:true\nkey_gui.xaero_open_map:key.keyboard.m\n",
        )
        .unwrap();
        assert!(apply(&XAERO_MAP, d.path(), &game).unwrap());
        assert!(options(&game).contains("key_gui.xaero_open_map:key.keyboard.j\n"));
    }

    #[test]
    fn a_players_own_key_is_kept() {
        let (d, game) = setup();
        std::fs::write(
            game.join("options.txt"),
            "version:5023\nkey_gui.xaero_open_map:key.keyboard.k\n",
        )
        .unwrap();
        assert!(apply(&XAERO_MAP, d.path(), &game).unwrap());
        assert_eq!(
            options(&game),
            "version:5023\nkey_gui.xaero_open_map:key.keyboard.k\n"
        );
    }

    #[test]
    fn nothing_without_the_map_mod() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join(".minecraft");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        assert!(!apply(&XAERO_MAP, d.path(), &game).unwrap());
        assert!(!game.join("options.txt").exists());
        assert!(!d.path().join(XAERO_MAP.marker).exists());
    }
}
