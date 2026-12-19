//! Xaero's Minimap and World Map keep their data per world and per server in the game folder:
//! `xaero/minimap/<key>/` (waypoints) and `xaero/world-map/<key>/` (map tiles). When a world's folder or a
//! server's address changes, or either goes to another game, the data follows here, so the waypoints and the map
//! are still there the next time the player joins.
//!
//! The keys are the mods' own, read from their jars (`xaerominimap-fabric-26.3-26.6.3`,
//! `xaeroworldmap-fabric-26.3-1.47.3`: `MinimapWorldStateUpdater.getAutoRootContainerPath`,
//! `MapProcessor.getMainId`, `MapWorld.convertWorldFolderToRootId`):
//! - singleplayer: the world's FOLDER name (never its LevelName), escaped;
//! - multiplayer: `Multiplayer_` + the server's ADDRESS without its port (never its name), escaped.
//!
//! The mods match an existing folder ignoring case; so does this. A folder already at the new key is never
//! overwritten or merged: it stays as it is and the old data stays where it was.

use std::path::{Path, PathBuf};

/// The two mods' data folders under the game folder, each with its own key.
const KINDS: [Kind; 2] = [Kind::Minimap, Kind::WorldMap];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Minimap,
    WorldMap,
}

impl Kind {
    fn dir(self, game: &Path) -> PathBuf {
        game.join("xaero").join(match self {
            Kind::Minimap => "minimap",
            Kind::WorldMap => "world-map",
        })
    }
}

/// What the data is keyed by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of<'a> {
    /// A singleplayer world, by its folder name in `saves/`.
    World(&'a str),
    /// A server, by its address as `servers.dat` has it (`ip`).
    Server(&'a str),
}

impl Of<'_> {
    fn key(self, kind: Kind) -> String {
        match (self, kind) {
            (Of::World(folder), Kind::Minimap) => minimap_world_key(folder),
            (Of::World(folder), Kind::WorldMap) => world_map_world_key(folder),
            (Of::Server(address), Kind::Minimap) => minimap_server_key(address),
            (Of::Server(address), Kind::WorldMap) => world_map_server_key(address),
        }
    }
}

/// Minimap, a world folder (key version 4).
pub fn minimap_world_key(folder: &str) -> String {
    folder
        .replace('_', "%us%")
        .replace('/', "%fs%")
        .replace('\\', "%bs%")
        .replace('[', "%lb%")
        .replace(']', "%rb%")
}

/// World Map, a world folder (key version 5).
pub fn world_map_world_key(folder: &str) -> String {
    let id = folder.replace('_', "^us^");
    let id = if id.starts_with("Multiplayer_") || id.starts_with("Realms_") {
        format!("^e^{id}")
    } else {
        id
    };
    id.replace('[', "%lb%").replace(']', "%rb%")
}

/// The address part both mods share: the port dropped (an IPv6 address with several `:` keeps everything up to its
/// last `]:`), every trailing dot dropped, the brackets removed, `:` made `.`.
fn host_part(address: &str) -> String {
    let mut a = address.to_string();
    let cut = if a.find(':') != a.rfind(':') {
        a.rfind("]:").map_or(0, |i| i + 1)
    } else {
        a.find(':').unwrap_or(0)
    };
    if cut > 0 {
        a.truncate(cut);
    }
    while a.ends_with('.') {
        a.pop();
    }
    a.replace(['[', ']'], "").replace(':', ".")
}

/// Both mods' last steps: trimmed, trailing dots made `,`, an empty one named.
fn finish(a: &str) -> String {
    let a = a.trim();
    let bare = a.trim_end_matches('.');
    let dots = a.len() - bare.len();
    let a = format!("{bare}{}", ",".repeat(dots));
    if a.is_empty() {
        "Multiplayer_Empty Address".into()
    } else {
        format!("Multiplayer_{a}")
    }
}

/// Minimap, a server (key version 4).
pub fn minimap_server_key(address: &str) -> String {
    let a = host_part(address)
        .replace('_', "%us%")
        .replace('/', "%fs%")
        .replace('\\', "%bs%");
    finish(&a)
}

/// World Map, a server (key version 5).
pub fn world_map_server_key(address: &str) -> String {
    finish(&host_part(address))
}

/// The folder in `dir` named `key`, ignoring case, as the mods find it.
fn existing(dir: &Path, key: &str) -> Option<PathBuf> {
    let exact = dir.join(key);
    if std::fs::symlink_metadata(&exact).is_ok_and(|m| m.is_dir()) {
        return Some(exact);
    }
    let lower = key.to_lowercase();
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
        (is_dir && e.file_name().to_string_lossy().to_lowercase() == lower).then(|| e.path())
    })
}

/// Whether game folder `game` has Xaero's Minimap or World Map (an enabled jar in `mods/`). Xaero's mods exist only
/// for the versions with a mod loader they support, so a game without them (a vanilla game, Beta, Alpha) gets no
/// map data: it could not use it.
pub fn installed(game: &Path) -> bool {
    std::fs::read_dir(game.join("mods")).is_ok_and(|dir| {
        dir.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            name.starts_with("xaero") && name.ends_with(".jar")
        })
    })
}

/// Makes the data of `from` in game folder `from_game` follow to `to` in `to_game`: copied (`moving` false: the
/// old data stays too, as when another server of the list still has the old address) or moved. Nothing to do
/// where the key does not change in the same game, where there is no data, or where the new key's folder is
/// there already (never merged, never overwritten). Returns the folders written.
pub fn follow(
    from_game: &Path,
    from: Of<'_>,
    to_game: &Path,
    to: Of<'_>,
    moving: bool,
) -> std::io::Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    // Another game without Xaero's mods gets nothing, and a move leaves the data where it was.
    if !same_dir(from_game, to_game) && !installed(to_game) {
        return Ok(written);
    }
    for kind in KINDS {
        let (old_key, new_key) = (from.key(kind), to.key(kind));
        let (src_dir, dst_dir) = (kind.dir(from_game), kind.dir(to_game));
        let same_game = same_dir(from_game, to_game);
        if same_game && old_key.eq_ignore_ascii_case(&new_key) {
            continue;
        }
        let Some(src) = existing(&src_dir, &old_key) else {
            continue;
        };
        if existing(&dst_dir, &new_key).is_some() {
            continue;
        }
        std::fs::create_dir_all(&dst_dir)?;
        let dst = dst_dir.join(&new_key);
        if moving && same_game {
            std::fs::rename(&src, &dst)?;
        } else {
            let part = dst_dir.join(format!(".{new_key}.pgl-part"));
            let _ = std::fs::remove_dir_all(&part);
            let mut skipped = Vec::new();
            super::worlds::copy_tree(&src, &part, &mut skipped)?;
            std::fs::rename(&part, &dst)?;
            if moving {
                std::fs::remove_dir_all(&src)?;
            }
        }
        written.push(dst);
    }
    Ok(written)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_keys_are_the_folder_name_escaped_as_each_mod_does() {
        assert_eq!(minimap_world_key("New World"), "New World");
        assert_eq!(minimap_world_key("my_world [2]"), "my%us%world %lb%2%rb%");
        assert_eq!(world_map_world_key("my_world [2]"), "my^us^world %lb%2%rb%");
        assert_eq!(world_map_world_key("Realms"), "Realms");
    }

    #[test]
    fn server_keys_are_the_address_without_its_port_never_the_name() {
        for (address, minimap, world_map) in [
            (
                "mc.playergency.com",
                "Multiplayer_mc.playergency.com",
                "Multiplayer_mc.playergency.com",
            ),
            (
                "mc.playergency.com:25570",
                "Multiplayer_mc.playergency.com",
                "Multiplayer_mc.playergency.com",
            ),
            (
                "Host_Name.org.",
                "Multiplayer_Host%us%Name.org",
                "Multiplayer_Host_Name.org",
            ),
            (
                "192.168.1.20:25565",
                "Multiplayer_192.168.1.20",
                "Multiplayer_192.168.1.20",
            ),
            (
                "[2001:db8::1]:25565",
                "Multiplayer_2001.db8..1",
                "Multiplayer_2001.db8..1",
            ),
            (
                "2001:db8::1",
                "Multiplayer_2001.db8..1",
                "Multiplayer_2001.db8..1",
            ),
            (" a. ", "Multiplayer_a,", "Multiplayer_a,"),
            ("", "Multiplayer_Empty Address", "Multiplayer_Empty Address"),
        ] {
            assert_eq!(minimap_server_key(address), minimap, "{address:?}");
            assert_eq!(world_map_server_key(address), world_map, "{address:?}");
        }
    }

    fn data(game: &Path, kind: &str, key: &str) -> PathBuf {
        let dir = game.join("xaero").join(kind).join(key);
        std::fs::create_dir_all(dir.join("dim%0")).unwrap();
        std::fs::write(dir.join("dim%0").join("waypoints.txt"), key).unwrap();
        dir
    }

    #[test]
    fn a_server_address_change_moves_the_data_only_when_the_key_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        data(&game, "minimap", "Multiplayer_old.example.org");
        data(&game, "world-map", "Multiplayer_old.example.org");
        // A port change keeps the key: nothing moves.
        let moved = follow(
            &game,
            Of::Server("old.example.org"),
            &game,
            Of::Server("old.example.org:25570"),
            true,
        )
        .unwrap();
        assert!(moved.is_empty());
        // A new host moves both folders.
        let moved = follow(
            &game,
            Of::Server("old.example.org"),
            &game,
            Of::Server("new.example.org"),
            true,
        )
        .unwrap();
        assert_eq!(moved.len(), 2);
        for kind in ["minimap", "world-map"] {
            let x = game.join("xaero").join(kind);
            assert!(!x.join("Multiplayer_old.example.org").exists());
            let file = x.join("Multiplayer_new.example.org/dim%0/waypoints.txt");
            assert_eq!(
                std::fs::read_to_string(file).unwrap(),
                "Multiplayer_old.example.org"
            );
        }
    }

    /// Game folder `game` with Xaero's Minimap installed.
    fn with_xaero(game: &Path) {
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(game.join("mods/xaerominimap-fabric-26.3-26.6.3.jar"), "jar").unwrap();
    }

    /// The map data goes only to a game that has Xaero's mods (a vanilla, Beta or Alpha game has
    /// none); a move there leaves it where it was. A disabled jar does not count.
    #[test]
    fn data_goes_only_to_a_game_with_xaero() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        data(&a, "minimap", "Multiplayer_mc.playergency.com");
        std::fs::create_dir_all(b.join("mods")).unwrap();
        std::fs::write(b.join("mods/xaerominimap.jar.disabled"), "jar").unwrap();
        let of = Of::Server("mc.playergency.com");
        assert!(follow(&a, of, &b, of, true).unwrap().is_empty());
        assert!(
            a.join("xaero/minimap/Multiplayer_mc.playergency.com")
                .is_dir()
        );
        assert!(!b.join("xaero").exists());
        with_xaero(&b);
        assert_eq!(follow(&a, of, &b, of, true).unwrap().len(), 1);
        assert!(
            b.join("xaero/minimap/Multiplayer_mc.playergency.com")
                .is_dir()
        );
    }

    #[test]
    fn data_goes_to_another_game_and_never_over_what_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        with_xaero(&b);
        data(&a, "minimap", "My%us%World");
        data(&a, "world-map", "My^us^World");
        // The world copied under another folder name: copied under its new keys, the old data stays.
        let written = follow(
            &a,
            Of::World("My_World"),
            &b,
            Of::World("My_World (2)"),
            false,
        )
        .unwrap();
        assert_eq!(written.len(), 2);
        assert!(
            b.join("xaero/minimap/My%us%World (2)/dim%0/waypoints.txt")
                .is_file()
        );
        assert!(
            b.join("xaero/world-map/My^us^World (2)/dim%0/waypoints.txt")
                .is_file()
        );
        assert!(a.join("xaero/minimap/My%us%World").is_dir());
        // A server moved to a game that has data under its key already: that data is kept as it was.
        data(&a, "minimap", "Multiplayer_mc.playergency.com");
        let there = data(&b, "minimap", "MULTIPLAYER_MC.PLAYERGENCY.COM");
        std::fs::write(there.join("dim%0").join("waypoints.txt"), "theirs").unwrap();
        let written = follow(
            &a,
            Of::Server("mc.playergency.com"),
            &b,
            Of::Server("mc.playergency.com"),
            true,
        )
        .unwrap();
        assert!(written.is_empty());
        assert_eq!(
            std::fs::read_to_string(there.join("dim%0").join("waypoints.txt")).unwrap(),
            "theirs"
        );
        assert!(
            a.join("xaero/minimap/Multiplayer_mc.playergency.com")
                .is_dir()
        );
        // Moved to a game without it: it leaves the first game.
        let c = tmp.path().join("c");
        with_xaero(&c);
        let written = follow(
            &a,
            Of::Server("mc.playergency.com"),
            &c,
            Of::Server("mc.playergency.com"),
            true,
        )
        .unwrap();
        assert_eq!(written.len(), 1);
        assert!(
            !a.join("xaero/minimap/Multiplayer_mc.playergency.com")
                .exists()
        );
        assert!(
            c.join("xaero/minimap/Multiplayer_mc.playergency.com/dim%0/waypoints.txt")
                .is_file()
        );
    }
}
