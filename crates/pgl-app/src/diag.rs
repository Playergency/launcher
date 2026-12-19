//! Diagnostics: frame times, idle CPU, the raw gamepad echo and the report file.

use pgl_core::os::libc;
use std::collections::VecDeque;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use pgl_core::Layout;

/// How many frames `FrameStats` keeps (10 s at 60 Hz).
pub const FRAME_WINDOW: usize = 600;

/// Clock ticks per second of `/proc/self/stat` (`USER_HZ`, 100 on Linux x86_64).
pub const TICKS_PER_SEC: f64 = 100.0;

/// Frame intervals of the last `FRAME_WINDOW` frames.
#[derive(Debug, Default, Clone)]
pub struct FrameStats {
    frames: VecDeque<Duration>,
}

impl FrameStats {
    pub fn push(&mut self, dt: Duration) {
        if self.frames.len() == FRAME_WINDOW {
            self.frames.pop_front();
        }
        self.frames.push_back(dt);
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn p50(&self) -> Duration {
        self.percentile(50)
    }

    pub fn p95(&self) -> Duration {
        self.percentile(95)
    }

    /// Nearest rank: the smallest value with at least `p` % of the frames at or below it.
    fn percentile(&self, p: usize) -> Duration {
        let mut sorted: Vec<Duration> = self.frames.iter().copied().collect();
        sorted.sort_unstable();
        let rank = (p * sorted.len()).div_ceil(100);
        sorted
            .get(rank.saturating_sub(1))
            .copied()
            .unwrap_or_default()
    }
}

/// CPU use of this process between two `(utime, stime)` samples, in percent of one core.
pub fn cpu_percent(prev: (u64, u64), now: (u64, u64), elapsed: Duration) -> f32 {
    let secs = elapsed.as_secs_f64();
    if secs <= 0.0 {
        return 0.0;
    }
    let ticks = (now.0 + now.1).saturating_sub(prev.0 + prev.1) as f64;
    // ticks / TICKS_PER_SEC seconds of CPU over `secs` seconds, times 100.
    (ticks * 100.0 / (TICKS_PER_SEC * secs)) as f32
}

/// `(utime, stime)` of this process in clock ticks.
pub fn read_self_ticks() -> std::io::Result<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/self/stat")?;
    parse_stat(&text).ok_or_else(|| std::io::Error::other("unexpected /proc/self/stat format"))
}

/// Fields 14 and 15 of `/proc/<pid>/stat`, counted after the `)` that closes the command name
/// (the name itself may hold spaces and parentheses).
fn parse_stat(text: &str) -> Option<(u64, u64)> {
    let (_, rest) = text.rsplit_once(')')?;
    // `rest` starts at field 3 (state), so utime (14) and stime (15) are its 12th and 13th.
    let mut fields = rest.split_whitespace().skip(11);
    let utime = fields.next()?.parse().ok()?;
    let stime = fields.next()?.parse().ok()?;
    Some((utime, stime))
}

/// What the app knows besides the environment, for the report.
#[derive(Debug, Clone, Default)]
pub struct DiagFacts {
    /// The `--version` line.
    pub version: String,
    /// Names of the variables present in the environment (values come from `report`'s `env`).
    pub env_names: Vec<String>,
    /// One line per gamepad: name and `vendor:product`.
    pub pads: Vec<String>,
    /// Expected backend, from the environment (`backend_name`).
    pub backend: String,
    /// What GPUI reports (`App::compositor_name`).
    pub compositor: String,
    /// `FontStatus::text`.
    pub font: String,
    pub viewport: String,
    pub scale_factor: f32,
    pub rem: f32,
    pub host: String,
    pub frames: FrameStats,
    pub cpu_idle: Option<f32>,
    /// The last lines about Steam from the launcher's log ([`steam_log_lines`]).
    pub steam_log: Vec<String>,
    /// The last game's log, when a game ran: its path and its last lines, both made fit to
    /// share ([`game_log_for_report`]).
    pub game_log: Option<GameLog>,
    /// What the last Play was missing, by name (empty when it was not refused).
    pub missing: Vec<String>,
}

/// The last game's log as the report and the diagnostics screen show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameLog {
    /// The file, with the home folder as `~`.
    pub path: String,
    /// Its last lines, oldest first; `None` when it could not be read.
    pub lines: Option<Vec<String>>,
}

/// Variables always listed (with "(brak)" when unset).
const FIXED_VARS: [&str; 5] = [
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "LD_PRELOAD",
];

/// Prefixes of the variables listed when present. Only these and `FIXED_VARS` are ever read,
/// so a client ID or a token in the environment never reaches the report.
const VAR_PREFIXES: [&str; 2] = ["Steam", "SDL_GAMECONTROLLER"];

/// Listed by name only: their values are the Steam account name.
const HIDDEN_VARS: [&str; 2] = ["SteamUser", "SteamAppUser"];

/// The diagnostics report as plain text.
pub fn report(env: impl Fn(&str) -> Option<String>, facts: &DiagFacts) -> String {
    let one_line = |v: String| v.replace(['\n', '\r'], " ");
    // A variable's value names no home folder (Steam's LD_PRELOAD is under the login's
    // home): `$HOME` and any `/home/<name>` become `~`. `HOME` itself is never listed.
    let home = env("HOME").filter(|h| h.trim_end_matches('/').len() > 1);
    let shown = |v: String| {
        let v = one_line(v);
        let v = match &home {
            Some(home) => replace_folder(&v, home.trim_end_matches('/')),
            None => v,
        };
        replace_homes(&v)
    };
    let mut out = String::new();
    let mut line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    line("Playergency Launcher – raport diagnostyczny".into());
    line(format!("wersja: {}", facts.version));
    line(format!("backend (oczekiwany): {}", facts.backend));
    line(format!("kompozytor (gpui): {}", facts.compositor));
    line(format!("czcionka: {}", facts.font));
    line(format!(
        "okno: {}, skala {:.2}, rem {}",
        facts.viewport, facts.scale_factor, facts.rem
    ));
    line(format!("urządzenie: {}", facts.host));
    line(match facts.cpu_idle {
        Some(p) => format!("CPU w spoczynku (10 s): {p:.2} %"),
        None => "CPU w spoczynku (10 s): brak pomiaru".into(),
    });
    line(if facts.frames.is_empty() {
        "klatka: brak pomiaru (Siatka 200 nie była otwarta)".into()
    } else {
        format!(
            "klatka p50 / p95: {:.2} ms / {:.2} ms ({} klatek)",
            facts.frames.p50().as_secs_f64() * 1000.0,
            facts.frames.p95().as_secs_f64() * 1000.0,
            facts.frames.len()
        )
    });
    // What adding to Steam ran into (the Steam screen sends the player here for it). The
    // lines name account folders and paths, never an account's name: none is ever logged.
    if facts.steam_log.is_empty() {
        line("Steam: brak wpisów w dzienniku".into());
    } else {
        line(format!(
            "Steam (ostatnie wpisy dziennika, {}):",
            facts.steam_log.len()
        ));
        for entry in &facts.steam_log {
            line(format!("  {}", one_line(entry.clone())));
        }
    }
    // The last game: where its log is, and how it ended (the core already took the tokens
    // out of it; the home folder, Steam account folders and the player are taken out here).
    match &facts.game_log {
        None => line("gra: nie była uruchomiona od startu launchera".into()),
        Some(log) => {
            line(format!("gra: dziennik {}", one_line(log.path.clone())));
            match &log.lines {
                None => line("  (nie da się odczytać dziennika)".into()),
                Some(lines) => {
                    let keep = lines.len().saturating_sub(REPORT_GAME_LOG_LINES);
                    line(format!(
                        "gra (ostatnie wiersze dziennika, {}):",
                        lines.len() - keep
                    ));
                    for entry in &lines[keep..] {
                        line(format!("  {}", one_line(entry.clone())));
                    }
                }
            }
        }
    }
    // Why the last Play was refused, when it was: what was missing (the screen said how to fix each).
    if !facts.missing.is_empty() {
        line(format!("Graj: brakuje: {}", facts.missing.join(", ")));
    }
    line(format!("pady ({}):", facts.pads.len()));
    for pad in &facts.pads {
        line(format!("  {pad}"));
    }
    line("środowisko:".into());
    for name in FIXED_VARS {
        let value = env(name).map_or_else(|| "(brak)".to_string(), shown);
        line(format!("  {name}={value}"));
    }
    let mut names: Vec<&str> = facts
        .env_names
        .iter()
        .map(String::as_str)
        .filter(|n| VAR_PREFIXES.iter().any(|p| n.starts_with(p)))
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        if HIDDEN_VARS.contains(&name) {
            line(format!("  {name}=(ukryte)"));
        } else if let Some(value) = env(name) {
            line(format!("  {name}={}", shown(value)));
        }
    }
    out
}

/// How many of the log's Steam lines the report carries.
pub const STEAM_LOG_LINES: usize = 20;
/// The log is read only up to this size (it is rotated at 1 MiB).
const LOG_READ_BYTES: u64 = 2 * 1024 * 1024;

/// Appends `<unix> <text>` to `logs/launcher.log` (0600, never through a link). For what the UI itself must leave a
/// trace of (`game input:` lines while a game runs); a log that cannot be written is dropped.
pub fn launcher_log_line(layout: &Layout, text: &str) {
    use pgl_core::os::fs::OpenOptionsExt as _;
    let path = layout.logs().join("launcher.log");
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{secs} {text}");
    }
}

/// The last [`STEAM_LOG_LINES`] lines of `logs/launcher.log` written by the Steam flow
/// (`<unix> steam: …`, also its "SteamApply" lines), oldest first, made fit to share
/// ([`redact_steam_lines`] with `home`); none when there is no log. The log itself keeps them
/// as they are.
pub fn steam_log_lines(layout: &Layout, home: Option<&str>) -> Vec<String> {
    let path = layout.logs().join("launcher.log");
    let readable =
        std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= LOG_READ_BYTES);
    if !readable {
        return Vec::new();
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| {
            l.split_once(' ').is_some_and(|(_, rest)| {
                rest.starts_with("steam:") || rest.starts_with("SteamApply")
            })
        })
        .map(str::to_string)
        .collect();
    let keep = lines.len().saturating_sub(STEAM_LOG_LINES);
    lines.drain(..keep);
    redact_steam_lines(lines, home)
}

/// The Steam lines as the shareable report carries them: the home folder as `~` (also at a
/// line's end or before `:`, and any `/home/<name>` when `home` is not known), and every Steam
/// account folder number (`userdata/<id>`, personal) as `[konto N]`, numbered by first
/// appearance over the whole report and the same for the same account in every line, also
/// where the number stands without its folder (before or after the line that names it).
pub fn redact_steam_lines(lines: Vec<String>, home: Option<&str>) -> Vec<String> {
    const MARK: &str = "userdata/";
    let home = home
        .map(|h| h.trim_end_matches('/'))
        .filter(|h| h.len() > 1);
    // All account numbers first, so a line before the one that names a folder is covered.
    let mut ids: Vec<String> = Vec::new();
    for line in &lines {
        let mut from = 0;
        while let Some(at) = line[from..].find(MARK) {
            let start = from + at + MARK.len();
            let digits: String = line[start..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if !digits.is_empty() && !ids.contains(&digits) {
                ids.push(digits.clone());
            }
            from = start + digits.len();
        }
    }
    lines
        .into_iter()
        .map(|line| {
            let mut line = match home {
                Some(home) => replace_folder(&line, home),
                None => line,
            };
            line = replace_homes(&line);
            for (n, id) in ids.iter().enumerate() {
                line = replace_number(&line, id, &format!("[konto {}]", n + 1));
            }
            line
        })
        .collect()
}

/// Whether `c` can continue a file name (so a folder name followed by it is another name).
fn continues_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// `text` with the folder `dir` (not a longer name that starts like it) replaced by `~`.
fn replace_folder(text: &str, dir: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(dir) {
        let after = rest[at + dir.len()..].chars().next();
        out.push_str(&rest[..at]);
        if after.is_some_and(continues_name) {
            out.push_str(dir);
        } else {
            out.push('~');
        }
        rest = &rest[at + dir.len()..];
    }
    out.push_str(rest);
    out
}

/// `text` with every `/home/<name>` replaced by `~` (a home folder that `$HOME` did not name).
fn replace_homes(text: &str) -> String {
    const HOME: &str = "/home/";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(HOME) {
        out.push_str(&rest[..at]);
        let name_len: usize = rest[at + HOME.len()..]
            .chars()
            .take_while(|c| continues_name(*c))
            .map(char::len_utf8)
            .sum();
        if name_len == 0 {
            out.push_str(HOME);
        } else {
            out.push('~');
        }
        rest = &rest[at + HOME.len() + name_len..];
    }
    out.push_str(rest);
    out
}

/// `text` with every whole number `id` (not part of a longer number) replaced by `with`.
fn replace_number(text: &str, id: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(id) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + id.len()..].chars().next();
        out.push_str(&rest[..at]);
        if before.is_some_and(|c| c.is_ascii_digit()) || after.is_some_and(|c| c.is_ascii_digit()) {
            out.push_str(id);
        } else {
            out.push_str(with);
        }
        rest = &rest[at + id.len()..];
    }
    out.push_str(rest);
    out
}

/// How many of the game log's last lines are read for its view on the diagnostics screen.
pub const GAME_LOG_LINES: usize = 200;
/// How many of them the report carries.
pub const REPORT_GAME_LOG_LINES: usize = 60;
/// Only the log's end is read: a game log can be large.
const GAME_LOG_TAIL_BYTES: u64 = 256 * 1024;
/// A longer line is cut (a dump of one huge line would fill the view).
const GAME_LOG_LINE_CHARS: usize = 500;

/// Who is signed in, as the game log may name them (the player's name and UUID).
#[derive(Debug, Clone, Default)]
pub struct Player {
    pub name: String,
    pub uuid: String,
}

/// The last [`GAME_LOG_LINES`] lines of the game log at `path`, oldest first, made fit to
/// share ([`shareable`]); `None` when it is not a regular file or cannot be read. Only the
/// file's last [`GAME_LOG_TAIL_BYTES`] are read, without following a link or waiting on a
/// pipe; bytes that are not UTF-8 are shown as `�`.
pub fn game_log_lines(
    path: &std::path::Path,
    home: Option<&str>,
    players: &[Player],
) -> Option<Vec<String>> {
    use pgl_core::os::fs::OpenOptionsExt as _;
    use std::io::{Read as _, Seek as _, SeekFrom};

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let from = meta.len().saturating_sub(GAME_LOG_TAIL_BYTES);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(GAME_LOG_TAIL_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text
        .lines()
        // Read from the middle of the file: its first line is only a line's end.
        .skip(usize::from(from > 0))
        .map(|l| {
            let l = l.replace('\t', "    ");
            let l: String = l.chars().filter(|c| !c.is_control()).collect();
            match l.char_indices().nth(GAME_LOG_LINE_CHARS) {
                Some((at, _)) => format!("{}…", &l[..at]),
                None => l,
            }
        })
        .collect();
    let keep = lines.len().saturating_sub(GAME_LOG_LINES);
    lines.drain(..keep);
    Some(shareable(lines, home, players))
}

/// What a log view shows of the file at `path` (Zaawansowane's „Dzienniki i awarie”, Diagnostics' game log): its
/// first [`GAME_LOG_LINES`] lines when `from_top` (a crash file, whose cause is at its beginning; HotSpot's run to
/// thousands of lines), else its last ones ([`game_log_lines`]); made fit to share ([`shareable`]) and redacted by
/// shape (`pgl_core::crashfile::redact`: `--accessToken`, `token:…:`, JWT), whichever file it came from. `None` when
/// it is not a regular file or cannot be read.
pub fn view_lines(
    path: &std::path::Path,
    from_top: bool,
    home: Option<&str>,
    players: &[Player],
) -> Option<Vec<String>> {
    let lines = if from_top {
        use pgl_core::os::fs::OpenOptionsExt as _;
        use std::io::Read as _;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            .ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(GAME_LOG_TAIL_BYTES)
            .read_to_end(&mut bytes)
            .ok()?;
        let lines: Vec<String> = String::from_utf8_lossy(&bytes)
            .lines()
            .take(GAME_LOG_LINES)
            .map(|l| {
                let l = l.replace('\t', "    ");
                let l: String = l.chars().filter(|c| !c.is_control()).collect();
                match l.char_indices().nth(GAME_LOG_LINE_CHARS) {
                    Some((at, _)) => format!("{}…", &l[..at]),
                    None => l,
                }
            })
            .collect();
        shareable(lines, home, players)
    } else {
        game_log_lines(path, home, players)?
    };
    Some(
        lines
            .into_iter()
            .map(|l| pgl_core::crashfile::redact(&l, &[]))
            .collect(),
    )
}

/// The last game's log for the report and the screen: the path and its last lines.
pub fn game_log_for_report(
    path: &std::path::Path,
    home: Option<&str>,
    players: &[Player],
) -> GameLog {
    GameLog {
        path: shareable(vec![path.display().to_string()], home, players)
            .pop()
            .unwrap_or_default(),
        lines: game_log_lines(path, home, players),
    }
}

/// `lines` made fit to share: what [`redact_steam_lines`] does (the home folder, Steam
/// account folders), and every signed-in player's name and UUID (also with its dashes) as
/// `[gracz]`.
pub fn shareable(lines: Vec<String>, home: Option<&str>, players: &[Player]) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for p in players {
        let uuid = p.uuid.replace('-', "");
        if uuid.len() == 32 {
            words.push(format!(
                "{}-{}-{}-{}-{}",
                &uuid[..8],
                &uuid[8..12],
                &uuid[12..16],
                &uuid[16..20],
                &uuid[20..]
            ));
        }
        words.extend([uuid, p.name.clone()]);
    }
    words.retain(|w| w.chars().count() >= 3);
    redact_steam_lines(lines, home)
        .into_iter()
        .map(|mut line| {
            for word in &words {
                line = replace_word(&line, word, "[gracz]");
            }
            line
        })
        .collect()
}

/// `text` with `word` (not inside a longer name, ASCII letters in any case) replaced by
/// `with`. ASCII case folding keeps every byte where it was, so the two texts line up.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let (lower, needle) = (text.to_ascii_lowercase(), word.to_ascii_lowercase());
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(at) = lower[from..].find(&needle) {
        let start = from + at;
        let end = start + needle.len();
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        out.push_str(&text[from..start]);
        if before.is_some_and(continues_name) || after.is_some_and(continues_name) {
            out.push_str(&text[start..end]);
        } else {
            out.push_str(with);
        }
        from = end;
    }
    out.push_str(&text[from..]);
    out
}

/// Writes the report to `logs/diagnostics-<unix>.txt` (mode 0600, never over an existing file).
pub fn write_report(layout: &Layout, text: &str) -> pgl_core::Result<PathBuf> {
    use pgl_core::os::fs::OpenOptionsExt;

    let io_err = |path: &std::path::Path| {
        let path = path.to_path_buf();
        move |source| pgl_core::Error::Io { path, source }
    };
    let dir = layout.logs();
    std::fs::create_dir_all(&dir).map_err(io_err(&dir))?;
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Two saves in the same second get a suffix; `create_new` also refuses a planted symlink.
    let mut attempt = 0u32;
    loop {
        let name = match attempt {
            0 => format!("diagnostics-{unix}.txt"),
            n => format!("diagnostics-{unix}-{n}.txt"),
        };
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(text.as_bytes()).map_err(io_err(&path))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 100 => {
                attempt += 1;
            }
            Err(e) => return Err(io_err(&path)(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn frame_stats_percentiles() {
        let mut s = FrameStats::default();
        for ms in 1..=100 {
            s.push(Duration::from_millis(ms));
        }
        assert_eq!(s.p50(), Duration::from_millis(50));
        assert_eq!(s.p95(), Duration::from_millis(95));
    }

    #[test]
    fn frame_stats_keep_the_last_600() {
        let mut s = FrameStats::default();
        for _ in 0..1000 {
            s.push(Duration::from_millis(100));
        }
        for _ in 0..FRAME_WINDOW {
            s.push(Duration::from_millis(10));
        }
        assert_eq!(s.len(), FRAME_WINDOW);
        assert_eq!(s.p95(), Duration::from_millis(10));
        assert_eq!(FrameStats::default().p95(), Duration::ZERO);
    }

    #[test]
    fn cpu_percent_math() {
        assert_eq!(
            cpu_percent((100, 0), (150, 0), Duration::from_secs(10)),
            5.0
        );
        assert_eq!(
            cpu_percent((10, 10), (60, 60), Duration::from_secs(1)),
            100.0
        );
        assert_eq!(cpu_percent((5, 5), (5, 5), Duration::ZERO), 0.0);
    }

    #[test]
    fn stat_fields_after_the_command_name() {
        let line =
            "4242 (my (odd) name) S 1 4242 4242 0 -1 4194304 100 0 0 0 1234 567 0 0 20 0 1 0";
        assert_eq!(parse_stat(line), Some((1234, 567)));
        assert_eq!(parse_stat("garbage"), None);
        // /proc is Linux's: the CPU measure is not there on Windows yet.
        if cfg!(target_os = "linux") {
            assert!(read_self_ticks().is_ok());
        }
    }

    /// Account numbers are personal and the report is shared: they become "konto 1, 2, …"
    /// (stable within one report), and the home folder becomes `~`.
    #[test]
    fn steam_lines_hide_account_numbers_and_the_home_folder() {
        let home = "/home/fixture-user";
        let lines = vec![
            format!(
                "1 steam: {home}/.local/share/Steam/userdata/424242421/config/shortcuts.vdf: denied"
            ),
            format!(
                "2 steam: {home}/.local/share/Steam/userdata/535353531: shortcuts.vdf cannot be read"
            ),
            format!(
                "3 steam: {home}/.local/share/Steam/userdata/424242421: no entry of ours (424242421)"
            ),
            "4 steam: artwork checked on 1 of 2 accounts".to_string(),
        ];
        let out = redact_steam_lines(lines, Some(&format!("{home}/")));
        assert_eq!(
            out,
            [
                "1 steam: ~/.local/share/Steam/userdata/[konto 1]/config/shortcuts.vdf: denied",
                "2 steam: ~/.local/share/Steam/userdata/[konto 2]: shortcuts.vdf cannot be read",
                "3 steam: ~/.local/share/Steam/userdata/[konto 1]: no entry of ours ([konto 1])",
                "4 steam: artwork checked on 1 of 2 accounts",
            ]
        );
        let text = report(
            |_| None,
            &DiagFacts {
                steam_log: out,
                ..DiagFacts::default()
            },
        );
        for secret in ["424242421", "535353531", home, "fixture-user"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        // Another folder that merely starts like the home folder is not taken for it, but as
        // a home folder of its own it is hidden all the same.
        assert_eq!(
            replace_folder("/home/fixture-user2/x", home),
            "/home/fixture-user2/x"
        );
        assert_eq!(
            redact_steam_lines(vec!["/home/fixture-user2/x".into()], Some(home)),
            ["~/x"]
        );
        // Edge cases: the home folder at a line's end and before ':', an id before the line
        // that names its folder, and a home folder that $HOME did not name.
        let edges = redact_steam_lines(
            vec![
                "1 steam: lost 535353531 again".into(),
                format!("2 steam: {home}: denied"),
                format!("3 steam: cannot read {home}"),
                "4 steam: /x/Steam/userdata/535353531: damaged".into(),
                "5 steam: /home/someone-else/.steam/steam: gone".into(),
            ],
            Some(home),
        );
        assert_eq!(
            edges,
            [
                "1 steam: lost [konto 1] again",
                "2 steam: ~: denied",
                "3 steam: cannot read ~",
                "4 steam: /x/Steam/userdata/[konto 1]: damaged",
                "5 steam: ~/.steam/steam: gone",
            ]
        );
        let unset = redact_steam_lines(vec![format!("{home}/x: denied")], None);
        assert_eq!(unset, ["~/x: denied"]);
        // A longer number that merely contains an id stays as it is.
        assert_eq!(
            replace_number("x 1424242421 y", "424242421", "K"),
            "x 1424242421 y"
        );
    }

    #[test]
    fn report_carries_the_last_steam_lines() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        assert!(steam_log_lines(&layout, None).is_empty());
        let facts = DiagFacts::default();
        assert!(report(|_| None, &facts).contains("Steam: brak wpisów w dzienniku"));
        std::fs::create_dir_all(layout.logs()).unwrap();
        let mut log = String::from("1 Play: network\n");
        for i in 0..25 {
            log.push_str(&format!("{i} steam: /home/x/userdata/1: entry {i}\n"));
        }
        log.push_str("99 SteamApply: ignored, one is running\n100 Repair: disk\n");
        std::fs::write(layout.logs().join("launcher.log"), log).unwrap();
        let lines = steam_log_lines(&layout, Some("/home/x"));
        assert_eq!(lines.len(), STEAM_LOG_LINES);
        assert_eq!(lines[0], "6 steam: ~/userdata/[konto 1]: entry 6");
        assert_eq!(lines[19], "99 SteamApply: ignored, one is running");
        let text = report(
            |_| None,
            &DiagFacts {
                steam_log: lines,
                ..DiagFacts::default()
            },
        );
        assert!(
            text.contains("Steam (ostatnie wpisy dziennika, 20):"),
            "{text}"
        );
        assert!(
            text.contains("  24 steam: ~/userdata/[konto 1]: entry 24"),
            "{text}"
        );
        assert!(
            !text.contains("Play: network") && !text.contains("Repair"),
            "{text}"
        );
    }

    #[cfg(unix)]
    /// Final review I3: the report names the last game's log and carries its end, made fit
    /// to share; a log that cannot be read is said, a large one is read from its end only.
    #[test]
    fn report_carries_the_game_logs_end() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_str().unwrap().to_string();
        let log = dir.path().join("logs").join("game-1.log");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        let mut text = String::new();
        for i in 0..300 {
            text.push_str(&format!("[{i}] line {i}\n"));
        }
        text.push_str(&format!(
            "Setting user: Steve_X\nuuid 0123456789abcdef0123456789abcdef in {home}/a\n"
        ));
        text.push_str("at /home/other/.steam/steam/userdata/4242/x \u{1b}[31mred\n");
        text.push_str(&"x".repeat(2000));
        text.push('\n');
        let mut bytes = text.into_bytes();
        bytes.extend_from_slice(b"bad \xff byte\n");
        std::fs::write(&log, &bytes).unwrap();
        let players = [Player {
            name: "steve_x".into(),
            uuid: "01234567-89ab-cdef-0123-456789abcdef".into(),
        }];
        let got = game_log_for_report(&log, Some(&home), &players);
        assert_eq!(got.path, "~/logs/game-1.log");
        let lines = got.lines.clone().unwrap();
        assert_eq!(lines.len(), GAME_LOG_LINES);
        assert_eq!(lines[GAME_LOG_LINES - 5], "Setting user: [gracz]");
        assert_eq!(lines[GAME_LOG_LINES - 4], "uuid [gracz] in ~/a");
        assert_eq!(
            lines[GAME_LOG_LINES - 3],
            "at ~/.steam/steam/userdata/[konto 1]/x [31mred"
        );
        assert_eq!(
            lines[GAME_LOG_LINES - 2].chars().count(),
            GAME_LOG_LINE_CHARS + 1
        );
        assert_eq!(lines[GAME_LOG_LINES - 1], "bad \u{fffd} byte");

        let report_text = report(
            |_| None,
            &DiagFacts {
                game_log: Some(got),
                ..DiagFacts::default()
            },
        );
        assert!(
            report_text.contains("gra: dziennik ~/logs/game-1.log\n"),
            "{report_text}"
        );
        assert!(
            report_text.contains(&format!(
                "gra (ostatnie wiersze dziennika, {REPORT_GAME_LOG_LINES}):"
            )),
            "{report_text}"
        );
        assert!(report_text.contains("  Setting user: [gracz]\n"));
        assert!(!report_text.contains("Steve_X") && !report_text.contains(&home));

        // Only the end of a large log is read; its cut first line is left out.
        let big = dir.path().join("big.log");
        let mut text = "y".repeat(GAME_LOG_TAIL_BYTES as usize);
        text.push_str("\nlast\n");
        std::fs::write(&big, text).unwrap();
        assert_eq!(game_log_lines(&big, None, &[]).unwrap(), ["last"]);

        // Not readable, a link, a folder: said, never followed.
        let gone = game_log_for_report(&dir.path().join("gone.log"), None, &[]);
        assert_eq!(gone.lines, None);
        std::os::unix::fs::symlink(&log, dir.path().join("link.log")).unwrap();
        assert_eq!(
            game_log_lines(&dir.path().join("link.log"), None, &[]),
            None
        );
        assert_eq!(game_log_lines(dir.path(), None, &[]), None);
        let text = report(
            |_| None,
            &DiagFacts {
                game_log: Some(gone),
                ..DiagFacts::default()
            },
        );
        assert!(text.contains("(nie da się odczytać dziennika)"), "{text}");
        assert!(report(|_| None, &DiagFacts::default()).contains("gra: nie była uruchomiona"));
    }

    #[test]
    fn report_lists_env_but_no_secrets() {
        let env: HashMap<&str, &str> = HashMap::from([
            ("PGL_CLIENT_ID", "secret-id"),
            ("DISPLAY", ":0"),
            ("SteamGameId", "123"),
            ("SDL_GAMECONTROLLER_IGNORE_DEVICES", "0x28de/0x1205"),
            ("HOME", "/home/fixture-login"),
            (
                "LD_PRELOAD",
                "/home/fixture-login/.local/share/Steam/ubuntu12_32/gameoverlayrenderer.so:\
                 /home/other-login/.steam/ubuntu12_64/gameoverlayrenderer.so",
            ),
            ("SteamClientLaunch", "/home/fixture-login/.steam/steam"),
        ]);
        let facts = DiagFacts {
            version: "playergency-launcher 0.1.0 (abc1234)".into(),
            env_names: env.keys().map(|k| k.to_string()).collect(),
            pads: vec!["Steam Deck (28de:1205)".into()],
            ..DiagFacts::default()
        };
        let text = report(|k| env.get(k).map(|v| v.to_string()), &facts);
        assert!(text.contains("DISPLAY=:0"), "{text}");
        assert!(text.contains("SteamGameId=123"), "{text}");
        assert!(
            text.contains("SDL_GAMECONTROLLER_IGNORE_DEVICES=0x28de/0x1205"),
            "{text}"
        );
        assert!(text.contains("WAYLAND_DISPLAY=(brak)"), "{text}");
        assert!(
            text.contains("playergency-launcher 0.1.0 (abc1234)"),
            "{text}"
        );
        assert!(text.contains("Steam Deck (28de:1205)"), "{text}");
        assert!(!text.contains("secret-id"), "{text}");
        assert!(!text.contains("PGL_CLIENT_ID"), "{text}");
        // Security M6: no login name through a path in a value.
        assert!(
            text.contains(
                "LD_PRELOAD=~/.local/share/Steam/ubuntu12_32/gameoverlayrenderer.so:\
                 ~/.steam/ubuntu12_64/gameoverlayrenderer.so"
            ),
            "{text}"
        );
        assert!(text.contains("SteamClientLaunch=~/.steam/steam"), "{text}");
        assert!(!text.contains("login"), "{text}");
        assert!(!text.contains("HOME="), "{text}");
    }

    /// Play refused for missing components: the report says which, and says nothing when nothing was missing.
    #[test]
    fn report_lists_what_play_was_missing() {
        let facts = DiagFacts {
            missing: vec!["Bubblewrap (bwrap)".into(), "Dźwięk".into()],
            ..DiagFacts::default()
        };
        let text = report(|_| None, &facts);
        assert!(
            text.contains("Graj: brakuje: Bubblewrap (bwrap), Dźwięk"),
            "{text}"
        );
        let text = report(|_| None, &DiagFacts::default());
        assert!(!text.contains("brakuje"), "{text}");
    }

    #[test]
    fn report_hides_steam_user_names_and_names_font_and_compositor() {
        let env: HashMap<&str, &str> = HashMap::from([
            ("SteamUser", "nephew_login"),
            ("SteamAppUser", "nephew_login"),
            ("SteamGameId", "123"),
        ]);
        let facts = DiagFacts {
            env_names: env.keys().map(|k| k.to_string()).collect(),
            backend: "X11".into(),
            compositor: "X11".into(),
            font: "Bricolage Grotesque – załadowana: tak".into(),
            ..DiagFacts::default()
        };
        let text = report(|k| env.get(k).map(|v| v.to_string()), &facts);
        assert!(text.contains("SteamUser=(ukryte)"), "{text}");
        assert!(text.contains("SteamAppUser=(ukryte)"), "{text}");
        assert!(text.contains("SteamGameId=123"), "{text}");
        assert!(!text.contains("nephew_login"), "{text}");
        assert!(text.contains("backend (oczekiwany): X11"), "{text}");
        assert!(text.contains("kompozytor (gpui): X11"), "{text}");
        assert!(
            text.contains("czcionka: Bricolage Grotesque – załadowana: tak"),
            "{text}"
        );
    }

    #[test]
    fn report_file_is_private_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let a = write_report(&layout, "one").unwrap();
        let b = write_report(&layout, "two").unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with(layout.logs()));
        let name = a.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with("diagnostics-") && name.ends_with(".txt"),
            "{name}"
        );
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "two");
        pgl_core::testing::assert_mode(&a, 0o600);
    }

    /// A log view never shows a token: planted after Minecraft's flag, in the old session string and as a JWT, in a
    /// crash file read from its top and in a log read from its end; a long crash file shows its beginning.
    #[test]
    fn a_log_view_shows_no_token_and_a_crash_file_from_its_top() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("hs_err.txt");
        let token = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJlLXZhbHVl";
        let mut text = format!(
            "# SIGSEGV first line\nCommand Line: x {} abcdefgh12345678 y\nsession token:{token}:uuid\n",
            pgl_core::crashfile::FLAG
        );
        for i in 0..5000 {
            text.push_str(&format!("frame {i}\n"));
        }
        std::fs::write(&p, &text).unwrap();
        for from_top in [true, false] {
            let lines = view_lines(&p, from_top, None, &[]).unwrap();
            let all = lines.join("\n");
            assert!(
                !all.contains("abcdefgh12345678") && !all.contains(token),
                "{from_top}"
            );
            assert_eq!(lines.len(), GAME_LOG_LINES);
        }
        let top = view_lines(&p, true, None, &[]).unwrap();
        assert_eq!(top[0], "# SIGSEGV first line");
        assert!(top[1].contains(pgl_core::crashfile::MASK));
        let end = view_lines(&p, false, None, &[]).unwrap();
        assert_eq!(end.last().map(String::as_str), Some("frame 4999"));
    }
}
