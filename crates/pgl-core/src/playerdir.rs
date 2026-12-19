//! A split player's own game folder (`<instance>/players/<uuid>`) made the pack's game, as the pack's own
//! `.minecraft` is (S6.7 audit at the TV PC: player 2 had mod settings of their own defaults, no
//! comfortable first options and the tutorial toasts). The rule: what the pack and the launcher define is applied
//! to every player's folder once, the way the primary got it; what is personal (the account, skin, servers the
//! player added, map data, controls and options the player changed afterwards) stays the player's.
//!
//! The mods, resource packs and shader packs are the instance's own folders, bound read-only into each player's
//! sandbox (`split::SHARED_RO`): outside the sandbox the player's `mods/`, `resourcepacks/` and `shaderpacks/` are
//! empty mount points by design. The other steps live with their own modules: the pack's shader and resource pack
//! choice in `packact::apply_to_player`, the map key in `modkeys::apply_for_player`, the language in `gamelang`.

use std::path::Path;

/// Once [`seed_config`] has copied the pack's mod settings into a player's folder.
pub const CONFIG_MARKER: &str = ".pgl-config-seeded";
/// Once [`comfort_once`] has written the comfortable first options into a player's folder.
pub const COMFORT_MARKER: &str = ".pgl-comfort";
/// The most a config copy takes (all files together): mod settings are small; anything larger is no setting.
const CONFIG_MAX_BYTES: u64 = 16 << 20;

/// The pack's mod settings (`<instance>/.minecraft/config/`, every regular file below it, links skipped) copied
/// into `player_dir/config/` once, over what the player's folder has there: the mods' own defaults its first start
/// wrote are not the pack's. Afterwards the player's changes stay (the marker). `true` when it copied.
pub fn seed_config(instance_dir: &Path, player_dir: &Path) -> std::io::Result<bool> {
    let marker = player_dir.join(CONFIG_MARKER);
    if marker.exists() {
        return Ok(false);
    }
    let from = instance_dir.join(".minecraft").join("config");
    let mut files = Vec::new();
    let mut total = 0u64;
    walk(&from, Path::new(""), &mut files, &mut total)?;
    for rel in &files {
        let to = player_dir.join("config").join(rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Never write through a link the player's folder has in its place.
        if std::fs::symlink_metadata(&to).is_ok_and(|m| m.file_type().is_symlink()) {
            std::fs::remove_file(&to)?;
        }
        let bytes = std::fs::read(from.join(rel))?;
        crate::fsutil::write_atomic(&to, &bytes, 0o644).map_err(std::io::Error::other)?;
    }
    crate::fsutil::write_atomic(&marker, b"", 0o644).map_err(std::io::Error::other)?;
    Ok(true)
}

fn walk(
    root: &Path,
    rel: &Path,
    out: &mut Vec<std::path::PathBuf>,
    total: &mut u64,
) -> std::io::Result<()> {
    let rd = match std::fs::read_dir(root.join(rel)) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for e in rd.flatten() {
        let t = e.file_type()?;
        let r = rel.join(e.file_name());
        if t.is_dir() {
            walk(root, &r, out, total)?;
        } else if t.is_file() {
            *total += e.metadata()?.len();
            if *total > CONFIG_MAX_BYTES {
                return Err(std::io::Error::other("the pack's config folder is too big"));
            }
            out.push(r);
        }
    }
    Ok(())
}

/// The comfortable first options (`comfort::defaults`, as a new game of the pack got them) written into a
/// player's folder once, with `comfort`'s own rule (only where a key is missing or at vanilla's default).
pub fn comfort_once(player_dir: &Path, pairs: &[(&str, String)]) -> std::io::Result<bool> {
    let marker = player_dir.join(COMFORT_MARKER);
    if marker.exists() {
        return Ok(false);
    }
    crate::comfort::write(player_dir, pairs)?;
    crate::fsutil::write_atomic(&marker, b"", 0o644).map_err(std::io::Error::other)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_packs_config_is_copied_once_over_the_mods_own_defaults() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join(".minecraft/config");
        std::fs::create_dir_all(cfg.join("jade")).unwrap();
        std::fs::write(
            cfg.join("voxy-config.json"),
            "{\"section_render_distance\":16.0}",
        )
        .unwrap();
        std::fs::write(cfg.join("jade/jade.json"), "{\"pack\":1}").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", cfg.join("link")).unwrap();
        let p2 = d.path().join("players/u2");
        std::fs::create_dir_all(p2.join("config")).unwrap();
        std::fs::write(
            p2.join("config/voxy-config.json"),
            "{\"section_render_distance\":4.0}",
        )
        .unwrap();
        std::fs::write(p2.join("config/own.json"), "{}").unwrap();
        assert!(seed_config(d.path(), &p2).unwrap());
        assert_eq!(
            std::fs::read_to_string(p2.join("config/voxy-config.json")).unwrap(),
            "{\"section_render_distance\":16.0}"
        );
        assert_eq!(
            std::fs::read_to_string(p2.join("config/jade/jade.json")).unwrap(),
            "{\"pack\":1}"
        );
        assert!(
            p2.join("config/own.json").exists(),
            "a file the pack has not stays"
        );
        assert!(!p2.join("config/link").exists(), "links are never copied");
        // The player changes a setting afterwards: kept.
        std::fs::write(
            p2.join("config/voxy-config.json"),
            "{\"section_render_distance\":8.0}",
        )
        .unwrap();
        assert!(!seed_config(d.path(), &p2).unwrap());
        assert_eq!(
            std::fs::read_to_string(p2.join("config/voxy-config.json")).unwrap(),
            "{\"section_render_distance\":8.0}"
        );
    }

    #[test]
    fn comfortable_options_are_written_once() {
        let d = tempfile::tempdir().unwrap();
        let pairs = crate::comfort::defaults(crate::comfort::Profile::PadTv, 16_000);
        std::fs::write(d.path().join("options.txt"), "tutorialStep:movement\n").unwrap();
        assert!(comfort_once(d.path(), &pairs).unwrap());
        let text = std::fs::read_to_string(d.path().join("options.txt")).unwrap();
        assert!(
            text.contains("tutorialStep:none") && text.contains("autoJump:true"),
            "{text}"
        );
        // The player sets the tutorial back on (vanilla's value): it stays.
        std::fs::write(d.path().join("options.txt"), "tutorialStep:movement\n").unwrap();
        assert!(!comfort_once(d.path(), &pairs).unwrap());
        assert_eq!(
            std::fs::read_to_string(d.path().join("options.txt")).unwrap(),
            "tutorialStep:movement\n"
        );
    }
}
