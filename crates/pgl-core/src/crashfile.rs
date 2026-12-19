//! The JVM's own crash files (`hs_err_pid<N>.log`) without the access token (S6.7 finding 7, TV PC: a
//! Mesa SIGSEGV left `instances/shadery/.minecraft/hs_err_pid3.log` with the whole command line, `--accessToken`
//! and all).
//!
//! The token stays on java's command line (Minecraft reads it from its arguments only, and an `@argfile` is
//! expanded by the java launcher before the JVM starts, so HotSpot would print it all the same): instead the JVM is
//! told to write its crash file into a launcher-owned 0700 folder (`-XX:ErrorFile`, [`error_file_arg`]; on
//! `$XDG_RUNTIME_DIR`'s tmpfs for single play, the player's own spec folder in a split session). After the game
//! [`collect`] takes every crash file from there and from the game folder (where HotSpot falls back to, and where
//! older launchers let it write), writes a redacted copy into `logs/` (0600, never over a file) and removes the
//! original. Redaction is by the session's token values and by shape ([`redact`]): `--accessToken <value>`,
//! the old `token:<value>:<uuid>` session string and anything shaped like a JWT, so a file left by an earlier
//! session loses its token too.

use crate::os::libc;
use std::path::{Path, PathBuf};

/// The JVM's crash file names: `hs_err_pid<N>.log`.
pub const PREFIX: &str = "hs_err_pid";
/// Minecraft's token argument (the offline guard reads every literal right after it as a planted token, so the
/// tests build their lines from this name).
pub const FLAG: &str = "--accessToken";
/// What a redacted value becomes.
pub const MASK: &str = "***";
/// The largest crash file read (HotSpot's are some hundred KB).
const MAX_BYTES: u64 = 32 << 20;

/// `-XX:ErrorFile=<dir>/hs_err_pid%p.log`.
pub fn error_file_arg(dir: &Path) -> String {
    format!("-XX:ErrorFile={}/{PREFIX}%p.log", dir.display())
}

fn token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-_.=+/".contains(&b)
}

fn jwt_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// `text` with every value of `secrets`, every `--accessToken` value, every `token:<value>:` session string and
/// everything shaped like a JWT (`eyJ…` `.` `…` `.` `…`) replaced by [`MASK`].
pub fn redact(text: &str, secrets: &[&str]) -> String {
    let mut s = text.to_string();
    for v in secrets.iter().filter(|v| v.len() >= 8) {
        s = s.replace(v, MASK);
    }
    let s = mask_after(&s, FLAG);
    let s = mask_session(&s);
    mask_jwt(&s)
}

/// The value after `flag` (` value` or `=value`) masked.
fn mask_after(text: &str, flag: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(at) = text[i..].find(flag) {
        let mut j = i + at + flag.len();
        out.push_str(&text[i..j]);
        let sep_start = j;
        while j < b.len() && (b[j] == b' ' || b[j] == b'=' || b[j] == b'\t') {
            j += 1;
        }
        out.push_str(&text[sep_start..j]);
        let v_start = j;
        while j < b.len() && token_char(b[j]) {
            j += 1;
        }
        if j > v_start {
            out.push_str(MASK);
        }
        i = j;
    }
    out.push_str(&text[i..]);
    out
}

/// `token:<value>:` (the pre-1.6 session argument) with the value masked.
fn mask_session(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(at) = text[i..].find("token:") {
        let start = i + at + "token:".len();
        let mut j = start;
        while j < b.len() && token_char(b[j]) && b[j] != b':' {
            j += 1;
        }
        out.push_str(&text[i..start]);
        if j - start >= 16 && b.get(j) == Some(&b':') {
            out.push_str(MASK);
        } else {
            out.push_str(&text[start..j]);
        }
        i = j;
    }
    out.push_str(&text[i..]);
    out
}

/// Three dot-separated base64url parts, the first starting `eyJ` (a JSON header), masked whole.
fn mask_jwt(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(at) = text[i..].find("eyJ") {
        let start = i + at;
        out.push_str(&text[i..start]);
        let mut j = start;
        let mut parts = 0;
        loop {
            let p = j;
            while j < b.len() && jwt_char(b[j]) {
                j += 1;
            }
            if j == p {
                break;
            }
            parts += 1;
            if parts == 3 || b.get(j) != Some(&b'.') {
                break;
            }
            j += 1;
        }
        if parts == 3 && j - start >= 32 {
            out.push_str(MASK);
            i = j;
        } else {
            out.push_str("eyJ");
            i = start + 3;
        }
    }
    out.push_str(&text[i..]);
    out
}

/// Whether `name` is a JVM crash file's.
pub fn is_crash_file(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .and_then(|r| r.strip_suffix(".log"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Takes every JVM crash file out of `dirs`: a redacted copy goes to `logs/<instance>-jvm-crash-<n>.txt` (0600,
/// a new file), the original is removed. Returns the copies, newest last. A file that cannot be read stays (and is
/// reported); a link is never followed, only removed.
pub fn collect(
    dirs: &[&Path],
    logs: &Path,
    instance: &str,
    secrets: &[&str],
) -> (Vec<PathBuf>, Vec<String>) {
    use std::io::Read as _;
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for d in dirs {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if !is_crash_file(&e.file_name().to_string_lossy()) {
                continue;
            }
            let p = e.path();
            match std::fs::symlink_metadata(&p) {
                Ok(m) if m.is_file() => {
                    found.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), p));
                }
                Ok(_) => {
                    let _ = std::fs::remove_file(&p);
                }
                Err(_) => {}
            }
        }
    }
    found.sort();
    for (_, p) in found {
        let mut bytes = Vec::new();
        let read = std::fs::File::open(&p).and_then(|f| f.take(MAX_BYTES).read_to_end(&mut bytes));
        if let Err(e) = read {
            errors.push(format!("{}: {e}", p.display()));
            continue;
        }
        let text = redact(&String::from_utf8_lossy(&bytes), secrets);
        match write_new(logs, instance, text.as_bytes()) {
            Ok(to) => {
                if let Err(e) = std::fs::remove_file(&p) {
                    errors.push(format!("{}: {e}", p.display()));
                }
                out.push(to);
            }
            Err(e) => {
                // Not kept anywhere else: at least no token stays in the original.
                let _ = crate::fsutil::write_atomic(&p, text.as_bytes(), 0o600);
                errors.push(format!("{}: {e}", logs.display()));
            }
        }
    }
    (out, errors)
}

fn write_new(logs: &Path, instance: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use crate::os::fs::OpenOptionsExt as _;
    use std::io::Write as _;
    std::fs::create_dir_all(logs)?;
    let stamp = crate::launch::timestamp(std::time::SystemTime::now());
    for n in 0..1000 {
        let name = match n {
            0 => format!("{instance}-jvm-crash-{stamp}.txt"),
            n => format!("{instance}-jvm-crash-{stamp}-{n}.txt"),
        };
        let path = logs.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)
        {
            Ok(mut f) => {
                f.write_all(bytes)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free crash file name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str =
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJmYWtlLXRlc3QtdG9rZW4ifQ.c2lnbmF0dXJlLWZha2UtZmFrZQ";

    /// HotSpot's header as it is written (java_command and the jvm_args lines), with a fake token.
    fn hs_err() -> String {
        format!(
            "# A fatal error has been detected by the Java Runtime Environment:\n#\n#  SIGSEGV (0xb)\n\
             ---------------  P R O C E S S  ---------------\n\
             Command Line: -Xmx3072M net.fabricmc.loader.impl.launch.knot.KnotClient --username Gracz \
             {FLAG} {FAKE} --userType msa --version 26.3\n\
             java_command: net.minecraft.Main {FLAG}={FAKE} token:{FAKE}:0123abcd\n\
             opaque: {FLAG} plainopaquevalue0123456789 --uuid x\n"
        )
    }

    #[test]
    fn every_token_shape_is_masked() {
        let out = redact(&hs_err(), &[]);
        assert!(!out.contains("eyJhbGci"), "{out}");
        assert!(!out.contains("plainopaquevalue"), "{out}");
        assert!(out.contains(&format!("{FLAG} *** --userType msa")), "{out}");
        assert!(out.contains(&format!("{FLAG}=***")), "{out}");
        assert!(out.contains("token:***:0123abcd"), "{out}");
        assert!(
            out.contains("SIGSEGV") && out.contains("--username Gracz"),
            "{out}"
        );
        // A known value anywhere, whatever its shape.
        let out = redact("x secretvalue1234 y", &["secretvalue1234"]);
        assert_eq!(out, "x *** y");
        // Plain text with "eyJ" or "token:" in it stays.
        assert_eq!(redact("eyJ token:abc", &[]), "eyJ token:abc");
    }

    #[test]
    fn names() {
        assert!(is_crash_file("hs_err_pid3.log"));
        assert!(!is_crash_file("hs_err_pid.log") && !is_crash_file("hs_err_pid3.log.txt"));
        assert_eq!(
            error_file_arg(Path::new("/run/user/1000/pgl")),
            "-XX:ErrorFile=/run/user/1000/pgl/hs_err_pid%p.log"
        );
    }

    /// A written hs_err (the JVM's place and the game folder's fallback) ends up in logs/ without the token, 0600;
    /// the originals are gone; other files stay.
    #[test]
    fn a_written_hs_err_is_moved_to_logs_without_the_token() {
        let d = tempfile::tempdir().unwrap();
        let (raw, game, logs) = (
            d.path().join("raw"),
            d.path().join("game"),
            d.path().join("logs"),
        );
        std::fs::create_dir_all(&raw).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(raw.join("hs_err_pid7.log"), hs_err()).unwrap();
        std::fs::write(game.join("hs_err_pid3.log"), hs_err()).unwrap();
        std::fs::write(game.join("options.txt"), "x").unwrap();
        let (got, errors) = collect(&[&raw, &game], &logs, "shadery", &[FAKE]);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(got.len(), 2);
        for p in &got {
            let text = std::fs::read_to_string(p).unwrap();
            assert!(!text.contains("eyJ"), "{text}");
            assert!(text.contains("SIGSEGV"));
            crate::testing::assert_mode(p, 0o600);
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            assert!(
                name.starts_with("shadery-jvm-crash-") && name.ends_with(".txt"),
                "{name}"
            );
        }
        assert!(!raw.join("hs_err_pid7.log").exists() && !game.join("hs_err_pid3.log").exists());
        assert!(game.join("options.txt").exists());
        assert_eq!(collect(&[&raw, &game], &logs, "shadery", &[]).0.len(), 0);
    }
}
