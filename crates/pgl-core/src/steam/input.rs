//! Steam Input's layout for our shortcut: Steam Input stays on with Valve's own
//! "Gamepad with Gyro" template since follow-up batch 2 ([`TEMPLATE`]; the plain "Gamepad" before), so the game reads
//! Steam's virtual pad with nothing remapped and the Deck's gyro arrives as Steam's "Gyro to Mouse". Steam keeps a
//! per-account, per-controller text VDF, `steamapps/common/Steam Controller Configs/<account>/config/configset_controller_neptune.vdf`
//! (the Deck's controller), keyed for a non-Steam shortcut by its lowercase name (read on the Deck:
//! `"hytale launcher" { "workshop" "…" }`, `"moonlight" { "template" "controller_neptune_gamepad_fps.vdf" }`).
//! The template named "Gamepad" in Steam's list is `controller_neptune_gamepad_joystick.vdf`, "Gamepad with Gyro" is
//! `controller_neptune_gamepad_mouse_gyro.vdf` (their English titles; the Deck's `controller_base/templates`).
//!
//! Written like the shortcut: only while Steam is stopped (Steam rewrites the file on exit), atomically, keeping
//! the file's mode, after a backup of the original (`<file>.pgl-bak`, once). The old text is never re-serialised:
//! our entry is inserted, so comments, escapes and spacing stay byte for byte. An entry for our name that is
//! already there is left alone: it is the player's own choice. Only on a Steam Deck (the file is the Deck
//! controller's).

use crate::os::fs::PermissionsExt as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::shortcut::APP_NAME;

/// Steam's "Gamepad with Gyro" template for the Deck's controller (the Deck's
/// gyro through Steam's own "Gyro to Mouse", preset instead of set by hand): Valve's "Gamepad" layout plus the gyro as
/// a mouse (group `gyro_to_mouse`, Steam's own activation and sensitivity) and the right pad as a mouse. A non-Steam
/// shortcut cannot switch Steam Input layouts or action sets at run time (that needs Steamworks), so the game's
/// „Żyroskop” switch cannot turn Steam's gyro on and off; the gyro is in the layout, with Steam's own default
/// activation for this template, and the mod makes that mouse behave (`SteamMouseGuard`).
pub const TEMPLATE: &str = "controller_neptune_gamepad_mouse_gyro.vdf";
/// Templates we wrote before (the plain "Gamepad" –): an entry that holds only one of them is ours
/// and moves to [`TEMPLATE`]; any other entry is the player's own choice and stays.
pub const OLD_TEMPLATES: &[&str] = &["controller_neptune_gamepad_joystick.vdf"];
const FILE: &str = "configset_controller_neptune.vdf";
const MAX_BYTES: u64 = 4 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Our entry was added with the "Gamepad" template.
    Written(PathBuf),
    /// An entry for our shortcut was already there (the player's choice, or ours from before); left as it is.
    Kept(PathBuf),
}

/// A node of Steam's text KeyValues: a key with a string or a block of children, in file order. A block keeps the
/// byte offset of its closing brace, where our entry is inserted.
#[derive(Debug, Clone, PartialEq)]
enum Kv {
    Str(String, String),
    Block(String, Vec<Kv>, usize),
}

/// A token: quoted or not, its text, and its byte offset in the file.
pub(super) type Token = (bool, String, usize);

pub(super) fn tokens(text: &str) -> Result<Vec<Token>, String> {
    // Braces come as unquoted "{" / "}". `//` comments are skipped: the file is never re-serialised, only an
    // insertion is made, so comments and escapes stay byte for byte. A BOM is refused (not whitespace).
    let mut out = Vec::new();
    let mut it = text.char_indices().peekable();
    while let Some((at, c)) = it.next() {
        match c {
            c if c.is_whitespace() => {}
            '{' | '}' => out.push((false, c.to_string(), at)),
            '/' if it.peek().map(|p| p.1) == Some('/') => {
                for (_, c) in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut s = String::new();
                loop {
                    match it.next() {
                        None => return Err("unterminated string".into()),
                        Some((_, '"')) => break,
                        Some((_, '\\')) => match it.next() {
                            Some((_, 'n')) => s.push('\n'),
                            Some((_, 't')) => s.push('\t'),
                            Some((_, o)) => s.push(o),
                            None => return Err("unterminated string".into()),
                        },
                        Some((_, o)) => s.push(o),
                    }
                }
                out.push((true, s, at));
            }
            o => return Err(format!("unexpected {o:?}")),
        }
    }
    Ok(out)
}

fn parse_block(t: &[Token], i: &mut usize, depth: usize) -> Result<Vec<Kv>, String> {
    if depth > 32 {
        return Err("too deep".into());
    }
    let mut out = Vec::new();
    while *i < t.len() {
        let (q, k, _) = &t[*i];
        if !q && k == "}" {
            return Ok(out);
        }
        if !q {
            return Err("a key must be a string".into());
        }
        *i += 1;
        match t.get(*i) {
            Some((true, v, _)) => {
                out.push(Kv::Str(k.clone(), v.clone()));
                *i += 1;
            }
            Some((false, b, _)) if b == "{" => {
                *i += 1;
                let children = parse_block(t, i, depth + 1)?;
                let end = match t.get(*i) {
                    Some((false, c, at)) if c == "}" => *at,
                    _ => return Err("missing }".into()),
                };
                *i += 1;
                out.push(Kv::Block(k.clone(), children, end));
            }
            _ => return Err(format!("no value for {k:?}")),
        }
    }
    Ok(out)
}

fn parse(text: &str) -> Result<Vec<Kv>, String> {
    let t = tokens(text)?;
    let mut i = 0;
    let top = parse_block(&t, &mut i, 0)?;
    if i != t.len() {
        return Err("unbalanced }".into());
    }
    Ok(top)
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Our entry as text, each line led by `indent`.
fn entry(key: &str, indent: &str) -> String {
    format!(
        "{indent}{}\n{indent}{{\n{indent}\t{}\t\t{}\n{indent}}}\n",
        quote(key),
        quote("template"),
        quote(TEMPLATE)
    )
}

/// The file's new text with our entry, or None when an entry for `name` is already there. The old text is kept
/// byte for byte (comments, escapes, spacing): our entry is inserted before `controller_config`'s closing brace,
/// or a new `controller_config` block is appended when the file has none.
pub fn with_gamepad_layout(text: Option<&str>, name: &str) -> Result<Option<String>, String> {
    let text = text.unwrap_or("");
    let top = parse(text)?;
    let key = name.to_lowercase();
    if top
        .iter()
        .any(|n| matches!(n, Kv::Str(k, _) if k.eq_ignore_ascii_case("controller_config")))
    {
        return Err("controller_config is not a block".into());
    }
    let Some((children, end)) = top.iter().find_map(|n| match n {
        Kv::Block(k, c, end) if k.eq_ignore_ascii_case("controller_config") => Some((c, *end)),
        _ => None,
    }) else {
        let mut out = text.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!(
            "{}\n{{\n{}}}\n",
            quote("controller_config"),
            entry(&key, "\t")
        ));
        return Ok(Some(out));
    };
    let present = children.iter().find(|n| match n {
        Kv::Str(k, _) | Kv::Block(k, _, _) => k.to_lowercase() == key,
    });
    if let Some(n) = present {
        // Ours from before (only an old template of ours): its value is replaced in place, the rest byte for byte.
        if let Kv::Block(_, c, end) = n
            && let [Kv::Str(k, v)] = c.as_slice()
            && k.eq_ignore_ascii_case("template")
            && OLD_TEMPLATES.contains(&v.as_str())
        {
            let open = text[..*end].rfind('{').unwrap_or(0);
            let old = quote(v);
            if let Some(at) = text[open..*end].rfind(&old) {
                let at = open + at;
                let mut out = String::with_capacity(text.len() + 16);
                out.push_str(&text[..at]);
                out.push_str(&quote(TEMPLATE));
                out.push_str(&text[at + old.len()..]);
                return Ok(Some(out));
            }
        }
        return Ok(None);
    }
    let line_start = text[..end].rfind('\n').map_or(0, |p| p + 1);
    let lead = &text[line_start..end];
    let mut out = String::with_capacity(text.len() + 128);
    if lead.chars().all(|c| c == ' ' || c == '\t') {
        // The brace on a line of its own: a block one level deeper, before that line.
        out.push_str(&text[..line_start]);
        out.push_str(&entry(&key, &format!("{lead}\t")));
        out.push_str(&text[line_start..]);
    } else {
        // An inline block (`… } }`): our entry on the same line, before the brace.
        out.push_str(&text[..end]);
        out.push_str(&format!(
            "{} {{ {} {} }} ",
            quote(&key),
            quote("template"),
            quote(TEMPLATE)
        ));
        out.push_str(&text[end..]);
    }
    Ok(Some(out))
}

/// The configset file of one account folder (`<root>/userdata/<id>`).
pub fn configset_path(user_dir: &Path) -> Option<PathBuf> {
    let id = user_dir.file_name()?;
    let root = user_dir.parent()?.parent()?;
    Some(
        root.join("steamapps/common/Steam Controller Configs")
            .join(id)
            .join("config")
            .join(FILE),
    )
}

/// For one account: adds our shortcut's "Gamepad" layout unless an entry is there. Steam must not be running.
pub fn apply_user(user_dir: &Path) -> Result<Outcome, String> {
    let path = configset_path(user_dir)
        .ok_or_else(|| format!("{}: not an account folder", user_dir.display()))?;
    let old = match super::read_file(&path, MAX_BYTES + 1) {
        Ok(b) if b.len() as u64 > MAX_BYTES => {
            return Err(format!("{}: too large", path.display()));
        }
        Ok(b) => Some(String::from_utf8(b).map_err(|_| format!("{}: not UTF-8", path.display()))?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let new = with_gamepad_layout(old.as_deref(), APP_NAME)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let Some(new) = new else {
        return Ok(Outcome::Kept(path));
    };
    if let (Some(old), Some(dir), Some(file)) = (&old, path.parent(), path.file_name()) {
        // The pristine original once, as `configset_controller_neptune.vdf.pgl-bak` (shortcut.rs's rule).
        let name = format!("{}.pgl-bak", file.to_string_lossy());
        super::shortcut::backup_named(dir, &name, old.as_bytes())
            .map_err(|(p, e)| format!("{}: {e}", p.display()))?;
    }
    let mode = match fs::metadata(&path) {
        Ok(m) => m.permissions().mode() & 0o7777,
        Err(_) => {
            let dir = path.parent().unwrap_or(Path::new("/"));
            fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            0o644
        }
    };
    crate::fsutil::write_atomic(&path, new.as_bytes(), mode)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Outcome::Written(path))
}

/// The account folders `accounts` (the account „Dodaj do Steam” wrote our entry to, `loginusers::all_accounts`, and any
/// whose old entry of ours was just renamed – never every account: the others may be other people's), only on a
/// Steam Deck: the file is the Deck controller's (`controller_neptune`), so a desktop Steam is left alone.
pub fn apply(accounts: &[PathBuf], steam_deck: bool) -> Vec<Result<Outcome, String>> {
    if !steam_deck {
        return Vec::new();
    }
    accounts.iter().map(|u| apply_user(u)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECK: &str = "\"controller_config\"\n{\n\t\"12120\"\n\t{\n\t\t\"workshop\"\t\t\"578743925\"\n\t}\n\t\"moonlight\"\n\t{\n\t\t\"template\"\t\t\"controller_neptune_gamepad_fps.vdf\"\n\t}\n}\n";

    fn entries(text: &str) -> Vec<Kv> {
        match parse(text).unwrap().into_iter().next() {
            Some(Kv::Block(_, c, _)) => c,
            other => panic!("{other:?}"),
        }
    }

    fn key(n: &Kv) -> &str {
        match n {
            Kv::Str(k, _) | Kv::Block(k, _, _) => k,
        }
    }

    #[test]
    fn our_old_gamepad_entry_moves_to_the_gyro_template_and_a_players_choice_stays() {
        let old = "\"controller_config\"\n{\n\t\"moonlight\"\n\t{\n\t\t\"template\"\t\t\"controller_neptune_gamepad_fps.vdf\"\n\t}\n\t\"playergency launcher\"\n\t{\n\t\t\"template\"\t\t\"controller_neptune_gamepad_joystick.vdf\"\n\t}\n}\n".replace("playergency launcher", &APP_NAME.to_lowercase());
        let old = old.as_str();
        let out = with_gamepad_layout(Some(old), APP_NAME)
            .unwrap()
            .expect("moved");
        assert_eq!(
            out,
            old.replace(
                "controller_neptune_gamepad_joystick.vdf",
                "controller_neptune_gamepad_mouse_gyro.vdf"
            )
        );
        assert_eq!(with_gamepad_layout(Some(&out), APP_NAME).unwrap(), None);
        // The player's own pick (another template, a workshop layout, or more than our one line) stays.
        let fps = old.replace(
            "controller_neptune_gamepad_joystick.vdf",
            "controller_neptune_gamepad_fps.vdf",
        );
        assert_eq!(with_gamepad_layout(Some(&fps), APP_NAME).unwrap(), None);
        let more = old.replace(
            "\"controller_neptune_gamepad_joystick.vdf\"\n",
            "\"controller_neptune_gamepad_joystick.vdf\"\n\t\t\"autosave\"\t\t\"1\"\n",
        );
        assert_eq!(with_gamepad_layout(Some(&more), APP_NAME).unwrap(), None);
    }

    #[test]
    fn launcher_writes_the_gamepad_layout_for_its_shortcut() {
        let out = with_gamepad_layout(Some(DECK), APP_NAME)
            .unwrap()
            .expect("written");
        let c = entries(&out);
        assert_eq!(
            c.iter().map(key).collect::<Vec<_>>(),
            ["12120", "moonlight", APP_NAME.to_lowercase().as_str()],
            "the other entries stay, ours last"
        );
        let Kv::Block(_, ours, _) = &c[2] else {
            panic!()
        };
        assert_eq!(ours, &vec![Kv::Str("template".into(), TEMPLATE.into())]);
        // Everything before our entry is the old file, byte for byte; the Deck's tab style is kept.
        let at = DECK.rfind('}').unwrap();
        assert_eq!(&out[..at], &DECK[..at]);
        assert!(
            out.contains(&format!(
                "\n\t\"{}\"\n\t{{\n\t\t\"template\"\t\t\"",
                APP_NAME.to_lowercase()
            )),
            "{out}"
        );
        // The same file again: our entry is there, nothing to write.
        assert_eq!(with_gamepad_layout(Some(&out), APP_NAME).unwrap(), None);
    }

    #[test]
    fn comments_and_escapes_survive_byte_for_byte() {
        let odd = "// written by Steam\n\"controller_config\"\n{\n\t// a note\n\t\"x\\ty\"\n\t{\n\t\t\"title\"\t\t\"a \\\"quoted\\\" \\\\ path\\n\"\n\t}\n}\n";
        let out = with_gamepad_layout(Some(odd), APP_NAME).unwrap().unwrap();
        let at = odd.rfind('}').unwrap();
        assert_eq!(&out[..at], &odd[..at]);
        assert_eq!(&out[out.len() - 2..], "}\n");
        assert_eq!(entries(&out).len(), 2);
        // An inline file gets an inline entry.
        let inline = "\"controller_config\" { \"moonlight\" { \"template\" \"t.vdf\" } }";
        let out = with_gamepad_layout(Some(inline), APP_NAME)
            .unwrap()
            .unwrap();
        assert!(
            out.starts_with("\"controller_config\" { \"moonlight\" { \"template\" \"t.vdf\" } ")
        );
        assert_eq!(entries(&out).len(), 2);
    }

    #[test]
    fn a_players_own_choice_is_kept_and_a_missing_file_is_created() {
        let mine = format!(
            "\"controller_config\" {{ \"{APP_NAME}\" {{ \"template\" \"controller_neptune_gamepad+mouse.vdf\" }} }}"
        );
        let mine = mine.as_str();
        assert_eq!(with_gamepad_layout(Some(mine), APP_NAME).unwrap(), None);
        let new = with_gamepad_layout(None, APP_NAME).unwrap().unwrap();
        assert!(
            new.starts_with(&format!(
                "\"controller_config\"\n{{\n\t\"{}\"\n",
                APP_NAME.to_lowercase()
            )),
            "{new}"
        );
        assert_eq!(entries(&new).len(), 1);
        assert!(with_gamepad_layout(Some("\"controller_config\" {"), APP_NAME).is_err());
        assert!(with_gamepad_layout(Some("\"controller_config\" \"x\""), APP_NAME).is_err());
    }

    #[test]
    fn the_file_is_unchanged_after_any_error() {
        let d = tempfile::tempdir().unwrap();
        let user = d.path().join("userdata/124053084");
        fs::create_dir_all(&user).unwrap();
        let p = configset_path(&user).unwrap();
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut big = DECK.as_bytes().to_vec();
        big.resize((MAX_BYTES + 1) as usize, b' ');
        let bom = [b"\xef\xbb\xbf".as_slice(), DECK.as_bytes()].concat();
        for bad in [
            b"\"controller_config\" {".to_vec(),
            b"\"controller_config\" { \"a\" }".to_vec(),
            b"\"controller_config\" { \"\xff\xfe\" { } }".to_vec(),
            big,
            bom,
        ] {
            fs::write(&p, &bad).unwrap();
            assert!(
                apply_user(&user).is_err(),
                "{:?}",
                String::from_utf8_lossy(&bad[..bad.len().min(40)])
            );
            assert_eq!(fs::read(&p).unwrap(), bad, "the bytes stay");
            assert!(
                !p.with_file_name(format!("{FILE}.pgl-bak")).exists(),
                "no backup before a refused write"
            );
        }
    }

    #[test]
    fn a_desktop_steam_is_left_alone_and_a_deck_writes_only_the_accounts_given() {
        let d = tempfile::tempdir().unwrap();
        let user = d.path().join("userdata/124053084");
        fs::create_dir_all(&user).unwrap();
        assert!(apply(std::slice::from_ref(&user), false).is_empty());
        assert!(!configset_path(&user).unwrap().exists());
        // On a Deck only the accounts given get the layout.
        let other = d.path().join("userdata/26732771");
        fs::create_dir_all(&other).unwrap();
        let done = apply(std::slice::from_ref(&user), true);
        assert!(matches!(done.as_slice(), [Ok(Outcome::Written(_))]));
        assert!(configset_path(&user).unwrap().exists());
        assert!(!configset_path(&other).unwrap().parent().unwrap().exists());
    }

    #[cfg(unix)]
    #[test]
    fn apply_user_writes_beside_the_account_and_keeps_the_mode() {
        let d = tempfile::tempdir().unwrap();
        let user = d.path().join("userdata/124053084");
        fs::create_dir_all(&user).unwrap();
        let p = configset_path(&user).unwrap();
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, DECK).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(apply_user(&user).unwrap(), Outcome::Written(p.clone()));
        let bak = p.with_file_name(format!("{FILE}.pgl-bak"));
        assert_eq!(
            fs::read_to_string(&bak).unwrap(),
            DECK,
            "the original is backed up once"
        );
        assert!(
            fs::read_to_string(&p)
                .unwrap()
                .contains("controller_neptune_gamepad_mouse_gyro.vdf")
        );
        crate::testing::assert_mode(&p, 0o600);
        assert_eq!(apply_user(&user).unwrap(), Outcome::Kept(p));
        let other = d.path().join("userdata/26732771");
        fs::create_dir_all(&other).unwrap();
        assert!(
            matches!(apply_user(&other).unwrap(), Outcome::Written(_)),
            "a missing file is created"
        );
        let made = configset_path(&other).unwrap();
        assert!(
            !made.with_file_name(format!("{FILE}.pgl-bak")).exists(),
            "nothing to back up for a new file"
        );
    }
}
