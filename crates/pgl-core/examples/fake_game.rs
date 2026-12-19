//! The tests' stand-in for a game (and for any small program a test starts) where no POSIX shell exists (Windows). Unix tests keep their `/bin/sh` scripts; on Windows a test writes `fake-game.txt` (one
//! command a line) into its temporary folder and starts this program (copied there, or served as a runtime's
//! `bin/javaw.exe`), which finds the nearest `fake-game.txt` in its own folder or one above it. Without one it
//! runs the commands appended to its own bytes after a last `\n#fake-game\n` line (a test that needs two different
//! binaries, e.g. the self-updater's old and new launcher), else prints `java` and exits 0 (the plain fixture's
//! `echo java`). Never shipped: an example, built for tests only.
//! After a rebuild Defender holds its first start for a cloud verdict (up to ~17 s on the Windows test machine): scripts/check-windows.ps1
//! starts it once before the tests (W6).
//!
//! Commands (`$@` = every argument joined by spaces, `$N` = argument N, `$$` = this process's id, `$ENV{NAME}` =
//! a variable):
//! `out <text>` a line on stdout · `err <text>` a line on stderr · `raw <text>` stdout without a newline ·
//! `bytes <hex>` raw bytes on stdout · `fill <n> <char>` the character n times on stdout · `repeat <n> <text>` the
//! line n times · `write <file> <text>` a file (and a newline) in the working folder · `sleep <ms>` · `wait` (sleep
//! until ended) · `exit <code>` · `read` (a line of stdin) · `ifline <word> <command>` (the command when the line
//! read last is that word) · `iffile <path> <command>` (the command when that file exists) · `envdump <file>` (every variable as `NAME=value` lines).

use std::io::Write as _;

/// The commands appended to this program's own file after its last `\n#fake-game\n` line, if any.
fn tail() -> Option<String> {
    let bytes = std::fs::read(std::env::current_exe().ok()?).ok()?;
    let mark = b"\n#fake-game\n";
    let at = bytes.windows(mark.len()).rposition(|w| w == mark)?;
    String::from_utf8(bytes[at + mark.len()..].to_vec()).ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let script = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.ancestors()
                .skip(1)
                .take(10)
                .map(|d| d.join("fake-game.txt"))
                .find(|p| p.is_file())
        })
        .and_then(|p| std::fs::read_to_string(p).ok())
        .or_else(tail)
        .unwrap_or_else(|| "out java\n".to_string());
    let expand = |s: &str| -> String {
        let mut out = s.replace("$@", &args.join(" "));
        out = out.replace("$$", &std::process::id().to_string());
        while let Some(i) = out.find("$ENV{") {
            let Some(j) = out[i..].find('}') else { break };
            let name = out[i + 5..i + j].to_string();
            out.replace_range(i..=i + j, &std::env::var(&name).unwrap_or_default());
        }
        for n in (1..=9).rev() {
            let v = args.get(n - 1).cloned().unwrap_or_default();
            out = out.replace(&format!("${n}"), &v);
        }
        out
    };
    let mut so = std::io::stdout();
    let mut se = std::io::stderr();
    let mut read = String::new();
    for line in script.lines() {
        let mut line = line;
        if let Some(cond) = line.strip_prefix("iffile ") {
            let (file, then) = cond.split_once(' ').unwrap_or((cond, ""));
            if !std::path::Path::new(&expand(file)).exists() {
                continue;
            }
            line = then;
        } else if let Some(cond) = line.strip_prefix("ifline ") {
            let (word, then) = cond.split_once(' ').unwrap_or((cond, ""));
            if read.trim_end() != word {
                continue;
            }
            line = then;
        }
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        match cmd {
            "read" => {
                read.clear();
                drop(std::io::stdin().read_line(&mut read));
            }
            "out" => drop(writeln!(so, "{}", expand(rest))),
            "err" => drop(writeln!(se, "{}", expand(rest))),
            "raw" => drop(write!(so, "{}", expand(rest))),
            "bytes" => {
                let b: Vec<u8> = (0..rest.len() / 2)
                    .filter_map(|i| u8::from_str_radix(&rest[i * 2..i * 2 + 2], 16).ok())
                    .collect();
                drop(so.write_all(&b));
            }
            "fill" | "repeat" => {
                let (n, what) = rest.split_once(' ').unwrap_or((rest, ""));
                let n: usize = n.parse().unwrap_or(0);
                let what = expand(what);
                for _ in 0..n {
                    if cmd == "fill" {
                        drop(write!(so, "{what}"));
                    } else {
                        drop(writeln!(so, "{what}"));
                    }
                }
            }
            "write" => {
                let (file, text) = rest.split_once(' ').unwrap_or((rest, ""));
                drop(std::fs::write(file, format!("{}\n", expand(text))));
            }
            "envdump" => {
                let text: String = std::env::vars()
                    .map(|(k, v)| format!("{k}={v}\n"))
                    .collect();
                drop(std::fs::write(rest.trim(), text));
            }
            "sleep" => std::thread::sleep(std::time::Duration::from_millis(
                rest.trim().parse().unwrap_or(0),
            )),
            "wait" => loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            },
            "exit" => {
                drop(so.flush());
                std::process::exit(rest.trim().parse().unwrap_or(0));
            }
            _ => {}
        }
    }
    drop(so.flush());
}
