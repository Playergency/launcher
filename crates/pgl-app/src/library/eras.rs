//! Which Minecraft version is older, for every id Mojang lists (Classic, Indev, Infdev, Alpha, Beta, releases,
//! pre-releases, release candidates, both kinds of snapshot, April Fools ids), and what a version's game can read:
//! its server list, a world from another version.
//!
//! The order (never send a world to an older game, which cannot load it and may break it):
//! - releases, pre-releases, release candidates and the new snapshots (`26.1-snapshot-1`) by their numbers
//!   ([`super::version_key`]), so a maintenance release (1.16.5) stays below the next version's
//!   snapshots that came out before it;
//! - Classic, Indev, Infdev, Alpha and Beta by release time (one line of versions, all before 1.0);
//! - a weekly snapshot or an April Fools id as a snapshot of the first release after it whose numbers are above
//!   every release before it (20w45a: of 1.16.5, the first release after it above 1.16.4). Where that is not the
//!   version it led to (20w45a led to 1.17), it only counts the snapshot older than it is: a world is refused a game
//!   it could have gone to, never sent to one too old for it.
//!
//! The ids and their release times are Mojang's manifest (`version-order.txt`, oldest first, written by
//! `scripts/make-version-order.py` from the full manifest fixture). An id newer than the list that has numbers
//! (26.5) is ordered by them; any other id it does not know cannot be compared (`None`).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Every id of Mojang's manifest, oldest first.
const ORDER: &str = include_str!("version-order.txt");

/// The first version whose game keeps a server list (`servers.dat`, the Multiplayer screen's saved servers): read
/// from the client jars. From a1.2.4_01 to b1.7.3 the game keeps only the last address typed
/// (`lastServer` in `options.txt`, a direct connect); before that, and in Classic and Infdev, nothing.
pub const SERVER_LIST_SINCE: &str = "b1.8";

/// A sortable key: era 0 before 1.0 (by time), era 1 from 1.0 (numbers, stage, n).
type Key = (u8, Vec<u32>, u8, u64);

fn keys() -> &'static HashMap<&'static str, Key> {
    static KEYS: OnceLock<HashMap<&'static str, Key>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let ids: Vec<&str> = ORDER.lines().filter(|l| !l.is_empty()).collect();
        let parsed: Vec<_> = ids.iter().map(|id| super::version_key(id)).collect();
        let mut out = HashMap::new();
        let mut newest: Option<Vec<u32>> = None;
        for (i, id) in ids.iter().enumerate() {
            let key = if let Some((nums, stage, n)) = &parsed[i] {
                (1, nums.clone(), *stage, u64::from(*n))
            } else if old_era(id) {
                (0, vec![i as u32], 3, 0)
            } else {
                // A weekly snapshot or an April Fools id: a snapshot of the first later release above every
                // release before it.
                let target = (parsed[i + 1..].iter().flatten())
                    .filter(|(_, stage, _)| *stage == 3)
                    .find(|(nums, _, _)| newest.as_ref().is_none_or(|top| nums > top))
                    .map(|(nums, _, _)| nums.clone())
                    .unwrap_or_else(|| vec![u32::MAX]);
                (1, target, 0, i as u64)
            };
            if let Some((nums, 3, _)) = &parsed[i]
                && newest.as_ref().is_none_or(|top| nums > top)
            {
                newest = Some(nums.clone());
            }
            out.insert(*id, key);
        }
        out
    })
}

/// Classic, Indev, Infdev, Alpha, Beta and the first pre-classic builds.
fn old_era(id: &str) -> bool {
    ["rd-", "c0.", "in-", "inf-", "a1.", "b1."]
        .iter()
        .any(|p| id.starts_with(p))
}

fn key(id: &str) -> Option<Key> {
    let id = id.trim();
    if let Some(k) = keys().get(id) {
        return Some(k.clone());
    }
    let (nums, stage, n) = super::version_key(id)?;
    Some((1, nums, stage, u64::from(n)))
}

/// How version `a` compares with `b` (`Less`: `a` is older); `None` when one of them is not known.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    Some(key(a)?.cmp(&key(b)?))
}

/// Whether `a` is at least as new as `b`.
pub fn at_least(a: &str, b: &str) -> bool {
    matches!(compare(a, b), Some(Ordering::Greater | Ordering::Equal))
}

/// Whether version `minecraft`'s game keeps a server list. An empty version (a game not made yet: it gets the newest
/// release) has one; an id that cannot be compared has one unless it looks like Classic to Beta.
pub fn has_server_list(minecraft: &str) -> bool {
    let v = minecraft.trim();
    if v.is_empty() {
        return true;
    }
    match compare(v, SERVER_LIST_SINCE) {
        Some(o) => o != Ordering::Less,
        None => !old_era(v),
    }
}

/// The keys of a server-list entry and the first version whose game reads each, from the client jars:
/// `name` and `ip` since b1.8, `acceptTextures` (1.3), `hideAddress` (only 1.5 to 1.6.4), `icon` (1.7.2, a base64
/// PNG), `hidden` (1.19-pre1, the direct-connect history), `acceptedCodeOfConduct` (1.21.11). The file is
/// uncompressed NBT in every version (b1.8 reads it with a plain `DataInputStream`).
pub const ENTRY_KEYS: [(&str, &str, Option<&str>); 7] = [
    ("name", "b1.8", None),
    ("ip", "b1.8", None),
    ("acceptTextures", "1.3", None),
    ("hideAddress", "1.5", Some("1.6.4")),
    ("icon", "1.7.2", None),
    ("hidden", "1.19-pre1", None),
    ("acceptedCodeOfConduct", "1.21.11", None),
];

/// Whether version `minecraft`'s game reads the server-list entry key `key` (a key not in [`ENTRY_KEYS`] is kept:
/// a game reads its entries by name and skips the rest).
pub fn entry_key_read(minecraft: &str, key: &str) -> bool {
    let Some((_, since, until)) = ENTRY_KEYS.iter().find(|(k, _, _)| *k == key) else {
        return true;
    };
    let v = minecraft.trim();
    if v.is_empty() || compare(v, since).is_none() {
        return true;
    }
    at_least(v, since) && until.is_none_or(|u| at_least(u, v))
}

/// The newest version a world in the given `level.dat` storage format can have been saved by, and the oldest that
/// reads it, for a world whose `level.dat` names no version (`Version.Name` came with 15w32a): `version` 19133
/// (Anvil, 1.2.1 to 1.8.9), 19132 (McRegion, b1.3b to 1.1), none (the Alpha format, Infdev to b1.2_02); the ids
/// as Mojang lists them (its manifest has no 1.2 snapshots).
pub fn storage_range(storage: Option<i64>) -> (&'static str, &'static str) {
    match storage {
        Some(19133) => ("1.2.1", "1.8.9"),
        Some(19132) => ("b1.3b", "1.1"),
        _ => ("inf-20100618", "b1.2_02"),
    }
}

/// The version a world was last played in: its `level.dat`'s `Version.Name`, else the version of the game it is in
/// (`from`) kept within what its storage format allows (a world copied in from elsewhere may be older than its game,
/// never older than its format; a game too new for an unnamed world means it was last played up to the format's
/// last version).
pub fn world_version(named: &str, storage: Option<i64>, from: &str) -> String {
    if !named.trim().is_empty() {
        return named.trim().to_string();
    }
    let (oldest, newest) = storage_range(storage);
    if compare(from, oldest) == Some(Ordering::Less) {
        oldest.to_string()
    } else if compare(from, newest) == Some(Ordering::Greater) || compare(from, newest).is_none() {
        newest.to_string()
    } else {
        from.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Ordering::{Equal, Less};

    #[test]
    fn every_kind_of_id_is_ordered() {
        for (a, b, o) in [
            ("rd-132211", "c0.30_01c", Less),
            ("c0.30_01c", "inf-20100618", Less),
            ("a1.2.6", "b1.0", Less),
            ("b1.7.3", "b1.8", Less),
            ("b1.8.1", "1.0", Less),
            ("1.2.5", "1.3", Less),
            ("1.14 Pre-Release 1", "1.14", Less),
            ("1.20.6-rc1", "1.20.6", Less),
            // A maintenance release after the next version's snapshots stays below them only where it is the
            // snapshot's own release (safe side), and a snapshot sits above the release before it.
            ("1.16.4", "20w45a", Less),
            ("20w45a", "1.17", Less),
            ("1.6.2", "13w36a", Less),
            ("13w36a", "1.7.2", Less),
            ("13w41a", "1.7.2", Less),
            ("26.1-snapshot-1", "26.1", Less),
            ("26.3", "26.4-pre-1", Less),
            // Newer than the list: by numbers.
            ("26.4-pre-1", "26.4", Less),
            ("26.4", "26.5", Less),
            ("1.21.4", "1.21.4", Equal),
            ("1.21", "1.21.0", Equal),
        ] {
            assert_eq!(compare(a, b), Some(o), "{a} vs {b}");
            assert_eq!(compare(b, a), Some(o.reverse()), "{b} vs {a}");
        }
        assert_eq!(compare("my-own-build", "1.21"), None);
    }

    /// Read from the client jars: `servers.dat` in b1.8 and every later jar, in none before.
    #[test]
    fn the_server_list_starts_with_beta_1_8() {
        for v in [
            "b1.8",
            "b1.8.1",
            "1.0",
            "1.2.5",
            "13w41a",
            "1.8.9",
            "1.21.4",
            "26.3",
            "26.1-snapshot-1",
            "",
            "26.9",
        ] {
            assert!(has_server_list(v), "{v}");
        }
        for v in [
            "rd-132211",
            "c0.30_01c",
            "inf-20100618",
            "a1.0.15",
            "a1.2.6",
            "b1.0",
            "b1.7.3",
            "b1.3_01",
        ] {
            assert!(!has_server_list(v), "{v}");
        }
    }

    #[test]
    fn each_entry_key_is_read_from_its_version_on() {
        assert!(entry_key_read("b1.8", "name") && entry_key_read("b1.8", "ip"));
        assert!(
            !entry_key_read("1.2.5", "acceptTextures") && entry_key_read("1.3", "acceptTextures")
        );
        assert!(!entry_key_read("1.4.7", "hideAddress") && entry_key_read("1.5.2", "hideAddress"));
        assert!(entry_key_read("1.6.4", "hideAddress") && !entry_key_read("1.7.10", "hideAddress"));
        assert!(!entry_key_read("1.6.4", "icon") && entry_key_read("1.7.10", "icon"));
        assert!(!entry_key_read("1.18.2", "hidden") && entry_key_read("1.19", "hidden"));
        assert!(
            !entry_key_read("1.21.10", "acceptedCodeOfConduct")
                && entry_key_read("26.3", "acceptedCodeOfConduct")
        );
        assert!(entry_key_read("b1.8", "somethingNew"));
    }

    #[test]
    fn an_unnamed_world_is_dated_by_its_game_within_its_format() {
        assert_eq!(world_version("1.21.4", Some(19133), "1.12.2"), "1.21.4");
        assert_eq!(world_version("", Some(19133), "1.7.10"), "1.7.10");
        assert_eq!(world_version("", Some(19133), "1.21.4"), "1.8.9");
        assert_eq!(world_version("", Some(19132), "b1.7.3"), "b1.7.3");
        assert_eq!(world_version("", Some(19132), "a1.2.6"), "b1.3b");
        assert_eq!(world_version("", None, "a1.2.6"), "a1.2.6");
        assert_eq!(world_version("", None, "1.21.4"), "b1.2_02");
    }
}
