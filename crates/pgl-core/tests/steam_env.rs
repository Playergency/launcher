//! The game inherits what Steam put in the launcher's environment.
//!
//! In gaming mode gamescope finds the window to show by `SteamGameId` / `SteamAppId`, and the
//! Steam overlay is loaded through `LD_PRELOAD`: a launcher that started its game with a
//! cleaned environment would hand the screen to a game Steam cannot see. In a test binary of
//! its own, because the variables have to be in the parent's real environment (there is no
//! safe way to set them inside a running test process): the test starts itself again with
//! them set.

use std::path::Path;
use std::process::Command;

use pgl_core::launch::{self, Arg, LaunchPlan, Stop};

/// Set for the second run of this test, which does the work.
const INNER: &str = "PGL_TEST_STEAM_ENV_INNER";
/// What Steam sets for a non-Steam shortcut, plus the overlay's preload. The preload names a
/// file that does not exist (as Steam's own 32-bit entry does for a 64-bit game): the loader
/// says so on stderr and goes on.
const STEAM: [(&str, &str); 3] = [
    ("SteamGameId", "17102873432658968576"),
    ("SteamAppId", "0"),
    ("LD_PRELOAD", "/nonexistent/pgl-test/gameoverlayrenderer.so"),
];

/// A program that writes its environment into `dir/out`: `env` through the shell on unix; on Windows the
/// fake game (`examples/fake_game.rs`, beside this test binary's folder) in a folder of its own with `envdump`.
fn plan(dir: &Path, out: &str) -> LaunchPlan {
    let (program, args) = if cfg!(unix) {
        (
            "/bin/sh".into(),
            vec![Arg::Plain("-c".into()), Arg::Plain(format!("env > {out}"))],
        )
    } else {
        // The nearest ancestor of the test binary with `examples/fake_game` (pgl_core::testing::fake_game_exe).
        let exe = std::env::current_exe().expect("test binary");
        let name = format!("fake_game{}", std::env::consts::EXE_SUFFIX);
        let fake = (exe.ancestors().skip(1))
            .map(|d| d.join("examples").join(&name))
            .find(|p| p.is_file())
            .expect("cargo build -p pgl-core --example fake_game");
        let own = dir.join(format!("{out}-program"));
        std::fs::create_dir_all(&own).expect("folder");
        let copy = own.join("fake.exe");
        std::fs::copy(&fake, &copy).expect("fake game");
        std::fs::write(
            own.join("fake-game.txt"),
            format!("envdump {}", dir.join(out).display()),
        )
        .expect("script");
        (copy, Vec::new())
    };
    LaunchPlan {
        program,
        args,
        cwd: dir.into(),
        warnings: vec![],
        env: Vec::new(),
        redact: Vec::new(),
        user_env: Vec::new(),
    }
}

#[tokio::test]
async fn spawn_keeps_steam_env() {
    if std::env::var_os(INNER).is_some() {
        // The second run: the variables are in this process's environment now.
        let dir = tempfile::tempdir().unwrap();
        let (log_a, log_g) = (dir.path().join("a.log"), dir.path().join("g.log"));
        let alone = launch::spawn(plan(dir.path(), "alone"), &log_a, &[]).await;
        assert!(alone.unwrap().success());
        let stop = Stop::new();
        let grouped = launch::spawn_in_group(
            plan(dir.path(), "grouped"),
            &log_g,
            &[],
            &stop,
            launch::STOP_GRACE,
        )
        .await;
        assert!(grouped.unwrap().success());
        for out in ["alone", "grouped"] {
            let env = std::fs::read_to_string(dir.path().join(out)).unwrap();
            let lines: Vec<&str> = env.lines().collect();
            for (name, value) in STEAM {
                let line = format!("{name}={value}");
                assert!(lines.contains(&line.as_str()), "{out}: no {line} in\n{env}");
            }
            // What the launcher does take away (it could load code into the game) is gone.
            assert!(
                !lines.iter().any(|l| l.starts_with("JAVA_TOOL_OPTIONS=")),
                "{out}:\n{env}"
            );
        }
        return;
    }
    let mut again = Command::new(std::env::current_exe().unwrap());
    again
        .args(["--exact", "spawn_keeps_steam_env", "--nocapture"])
        .env(INNER, "1")
        .env("JAVA_TOOL_OPTIONS", "-Dpgl.test=1");
    for (name, value) in STEAM {
        again.env(name, value);
    }
    let out = again.output().unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // The second run really ran the test (a wrong name would pass with "0 tests").
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("1 passed"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}
