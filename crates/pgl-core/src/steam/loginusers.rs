//! The names Steam shows for its accounts, read from Steam's own `config/loginusers.vdf` (a
//! text KeyValues file): `users` → `<SteamID64>` → `PersonaName`. An account folder under
//! `userdata/` is named by the account's 32-bit id; the 64-bit id is that plus
//! [`STEAMID64_BASE`].
//!
//! The names are for the screen only: they are never logged or written anywhere.
//!
//! The same file says which account signed in last (`MostRecent`, [`target`]); „Dodaj do Steam” still writes to every
//! account of the install ([`targets`]).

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

/// The Steam account a new shortcut of ours goes to, on one install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The account folder (`<root>/userdata/<id>`) of the account signed in now or last.
    Account(PathBuf),
    /// Several accounts and none known to be the one signed in last: nothing is written.
    Undetermined,
    /// No account folder at all (Steam never signed in here).
    NoAccount,
}

/// What the current OS user's own settings say about their Steam account, ahead of `loginusers.vdf` (which belongs to
/// the Steam install, shared by every Windows user of a PC): on Windows `HKCU\Software\Valve\Steam`'s
/// `ActiveProcess\ActiveUser` (the account signed in now, while this user's Steam runs) and `AutoLoginUser` (the
/// account name this user's Steam signs in with). A trait so the order is tested anywhere ([`Hints`] is the plain
/// data); [`registry_hints`] reads the real values on Windows.
pub trait AccountHints {
    /// The 32-bit account id signed in now (`ActiveUser`, only while Steam runs; 0 or none: nobody).
    fn active_user(&self) -> Option<u32>;
    /// The account name (`AccountName` in `loginusers.vdf`) this OS user's Steam signs in with.
    fn auto_login_user(&self) -> Option<String>;
}

/// [`AccountHints`] as plain values: none on Linux (Steam is installed per Linux user there, so `MostRecent` is that
/// user's), fixtures in tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hints {
    pub active_user: Option<u32>,
    pub auto_login_user: Option<String>,
}

impl AccountHints for Hints {
    fn active_user(&self) -> Option<u32> {
        self.active_user
    }
    fn auto_login_user(&self) -> Option<String> {
        self.auto_login_user.clone()
    }
}

/// The current Windows user's values (winsafe's safe registry calls; a missing key or value is none). `ActiveUser`
/// counts only while Steam runs (`steam_running`): a Steam that crashed leaves its last value behind.
#[cfg(windows)]
pub struct RegistryHints {
    pub steam_running: bool,
}

#[cfg(windows)]
impl AccountHints for RegistryHints {
    fn active_user(&self) -> Option<u32> {
        use winsafe::{HKEY, RegistryValue, co};
        if !self.steam_running {
            return None;
        }
        match HKEY::CURRENT_USER.RegGetValue(
            Some(r"Software\Valve\Steam\ActiveProcess"),
            Some("ActiveUser"),
            co::RRF::RT_REG_DWORD,
        ) {
            Ok(RegistryValue::Dword(n)) => Some(n),
            _ => None,
        }
    }
    fn auto_login_user(&self) -> Option<String> {
        use winsafe::{HKEY, RegistryValue, co};
        match HKEY::CURRENT_USER.RegGetValue(
            Some(r"Software\Valve\Steam"),
            Some("AutoLoginUser"),
            co::RRF::RT_REG_SZ,
        ) {
            Ok(RegistryValue::Sz(s)) => Some(s),
            _ => None,
        }
    }
}

/// This machine's [`AccountHints`]: the registry on Windows, none elsewhere.
pub fn registry_hints(steam_running: bool) -> Box<dyn AccountHints> {
    #[cfg(windows)]
    return Box::new(RegistryHints { steam_running });
    #[cfg(not(windows))]
    {
        let _ = steam_running;
        Box::new(Hints::default())
    }
}

/// Which of `accounts` (an install's account folders, [`user_dirs`]) is the one signed in now or last, given the text
/// of the install's `loginusers.vdf` and this OS user's [`AccountHints`], in this order:
/// 1. `ActiveUser`, non-zero: the account signed in now in this user's Steam;
/// 2. `AutoLoginUser`, matched to its SteamID by `AccountName` in `loginusers.vdf`: this user's own account;
/// 3. the account `MostRecent` names (the install's last sign-in, whichever OS user made it);
/// 4. without any of these, the only folder there is.
///
/// A hint whose account has no folder here, and anything else, is [`Target::Undetermined`], never "all": Steam makes
/// the folder at sign-in, so a named account without one is someone else than the folders there, and of several
/// folders any could be another person's. An `AutoLoginUser` that `loginusers.vdf` does not list says nothing.
pub fn choose(accounts: &[PathBuf], loginusers: Option<&str>, hints: &dyn AccountHints) -> Target {
    if accounts.is_empty() {
        return Target::NoAccount;
    }
    let folder = |id: u64| {
        let id = id.to_string();
        accounts
            .iter()
            .find(|d| d.file_name().and_then(|f| f.to_str()) == Some(id.as_str()))
            .map_or(Target::Undetermined, |d| Target::Account(d.clone()))
    };
    if let Some(id) = hints.active_user().filter(|&id| id != 0) {
        return folder(u64::from(id));
    }
    let users = loginusers.and_then(parse);
    if let Some(name) = hints.auto_login_user().filter(|n| !n.trim().is_empty())
        && let Some(id64) = users
            .as_deref()
            .and_then(|u| by_account_name(u, name.trim()))
    {
        return id64
            .checked_sub(STEAMID64_BASE)
            .map_or(Target::Undetermined, folder);
    }
    if let Some(id64) = users.as_deref().and_then(most_recent) {
        return id64
            .checked_sub(STEAMID64_BASE)
            .map_or(Target::Undetermined, folder);
    }
    // A file that cannot be read as KeyValues says nothing either way: only a lone folder is sure.
    match accounts {
        [only] => Target::Account(only.clone()),
        _ => Target::Undetermined,
    }
}

/// The SteamID64 whose `AccountName` is `name` (without regard to case, as Steam's sign-in names).
fn by_account_name(pairs: &[(String, Node)], name: &str) -> Option<u64> {
    let Some(Node::Block(users)) = find(pairs, "users") else {
        return None;
    };
    users.iter().find_map(|(id, user)| {
        let Node::Block(user) = user else {
            return None;
        };
        match find(user, "AccountName") {
            Some(Node::Text(n)) if n.trim().eq_ignore_ascii_case(name) => id.trim().parse().ok(),
            _ => None,
        }
    })
}

/// The SteamID64 `MostRecent` names (`"MostRecent" "1"`); of several such (an odd file), the one with the latest
/// `Timestamp`.
fn most_recent(pairs: &[(String, Node)]) -> Option<u64> {
    let Some(Node::Block(users)) = find(pairs, "users") else {
        return None;
    };
    let text = |user: &[(String, Node)], key: &str| match find(user, key) {
        Some(Node::Text(v)) => Some(v.trim().to_string()),
        _ => None,
    };
    users
        .iter()
        .filter_map(|(id, user)| {
            let Node::Block(user) = user else {
                return None;
            };
            let id: u64 = id.trim().parse().ok()?;
            (text(user, "MostRecent").as_deref() == Some("1")).then(|| {
                let stamp: u64 = text(user, "Timestamp")
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(0);
                (stamp, id)
            })
        })
        // The latest stamp; of equal ones the first in the file.
        .fold(None, |best: Option<(u64, u64)>, (stamp, id)| match best {
            Some((b, _)) if b >= stamp => best,
            _ => Some((stamp, id)),
        })
        .map(|(_, id)| id)
}

/// [`choose`] on a Steam install: its account folders and its `config/loginusers.vdf` (a file that is missing, too
/// large, not a regular file or not UTF-8 counts as none).
pub fn target(install: &SteamInstall, hints: &dyn AccountHints) -> Target {
    let file = install.root.join("config/loginusers.vdf");
    let text = super::read_file(&file, MAX_BYTES + 1)
        .ok()
        .filter(|b| b.len() as u64 <= MAX_BYTES)
        .and_then(|b| String::from_utf8(b).ok());
    choose(&user_dirs(install), text.as_deref(), hints)
}

/// The accounts a new shortcut goes to: every account folder of each native install (a Flatpak Steam is never written
/// to): „Dodaj do Steam” adds the launcher to every Steam account here, so whoever signs in finds it. Guessing one
/// account is not reliable: a `loginusers.vdf` may have no `MostRecent` at all, and with two accounts nothing would be
/// written. `undetermined` stays for the callers and is never set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Targets {
    pub accounts: Vec<PathBuf>,
    pub undetermined: bool,
}

pub fn targets(installs: &[SteamInstall], _hints: &dyn AccountHints) -> Targets {
    Targets {
        accounts: all_accounts(installs),
        undetermined: false,
    }
}

/// Every account folder of the native installs: where an entry of ours may already be (an older launcher wrote to every
/// account), which the steps that only touch an existing entry of ours look at.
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

    /// Without hints (Linux, or a Windows user whose own Steam settings say nothing).
    fn choose(accounts: &[PathBuf], loginusers: Option<&str>) -> Target {
        super::choose(accounts, loginusers, &Hints::default())
    }

    fn target(install: &SteamInstall) -> Target {
        super::target(install, &Hints::default())
    }

    fn targets(installs: &[SteamInstall]) -> Targets {
        super::targets(installs, &Hints::default())
    }

    fn hints(active: Option<u32>, auto: Option<&str>) -> Hints {
        Hints {
            active_user: active,
            auto_login_user: auto.map(str::to_string),
        }
    }

    /// Windows: one Steam install for every Windows user, so this user's own values come before the install's
    /// `MostRecent` (another Windows user's sign-in): `ActiveUser` while Steam runs, then `AutoLoginUser` by its
    /// `AccountName`, then `MostRecent`, then a lone folder.
    #[test]
    fn this_os_users_own_steam_account_comes_before_the_installs_last_sign_in() {
        let accounts = dirs(&["11", "22", "33"]);
        // The install's last sign-in is 11 (fixture_one); 22 is fixture_two; 33 has no loginusers entry.
        let text = LOGINUSERS;
        let pick = |h: Hints| super::choose(&accounts, Some(text), &h);
        assert_eq!(
            pick(hints(None, None)),
            Target::Account(accounts[0].clone())
        );
        assert_eq!(
            pick(hints(None, Some("FIXTURE_TWO"))),
            Target::Account(accounts[1].clone()),
            "AutoLoginUser beats MostRecent, matched without case"
        );
        assert_eq!(
            pick(hints(Some(33), Some("fixture_two"))),
            Target::Account(accounts[2].clone()),
            "ActiveUser beats AutoLoginUser"
        );
        // ActiveUser 0 is nobody: the next rule decides.
        assert_eq!(
            pick(hints(Some(0), Some("fixture_two"))),
            Target::Account(accounts[1].clone())
        );
        // An AutoLoginUser loginusers.vdf does not list says nothing: MostRecent decides.
        assert_eq!(
            pick(hints(None, Some("somebody_else"))),
            Target::Account(accounts[0].clone())
        );
        assert_eq!(
            pick(hints(None, Some("  "))),
            Target::Account(accounts[0].clone())
        );
        // A hint naming an account without a folder here is someone else's: nothing, never MostRecent's or all.
        assert_eq!(pick(hints(Some(44), None)), Target::Undetermined);
        assert_eq!(
            super::choose(
                &dirs(&["11"]),
                Some(text),
                &hints(None, Some("fixture_two"))
            ),
            Target::Undetermined
        );
        // Without loginusers.vdf: ActiveUser still names the folder; AutoLoginUser cannot be matched.
        assert_eq!(
            super::choose(&accounts, None, &hints(Some(22), None)),
            Target::Account(accounts[1].clone())
        );
        assert_eq!(
            super::choose(&accounts, None, &hints(None, Some("fixture_two"))),
            Target::Undetermined
        );
        // No account at all stays NoAccount whatever the hints say.
        assert_eq!(
            super::choose(&[], Some(text), &hints(Some(11), None)),
            Target::NoAccount
        );
    }

    #[test]
    fn linux_has_no_registry_hints() {
        #[cfg(not(windows))]
        {
            let h = registry_hints(true);
            assert_eq!(h.active_user(), None);
            assert_eq!(h.auto_login_user(), None);
        }
    }

    fn dirs(ids: &[&str]) -> Vec<PathBuf> {
        ids.iter()
            .map(|id| PathBuf::from("/s/userdata").join(id))
            .collect()
    }

    fn users(entries: &[(u64, &str)]) -> String {
        let mut t = String::from("\"users\"\n{\n");
        for (id, fields) in entries {
            t.push_str(&format!(
                "\t\"{}\"\n\t{{\n{fields}\n\t}}\n",
                STEAMID64_BASE + id
            ));
        }
        t + "}\n"
    }

    #[test]
    fn the_account_signed_in_last_is_the_target() {
        let accounts = dirs(&["11", "22", "33"]);
        // The fixture: 11 is MostRecent.
        assert_eq!(
            choose(&accounts, Some(LOGINUSERS)),
            Target::Account(accounts[0].clone())
        );
        let text = users(&[
            (11, "\"MostRecent\" \"0\""),
            (22, "\"mostrecent\" \"1\" \"Timestamp\" \"100\""),
            (33, "\"PersonaName\" \"x\""),
        ]);
        assert_eq!(
            choose(&accounts, Some(&text)),
            Target::Account(accounts[1].clone())
        );
        // Two MostRecent (an odd file): the later sign-in.
        let text = users(&[
            (11, "\"MostRecent\" \"1\" \"Timestamp\" \"300\""),
            (22, "\"MostRecent\" \"1\" \"Timestamp\" \"200\""),
        ]);
        assert_eq!(
            choose(&accounts, Some(&text)),
            Target::Account(accounts[0].clone())
        );
    }

    #[test]
    fn several_accounts_without_a_known_last_one_are_undetermined_never_all() {
        let accounts = dirs(&["11", "22"]);
        assert_eq!(choose(&accounts, None), Target::Undetermined);
        let none = users(&[(11, "\"MostRecent\" \"0\""), (22, "\"PersonaName\" \"x\"")]);
        assert_eq!(choose(&accounts, Some(&none)), Target::Undetermined);
        assert_eq!(
            choose(&accounts, Some("not keyvalues {")),
            Target::Undetermined
        );
        // MostRecent names an account without a folder here: someone else's sign-in, not one of these.
        let elsewhere = users(&[(44, "\"MostRecent\" \"1\"")]);
        assert_eq!(choose(&accounts, Some(&elsewhere)), Target::Undetermined);
        assert_eq!(
            choose(&dirs(&["11"]), Some(&elsewhere)),
            Target::Undetermined
        );
    }

    #[test]
    fn a_lone_account_needs_no_file_and_none_is_no_account() {
        let one = dirs(&["11"]);
        assert_eq!(choose(&one, None), Target::Account(one[0].clone()));
        let none = users(&[(11, "\"MostRecent\" \"0\"")]);
        assert_eq!(choose(&one, Some(&none)), Target::Account(one[0].clone()));
        assert_eq!(choose(&[], Some(LOGINUSERS)), Target::NoAccount);
    }

    #[test]
    fn targets_read_each_native_install() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        for id in ["11", "22"] {
            std::fs::create_dir_all(root.join("userdata").join(id)).unwrap();
        }
        let native = SteamInstall {
            root: root.clone(),
            kind: InstallKind::Native,
        };
        assert_eq!(target(&native), Target::Undetermined);
        // „Dodaj do Steam” goes to every account, whether or not one is known as the last.
        let every = Targets {
            accounts: vec![root.join("userdata/11"), root.join("userdata/22")],
            undetermined: false,
        };
        assert_eq!(targets(std::slice::from_ref(&native)), every);
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::write(root.join("config/loginusers.vdf"), LOGINUSERS).unwrap();
        assert_eq!(target(&native), Target::Account(root.join("userdata/11")));
        assert_eq!(targets(std::slice::from_ref(&native)), every);
        // A Flatpak Steam is never a target, but its folders are not "all accounts" either.
        let flatpak = SteamInstall {
            root: root.clone(),
            kind: InstallKind::Flatpak,
        };
        assert_eq!(targets(std::slice::from_ref(&flatpak)), Targets::default());
        assert!(all_accounts(&[flatpak]).is_empty());
        assert_eq!(
            all_accounts(std::slice::from_ref(&native)),
            vec![root.join("userdata/11"), root.join("userdata/22")]
        );
        // A file too large to be Steam's says nothing: two folders, undetermined.
        std::fs::write(
            root.join("config/loginusers.vdf"),
            vec![b' '; MAX_BYTES as usize + 1],
        )
        .unwrap();
        assert_eq!(target(&native), Target::Undetermined);
    }
}
