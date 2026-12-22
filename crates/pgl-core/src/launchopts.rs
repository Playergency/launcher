//! A game's own launch options from Zaawansowane: extra JVM arguments, environment variables and
//! a wrapper command (`prime-run`, `mangohud`), and the rules that keep them from breaking the launcher's guarantees.
//!
//! The rules are conservative and the same in the UI (which refuses with the reason) and in the plan
//! ([`crate::launch::plan`] leaves a refused one out and warns: `instance.toml` and the CLI bypass the UI). What they
//! guard:
//!
//! - **No other sign-in.** No Java agent at all (`-javaagent`, `-agentlib`, `-agentpath`, a debugger): an agent such
//!   as authlib-injector swaps Mojang's session servers for another, which is an offline path; an agent inside the
//!   game folder is no better (arbitrary code with the session in reach; mods are the supported way). No
//!   `-Dminecraft.api.*` (the same swap by property), no own trust store (`javax.net.ssl.*`).
//! - **The token stays where it is.** Nothing the JVM would write its command line or memory to a file with: the
//!   crash file (the launcher points it at its own 0700 folder), heap dumps, `-XX:OnError`, `-XX:Flags`, VM logs,
//!   flight recordings, `-Xlog`, JMX. Nothing is ever expanded: an argument, a value or a wrapper word with `${` is
//!   refused, so a later change of the expansion cannot reach the session's variables. The environment cannot smuggle
//!   JVM options past these rules (`JAVA_TOOL_OPTIONS` and its siblings, `CLASSPATH`), cannot preload a library
//!   (`LD_PRELOAD`, `LD_AUDIT`) and cannot set the launcher's own variables (`PGL_*`).
//! - **The command line keeps its shape.** Every JVM argument is one self-contained option starting with `-`: a bare
//!   word would land before the main class and become it. No class path, module path, `-jar` or `@argfile`. The
//!   launcher's own properties (`-Duser.home`, `-Djava.class.path`, `-Djava.library.path`, `-Dplayergency.*`) and
//!   the mod loaders' extra-mod lists (`-Dfabric.addMods`, `-Dloader.addMods`: a ready pack's mods stay the pack's)
//!   are refused. Memory is „Pamięć dla gry”'s (`-Xmx`, `-Xms`).
//! - **The wrapper is a known program, not a shell line.** Its words are split on white space and never pass through
//!   a shell; the first is one of [`WRAPPERS`] (GPU offload, overlays, scheduling: programs that run the command they
//!   are given and nothing else), found on the `PATH` by name (no path of its own), never one that runs the game as
//!   another user. Its other words are options or numbers only (`-n 5`, `-c 0-3`), so no word can name a second
//!   program: `nice env LD_PRELOAD=…`, `prime-run sh -c …` or `strace` (which prints every argument) are refused, and
//!   so the variable and agent rules cannot be walked around through the wrapper. It runs innermost, right before
//!   java, so it sees java's arguments as gamescope, gamemoderun and MangoHud do (the session's token among them for
//!   1.7.2 and newer: Mojang's games read it from `--accessToken`; every process of the same user can read a command
//!   line anyway). A program of the same name earlier on the player's own `PATH` is his own choice on his own
//!   account, as every program he starts is.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// At most this many JVM arguments, environment variables or wrapper words.
pub const MAX_ITEMS: usize = 64;
/// At most this many characters in one of them.
pub const MAX_LEN: usize = 1024;

/// Why an option is refused (the UI says it in its words).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Too many, or one too long.
    TooLong,
    /// A JVM argument that is not one `-option` (a bare word, white space, an `@argfile`).
    NotAnOption,
    /// `-Xmx` / `-Xms`: „Pamięć dla gry” sets them.
    Memory,
    /// A Java agent or a debugger.
    Agent,
    /// Something that writes the command line or the memory to a file (crash file, heap dump, VM log, flight
    /// recording, JMX, `OnError`).
    Dumps,
    /// A class path, module path or `-jar`: the launcher builds those.
    ClassPath,
    /// A property the launcher sets or guards (`user.home`, `minecraft.api.*`, `fabric.addMods`, …).
    Reserved,
    /// `${`: nothing here is ever expanded.
    Expansion,
    /// An environment variable's name that is not `[A-Za-z_][A-Za-z0-9_]*`.
    EnvName,
    /// A variable the launcher guards (`JAVA_TOOL_OPTIONS`, `LD_PRELOAD`, `PGL_*`, …).
    EnvReserved,
    /// A value with a line break or a NUL.
    EnvValue,
    /// A wrapper whose program is not a plain name found on the `PATH`.
    WrapperNotFound,
    /// A wrapper that runs the game as another user.
    WrapperAsRoot,
    /// A wrapper's program given as a path: only a name from the `PATH`.
    WrapperPath,
    /// A wrapper's program that is not one of [`WRAPPERS`].
    WrapperNotAllowed,
    /// A wrapper's argument that is neither an option (`-…`) nor a number (`5`, `0-3`, `0,2`).
    WrapperArg,
}

/// The JVM options a player may add that take no file or class (prefix forms, e.g. `--add-opens=`).
const LONG_OPTIONS: [&str; 7] = [
    "--add-opens=",
    "--add-exports=",
    "--add-reads=",
    "--add-modules=",
    "--enable-native-access=",
    "--enable-preview",
    "--illegal-access=",
];

/// Parts of an `-XX:` flag's name (lower case) that write something to a file or run a command.
const XX_DUMPS: [&str; 9] = [
    "file",
    "path",
    "dump",
    "onerror",
    "onoutofmemory",
    "log",
    "flight",
    "jfr",
    "flags",
];

/// Property names (lower case, a prefix where it ends in `.`) the launcher sets or guards.
const RESERVED_PROPS: [&str; 10] = [
    "user.home",
    "java.class.path",
    "java.library.path",
    "java.home",
    "playergency.",
    "minecraft.api.",
    "fabric.addmods",
    "loader.addmods",
    "javax.net.ssl.",
    "jdk.attach.",
];

/// Whether `name` (lower case) names log4j's configuration file, which decides what is written where: log4j reads the
/// property under every one of its prefixes and spellings (`log4j2.configurationFile`, `log4j.configuration-file`,
/// `org.apache.logging.log4j.configurationFile`).
fn is_log4j_config(name: &str) -> bool {
    let plain: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    plain.contains("log4j") && plain.ends_with("configurationfile")
}

/// Variables the player cannot set: JVM options past the rules above, preloads, the launcher's own.
const RESERVED_ENV: [&str; 8] = [
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "CLASSPATH",
    "LD_PRELOAD",
    "LD_AUDIT",
    "JAVA_HOME",
    "PATH",
];

/// Wrapper programs that would run the game as another user.
const AS_ROOT: [&str; 5] = ["sudo", "doas", "pkexec", "su", "run0"];

/// The programs a wrapper may be: each runs the command it is given (java, with its arguments) and adds only what
/// it is for: GPU offload (`prime-run`, `nvidia-offload`, `pvkrun`, `primusrun`, `optirun`), an overlay or capture
/// (`mangohud`, `obs-gamecapture`), a frame limiter (`strangle`), Feral GameMode (`gamemoderun`), PipeWire's JACK
/// (`pw-jack`), and the scheduling tools (`nice`, `ionice`, `taskset`). No shell, no interpreter, no `env`, no
/// tracer or debugger (each would let a word run something else or print java's arguments into the game's log).
pub const WRAPPERS: [&str; 13] = [
    "prime-run",
    "nvidia-offload",
    "pvkrun",
    "primusrun",
    "optirun",
    "mangohud",
    "obs-gamecapture",
    "strangle",
    "gamemoderun",
    "pw-jack",
    "nice",
    "ionice",
    "taskset",
];

/// Checks one extra JVM argument.
pub fn check_jvm_arg(arg: &str) -> Result<(), Why> {
    if arg.chars().count() > MAX_LEN {
        return Err(Why::TooLong);
    }
    if arg.contains("${") {
        return Err(Why::Expansion);
    }
    if !arg.starts_with('-')
        || arg.len() < 2
        || arg.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(Why::NotAnOption);
    }
    let lower = arg.to_ascii_lowercase();
    if lower.starts_with("--") {
        return match LONG_OPTIONS.iter().any(|o| lower.starts_with(o)) {
            true => Ok(()),
            false
                if [
                    "--class-path",
                    "--module-path",
                    "--module",
                    "--upgrade-module-path",
                ]
                .iter()
                .any(|o| lower.starts_with(o)) =>
            {
                Err(Why::ClassPath)
            }
            false => Err(Why::NotAnOption),
        };
    }
    if lower.starts_with("-javaagent")
        || lower.starts_with("-agentlib")
        || lower.starts_with("-agentpath")
        || lower.starts_with("-xrun")
        || lower.starts_with("-xdebug")
        || lower.contains("jdwp")
    {
        return Err(Why::Agent);
    }
    if lower.contains("jmxremote") || lower.starts_with("-xlog") {
        return Err(Why::Dumps);
    }
    if lower.starts_with("-xmx") || lower.starts_with("-xms") {
        return Err(Why::Memory);
    }
    if ["-cp", "-classpath", "-jar", "-p", "-m"].contains(&lower.as_str())
        || lower.starts_with("-xbootclasspath")
    {
        return Err(Why::ClassPath);
    }
    if let Some(flag) = lower.strip_prefix("-xx:") {
        let name = flag.trim_start_matches(['+', '-']);
        let name = name.split('=').next().unwrap_or_default();
        return match XX_DUMPS.iter().any(|d| name.contains(d)) {
            true => Err(Why::Dumps),
            false => Ok(()),
        };
    }
    if let Some(prop) = arg.strip_prefix("-D") {
        let name = prop
            .split('=')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name.is_empty() {
            return Err(Why::NotAnOption);
        }
        let reserved = RESERVED_PROPS.iter().any(|r| match r.ends_with('.') {
            true => name.starts_with(r),
            false => name == **r,
        });
        return match reserved
            || is_log4j_config(&name)
            || name.contains("token")
            || name.contains("session")
        {
            true => Err(Why::Reserved),
            false => Ok(()),
        };
    }
    // The other one-word options: `-X…` sizes and switches (the stack, the young generation, `-Xshare:…`), asserts,
    // `-server`, `-verbose:…`.
    let plain = lower.starts_with("-x")
        || ["-ea", "-da", "-esa", "-dsa", "-server", "-client"]
            .iter()
            .any(|o| lower == *o || lower.starts_with(&format!("{o}:")))
        || lower.starts_with("-enableassertions")
        || lower.starts_with("-disableassertions")
        || lower.starts_with("-verbose");
    match plain {
        true => Ok(()),
        false => Err(Why::NotAnOption),
    }
}

/// Checks a list of extra JVM arguments: the first refused one with its reason.
pub fn check_jvm_args(args: &[String]) -> Result<(), (String, Why)> {
    if args.len() > MAX_ITEMS {
        return Err((String::new(), Why::TooLong));
    }
    args.iter()
        .try_for_each(|a| check_jvm_arg(a).map_err(|why| (a.clone(), why)))
}

/// Checks one environment variable.
pub fn check_env(name: &str, value: &str) -> Result<(), Why> {
    let mut chars = name.chars();
    let shaped = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !shaped {
        return Err(Why::EnvName);
    }
    if name.len() > MAX_LEN || value.chars().count() > MAX_LEN {
        return Err(Why::TooLong);
    }
    let upper = name.to_ascii_uppercase();
    if RESERVED_ENV.contains(&upper.as_str()) || upper.starts_with("PGL_") {
        return Err(Why::EnvReserved);
    }
    if value.contains("${") {
        return Err(Why::Expansion);
    }
    if value.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err(Why::EnvValue);
    }
    Ok(())
}

/// Checks the environment variables: the first refused one (its name) with its reason.
pub fn check_envs(env: &BTreeMap<String, String>) -> Result<(), (String, Why)> {
    if env.len() > MAX_ITEMS {
        return Err((String::new(), Why::TooLong));
    }
    env.iter()
        .try_for_each(|(k, v)| check_env(k, v).map_err(|why| (k.clone(), why)))
}

/// Checks a wrapper's words without looking for its program (that is [`resolve_wrapper`]).
pub fn check_wrapper(words: &[String]) -> Result<(), Why> {
    if words.len() > MAX_ITEMS || words.iter().any(|w| w.chars().count() > MAX_LEN) {
        return Err(Why::TooLong);
    }
    if words.iter().any(|w| w.contains("${")) {
        return Err(Why::Expansion);
    }
    if words
        .iter()
        .any(|w| w.is_empty() || w.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err(Why::NotAnOption);
    }
    let Some(program) = words.first() else {
        return Ok(());
    };
    if program.contains(['/', '\\']) {
        return Err(Why::WrapperPath);
    }
    if AS_ROOT.contains(&program.as_str()) {
        return Err(Why::WrapperAsRoot);
    }
    if !WRAPPERS.contains(&program.as_str()) {
        return Err(Why::WrapperNotAllowed);
    }
    // An option, or a number or a range of them: never a word that could be a program or a variable.
    let plain =
        |w: &str| w.starts_with('-') || w.chars().all(|c| c.is_ascii_digit() || ",.:-".contains(c));
    if words[1..].iter().any(|w| !plain(w)) {
        return Err(Why::WrapperArg);
    }
    Ok(())
}

/// The wrapper's program found on `path` (the `PATH`), as an absolute path, with the rest of its words; `Err` when
/// a word is refused or the program is not there. An empty wrapper is `Ok(None)`.
pub fn resolve_wrapper(
    words: &[String],
    path: Option<&std::ffi::OsStr>,
) -> Result<Option<(PathBuf, Vec<String>)>, Why> {
    check_wrapper(words)?;
    let Some((program, rest)) = words.split_first() else {
        return Ok(None);
    };
    match crate::host::search_path(path, program) {
        Some(found) => Ok(Some((found, rest.to_vec()))),
        None => Err(Why::WrapperNotFound),
    }
}

/// A line of the UI's JVM-arguments field as arguments: split on white space.
pub fn parse_words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

/// A line of the UI's variables field (`NAME=value NAME2=value`) as variables; `Err` with the word that is not
/// `NAME=value`.
pub fn parse_env(line: &str) -> Result<BTreeMap<String, String>, String> {
    line.split_whitespace()
        .map(|w| match w.split_once('=') {
            Some((k, v)) if !k.is_empty() => Ok((k.to_string(), v.to_string())),
            _ => Err(w.to_string()),
        })
        .collect()
}

/// The variables as the field shows them (`NAME=value NAME2=value`).
pub fn env_line(env: &BTreeMap<String, String>) -> String {
    env.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyday_jvm_arguments_pass() {
        for a in [
            "-XX:+UseZGC",
            "-XX:+ZGenerational",
            "-XX:+UseG1GC",
            "-XX:MaxGCPauseMillis=50",
            "-XX:G1HeapRegionSize=16M",
            "-XX:+UnlockExperimentalVMOptions",
            "-XX:+AlwaysPreTouch",
            "-XX:+DisableExplicitGC",
            "-Xss16M",
            "-Xmn512M",
            "-Dsodium.checks.issue2561=false",
            "-Dfile.encoding=UTF-8",
            "-Dlog4j2.formatMsgNoLookups=true",
            "-Dfabric.debug.disableClassPathIsolation",
            "-ea",
            "--add-opens=java.base/java.lang=ALL-UNNAMED",
            "--enable-native-access=ALL-UNNAMED",
            "-verbose:gc",
        ] {
            assert_eq!(check_jvm_arg(a), Ok(()), "{a}");
        }
    }

    #[test]
    fn arguments_that_break_a_guarantee_are_refused_with_their_reason() {
        for (a, why) in [
            ("-javaagent:authlib-injector.jar=example.com", Why::Agent),
            ("-javaagent:/home/p/.minecraft/agent.jar", Why::Agent),
            ("-agentlib:jdwp=transport=dt_socket", Why::Agent),
            ("-agentpath:/tmp/x.so", Why::Agent),
            ("-Xrunjdwp:transport=dt_socket", Why::Agent),
            ("-XX:ErrorFile=/home/p/err.log", Why::Dumps),
            ("-XX:+HeapDumpOnOutOfMemoryError", Why::Dumps),
            ("-XX:HeapDumpPath=/tmp", Why::Dumps),
            ("-XX:OnError=sh", Why::Dumps),
            ("-XX:OnOutOfMemoryError=kill", Why::Dumps),
            ("-XX:Flags=/tmp/f", Why::Dumps),
            ("-XX:VMOptionsFile=/tmp/f", Why::Dumps),
            ("-XX:+LogVMOutput", Why::Dumps),
            ("-XX:LogFile=/tmp/vm.log", Why::Dumps),
            ("-XX:StartFlightRecording=filename=x.jfr", Why::Dumps),
            ("-Xlog:arguments:file=/tmp/a", Why::Dumps),
            ("-Dcom.sun.management.jmxremote", Why::Dumps),
            ("-Xmx16G", Why::Memory),
            ("-Xms4G", Why::Memory),
            ("-cp", Why::ClassPath),
            ("-jar", Why::ClassPath),
            ("--module-path=/tmp", Why::ClassPath),
            ("-Xbootclasspath/a:/tmp/x.jar", Why::ClassPath),
            ("-Duser.home=/tmp", Why::Reserved),
            ("-Djava.class.path=/tmp", Why::Reserved),
            ("-Djava.library.path=/tmp", Why::Reserved),
            ("-Dplayergency.pad.off=true", Why::Reserved),
            (
                "-Dminecraft.api.session.host=https://example.com",
                Why::Reserved,
            ),
            (
                "-Dminecraft.api.auth.host=https://example.com",
                Why::Reserved,
            ),
            ("-Dfabric.addMods=/tmp/mods", Why::Reserved),
            ("-Dloader.addMods=/tmp/mods", Why::Reserved),
            ("-Djavax.net.ssl.trustStore=/tmp/ts", Why::Reserved),
            ("-DaccessToken=x", Why::Reserved),
            ("-Djdk.attach.allowAttachSelf", Why::Reserved),
            ("-Djdk.attach.allowAttachSelf=true", Why::Reserved),
            ("-Dlog4j.configurationFile=/tmp/l.xml", Why::Reserved),
            ("-Dlog4j2.configurationFile=/tmp/l.xml", Why::Reserved),
            ("-Dlog4j2.configuration-file=/tmp/l.xml", Why::Reserved),
            ("-Dlog4jConfigurationFile=/tmp/l.xml", Why::Reserved),
            (
                "-Dorg.apache.logging.log4j.configurationFile=/tmp/l.xml",
                Why::Reserved,
            ),
            ("-Dx=${auth_access_token}", Why::Expansion),
            ("--accessToken", Why::NotAnOption),
            ("net.minecraft.client.main.Main", Why::NotAnOption),
            ("@/tmp/args", Why::NotAnOption),
            ("-Dx=a b", Why::NotAnOption),
            ("-", Why::NotAnOption),
            ("-D", Why::NotAnOption),
            ("-foo", Why::NotAnOption),
        ] {
            assert_eq!(check_jvm_arg(a), Err(why), "{a}");
        }
        let long = format!("-D{}=1", "a".repeat(MAX_LEN));
        assert_eq!(check_jvm_arg(&long), Err(Why::TooLong));
        let many = vec!["-ea".to_string(); MAX_ITEMS + 1];
        assert!(check_jvm_args(&many).is_err());
        let list = vec!["-XX:+UseZGC".to_string(), "-Xmx2G".to_string()];
        assert_eq!(check_jvm_args(&list), Err(("-Xmx2G".into(), Why::Memory)));
    }

    #[test]
    fn variables_are_checked_by_name_and_value() {
        assert_eq!(check_env("MANGOHUD", "1"), Ok(()));
        assert_eq!(check_env("__GL_THREADED_OPTIMIZATIONS", "1"), Ok(()));
        assert_eq!(check_env("DRI_PRIME", "1"), Ok(()));
        for (k, v, why) in [
            ("JAVA_TOOL_OPTIONS", "-javaagent:x.jar", Why::EnvReserved),
            ("_JAVA_OPTIONS", "-Xmx1G", Why::EnvReserved),
            ("jdk_java_options", "-Xmx1G", Why::EnvReserved),
            ("LD_PRELOAD", "/tmp/x.so", Why::EnvReserved),
            ("LD_AUDIT", "/tmp/x.so", Why::EnvReserved),
            ("CLASSPATH", "/tmp", Why::EnvReserved),
            ("PGL_JOIN", "x", Why::EnvReserved),
            ("PATH", "/tmp", Why::EnvReserved),
            ("1ABC", "x", Why::EnvName),
            ("A-B", "x", Why::EnvName),
            ("", "x", Why::EnvName),
            ("X", "${auth_access_token}", Why::Expansion),
            ("X", "a\nb", Why::EnvValue),
        ] {
            assert_eq!(check_env(k, v), Err(why), "{k}={v}");
        }
    }

    #[test]
    fn a_wrapper_is_a_known_program_on_the_path_with_options_only() {
        let w = |s: &str| parse_words(s);
        assert_eq!(check_wrapper(&w("prime-run")), Ok(()));
        assert_eq!(check_wrapper(&w("obs-gamecapture --flag")), Ok(()));
        assert_eq!(check_wrapper(&w("nice -n 5")), Ok(()));
        assert_eq!(check_wrapper(&w("taskset -c 0-3")), Ok(()));
        // No program but the known wrappers, and no argument that could be one: the variable and agent rules
        // cannot be walked around, nor java's arguments (the token's) printed.
        for (line, why) in [
            (
                "env JAVA_TOOL_OPTIONS=-javaagent:x.jar",
                Why::WrapperNotAllowed,
            ),
            ("env LD_PRELOAD=/tmp/x.so", Why::WrapperNotAllowed),
            ("sh -c", Why::WrapperNotAllowed),
            ("bash", Why::WrapperNotAllowed),
            ("python3", Why::WrapperNotAllowed),
            ("strace -f", Why::WrapperNotAllowed),
            ("gdb", Why::WrapperNotAllowed),
            ("nice env LD_PRELOAD=/tmp/x.so", Why::WrapperArg),
            ("prime-run sh -c", Why::WrapperArg),
            ("mangohud LD_PRELOAD=/tmp/x.so", Why::WrapperArg),
            ("taskset -c 0-3 strace", Why::WrapperArg),
        ] {
            assert_eq!(check_wrapper(&w(line)), Err(why), "{line}");
        }
        assert_eq!(check_wrapper(&[]), Ok(()));
        assert_eq!(check_wrapper(&w("sudo prime-run")), Err(Why::WrapperAsRoot));
        assert_eq!(check_wrapper(&w("/tmp/evil")), Err(Why::WrapperPath));
        assert_eq!(check_wrapper(&w("./evil")), Err(Why::WrapperPath));
        assert_eq!(
            check_wrapper(&w("strace ${auth_access_token}")),
            Err(Why::Expansion)
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prime-run");
        std::fs::write(&path, "#!/bin/sh\nexec \"$@\"\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let p = Some(dir.path().as_os_str());
        assert_eq!(
            resolve_wrapper(&w("no-such-tool"), p),
            Err(Why::WrapperNotAllowed)
        );
        assert_eq!(
            resolve_wrapper(&w("prime-run -x"), p),
            Ok(Some((path, vec!["-x".to_string()])))
        );
        assert_eq!(
            resolve_wrapper(&w("mangohud"), p),
            Err(Why::WrapperNotFound)
        );
        assert_eq!(resolve_wrapper(&[], p), Ok(None));
    }

    #[test]
    fn the_fields_read_and_write_their_lines() {
        let env = parse_env(" MANGOHUD=1  DRI_PRIME=pci-0000_01_00_0 ").unwrap();
        assert_eq!(env.len(), 2);
        assert_eq!(env_line(&env), "DRI_PRIME=pci-0000_01_00_0 MANGOHUD=1");
        assert_eq!(parse_env("MANGOHUD"), Err("MANGOHUD".into()));
        assert_eq!(parse_env("=1"), Err("=1".into()));
        assert_eq!(
            parse_env("A="),
            Ok(BTreeMap::from([("A".into(), String::new())]))
        );
        assert_eq!(parse_words(" -ea  -Xss8M\n"), vec!["-ea", "-Xss8M"]);
    }
}
