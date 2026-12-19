//! The game's language follows the launcher's: every pack has „Język gry”, by default
//! „Jak w launcherze” (`InstanceConfig::game_lang` = `None`). Before every start – single play and every split
//! player – the launcher writes Minecraft's `lang:` into the game folder's `options.txt` and remembers what it wrote
//! there ([`MARKER`]). A player who changes the language in game leaves an `options.txt` that differs from what the
//! launcher last wrote: the next start notices ([`detect`]), keeps that language and the pack's setting becomes it,
//! instead of writing over it. Zaawansowane puts it back to „Jak w launcherze” or picks a language.
//!
//! Minecraft's codes are lower case since 1.11 (`pl_pl`); 1.1 to 1.10 spelled them `pl_PL` ([`spelled_for`]). The
//! launcher keeps them lower case and compares without case.

use std::path::Path;

/// What the launcher last wrote as `lang:` into a game folder's `options.txt` (one line, the code).
pub const MARKER: &str = ".pgl-lang";
/// The game's options, in the game folder.
pub const OPTIONS: &str = "options.txt";
/// Minecraft's own default language: an `options.txt` that names it says nothing about a player's choice.
pub const GAME_DEFAULT: &str = "en_us";

/// The Minecraft code of a launcher language (`settings::lang_code`: `pl`, `en`); anything else is English.
pub fn code_of_launcher(lang: &str) -> &'static str {
    match lang {
        "pl" => "pl_pl",
        _ => "en_us",
    }
}

/// A language code Minecraft could have written: `xx_yy` style, ASCII letters, digits and `_`, at most 16.
pub fn valid_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 16
        && code.contains('_')
        && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The language a start writes: the pack's own, else the launcher's.
pub fn wanted(pack: Option<&str>, launcher: &str) -> String {
    match pack {
        Some(c) if valid_code(c) => c.to_ascii_lowercase(),
        _ => code_of_launcher(launcher).to_string(),
    }
}

/// `code` as `minecraft` spells it: `pl_PL` for 1.1 to 1.10, lower case otherwise (1.11 and later, the year-named
/// versions, Alpha and Beta, which ignore the line).
pub fn spelled_for(code: &str, minecraft: &str) -> String {
    let code = code.to_ascii_lowercase();
    let minor = minecraft
        .strip_prefix("1.")
        .and_then(|r| r.split(['.', '-', ' ']).next())
        .and_then(|m| m.parse::<u32>().ok());
    match (minor, code.split_once('_')) {
        (Some(m), Some((a, b))) if m < 11 => format!("{a}_{}", b.to_ascii_uppercase()),
        _ => code,
    }
}

/// The `lang:` value of an `options.txt` text.
fn lang_in(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("lang:"))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// The language the player chose in game since the launcher last wrote one, lower case: `options.txt` names a
/// language that differs from [`MARKER`]. A missing line is no choice. A folder the launcher never wrote (a pack
/// played before this feature) counts a language other than the game's default and other than `ours` (what this
/// start would write) as the player's.
pub fn detect(game_dir: &Path, ours: &str) -> Option<String> {
    let text = std::fs::read_to_string(game_dir.join(OPTIONS)).ok()?;
    let now = lang_in(&text)?.to_ascii_lowercase();
    if !valid_code(&now) {
        return None;
    }
    let last = std::fs::read_to_string(game_dir.join(MARKER))
        .ok()
        .map(|m| m.trim().to_ascii_lowercase());
    let changed = match last {
        Some(last) => last != now,
        None => now != GAME_DEFAULT && now != ours.to_ascii_lowercase(),
    };
    changed.then_some(now)
}

/// Writes `lang:<code>` (as `minecraft` spells it) into `game_dir`'s `options.txt` – the line replaced or appended,
/// every other line kept, a missing file made with the one line – and remembers it in [`MARKER`].
pub fn write(game_dir: &Path, code: &str, minecraft: &str) -> std::io::Result<()> {
    let spelled = spelled_for(code, minecraft);
    let path = game_dir.join(OPTIONS);
    let old = match std::fs::read_to_string(&path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let text = old.as_deref().unwrap_or("");
    let mut out = String::with_capacity(text.len() + 16);
    let mut done = false;
    for line in text.lines() {
        if line.starts_with("lang:") {
            if !done {
                out.push_str(&format!("lang:{spelled}\n"));
                done = true;
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !done {
        out.push_str(&format!("lang:{spelled}\n"));
    }
    if old.as_deref() != Some(out.as_str()) {
        crate::fsutil::write_atomic(&path, out.as_bytes(), 0o644).map_err(std::io::Error::other)?;
    }
    crate::fsutil::write_atomic(
        &game_dir.join(MARKER),
        format!("{}\n", code.to_ascii_lowercase()).as_bytes(),
        0o644,
    )
    .map_err(std::io::Error::other)
}

/// One start's language step over its game folders (single play: one; split: every player's, player 1 first):
/// the first in-game change found becomes the pack's language (returned, for the caller to save), then every
/// folder gets the language the pack now wants. A folder that cannot be written is reported, never fatal.
pub fn prepare(
    dirs: &[&Path],
    pack: Option<&str>,
    launcher: &str,
    minecraft: &str,
) -> (Option<String>, Vec<String>) {
    let ours = wanted(pack, launcher);
    let found = dirs.iter().find_map(|d| detect(d, &ours));
    let code = match &found {
        Some(c) => c.clone(),
        None => ours,
    };
    let errors = dirs
        .iter()
        .filter_map(|d| {
            write(d, &code, minecraft)
                .err()
                .map(|e| format!("{}: {e}", d.display()))
        })
        .collect();
    (found, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(dir: &Path) -> String {
        std::fs::read_to_string(dir.join(OPTIONS)).unwrap()
    }

    #[test]
    fn codes_and_spellings() {
        assert_eq!(code_of_launcher("pl"), "pl_pl");
        assert_eq!(code_of_launcher("en"), "en_us");
        assert_eq!(wanted(None, "pl"), "pl_pl");
        assert_eq!(wanted(Some("de_DE"), "pl"), "de_de");
        assert_eq!(wanted(Some("../x"), "en"), "en_us");
        assert_eq!(spelled_for("pl_pl", "26.3"), "pl_pl");
        assert_eq!(spelled_for("pl_pl", "1.21.4"), "pl_pl");
        assert_eq!(spelled_for("pl_pl", "1.11"), "pl_pl");
        assert_eq!(spelled_for("pl_pl", "1.8.9"), "pl_PL");
        assert_eq!(spelled_for("en_us", "1.10.2"), "en_US");
        assert_eq!(spelled_for("pl_pl", "b1.7.3"), "pl_pl");
        assert!(
            valid_code("pl_pl") && valid_code("en_US") && !valid_code("pl") && !valid_code("a/b_c")
        );
    }

    /// A fresh pack starts in the launcher's language; every other line stays; the marker says what was written.
    #[test]
    fn a_fresh_folder_gets_the_launchers_language() {
        let dir = tempfile::tempdir().unwrap();
        let (found, errors) = prepare(&[dir.path()], None, "pl", "26.3");
        assert_eq!((found, errors.len()), (None, 0));
        assert_eq!(options(dir.path()), "lang:pl_pl\n");
        std::fs::write(
            dir.path().join(OPTIONS),
            "fov:0.5\nlang:pl_pl\nguiScale:0\n",
        )
        .unwrap();
        // The launcher switches to English: the game follows on the next start.
        let (found, _) = prepare(&[dir.path()], None, "en", "26.3");
        assert_eq!(found, None);
        assert_eq!(options(dir.path()), "fov:0.5\nlang:en_us\nguiScale:0\n");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(MARKER)).unwrap(),
            "en_us\n"
        );
    }

    /// The player picks Deutsch in game: the next start keeps it and hands it back as the pack's setting; after
    /// that the pack's setting rules (the launcher's language changes nothing) until Zaawansowane puts it back.
    #[test]
    fn an_in_game_change_is_kept_for_the_pack() {
        let dir = tempfile::tempdir().unwrap();
        prepare(&[dir.path()], None, "pl", "26.3");
        std::fs::write(dir.path().join(OPTIONS), "lang:de_de\nfov:1\n").unwrap();
        let (found, _) = prepare(&[dir.path()], None, "pl", "26.3");
        assert_eq!(found.as_deref(), Some("de_de"));
        assert_eq!(options(dir.path()), "lang:de_de\nfov:1\n");
        // Saved as the pack's: no change seen any more, the launcher's English does not win.
        let (found, _) = prepare(&[dir.path()], Some("de_de"), "en", "26.3");
        assert_eq!(found, None);
        assert_eq!(options(dir.path()), "lang:de_de\nfov:1\n");
        // „Jak w launcherze” again: written over.
        let (found, _) = prepare(&[dir.path()], None, "pl", "26.3");
        assert_eq!(found, None);
        assert_eq!(options(dir.path()), "lang:pl_pl\nfov:1\n");
    }

    /// A folder from before this feature: a language the player chose (not the game's default) is kept; the
    /// default English is the launcher's to replace. A missing `lang:` line is no choice.
    #[test]
    fn a_folder_the_launcher_never_wrote() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(OPTIONS), "lang:en_us\n").unwrap();
        assert_eq!(prepare(&[dir.path()], None, "pl", "26.3").0, None);
        assert_eq!(options(dir.path()), "lang:pl_pl\n");
        let old = tempfile::tempdir().unwrap();
        std::fs::write(old.path().join(OPTIONS), "lang:fr_fr\n").unwrap();
        assert_eq!(
            prepare(&[old.path()], None, "pl", "26.3").0.as_deref(),
            Some("fr_fr")
        );
        let none = tempfile::tempdir().unwrap();
        std::fs::write(none.path().join(MARKER), "pl_pl\n").unwrap();
        std::fs::write(none.path().join(OPTIONS), "fov:1\n").unwrap();
        assert_eq!(prepare(&[none.path()], None, "pl", "26.3").0, None);
        assert_eq!(options(none.path()), "fov:1\nlang:pl_pl\n");
    }

    /// Split: a change in any player's folder becomes the pack's and every player gets it on this start; an old
    /// version gets its own spelling, and a case change alone is no change.
    #[test]
    fn split_players_share_the_packs_language() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dirs = [a.path(), b.path()];
        prepare(&dirs, None, "pl", "1.8.9");
        assert_eq!(options(a.path()), "lang:pl_PL\n");
        assert_eq!(
            prepare(&dirs, None, "pl", "1.8.9").0,
            None,
            "pl_PL is pl_pl"
        );
        std::fs::write(b.path().join(OPTIONS), "lang:en_GB\n").unwrap();
        let (found, _) = prepare(&dirs, None, "pl", "1.8.9");
        assert_eq!(found.as_deref(), Some("en_gb"));
        assert_eq!(options(a.path()), "lang:en_GB\n");
        assert_eq!(options(b.path()), "lang:en_GB\n");
    }
}
