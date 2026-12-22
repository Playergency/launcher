//! A game's last runs and crashes, for Zaawansowane's „Dzienniki i awarie” (batch B): which files there
//! are and the line that says why a crash happened.
//!
//! The files: Minecraft's crash reports (`.minecraft/crash-reports/crash-*.txt`), the JVM's crash files as the
//! launcher keeps them (`logs/<instance>-jvm-crash-*.txt`, already redacted by [`crate::crashfile`]), the game's own
//! `latest.log`, the launcher's log of each run (`logs/<instance>-<UTC time>.log`, redacted while written) and the
//! launcher's own device-wide `logs/launcher.log`. Crashes come first, newest first; then
//! `latest.log`; then the runs, newest first; at most [`KEEP`] of each kind; `launcher.log` last. Nothing
//! is followed through a link, and only regular files count. The viewer redacts what it shows again
//! ([`crate::crashfile::redact`]): a token never reaches the screen, whichever file it came from.

use crate::os::libc;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::layout::Layout;

/// How many files of each kind are listed.
pub const KEEP: usize = 3;
/// How many run logs of one game stay in `logs/` ([`prune_runs`]): more than the viewer lists, so a player asked for
/// "the log of the day before" still has it. Each is at most about 32 MB (`logcap`), most far smaller.
pub const KEEP_RUNS: usize = 10;
/// How much of a file's beginning [`cause`] reads.
const HEAD_BYTES: u64 = 256 * 1024;

/// What a listed file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    /// Minecraft's own crash report.
    CrashReport,
    /// The JVM crashed (HotSpot's `hs_err` file, the launcher's redacted copy).
    JvmCrash,
    /// The game's `latest.log` (its last run, as the game writes it).
    Latest,
    /// The launcher's log of one run (the game's output).
    Run,
    /// The launcher's own `logs/launcher.log` (sign-ins, updates, failures; never a token).
    Launcher,
}

impl LogKind {
    /// Crash files open at their beginning (the cause is there); logs at their end (where a run stops).
    pub fn opens_at_top(self) -> bool {
        matches!(self, LogKind::CrashReport | LogKind::JvmCrash)
    }
}

/// One listed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    pub kind: LogKind,
    pub path: PathBuf,
    /// The file's name, as the viewer names it.
    pub name: String,
}

/// Regular files of `dir` whose names `keep` accepts, newest first, at most [`KEEP`].
fn newest(dir: &Path, keep: impl Fn(&str) -> bool) -> Vec<(String, PathBuf)> {
    let mut found = by_age(dir, keep);
    found.truncate(KEEP);
    found
}

/// Deletes the run logs of `instance` older than its newest [`KEEP_RUNS`] (by last write, the viewer's order), before
/// a game of it starts, so none of them is a running game's. Only names of this game's run logs
/// (`<instance>-YYYYmmdd-HHMMSS.log`) and only regular files: crash files, other games' logs and the launcher's own
/// stay. Best effort: a log that cannot be deleted stays for the next start.
pub fn prune_runs(layout: &Layout, instance: &str) {
    for (_, path) in
        (by_age(&layout.logs(), |n| is_run_log(n, instance)).into_iter()).skip(KEEP_RUNS)
    {
        let _ = std::fs::remove_file(path);
    }
}

/// Regular files of `dir` whose names `keep` accepts, newest first.
fn by_age(dir: &Path, keep: impl Fn(&str) -> bool) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(SystemTime, String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if !keep(&name) {
                return None;
            }
            let meta = std::fs::symlink_metadata(e.path()).ok()?;
            meta.is_file().then(|| {
                (
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    name,
                    e.path(),
                )
            })
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    found.into_iter().map(|(_, n, p)| (n, p)).collect()
}

/// `<instance>-YYYYmmdd-HHMMSS.log`: a run log of this instance (and not of one whose name only starts the same).
fn is_run_log(name: &str, instance: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(instance)
        .and_then(|r| r.strip_prefix('-'))
        .and_then(|r| r.strip_suffix(".log"))
    else {
        return false;
    };
    let b = rest.as_bytes();
    b.len() == 15
        && b[8] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 8 || c.is_ascii_digit())
}

/// The files of `instance`'s last runs and crashes, in the viewer's order (see the module). An instance name that is
/// not one plain name lists nothing.
pub fn list(layout: &Layout, instance: &str) -> Vec<LogFile> {
    if !crate::instance::valid_name(instance) {
        return Vec::new();
    }
    let Ok(dir) = layout.instance(instance) else {
        return Vec::new();
    };
    let game = dir.join(".minecraft");
    let logs = layout.logs();
    let jvm_prefix = format!("{instance}-jvm-crash-");
    let mut out = Vec::new();
    let mut add = |kind, found: Vec<(String, PathBuf)>| {
        out.extend(
            found
                .into_iter()
                .map(|(name, path)| LogFile { kind, path, name }),
        )
    };
    add(
        LogKind::CrashReport,
        newest(&game.join("crash-reports"), |n| {
            n.starts_with("crash-") && n.ends_with(".txt")
        }),
    );
    add(
        LogKind::JvmCrash,
        newest(&logs, |n| n.starts_with(&jvm_prefix) && n.ends_with(".txt")),
    );
    add(
        LogKind::Latest,
        newest(&game.join("logs"), |n| n == "latest.log"),
    );
    add(LogKind::Run, newest(&logs, |n| is_run_log(n, instance)));
    add(LogKind::Launcher, newest(&logs, |n| n == "launcher.log"));
    out
}

/// The beginning of `path` (at most [`HEAD_BYTES`]), never through a link or from a pipe.
fn head(path: &Path) -> Option<String> {
    use crate::os::fs::OpenOptionsExt as _;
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
    file.take(HEAD_BYTES).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The line that says why, for a crash file of `kind` at `path` (redacted, at most 300 characters); `None` for a
/// log, or when the file names no cause.
pub fn cause(kind: LogKind, path: &Path) -> Option<String> {
    let text = head(path)?;
    let line = match kind {
        LogKind::CrashReport => crash_report_cause(&text),
        LogKind::JvmCrash => jvm_crash_cause(&text),
        LogKind::Latest | LogKind::Run | LogKind::Launcher => None,
    }?;
    let line = crate::crashfile::redact(&line, &[]);
    Some(match line.char_indices().nth(300) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    })
}

/// Minecraft's crash report: its `Description:` and the exception right under it
/// (`java.lang.NullPointerException: …`), joined.
pub fn crash_report_cause(text: &str) -> Option<String> {
    let mut lines = text.lines();
    let description = lines
        .by_ref()
        .find_map(|l| l.strip_prefix("Description:"))
        .map(str::trim)?;
    let exception = lines
        .map(str::trim)
        .find(|l| !l.is_empty())
        .filter(|l| !l.starts_with("at ") && !l.starts_with("--"));
    Some(match exception {
        Some(e) => format!("{description} – {e}"),
        None => description.to_string(),
    })
}

/// HotSpot's crash file: the signal or error line (`SIGSEGV (0xb) at pc=…`, `There is insufficient memory …`,
/// `Internal Error …`) and the problematic frame (`C  [libgallium-26.1.2.so+0x…]`), joined.
pub fn jvm_crash_cause(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let body = |l: &str| l.trim_start_matches('#').trim().to_string();
    let what = lines.iter().take(60).map(|l| body(l)).find(|l| {
        [
            "SIG",
            "EXCEPTION_",
            "There is insufficient memory",
            "Internal Error",
            "Out of Memory",
        ]
        .iter()
        .any(|k| l.starts_with(k))
    })?;
    let frame = lines
        .iter()
        .position(|l| body(l).starts_with("Problematic frame:"))
        .and_then(|at| lines.get(at + 1))
        .map(|l| body(l))
        .filter(|l| !l.is_empty());
    Some(match frame {
        Some(f) => format!("{what} – {f}"),
        None => what,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn touch(p: &Path, text: &str, age_secs: u64) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
        let t = SystemTime::now() - std::time::Duration::from_secs(age_secs);
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(t).unwrap();
    }

    #[cfg(unix)]
    /// Crashes first (newest first), then latest.log, then the runs; at most three of each; another instance's
    /// logs, a link and a folder never.
    #[test]
    fn the_files_are_listed_crashes_first() {
        let d = tempfile::tempdir().unwrap();
        let layout = Layout::new(d.path());
        let game = layout.instance("main").unwrap().join(".minecraft");
        let logs = layout.logs();
        for (i, age) in [(1, 50), (2, 40), (3, 30), (4, 20)] {
            touch(
                &logs.join(format!("main-2026113{i}-120000.log")),
                "run",
                age,
            );
        }
        touch(&logs.join("main-a-20261130-120000.log"), "other", 1);
        touch(&logs.join("main2-20261130-120000.log"), "other", 1);
        touch(
            &logs.join("main-jvm-crash-20261130-120000.txt"),
            "# SIGSEGV",
            5,
        );
        touch(
            &game.join("crash-reports/crash-2026-11-30_12.00.00-client.txt"),
            "x",
            3,
        );
        touch(&game.join("logs/latest.log"), "latest", 2);
        touch(&logs.join("launcher.log"), "1 update: none", 100);
        touch(&logs.join("launcher.log.1"), "old", 100);
        std::os::unix::fs::symlink("/etc/passwd", logs.join("main-20261130-130000.log")).unwrap();
        std::fs::create_dir_all(game.join("crash-reports/crash-dir.txt")).unwrap();

        let got: Vec<(LogKind, String)> = list(&layout, "main")
            .into_iter()
            .map(|f| (f.kind, f.name))
            .collect();
        assert_eq!(
            got,
            [
                (
                    LogKind::CrashReport,
                    "crash-2026-11-30_12.00.00-client.txt".into()
                ),
                (
                    LogKind::JvmCrash,
                    "main-jvm-crash-20261130-120000.txt".into()
                ),
                (LogKind::Latest, "latest.log".into()),
                (LogKind::Run, "main-20261134-120000.log".into()),
                (LogKind::Run, "main-20261133-120000.log".into()),
                (LogKind::Run, "main-20261132-120000.log".into()),
                (LogKind::Launcher, "launcher.log".into()),
            ]
        );
        assert!(list(&layout, "../main").is_empty());
        // A game that never ran still shows the launcher's own log (device-wide).
        let none: Vec<LogKind> = list(&layout, "none").into_iter().map(|f| f.kind).collect();
        assert_eq!(none, [LogKind::Launcher]);
    }

    #[test]
    fn the_cause_line_of_each_crash_kind() {
        let report = "---- Minecraft Crash Report ----\n// Oops.\n\nTime: 2026-11-30\nDescription: Rendering overlay\n\n\
                      java.lang.NullPointerException: Cannot invoke \"x\"\n\tat a.b(c.java:1)\n";
        assert_eq!(
            crash_report_cause(report).as_deref(),
            Some("Rendering overlay – java.lang.NullPointerException: Cannot invoke \"x\"")
        );
        let hs = "#\n# A fatal error has been detected by the Java Runtime Environment:\n#\n\
                  #  SIGSEGV (0xb) at pc=0x00007f, pid=3, tid=4\n#\n# JRE version: 21\n# Problematic frame:\n\
                  # C  [libgallium-26.1.2.so+0x1234]\n#\n";
        assert_eq!(
            jvm_crash_cause(hs).as_deref(),
            Some("SIGSEGV (0xb) at pc=0x00007f, pid=3, tid=4 – C  [libgallium-26.1.2.so+0x1234]")
        );
        let oom =
            "#\n# There is insufficient memory for the Java Runtime Environment to continue.\n";
        assert!(
            jvm_crash_cause(oom)
                .unwrap()
                .starts_with("There is insufficient memory")
        );
        assert_eq!(crash_report_cause("no report"), None);

        // Through the file: redacted, and a log has no cause line.
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.txt");
        let token = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJlLXZhbHVl";
        std::fs::write(&p, format!("Description: boom {token}\n\nx\n")).unwrap();
        let line = cause(LogKind::CrashReport, &p).unwrap();
        assert!(
            !line.contains(token) && line.contains(crate::crashfile::MASK),
            "{line}"
        );
        assert_eq!(cause(LogKind::Run, &p), None);
    }
}
