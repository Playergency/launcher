//! The names Steam shows for its accounts, read from Steam's own `config/loginusers.vdf` (a
//! text KeyValues file): `users` → `<SteamID64>` → `PersonaName`. An account folder under
//! `userdata/` is named by the account's 32-bit id; the 64-bit id is that plus
//! [`STEAMID64_BASE`].
//!
//! The names are for the screen only: they are never logged or written anywhere.
//!
//! The same file may say which account signed in last (`MostRecent`), but not on every device: „Dodaj do Steam” never
//! picks one account and writes to every account of the install ([`all_accounts`]).

use super::install::{InstallKind, SteamInstall, user_dirs};
use std::path::{Path, PathBuf};

/// What turns an account folder's number into the SteamID64 of `loginusers.vdf`.
pub const STEAMID64_BASE: u64 = 76_561_197_960_265_728;
/// A name longer than this is cut (Steam allows 32 characters).
const MAX_CHARS: usize = 32;
/// `loginusers.vdf` is small; anything much larger is not Steam's file.
const MAX_BYTES: u64 = 1024 * 1024;

/// A KeyValues value: a string or a block of pairs.
#[derive(Debug, PartialEq, Eq)]
enum Node {
    Text(String),
    Block(Vec<(String, Node)>),
}

/// Every account folder of each native install (a Flatpak Steam is never written to): „Dodaj do Steam” adds the launcher
/// to every Steam account here, so whoever signs in finds it, and an entry of ours may already be in any. Guessing one
/// account is not reliable: a `loginusers.vdf` may have no `MostRecent` at all.
pub fn all_accounts(installs: &[SteamInstall]) -> Vec<PathBuf> {
    installs
        .iter()
        .filter(|i| i.kind == InstallKind::Native)
        .flat_map(user_dirs)
        .collect()
}

/// The name Steam shows for the account in `user_dir` (`<install>/userdata/<id>`), when its
/// install's `config/loginusers.vdf` has one.
pub fn persona_name(user_dir: &Path) -> Option<String> {
    let id: u64 = user_dir.file_name()?.to_str()?.parse().ok()?;
    let file = user_dir.parent()?.parent()?.join("config/loginusers.vdf");
    // Only a regular file, read without waiting; a larger one is not read on.
    let bytes = super::read_file(&file, MAX_BYTES + 1).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    name_in(&text, id.checked_add(STEAMID64_BASE)?)
}

/// `PersonaName` of `steam_id64` in the text of a `loginusers.vdf`, made fit for one line.
fn name_in(text: &str, steam_id64: u64) -> Option<String> {
    let pairs = parse(text)?;
    let users = find(&pairs, "users")?;
    let Node::Block(users) = users else {
        return None;
    };
    let Node::Block(user) = find(users, &steam_id64.to_string())? else {
        return None;
    };
    let Node::Text(name) = find(user, "PersonaName")? else {
        return None;
    };
    clean(name)
}

/// The first value under `key`, compared as KeyValues does: without regard to case.
fn find<'a>(pairs: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    pairs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

/// One line of at most [`MAX_CHARS`] characters, control characters dropped; `None` when
/// nothing is left.
fn clean(name: &str) -> Option<String> {
    let line: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_CHARS)
        .collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_string())
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Str(String),
    Open,
    Close,
}

/// The tokens of a KeyValues text: quoted strings (with `\"`, `\\`, `\n`, `\t`), bare words,
/// braces; `//` comments and `[$…]` conditions skipped. `None` for an unclosed string.
fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            other => s.push(other),
                        },
                        other => s.push(other),
                    }
                }
                out.push(Token::Str(s));
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '[' => {
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            c => {
                let mut s = String::from(c);
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || matches!(n, '{' | '}' | '"') {
                        break;
                    }
                    s.push(n);
                    chars.next();
                }
                out.push(Token::Str(s));
            }
        }
    }
    Some(out)
}

/// The pairs of a KeyValues text; `None` when it is not well formed.
fn parse(text: &str) -> Option<Vec<(String, Node)>> {
    let tokens = tokens(text)?;
    let mut at = 0;
    let pairs = block(&tokens, &mut at, 0)?;
    (at == tokens.len()).then_some(pairs)
}

/// Pairs until a closing brace (consumed) or the end (only at depth 0).
fn block(tokens: &[Token], at: &mut usize, depth: usize) -> Option<Vec<(String, Node)>> {
    // Steam's files are a few levels deep; a deeper one is not worth a stack.
    if depth > 16 {
        return None;
    }
    let mut pairs = Vec::new();
    loop {
        match tokens.get(*at) {
            None => return (depth == 0).then_some(pairs),
            Some(Token::Close) => {
                *at += 1;
                return (depth > 0).then_some(pairs);
            }
            Some(Token::Open) => return None,
            Some(Token::Str(key)) => {
                *at += 1;
                let value = match tokens.get(*at)? {
                    Token::Str(v) => {
                        *at += 1;
                        Node::Text(v.clone())
                    }
                    Token::Open => {
                        *at += 1;
                        Node::Block(block(tokens, at, depth + 1)?)
                    }
                    Token::Close => return None,
                };
                pairs.push((key.clone(), value));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up `loginusers.vdf` in Steam's layout; the names are fixtures.
    const LOGINUSERS: &str = r#""users"
{
	"76561197960265739"
	{
		"AccountName"		"fixture_one"
		"PersonaName"		"Blokowy Kuba"
		"RememberPassword"		"1"
		"MostRecent"		"1"
	}
	// a comment
	"76561197960265750"
	{
		"AccountName"		"fixture_two"
		"personaname"		"Ania \"MC\"\t"
	}
}
"#;

    #[test]
    fn names_by_account_folder() {
        assert_eq!(
            name_in(LOGINUSERS, STEAMID64_BASE + 11),
            Some("Blokowy Kuba".into())
        );
        // Keys are compared without case; escapes are read; a tab is dropped.
        assert_eq!(
            name_in(LOGINUSERS, STEAMID64_BASE + 22),
            Some("Ania \"MC\"".into())
        );
        assert_eq!(name_in(LOGINUSERS, STEAMID64_BASE + 33), None);
    }

    #[test]
    fn broken_or_odd_files_give_no_name() {
        assert_eq!(name_in("", STEAMID64_BASE + 11), None);
        assert_eq!(name_in("\"users\" { \"x\"", STEAMID64_BASE + 11), None);
        assert_eq!(name_in("\"users\" \"flat\"", STEAMID64_BASE + 11), None);
        assert_eq!(name_in("}", STEAMID64_BASE + 11), None);
        let blank = "\"users\" { \"76561197960265739\" { \"PersonaName\" \"  \" } }";
        assert_eq!(name_in(blank, STEAMID64_BASE + 11), None);
        let deep = "\"a\" {".repeat(40);
        assert_eq!(name_in(&deep, STEAMID64_BASE + 11), None);
    }

    #[test]
    fn a_long_name_is_cut_to_one_line() {
        let long = format!(
            "\"users\" {{ \"76561197960265739\" {{ \"PersonaName\" \"{}\\nnext\" }} }}",
            "ż".repeat(40)
        );
        let name = name_in(&long, STEAMID64_BASE + 11).unwrap();
        assert_eq!(name.chars().count(), 32);
        assert!(!name.contains('\n'));
    }

    #[test]
    fn read_from_the_install_beside_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::create_dir_all(root.join("userdata/11")).unwrap();
        std::fs::write(root.join("config/loginusers.vdf"), LOGINUSERS).unwrap();
        assert_eq!(
            persona_name(&root.join("userdata/11")),
            Some("Blokowy Kuba".into())
        );
        assert_eq!(persona_name(&root.join("userdata/33")), None);
        assert_eq!(persona_name(&root.join("userdata/notanumber")), None);
        std::fs::remove_file(root.join("config/loginusers.vdf")).unwrap();
        assert_eq!(persona_name(&root.join("userdata/11")), None);
    }

    /// „Dodaj do Steam” goes to every account of a native install, whatever `loginusers.vdf` says.
    #[test]
    fn every_account_of_each_native_install() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        for id in ["11", "22"] {
            std::fs::create_dir_all(root.join("userdata").join(id)).unwrap();
        }
        let of = |kind| SteamInstall {
            root: root.clone(),
            kind,
        };
        let every = vec![root.join("userdata/11"), root.join("userdata/22")];
        assert_eq!(all_accounts(&[of(InstallKind::Native)]), every);
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::write(root.join("config/loginusers.vdf"), LOGINUSERS).unwrap();
        assert_eq!(all_accounts(&[of(InstallKind::Native)]), every);
        assert!(all_accounts(&[of(InstallKind::Flatpak)]).is_empty());
    }
}
