//! Steam's per-account `config/localconfig.vdf` (text KeyValues): what Steam keeps per game on this machine, play time
//! among it (`Playtime` in minutes, `LastPlayed`). A shortcut's entry sits under
//! `UserLocalConfigStore/Software/Valve/Steam/apps` keyed by its appid as a signed 32-bit number. A shortcut whose
//! appid changes (the test build's move, `shortcut::migrate_legacy_exe`) would leave its play time under the old key,
//! so that entry is renamed to the new appid: every other byte of the file is kept. Steam also keeps a second entry
//! per shortcut under the unsigned appid with only its caches (`BadgeData`, `perfreporting`); the old appid's goes.

use super::input::tokens;

pub const FILE: &str = "localconfig.vdf";
/// The pristine original, written once before our first change (the backup rule of `shortcut::backup_named`).
pub const BACKUP: &str = "localconfig.vdf.pgl-bak";
const APPS: [&str; 5] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];

/// A shortcut appid as localconfig.vdf's key: the signed 32-bit number.
pub fn app_key(appid: u32) -> String {
    (appid as i32).to_string()
}

/// What Steam keeps under an unsigned appid key beside the signed one (the badge cache, the frame-time reports):
/// nothing of the player's, so the old appid's block of only these is removed with the move.
const CACHE_ONLY: [&str; 2] = ["BadgeData", "perfreporting"];

/// An `apps` child block: its key, where its key and its closing brace are, its direct children's keys.
struct AppBlock {
    key: String,
    key_at: usize,
    close_at: usize,
    children: Vec<String>,
}

fn app_blocks(text: &str) -> Result<Vec<AppBlock>, String> {
    let t = tokens(text)?;
    let mut path: Vec<&str> = Vec::new();
    let mut out: Vec<AppBlock> = Vec::new();
    let in_apps = |path: &[&str]| {
        path.len() == APPS.len()
            && path
                .iter()
                .zip(APPS)
                .all(|(p, a)| p.eq_ignore_ascii_case(a))
    };
    let mut i = 0;
    while i < t.len() {
        let (quoted, s, at) = &t[i];
        if !quoted {
            if s != "}" {
                return Err(format!("unexpected {s:?}"));
            }
            path.pop().ok_or("unbalanced }")?;
            if in_apps(&path)
                && let Some(b) = out.last_mut()
            {
                b.close_at = *at;
            }
            i += 1;
            continue;
        }
        // A direct child of an apps block.
        if path.len() == APPS.len() + 1
            && in_apps(&path[..APPS.len()])
            && let Some(b) = out.last_mut()
        {
            b.children.push(s.clone());
        }
        match t.get(i + 1) {
            Some((false, b, _)) if b == "{" => {
                if in_apps(&path) {
                    out.push(AppBlock {
                        key: s.clone(),
                        key_at: *at,
                        close_at: 0,
                        children: Vec::new(),
                    });
                }
                path.push(s);
                i += 2;
            }
            Some((true, _, _)) => i += 2,
            _ => return Err(format!("no value for {s:?}")),
        }
    }
    if !path.is_empty() {
        return Err("missing }".into());
    }
    Ok(out)
}

/// `text` after a shortcut's appid changed from `old` to `new`, or `None` when there is nothing to do. The signed key's
/// entry (play time) is renamed to the new appid, unless `new` has one already (never two entries for one appid, never
/// a merge). The old unsigned key's entry is removed when it holds only Steam's caches ([`CACHE_ONLY`]); anything
/// else there is left alone. Every other byte of the file is kept.
pub fn with_app_renamed(text: &str, old: u32, new: u32) -> Result<Option<String>, String> {
    if old == new {
        return Ok(None);
    }
    let blocks = app_blocks(text)?;
    let (old_key, new_key) = (app_key(old), app_key(new));
    // (start, end, replacement), applied from the end so earlier offsets stay right.
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    if !blocks.iter().any(|b| b.key == new_key)
        && let Some(b) = blocks.iter().find(|b| b.key == old_key)
    {
        let quoted_old = format!("\"{old_key}\"");
        if !text[b.key_at..].starts_with(&quoted_old) {
            return Err("the old entry's key is written with escapes".into());
        }
        edits.push((
            b.key_at,
            b.key_at + quoted_old.len(),
            format!("\"{new_key}\""),
        ));
    }
    let unsigned = old.to_string();
    if unsigned != old_key
        && let Some(b) = blocks.iter().find(|b| b.key == unsigned)
        && b.children
            .iter()
            .all(|c| CACHE_ONLY.iter().any(|k| k.eq_ignore_ascii_case(c)))
    {
        // The whole lines: from the key's line start (when only indentation is before it) to the brace's line end.
        let line = text[..b.key_at].rfind('\n').map_or(0, |n| n + 1);
        let start = if text[line..b.key_at].trim().is_empty() {
            line
        } else {
            b.key_at
        };
        let mut end = b.close_at + 1;
        if text[end..].starts_with('\n') {
            end += 1;
        }
        edits.push((start, end, String::new()));
    }
    if edits.is_empty() {
        return Ok(None);
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = text.to_string();
    for (start, end, with) in edits {
        out.replace_range(start..end, &with);
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE_TEXT: &str = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"10\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"Playtime\"\t\t\"4721\"\n\t\t\t\t\t}\n\t\t\t\t\t\"-1309527065\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1797713594\"\n\t\t\t\t\t\t\"Playtime\"\t\t\"2\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n\t\"friends\"\n\t{\n\t\t\"-1309527065\"\n\t\t{\n\t\t}\n\t}\n}\n";

    #[test]
    fn a_shortcut_s_play_time_follows_its_new_appid() {
        // A real pair: the old entry's appid 2985440231 is "-1309527065" here; the new one 3211323189.
        assert_eq!(app_key(2_985_440_231), "-1309527065");
        assert_eq!(app_key(10), "10");
        let new = with_app_renamed(FILE_TEXT, 2_985_440_231, 3_211_323_189)
            .unwrap()
            .expect("renamed");
        assert_eq!(
            new,
            FILE_TEXT.replacen(
                "\"-1309527065\"",
                &format!("\"{}\"", app_key(3_211_323_189)),
                1
            ),
            "only the apps entry's key changes; the same number elsewhere stays"
        );
        // Again: nothing more to carry (the new key is there, the old one gone).
        assert_eq!(
            with_app_renamed(&new, 2_985_440_231, 3_211_323_189).unwrap(),
            None
        );
    }

    #[test]
    fn the_old_appid_s_cache_entry_goes_and_nothing_else() {
        // As on the Deck: the unsigned key holds only Steam's caches, the signed one the play time.
        let cache = "\t\t\t\t\t\"2985440231\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"BadgeData\"\t\t\"020000000833\"\n\t\t\t\t\t\t\"perfreporting\"\n\t\t\t\t\t\t{\n\t\t\t\t\t\t\t\"weekstart\"\t\t\"1796380997\"\n\t\t\t\t\t\t}\n\t\t\t\t\t}\n";
        let at = FILE_TEXT.find("\t\t\t\t\t\"-1309527065\"").unwrap();
        let with_cache = format!("{}{cache}{}", &FILE_TEXT[..at], &FILE_TEXT[at..]);
        let new = with_app_renamed(&with_cache, 2_985_440_231, 3_211_323_189)
            .unwrap()
            .expect("changed");
        let want = FILE_TEXT.replacen(
            "\"-1309527065\"",
            &format!("\"{}\"", app_key(3_211_323_189)),
            1,
        );
        assert_eq!(
            new, want,
            "the cache block's lines gone, the play time renamed"
        );
        // Only the cache: the block goes even when the play time cannot be carried (the new appid has one).
        let both = with_cache.replace("\"10\"", &format!("\"{}\"", app_key(3_211_323_189)));
        let only = with_app_renamed(&both, 2_985_440_231, 3_211_323_189)
            .unwrap()
            .expect("changed");
        assert!(!only.contains("BadgeData") && only.contains("\"-1309527065\""));
        // Anything else under the unsigned key (not a cache): left as it is.
        let kept = with_cache.replace("\"BadgeData\"", "\"Playtime\"");
        let out = with_app_renamed(&kept, 2_985_440_231, 3_211_323_189)
            .unwrap()
            .expect("renamed");
        assert!(out.contains("\"2985440231\""));
    }

    #[test]
    fn nothing_is_carried_without_an_entry_or_onto_one() {
        assert_eq!(
            with_app_renamed(FILE_TEXT, 2_000_000_000, 3_211_323_189).unwrap(),
            None
        );
        // The new appid has an entry already (played meanwhile): never merged, never two.
        let both = FILE_TEXT.replace("\"10\"", &format!("\"{}\"", app_key(3_211_323_189)));
        assert_eq!(
            with_app_renamed(&both, 2_985_440_231, 3_211_323_189).unwrap(),
            None
        );
        assert!(with_app_renamed("\"a\"\n{\n", 1, 2).is_err());
        assert!(with_app_renamed("}", 1, 2).is_err());
    }
}
