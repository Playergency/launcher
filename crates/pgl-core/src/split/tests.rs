use super::*;

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

fn slot(n: u8, nodes: &[&str]) -> Slot {
    Slot {
        player: n,
        pad_nodes: nodes.iter().map(|s| p(s)).collect(),
        keyboard_mouse: nodes.is_empty(),
        kbm_nodes: Vec::new(),
    }
}

/// splitall step 2: several keyboard-and-mouse players only when each has his own devices, no node twice, a pad's
/// slot never with a keyboard; such a player is never pinned and runs on his own X server.
#[cfg(unix)] // Linux paths (/dev/input, /run/user): split's devices and chain are Linux only
#[test]
fn own_keyboards_for_several_players() {
    let own = |n: u8, nodes: &[&str]| Slot {
        player: n,
        pad_nodes: Vec::new(),
        keyboard_mouse: true,
        kbm_nodes: nodes.iter().map(|s| p(s)).collect(),
    };
    let two = [
        own(1, &["/dev/input/event3", "/dev/input/event12"]),
        own(2, &["/dev/input/event4"]),
    ];
    assert_eq!(check_slots(&two), Ok(()));
    assert_eq!(pinned(&two), None);
    assert!(
        check_slots(&[own(1, &["/dev/input/event3"]), slot(2, &[])]).is_err(),
        "one without own devices"
    );
    assert!(
        check_slots(&[
            own(1, &["/dev/input/event3"]),
            own(2, &["/dev/input/event3"])
        ])
        .is_err()
    );
    assert!(check_slots(&[own(1, &["/tmp/x"]), slot(2, &["/dev/input/event5"])]).is_err());
    let mut bad = slot(2, &["/dev/input/event5"]);
    bad.kbm_nodes = vec![p("/dev/input/event3")];
    assert!(check_slots(&[slot(1, &["/dev/input/event6"]), bad]).is_err());
    assert_eq!(
        pinned(&[slot(1, &[]), slot(2, &["/dev/input/event5"])]),
        Some(1)
    );
}

#[test]
fn layout_tables() {
    let t = |players, l| {
        layout_in(players, 1280, 801, l)
            .iter()
            .map(|t| (t.x, t.y, t.w, t.h))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        t(2, Layout::TopBottom),
        [(0, 0, 1280, 400), (0, 400, 1280, 401)]
    );
    assert_eq!(
        t(2, Layout::SideBySide),
        [(0, 0, 640, 801), (640, 0, 640, 801)]
    );
    assert_eq!(
        t(3, Layout::TopBottom),
        [(0, 0, 1280, 400), (0, 400, 640, 401), (640, 400, 640, 401)]
    );
    assert_eq!(
        t(4, Layout::SideBySide),
        [
            (0, 0, 640, 400),
            (640, 0, 640, 400),
            (0, 400, 640, 401),
            (640, 400, 640, 401)
        ]
    );
    assert!(t(1, Layout::TopBottom).is_empty() && t(5, Layout::TopBottom).is_empty());
}

// Linux's pads are event nodes; Windows' are XInput pins (`windows_slots_hold_xinput_pins`).
#[cfg(unix)]
#[test]
fn slots_are_checked() {
    assert!(check_slots(&[slot(1, &["/dev/input/event3"]), slot(2, &[])]).is_ok());
    assert!(
        check_slots(&[slot(1, &["/dev/input/event3"])]).is_err(),
        "one player"
    );
    assert!(
        check_slots(&[slot(1, &[]), slot(2, &[])]).is_err(),
        "two keyboards"
    );
    assert!(
        check_slots(&[
            slot(1, &["/dev/input/event3"]),
            slot(2, &["/dev/input/event3"])
        ])
        .is_err(),
        "one node in two slots"
    );
    assert!(
        check_slots(&[
            slot(2, &["/dev/input/event3"]),
            slot(1, &["/dev/input/event4"])
        ])
        .is_err()
    );
    for bad in [
        "/dev/input/js0",
        "/dev/input/../input/event3",
        "/tmp/event3",
        "/dev/input/event",
    ] {
        assert!(
            check_slots(&[slot(1, &[bad]), slot(2, &[])]).is_err(),
            "{bad}"
        );
    }
    let mut both = slot(1, &["/dev/input/event3"]);
    both.keyboard_mouse = true;
    assert!(check_slots(&[both, slot(2, &["/dev/input/event4"])]).is_err());
    assert_eq!(
        pinned(&[slot(1, &["/dev/input/event3"]), slot(2, &[])]),
        Some(2)
    );
}

#[test]
fn folders_per_account() {
    let inst = p("/data/instances/default");
    assert_eq!(
        game_dir(&inst, "abc", true).unwrap(),
        p("/data/instances/default/.minecraft")
    );
    assert_eq!(
        game_dir(&inst, "0123-abcd", false).unwrap(),
        p("/data/instances/default/players/0123-abcd")
    );
    for bad in ["../x", "a/b", "", "index", "é"] {
        assert!(game_dir(&inst, bad, false).is_err(), "{bad:?}");
    }
    let own = game_dir(&inst, "u2", false).unwrap();
    assert!(shared_dirs(&inst, &inst.join(".minecraft"), true).is_empty());
    assert_eq!(
        shared_dirs(&inst, &own, false),
        SHARED_RO
            .iter()
            .map(|d| (inst.join(".minecraft").join(d), own.join(d)))
            .collect::<Vec<_>>()
    );
}

#[cfg(unix)]
#[test]
fn player_dirs_are_private_and_refuse_links() {
    use crate::os::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let inst = tmp.path().join("inst");
    let own = game_dir(&inst, "u2", false).unwrap();
    make_player_dirs(&inst, &own, false).unwrap();
    let mode = std::fs::metadata(&own).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    for d in SHARED_RO {
        assert!(own.join(d).is_dir() && inst.join(".minecraft").join(d).is_dir());
    }
    let linked = inst.join("players").join("u3");
    std::os::unix::fs::symlink(tmp.path(), &linked).unwrap();
    assert!(make_player_dirs(&inst, &linked, false).is_err());
}

#[test]
fn overrides_follow_the_table() {
    let o = overrides(Device::Deck, 2);
    assert_eq!(
        (o.render, o.simulation, o.shaders_off, o.heap_mb),
        (6, 5, true, 2560)
    );
    let o = overrides(Device::Deck, 4);
    assert_eq!((o.render, o.simulation, o.heap_mb), (4, 4, 2048));
    let o = overrides(Device::Ram32, 3);
    assert_eq!(
        (o.render, o.simulation, o.shaders_off, o.heap_mb),
        (8, 6, false, 3072)
    );
    assert!(overrides(Device::Ram32, 4).shaders_off);
    let o = overrides(Device::Ram16, 2);
    assert_eq!(
        (o.render, o.simulation, o.shaders_off, o.heap_mb),
        (8, 6, false, 3072)
    );
    assert_eq!(overrides(Device::Ram16, 4).sodium_threads, 2);
}

#[test]
fn full_screen_goes_off_for_one_start_and_comes_back() {
    let tmp = tempfile::tempdir().unwrap();
    let g = tmp.path();
    let options = g.join("options.txt");
    // No options yet, or a window already: nothing is written.
    assert!(!override_fullscreen(g).unwrap());
    let windowed = "version:4790\nfullscreen:false\nfov:0.0\n";
    std::fs::write(&options, windowed).unwrap();
    assert!(!override_fullscreen(g).unwrap());
    assert_eq!(std::fs::read_to_string(&options).unwrap(), windowed);
    assert!(!g.join(RESTORE_FILE).exists());
    // On: off for the start, on again after it, whatever else the game saved meanwhile.
    std::fs::write(&options, "version:4790\nfullscreen:true\nfov:0.0\n").unwrap();
    assert!(override_fullscreen(g).unwrap());
    assert_eq!(std::fs::read_to_string(&options).unwrap(), windowed);
    std::fs::write(&options, "version:4790\nfullscreen:false\nfov:0.5\n").unwrap();
    assert!(restore_overrides(g).unwrap());
    assert_eq!(
        std::fs::read_to_string(&options).unwrap(),
        "version:4790\nfullscreen:true\nfov:0.5\n"
    );
    assert!(!restore_overrides(g).unwrap());
}

#[test]
fn full_screen_off_keeps_a_record_that_was_never_put_back() {
    let tmp = tempfile::tempdir().unwrap();
    let g = tmp.path();
    let options = g.join("options.txt");
    // A split session's values are still in the file (its restore failed), the player's in the record.
    std::fs::write(&options, "renderDistance:6\nfullscreen:true\n").unwrap();
    std::fs::write(
        g.join(RESTORE_FILE),
        r#"{"options.txt":{"renderDistance":"16"}}"#,
    )
    .unwrap();
    assert!(override_fullscreen(g).unwrap());
    assert!(restore_overrides(g).unwrap());
    assert_eq!(
        std::fs::read_to_string(&options).unwrap(),
        "renderDistance:16\nfullscreen:true\n"
    );
    // The record's own full screen wins over what the file says now.
    std::fs::write(
        g.join(RESTORE_FILE),
        r#"{"options.txt":{"fullscreen":"false"}}"#,
    )
    .unwrap();
    assert!(override_fullscreen(g).unwrap());
    assert!(restore_overrides(g).unwrap());
    assert_eq!(
        std::fs::read_to_string(&options).unwrap(),
        "renderDistance:16\nfullscreen:false\n"
    );
}

#[test]
fn overrides_are_applied_and_restored() {
    let tmp = tempfile::tempdir().unwrap();
    let g = tmp.path();
    std::fs::write(
        g.join("options.txt"),
        "renderDistance:16\nfov:0.5\nguiScale:3\n",
    )
    .unwrap();
    std::fs::create_dir_all(g.join("config")).unwrap();
    std::fs::write(
        g.join("config/sodium-options.json"),
        r#"{"performance":{"chunk_builder_threads":0,"x":1}}"#,
    )
    .unwrap();
    apply_overrides(g, &overrides(Device::Deck, 2), 2).unwrap();
    let opts = std::fs::read_to_string(g.join("options.txt")).unwrap();
    for want in [
        "renderDistance:6",
        "simulationDistance:5",
        "guiScale:0",
        "pauseOnLostFocus:false",
        "fov:0.5",
    ] {
        assert!(opts.lines().any(|l| l == want), "{want} in {opts}");
    }
    assert!(
        std::fs::read_to_string(g.join("config/iris.properties"))
            .unwrap()
            .contains("enableShaders=false")
    );
    let sodium: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(g.join("config/sodium-options.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(sodium["performance"]["chunk_builder_threads"], 2);
    // A second session before a restore keeps the first record (the player's own values).
    apply_overrides(g, &overrides(Device::Deck, 4), 2).unwrap();
    assert!(restore_overrides(g).unwrap());
    let opts = std::fs::read_to_string(g.join("options.txt")).unwrap();
    assert!(
        opts.contains("renderDistance:16")
            && opts.contains("guiScale:3")
            && opts.contains("fov:0.5")
    );
    assert!(
        !opts.contains("simulationDistance") && !opts.contains("pauseOnLostFocus"),
        "{opts}"
    );
    assert!(
        !std::fs::read_to_string(g.join("config/iris.properties"))
            .unwrap()
            .contains("enableShaders")
    );
    let sodium: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(g.join("config/sodium-options.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(sodium["performance"]["chunk_builder_threads"], 0);
    assert_eq!(sodium["performance"]["x"], 1);
    assert!(!g.join(RESTORE_FILE).exists());
    assert!(!restore_overrides(g).unwrap(), "nothing left to restore");
}

/// An options.txt with bytes that are not UTF-8 (an old game writes the system's encoding: a server's name in
/// CP1250) keeps every line through a session; one that cannot be read stops the start instead of being taken for
/// an empty file, and its record stays for the next try.
#[test]
fn overrides_keep_an_options_file_that_is_not_utf8() {
    let tmp = tempfile::tempdir().unwrap();
    let g = tmp.path();
    let own = b"renderDistance:16\nlastServer:\xb3\xf3d\xbf\nguiScale:3\nkey_key.jump:57\n";
    std::fs::write(g.join("options.txt"), own).unwrap();
    apply_overrides(g, &overrides(Device::Deck, 2), 2).unwrap();
    let during = std::fs::read(g.join("options.txt")).unwrap();
    let has = |line: &[u8]| during.split(|b| *b == b'\n').any(|l| l == line);
    assert!(has(b"lastServer:\xb3\xf3d\xbf") && has(b"key_key.jump:57"));
    assert!(has(b"renderDistance:6") && has(b"guiScale:0"));
    assert!(restore_overrides(g).unwrap());
    assert_eq!(std::fs::read(g.join("options.txt")).unwrap(), own);

    // Unreadable (a folder in its place): an error, nothing written, no record of values nobody read.
    std::fs::remove_file(g.join("options.txt")).unwrap();
    std::fs::create_dir(g.join("options.txt")).unwrap();
    assert!(apply_overrides(g, &overrides(Device::Deck, 2), 2).is_err());
    assert!(!g.join(RESTORE_FILE).exists());
    // The same at the restore: the record is kept.
    std::fs::write(g.join(RESTORE_FILE), r#"{"options.txt":{"guiScale":"3"}}"#).unwrap();
    assert!(restore_overrides(g).is_err());
    assert!(g.join(RESTORE_FILE).exists());
}

fn player_box() -> PlayerBox {
    let s = SessionDir::new(Path::new("/run/user/1000"), "1-2").unwrap();
    PlayerBox {
        tile: Tile {
            player: 2,
            x: 0,
            y: 400,
            w: 1280,
            h: 400,
        },
        chain: Chain::Gamescope,
        render: None,
        gamescope: "gamescope".into(),
        spec_dir: s.launch_of(2),
        exe: p("/usr/bin/playergency-launcher"),
        spec: s.spec_of(2),
    }
}

// The sway/gamescope chain is Linux's (Windows split: `split::direct`).
#[cfg(unix)]
#[test]
fn player_argv_every_argument() {
    let a = argv_player(&player_box()).unwrap();
    let want: Vec<&str> = vec![
        "gamescope",
        "--backend",
        "wayland",
        "-W",
        "1280",
        "-H",
        "400",
        "-w",
        "1280",
        "-h",
        "400",
        "--",
        "/usr/bin/playergency-launcher",
        "--split-exec",
        "/run/user/1000/playergency-split/1-2/launch/p2/spec.json",
    ];
    assert_eq!(
        a, want,
        "no bwrap, no unshare: blocked inside a Flatpak (stage 4b)"
    );
}

/// splitall: the plain chain, the only one users get. An SDL 3 game is a Wayland window of sway with no `DISPLAY`;
/// an X11 game gets its own X server at its tile's size; the pick screen too; nothing carries a gamescope.
#[cfg(unix)] // Linux paths (/dev/input, /run/user): split's devices and chain are Linux only
#[test]
fn plain_chain_argv() {
    let mut b = player_box();
    b.chain = Chain::Wayland;
    let spec = "/run/user/1000/playergency-split/1-2/launch/p2/spec.json";
    assert_eq!(
        argv_player(&b).unwrap(),
        [
            "env",
            "-u",
            "DISPLAY",
            "SDL_VIDEO_DRIVER=wayland",
            "/usr/bin/playergency-launcher",
            "--split-exec",
            spec
        ]
    );
    b.chain = Chain::Xwayland;
    let x = argv_player(&b).unwrap();
    assert_eq!(
        x,
        [
            "env",
            "-u",
            "DISPLAY",
            "/usr/bin/playergency-launcher",
            "--split-x11",
            "1280x400",
            "--",
            "/usr/bin/playergency-launcher",
            "--split-exec",
            spec
        ]
    );
    let pick = Path::new("/run/s/state/pick-2.json");
    for chain in [Chain::Wayland, Chain::Xwayland] {
        b.chain = chain;
        let a = pick_argv(&argv_player(&b).unwrap(), chain, &b.tile, pick).unwrap();
        assert_eq!(
            a[3..],
            [
                "/usr/bin/playergency-launcher",
                "--split-x11",
                "1280x400",
                "--",
                "/usr/bin/playergency-launcher",
                "--split-pick",
                "/run/s/state/pick-2.json"
            ],
            "{chain:?}: GPUI's pick screen is X11"
        );
    }
    b.chain = Chain::Gamescope;
    let g = pick_argv(&argv_player(&b).unwrap(), Chain::Gamescope, &b.tile, pick).unwrap();
    assert_eq!(g[0], "gamescope");
    assert_eq!(
        g[g.len() - 2..],
        ["--split-pick", "/run/s/state/pick-2.json"]
    );
}

/// The chain follows the game's classpath: LWJGL's SDL binding (Minecraft 26.x) draws on Wayland, the rest is X11;
/// only `PGL_SPLIT_CHAIN=gamescope` brings the old chain back.
#[test]
fn chain_by_the_games_libraries() {
    let cp26 = "/l/org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3.jar:/l/org/lwjgl/lwjgl-sdl/3.4.3-mojang/lwjgl-sdl-3.4.3-mojang.jar";
    assert_eq!(Chain::of_args(["-cp", cp26]), Chain::Wayland);
    let cp1201 = "/l/org/lwjgl/lwjgl-glfw/3.3.1/lwjgl-glfw-3.3.1.jar";
    assert_eq!(Chain::of_args(["-cp", cp1201]), Chain::Xwayland);
    assert_eq!(
        Chain::of_args(["-cp", "/l/org/lwjgl/lwjgl/lwjgl/2.9.4/lwjgl-2.9.4.jar"]),
        Chain::Xwayland
    );
    assert!(Chain::forced_gamescope(Some("gamescope")));
    for v in [None, Some("plain"), Some("")] {
        assert!(!Chain::forced_gamescope(v));
    }
    let plan = LaunchPlan {
        program: p("/j/bin/java"),
        args: vec![
            Arg::Secret(Secret::new(cp26.to_string())),
            Arg::Plain(cp1201.into()),
        ],
        cwd: p("/g"),
        warnings: Vec::new(),
        env: Vec::new(),
        redact: Vec::new(),
        user_env: Vec::new(),
    };
    assert_eq!(
        Chain::of_plan(&plan),
        Chain::Xwayland,
        "a secret is no classpath"
    );
    let s: AgentSlot =
        serde_json::from_str(r#"{"player":1,"argv":["x"],"pads":[],"exit":"/e","game_log":"/l"}"#)
            .unwrap();
    assert_eq!(
        s.chain,
        Chain::Wayland,
        "an older plan reads as the default"
    );
}

// The sway/gamescope chain is Linux's (Windows split: `split::direct`).
#[cfg(unix)]
#[test]
fn fsr_renders_smaller() {
    let mut b = player_box();
    b.render = Some((640, 200));
    b.gamescope = "/opt/t/bin/gamescope".into();
    let a = argv_player(&b).unwrap();
    assert_eq!(a[0], "/opt/t/bin/gamescope");
    assert_eq!(
        &a[3..13],
        [
            "-W", "1280", "-H", "400", "-w", "640", "-h", "200", "-F", "fsr"
        ]
    );
}

#[test]
fn player_argv_refuses_bad_paths() {
    let mut b = player_box();
    b.spec = p("/run/user/1000/playergency-split/1-2/launch/p1/spec.json");
    assert!(argv_player(&b).is_err(), "another player's spec");
    let mut b = player_box();
    b.exe = p("relative");
    assert!(argv_player(&b).is_err());
    let mut b = player_box();
    b.spec_dir = p("/a/../b");
    assert!(argv_player(&b).is_err());
}

#[test]
fn tools_come_from_the_prefix_or_path() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("bin")).unwrap();
    std::fs::write(tmp.path().join("bin/sway"), "").unwrap();
    let dir = tmp.path().display().to_string();
    assert_eq!(
        tool_path("sway", &[Some(&dir)]),
        tmp.path().join("bin").join("sway").display().to_string()
    );
    assert_eq!(
        tool_path("sway", &[Some("/nonexistent"), Some(&dir)]),
        tmp.path().join("bin").join("sway").display().to_string(),
        "the next prefix when the first has none"
    );
    assert_eq!(tool_path("gamescope", &[Some(&dir)]), "gamescope");
    assert_eq!(tool_path("sway", &[None]), "sway");
    assert_eq!(tool_path("sway", &[Some("")]), "sway");
}

#[cfg(unix)]
#[test]
fn shared_folders_are_hard_links_kept_in_step() {
    use crate::os::fs::MetadataExt;
    let tmp = tempfile::tempdir().unwrap();
    let inst = tmp.path().join("inst");
    let own = game_dir(&inst, "u2", false).unwrap();
    make_player_dirs(&inst, &own, false).unwrap();
    let mods = inst.join(".minecraft/mods");
    std::fs::write(mods.join("a.jar"), "a").unwrap();
    std::fs::create_dir_all(inst.join(".minecraft/shaderpacks/folder/shaders")).unwrap();
    std::fs::write(
        inst.join(".minecraft/shaderpacks/folder/shaders/x.fsh"),
        "x",
    )
    .unwrap();
    std::os::unix::fs::symlink("/etc/passwd", mods.join("link.jar")).unwrap();
    // What the player's folder had: a stale mod, and a link where a folder goes.
    std::fs::write(own.join("mods/old.jar"), "old").unwrap();
    std::os::unix::fs::symlink(tmp.path(), own.join("shaderpacks/folder")).unwrap();
    let m = mirror_shared(&inst, &own, false).unwrap();
    assert_eq!((m.linked, m.copied, m.removed), (2, 0, 1), "{m:?}");
    let ino = |p: &Path| std::fs::metadata(p).unwrap().ino();
    assert_eq!(ino(&own.join("mods/a.jar")), ino(&mods.join("a.jar")));
    assert!(!own.join("mods/old.jar").exists() && !own.join("mods/link.jar").exists());
    assert!(
        !std::fs::symlink_metadata(own.join("shaderpacks/folder"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(own.join("shaderpacks/folder/shaders/x.fsh").is_file());
    // A second run keeps everything; a file replaced in the instance (a pack update) is linked again.
    assert_eq!(mirror_shared(&inst, &own, false).unwrap().kept, 2);
    std::fs::remove_file(mods.join("a.jar")).unwrap();
    std::fs::write(mods.join("a.jar"), "a2").unwrap();
    let m = mirror_shared(&inst, &own, false).unwrap();
    assert_eq!((m.kept, m.linked), (1, 1));
    assert_eq!(
        std::fs::read_to_string(own.join("mods/a.jar")).unwrap(),
        "a2"
    );
    // The primary has nothing to mirror.
    assert_eq!(
        mirror_shared(&inst, &inst.join(".minecraft"), true).unwrap(),
        Mirrored::default()
    );
}

#[cfg(unix)]
#[test]
fn pad_files() {
    assert_eq!(
        pad_file_text(Some((Path::new("/dev/input/event7"), "input31"))),
        "/dev/input/event7 input31\n"
    );
    assert_eq!(pad_file_text(None), "none\n");
    let tmp = tempfile::tempdir().unwrap();
    let dev = tmp.path().join("devices/input31");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::create_dir_all(tmp.path().join("event7")).unwrap();
    std::os::unix::fs::symlink(&dev, tmp.path().join("event7/device")).unwrap();
    assert_eq!(
        input_of(tmp.path(), Path::new("/dev/input/event7")),
        Some("input31".into())
    );
    assert_eq!(input_of(tmp.path(), Path::new("/dev/input/event8")), None);
    let s = SessionDir::new(Path::new("/r"), "1-2").unwrap();
    assert_eq!(s.pad_file(2), p("/r/playergency-split/1-2/share/p2/pad"));
}

// The sway/gamescope chain is Linux's (Windows split: `split::direct`).
#[cfg(unix)]
#[test]
fn no_token_in_any_argv() {
    let token = "eyJ-secret-token";
    let plan = LaunchPlan {
        program: p("/data/runtimes/java/bin/java"),
        args: vec![
            Arg::Plain("-Xmx2560M".into()),
            Arg::Plain("--accessToken".into()),
            Arg::Secret(Secret::new(token)),
        ],
        cwd: p("/data/instances/default/players/u2"),
        warnings: vec![],
        env: Vec::new(),
        redact: Vec::new(),
        user_env: Vec::new(),
    };
    let spec = ExecSpec::from_plan(
        &plan,
        &game_props(
            2,
            Some(Path::new("/dev/input/event7")),
            Path::new("/s"),
            25565,
            false,
        ),
        p("/l"),
        p("/e"),
    );
    assert!(!format!("{spec:?}").contains(token), "Debug hides it");
    assert_eq!(spec.args[0].value, "-Dplayergency.pad=/dev/input/event7");
    let s = SessionDir::new(Path::new("/run/user/1000"), "1-2").unwrap();
    let mut all = argv_player(&player_box()).unwrap();
    all.extend(argv_sway("sway", &s.sway_config()));
    all.push(agent_sh(
        Path::new("/usr/bin/playergency-launcher"),
        &s.agent_plan(),
    ));
    assert!(all.iter().all(|a| !a.contains(token)));
    let back = spec.into_plan();
    assert!(matches!(&back.args[back.args.len() - 1], Arg::Secret(x) if x.expose() == token));
}

/// A pre-1.6 split player's join ticket (slice 3): the plan's environment and redactions survive the spec, the
/// key never shows in `Debug`, and the plan the exec step rebuilds sets it again.
#[test]
fn a_join_ticket_rides_the_spec_and_stays_hidden() {
    let key = "0123456789abcdef0123456789abcdef";
    let plan = LaunchPlan {
        program: p("/java"),
        args: vec![Arg::Plain("-Xmx1G".into())],
        cwd: p("/g"),
        warnings: vec![],
        env: vec![("PGL_JOIN".into(), Secret::new(format!("40001:{key}")))],
        redact: vec![Secret::new(key)],
        user_env: vec![],
    };
    let spec = ExecSpec::from_plan(&plan, &[], p("/l"), p("/e"));
    assert!(!format!("{spec:?}").contains(key), "{spec:?}");
    assert!(format!("{spec:?}").contains("PGL_JOIN"));
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("spec.json");
    write_spec(&path, &spec).unwrap();
    let back = take_spec(&path).unwrap().into_plan();
    assert_eq!(back.env.len(), 1);
    assert_eq!(back.env[0].0, "PGL_JOIN");
    assert_eq!(back.env[0].1.expose(), format!("40001:{key}"));
    assert_eq!(back.redact[0].expose(), key);
    // An old spec without the fields still reads (serde default).
    let old = r#"{"program":"/j","args":[],"cwd":"/g","log":"/l","exit":"/e"}"#;
    let o: ExecSpec = serde_json::from_str(old).unwrap();
    assert!(o.env.is_empty() && o.redact.is_empty());
}

#[cfg(unix)]
#[test]
fn spec_is_read_once_and_must_be_private() {
    use crate::os::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("spec.json");
    let spec = ExecSpec {
        program: p("/java"),
        args: vec![SpecArg {
            value: "t".into(),
            secret: true,
        }],
        cwd: p("/g"),
        log: p("/l"),
        exit: p("/e"),
        env: vec![("PGL_JOIN".into(), "4242:k".into())],
        redact: vec!["k".into()],
    };
    write_spec(&path, &spec).unwrap();
    crate::testing::assert_mode(&path, 0o600);
    assert_eq!(take_spec(&path).unwrap(), spec);
    assert!(!path.exists(), "unlinked once read");
    write_spec(&path, &spec).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(take_spec(&path).is_err());
    let link = tmp.path().join("link.json");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(take_spec(&link).is_err(), "never through a link");
}

// The sway/gamescope chain is Linux's (Windows split: `split::direct`).
#[cfg(unix)]
#[test]
fn props_and_sway() {
    assert_eq!(
        game_props(3, None, Path::new("/s"), 25600, true),
        [
            "-Dplayergency.pad=none",
            "-Dplayergency.player=3",
            "-Dplayergency.split=/s",
            "-Dplayergency.split.port=25602"
        ]
    );
    let s = SessionDir::new(Path::new("/run/user/1000"), "7-1").unwrap();
    let k = argv_sway("/t/bin/sway", &s.sway_config());
    assert_eq!(
        k[0..5],
        ["env", "-u", "WAYLAND_DISPLAY", "-u", "LD_PRELOAD"]
    );
    assert!(k.contains(&"WLR_BACKENDS=x11".to_string()));
    assert!(k.contains(&"ENABLE_GAMESCOPE_WSI=0".to_string()));
    assert_eq!(
        k[k.len() - 4..],
        [
            "/t/bin/sway",
            "--unsupported-gpu",
            "-c",
            "/run/user/1000/playergency-split/7-1/sway.conf"
        ]
    );
    assert!(SessionDir::new(Path::new("/r"), "../x").is_err());
    let sh = agent_sh(Path::new("/opt/it's/pl"), Path::new("/r/a.json"));
    assert!(sh.ends_with(
        "'/opt/it'\\''s/pl' --split-agent '/r/a.json'\n'/opt/it'\\''s/pl' --split-exit\n"
    ));
}

#[test]
fn outcomes_and_summary() {
    let st = |phase, code, lost| PlayerState {
        player: 1,
        phase,
        pid: Some(9),
        code,
        pad_lost: lost,
        game_log: p("/l/p1.log"),
    };
    assert_eq!(outcome(&st(Phase::Exited, Some(0), false)), Outcome::Played);
    assert_eq!(outcome(&st(Phase::Exited, Some(0), true)), Outcome::PadLost);
    assert_eq!(
        outcome(&st(Phase::Exited, Some(1), false)),
        Outcome::Crashed {
            code: Some(1),
            log: p("/l/p1.log")
        }
    );
    assert_eq!(
        outcome(&st(Phase::Starting, None, false)),
        Outcome::NotStarted
    );
    assert_eq!(
        summary_line(2, "Kasia", &Outcome::Played),
        "Gracz 2 (Kasia): zagrane."
    );
    assert_eq!(
        summary_shown("Kasia", &Outcome::Played).as_deref(),
        Some("Kasia")
    );
    assert_eq!(summary_shown("Kasia", &Outcome::PadLost), None);
    assert!(
        summary_line(
            1,
            "A",
            &Outcome::Crashed {
                code: Some(1),
                log: p("/x.log")
            }
        )
        .contains("(kod 1). Dziennik: /x.log")
    );
}

#[test]
fn pad_nodes_prefer_steam_virtual() {
    let tmp = tempfile::tempdir().unwrap();
    let mk = |ev: &str, vid: &str, pid: &str, name: &str, uniq: &str, js: bool| {
        let dev = tmp.path().join(ev).join("device");
        std::fs::create_dir_all(dev.join("id")).unwrap();
        if js {
            std::fs::create_dir_all(dev.join("js0")).unwrap();
        }
        std::fs::write(dev.join("id/vendor"), vid).unwrap();
        std::fs::write(dev.join("id/product"), pid).unwrap();
        std::fs::write(dev.join("name"), name).unwrap();
        std::fs::write(dev.join("uniq"), uniq).unwrap();
    };
    mk(
        "event3",
        "054c",
        "0ce6",
        "DualSense Wireless Controller",
        "aa:bb",
        true,
    );
    mk(
        "event4",
        "054c",
        "0ce6",
        "DualSense Wireless Controller Motion Sensors",
        "aa:bb",
        false,
    );
    mk("event2", "0001", "0001", "Keyboard", "", false);
    let pads = pad_nodes_in(tmp.path());
    assert_eq!(
        pads.iter().map(|p| p.node.clone()).collect::<Vec<_>>(),
        [p("/dev/input/event3")]
    );
    assert_eq!(
        motion_sibling(tmp.path(), &pads[0]),
        Some(p("/dev/input/event4"))
    );
    assert_eq!(
        with_motion(tmp.path(), &[p("/dev/input/event3")]),
        [p("/dev/input/event3"), p("/dev/input/event4")],
        "the DualSense's gyro is bound with it"
    );
    assert_eq!(
        with_motion(tmp.path(), &[p("/dev/input/event2")]),
        [p("/dev/input/event2")]
    );
    mk(
        "event9",
        "28de",
        "11ff",
        "Microsoft X-Box 360 pad 0",
        "",
        true,
    );
    let pads = pad_nodes_in(tmp.path());
    assert_eq!(pads.len(), 1);
    assert!(pads[0].steam_virtual && pads[0].node == p("/dev/input/event9"));
}

// The sway/gamescope chain is Linux's (Windows split: `split::direct`).
#[cfg(unix)]
#[test]
fn a_written_session_keeps_the_token_in_its_spec_only() {
    use crate::os::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let dir = SessionDir::new(tmp.path(), "5-9").unwrap();
    let token = "eyJ-written-token";
    let inst = tmp.path().join("inst");
    let player = |n: u8, nodes: &[&str], uuid: &str, primary: bool| {
        let game_dir = game_dir(&inst, uuid, primary).unwrap();
        SessionPlayer {
            slot: slot(n, nodes),
            plan: LaunchPlan {
                program: p("/rt/bin/java"),
                args: vec![
                    Arg::Plain("--accessToken".into()),
                    Arg::Secret(Secret::new(token)),
                ],
                cwd: game_dir.clone(),
                warnings: vec![],
                env: Vec::new(),
                redact: Vec::new(),
                user_env: Vec::new(),
            },
            game_dir,
            game_log: tmp.path().join(format!("p{n}.log")),
            name: format!("P{n}"),
        }
    };
    let spec = SessionSpec {
        dir: dir.clone(),
        host_root: None,
        players: vec![
            player(1, &["/dev/input/event5"], "a", true),
            player(2, &[], "b", false),
        ],
        outer: (1280, 800),
        layout: Layout::SideBySide,
        exe: p("/usr/bin/playergency-launcher"),
        sway: "sway".into(),
        gamescope: "gamescope".into(),
        chain: None,
        port_base: 25570,
        log: None,
        runtime: Some(dir.run()),
        steam_game: None,
        env: vec![],
        env_remove: vec![],
        render: None,
        fullscreen: true,
        lan: true,
        keys: seats::KeyLayout::Pl,
    };
    let sway = write_session(&spec).unwrap();
    assert!(sway.iter().all(|a| !a.contains(token)));
    assert!(sway.ends_with(&[dir.sway_config().display().to_string()]));
    for f in [dir.agent_plan(), dir.agent_sh(), dir.sway_config()] {
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(!text.contains(token), "{}", f.display());
    }
    let plan: AgentPlan =
        serde_json::from_slice(&std::fs::read(dir.agent_plan()).unwrap()).unwrap();
    assert_eq!(plan.share, Some(dir.share()));
    assert_eq!((plan.outer, plan.fullscreen), ((1280, 800), true));
    // The launcher's language picks the players' keyboard layout; an older plan without it reads as English.
    assert_eq!(plan.keys, seats::KeyLayout::Pl);
    for code in ["pl", "en"] {
        assert_eq!(seats::KeyLayout::for_lang(code).lang(), code);
    }
    let mut old: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.agent_plan()).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("keys");
    let old: AgentPlan = serde_json::from_value(old).unwrap();
    assert_eq!(old.keys, seats::KeyLayout::Us);
    for d in [
        dir.root.clone(),
        dir.launch_of(1),
        dir.share(),
        dir.share_of(2),
        dir.state(),
    ] {
        assert_eq!(
            std::fs::metadata(&d).unwrap().permissions().mode() & 0o777,
            0o700,
            "{}",
            d.display()
        );
    }
    assert_eq!(plan.pin, Some(2), "the keyboard player keeps the focus");
    assert_eq!(
        plan.slots[1].share_files,
        [
            dir.share_of(2).join("world-2.json"),
            dir.share_of(2).join("join-2.json")
        ]
    );
    assert!(
        plan.slots[1]
            .argv
            .iter()
            .all(|a| !a.starts_with("/dev/input/event"))
    );
    let s1 = take_spec(&dir.spec_of(1)).unwrap();
    let values: Vec<&str> = s1.args.iter().map(|a| a.value.as_str()).collect();
    let share = format!("-Dplayergency.split={}", dir.share_of(1).display());
    assert_eq!(
        values[..4],
        [
            "-Dplayergency.pad=/dev/input/event5",
            "-Dplayergency.player=1",
            share.as_str(),
            "-Dplayergency.split.port=25570"
        ]
    );
    assert!(s1.args.iter().any(|a| a.secret && a.value == token));
    // The pad player re-binds through its pad file, the mod told so; the keyboard player has neither.
    assert_eq!(plan.slots[0].pad_file, Some(dir.pad_file(1)));
    assert_eq!(plan.slots[1].pad_file, None);
    assert!(values.contains(&"-Dplayergency.split.rebind=true"));
    // No such node on this machine: the mod waits for the agent's word.
    assert!(
        std::fs::read_to_string(dir.pad_file(1)).unwrap() == "none\n"
            || std::path::Path::new("/sys/class/input/event5").exists()
    );
    assert!(!dir.pad_file(2).exists());
    let s2 = take_spec(&dir.spec_of(2)).unwrap();
    assert!(
        s2.args
            .iter()
            .any(|a| a.value == "-Dplayergency.split.port=25571")
    );
    assert!(
        s2.args
            .iter()
            .filter(|a| a.value.starts_with("-Dplayergency.pad"))
            .all(|a| a.value == "-Dplayergency.pad=none")
    );
    assert!(
        !s2.args
            .iter()
            .any(|a| a.value.starts_with("-Dplayergency.split.rebind"))
    );
    // A rejoin (split::rejoin): the taken spec is written again at the same path, the same game for the same argv.
    assert!(!dir.spec_of(2).exists());
    rewrite_spec(&spec, 2).unwrap();
    let again = take_spec(&dir.spec_of(2)).unwrap();
    // Its own log (the exec step creates the log as a new file), everything else the same.
    assert_eq!(again.log, tmp.path().join("p2-2.log"));
    assert_eq!(
        ExecSpec {
            log: s2.log.clone(),
            ..again
        },
        s2
    );
    std::fs::write(tmp.path().join("p2-2.log"), b"").unwrap();
    rewrite_spec(&spec, 2).unwrap();
    assert_eq!(
        take_spec(&dir.spec_of(2)).unwrap().log,
        tmp.path().join("p2-3.log")
    );
    assert!(rewrite_spec(&spec, 3).is_err());
    // Different Minecraft versions: nothing is relayed, every game still gets its own share folder and the
    // split module's properties (tag, caps, defaults, lost-pad line).
    let mut apart = spec;
    apart.lan = false;
    write_session(&apart).unwrap();
    let plan: AgentPlan =
        serde_json::from_slice(&std::fs::read(dir.agent_plan()).unwrap()).unwrap();
    assert_eq!(plan.share, None, "no relay: no join button, no LAN opening");
    let s1 = take_spec(&dir.spec_of(1)).unwrap();
    assert!(s1.args.iter().any(|a| a.value == share));
    // Side by side is a two-player layout only.
    let mut three = apart;
    three
        .players
        .push(player(3, &["/dev/input/event6"], "c", false));
    assert!(write_session(&three).is_err());
}

#[cfg(unix)]
#[test]
fn relay_copies_only_each_players_own_files() {
    let tmp = tempfile::tempdir().unwrap();
    let share = tmp.path();
    for n in 1..=3 {
        std::fs::create_dir(share.join(format!("p{n}"))).unwrap();
    }
    std::fs::write(share.join("p1/world-1.json"), r#"{"port":25565}"#).unwrap();
    std::fs::write(share.join("p2/join-2.json"), r#"{"to":1}"#).unwrap();
    // Player 3 forges player 1's world in its own folder: nobody else sees it.
    std::fs::write(share.join("p3/world-1.json"), r#"{"port":1}"#).unwrap();
    std::fs::write(share.join("p3/world-2.json"), "forged").unwrap();
    relay(share, 3);
    let read = |p: &str| std::fs::read_to_string(share.join(p)).ok();
    assert_eq!(
        read("p2/world-1.json").as_deref(),
        Some(r#"{"port":25565}"#)
    );
    assert_eq!(
        read("p3/world-1.json").as_deref(),
        Some(r#"{"port":25565}"#),
        "the forgery is overwritten"
    );
    assert_eq!(read("p1/join-2.json").as_deref(), Some(r#"{"to":1}"#));
    assert_eq!(
        read("p3/world-2.json"),
        None,
        "no world of player 2: its copy goes"
    );
    assert_eq!(read("p1/world-3.json"), None);
    // Player 1's game exits: its file goes, then every copy.
    std::fs::remove_file(share.join("p1/world-1.json")).unwrap();
    relay(share, 3);
    assert_eq!(read("p2/world-1.json"), None);
    assert_eq!(read("p3/world-1.json"), None);
    // A link is never followed.
    std::os::unix::fs::symlink("/etc/hostname", share.join("p2/world-2.json")).unwrap();
    relay(share, 3);
    assert_eq!(read("p1/world-2.json"), None);
}

#[cfg(unix)]
fn sys_node(root: &Path, ev: &str, phys: &str, js: bool, ev_caps: &str, key_caps: &str) {
    let dev = root.join(ev).join("device");
    std::fs::create_dir_all(dev.join("id")).unwrap();
    std::fs::create_dir_all(dev.join("capabilities")).unwrap();
    if js {
        std::fs::create_dir_all(dev.join("js0")).unwrap();
    }
    std::fs::write(dev.join("id/vendor"), "37d7").unwrap();
    std::fs::write(dev.join("id/product"), "2501").unwrap();
    std::fs::write(dev.join("name"), "Flydigi Apex 5").unwrap();
    std::fs::write(dev.join("uniq"), "").unwrap();
    std::fs::write(dev.join("phys"), phys).unwrap();
    std::fs::write(dev.join("capabilities/ev"), ev_caps).unwrap();
    std::fs::write(dev.join("capabilities/key"), key_caps).unwrap();
}

#[cfg(unix)]
/// A keyboard's capabilities: EV_SYN, EV_KEY, EV_MSC, EV_LED, EV_REP; Enter among its keys.
const KBD_EV: &str = "120013";
#[cfg(unix)]
const KBD_KEY: &str = "1000000000007 ff9f207ac14057ff febeffdfffefffff fffffffffffffffe";

// sysfs pads and keyboards: Linux only (Windows offers the keyboard slot, `windows_slots_hold_xinput_pins`).
#[cfg(unix)]
#[test]
fn two_identical_flydigi_pads_differ_only_by_port_and_their_keyboards_do_not_count() {
    let tmp = tempfile::tempdir().unwrap();
    // Two pads, each dongle with a keyboard node on the same port (another interface).
    sys_node(
        tmp.path(),
        "event5",
        "usb-0000:0a:00.3-2.3/input0",
        true,
        "1b",
        "",
    );
    sys_node(
        tmp.path(),
        "event6",
        "usb-0000:0a:00.3-2.3/input1",
        false,
        KBD_EV,
        KBD_KEY,
    );
    sys_node(
        tmp.path(),
        "event7",
        "usb-0000:0a:00.3-3.3/input0",
        true,
        "1b",
        "",
    );
    sys_node(
        tmp.path(),
        "event8",
        "usb-0000:0a:00.3-3.3/input1",
        false,
        KBD_EV,
        KBD_KEY,
    );
    let pads = pad_nodes_in(tmp.path());
    assert_eq!(pads.len(), 2, "the dongles' keyboard nodes are no pads");
    assert_eq!(pads[0].name, pads[1].name);
    assert_eq!(pads[0].port().as_deref(), Some("usb-0000:0a:00.3-2.3"));
    assert_eq!(pads[1].port().as_deref(), Some("usb-0000:0a:00.3-3.3"));
    assert!(
        !keyboard_slot_offered(tmp.path()),
        "only the dongles' keyboards: no keyboard slot"
    );
    sys_node(
        tmp.path(),
        "event2",
        "usb-0000:0a:00.3-4/input0",
        false,
        KBD_EV,
        KBD_KEY,
    );
    assert!(
        keyboard_slot_offered(tmp.path()),
        "a real keyboard on its own port"
    );
    assert_eq!(port_of(""), None);
    assert_eq!(
        port_of("isa0060/serio0/input0").as_deref(),
        Some("isa0060/serio0")
    );
}

// sysfs pads and keyboards: Linux only (Windows offers the keyboard slot, `windows_slots_hold_xinput_pins`).
#[cfg(unix)]
#[test]
fn a_mouse_or_a_keyless_node_is_no_keyboard() {
    let tmp = tempfile::tempdir().unwrap();
    sys_node(
        tmp.path(),
        "event3",
        "usb-1/input0",
        false,
        "17",
        "70000 0 0 0 0",
    );
    sys_node(tmp.path(), "event4", "", false, "100003", "0");
    assert!(!keyboard_slot_offered(tmp.path()));
}

#[test]
fn quick_play_only_for_what_was_picked_and_only_valid_names() {
    let named = ["--gameDir".to_string(), "/g".to_string()];
    assert!(quick_play_args(1, None, "26.3", &named).is_empty());
    let w = QuickPlay::World("Nowy świat".into());
    assert_eq!(
        quick_play_args(1, Some(&w), "26.3", &named),
        ["--quickPlaySingleplayer", "Nowy świat"]
    );
    assert!(
        quick_play_args(2, Some(&w), "26.3", &named).is_empty(),
        "the others join from their title screens"
    );
    let s = QuickPlay::Server("mc.playergency.com".into());
    assert_eq!(
        quick_play_args(3, Some(&s), "26.3", &named),
        ["--quickPlayMultiplayer", "mc.playergency.com"]
    );
    for bad in ["", "..", "a/b", "a\\b", "x\ny"] {
        assert!(!valid_world_folder(bad), "{bad:?}");
    }
    assert!(valid_world_folder("Świat 2"));
    for bad in ["", "-Dx=1", "a b", "evil;rm", "x\n"] {
        assert!(!valid_server_address(bad), "{bad:?}");
    }
    assert!(valid_server_address("mc.playergency.com:25565"));
    assert!(valid_server_address("[::1]:25565"));
}

#[test]
fn java_is_found_under_its_gamescope_only() {
    let tmp = tempfile::tempdir().unwrap();
    let mk = |pid: u32, ppid: u32, comm: &str, argv0: &str| {
        let d = tmp.path().join(pid.to_string());
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("stat"), format!("{pid} ({comm}) S {ppid} 1 1 0")).unwrap();
        std::fs::write(d.join("cmdline"), format!("{argv0}\0-Xmx2G\0")).unwrap();
    };
    mk(10, 1, "gamescope", "/usr/bin/gamescope");
    mk(11, 10, "bwrap", "/usr/bin/bwrap");
    mk(12, 11, "pgl (split) x", "/opt/pgl/playergency-launcher");
    mk(13, 12, "java", "/data/runtime/bin/java");
    mk(20, 1, "gamescope", "/usr/bin/gamescope");
    mk(23, 20, "java", "/data/runtime/bin/java");
    std::fs::create_dir_all(tmp.path().join("self")).unwrap();
    assert_eq!(java_under(tmp.path(), 10), [13]);
    assert_eq!(java_under(tmp.path(), 20), [23]);
    assert!(java_under(tmp.path(), 13).is_empty());
}

#[cfg(unix)]
#[test]
fn a_game_draws_once_a_process_under_its_gamescope_holds_a_gpu_device() {
    let tmp = tempfile::tempdir().unwrap();
    let mk = |pid: u32, ppid: u32, comm: &str, fds: &[&str]| {
        let d = tmp.path().join(pid.to_string());
        std::fs::create_dir_all(d.join("fd")).unwrap();
        std::fs::write(d.join("stat"), format!("{pid} ({comm}) S {ppid} 1 1 0")).unwrap();
        std::fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
        for (i, t) in fds.iter().enumerate() {
            std::os::unix::fs::symlink(t, d.join("fd").join(i.to_string())).unwrap();
        }
    };
    // Player 1: its gamescope's Xwayland has the GPU open, its game not yet.
    mk(10, 1, "gamescope", &["/dev/dri/renderD128"]);
    mk(11, 10, "Xwayland", &["/dev/dri/renderD128"]);
    mk(12, 10, "bwrap", &["/dev/null"]);
    mk(13, 12, "java", &["/dev/null", "socket:[42]"]);
    // Player 2 on NVIDIA's driver: its game opened /dev/nvidiactl.
    mk(20, 1, "gamescope", &[]);
    mk(21, 20, "playergency-lau", &[]);
    mk(23, 21, "java", &["/dev/nvidiactl"]);
    // Player 3 on Mesa: a render node.
    mk(30, 1, "gamescope", &[]);
    mk(33, 30, "java", &["/dev/dri/renderD129"]);
    assert!(
        !drawing_under(tmp.path(), 10),
        "Xwayland alone is not the game"
    );
    assert!(drawing_under(tmp.path(), 20));
    assert!(drawing_under(tmp.path(), 30));
    assert!(!drawing_under(tmp.path(), 99), "no such gamescope");
    assert!(game_under(tmp.path(), 10) && game_under(tmp.path(), 20));
    mk(40, 1, "gamescope", &[]);
    mk(41, 40, "Xwayland", &["/dev/dri/renderD128"]);
    assert!(
        !game_under(tmp.path(), 40),
        "only its Xwayland is left: the game is gone"
    );
    assert!(is_gpu_device(Path::new("/dev/nvidia0")));
    assert!(!is_gpu_device(Path::new("/dev/input/event3")));
    assert!(!is_gpu_device(Path::new("/tmp/dev/nvidia0")));
}

#[test]
fn each_game_opens_at_its_tile_size() {
    let tiles = layout_in(2, 1280, 800, Layout::TopBottom);
    let named: Vec<String> = ["--version", "26.3", "--gameDir", "/g"]
        .map(String::from)
        .to_vec();
    assert_eq!(
        window_args(&tiles[1], &named),
        ["--width", "1280", "--height", "400"]
    );
    let positional: Vec<String> = ["Gracz", "1"].map(String::from).to_vec();
    assert!(window_args(&tiles[0], &positional).is_empty());
}

#[test]
fn an_older_game_joins_a_server_its_own_way_and_the_oldest_not_at_all() {
    let named = ["--gameDir".to_string(), "/g".to_string()];
    let s = QuickPlay::Server("mc.playergency.com:25570".into());
    assert_eq!(
        quick_play_args(2, Some(&s), "1.12.2", &named),
        ["--server", "mc.playergency.com", "--port", "25570"]
    );
    let plain = QuickPlay::Server("mc.playergency.com".into());
    assert_eq!(
        quick_play_args(1, Some(&plain), "1.8.9", &named),
        ["--server", "mc.playergency.com"]
    );
    let v6 = QuickPlay::Server("[::1]:25565".into());
    assert_eq!(
        quick_play_args(1, Some(&v6), "1.19.4", &named),
        ["--server", "::1", "--port", "25565"]
    );
    // No world quick play before 1.20: player 1's title screen.
    let w = QuickPlay::World("Świat".into());
    assert!(quick_play_args(1, Some(&w), "1.16.5", &named).is_empty());
    // Positional arguments only (before 1.6): nothing.
    assert!(quick_play_args(1, Some(&s), "b1.7.3", &[]).is_empty());
    for (id, quick) in [
        ("1.20", true),
        ("1.20.1", true),
        ("1.21-pre1", true),
        ("26.3", true),
        ("24w14a", true),
        ("23w14a", true),
        ("23w13a", false),
        ("13w16a", false),
        ("1.19.4", false),
        ("1.12.2", false),
        ("b1.7.3", false),
        ("a1.0.4", false),
        ("rd-132211", false),
    ] {
        assert_eq!(has_quick_play(id), quick, "{id}");
    }
}

#[test]
fn lan_join_only_on_one_version() {
    assert!(lan_join(&["26.3", "26.3"]));
    assert!(lan_join::<&str>(&[]));
    assert!(!lan_join(&["26.3", "1.12.2"]));
    assert!(!lan_join(&["26.3", "26.3", "1.21.4"]));
}

#[test]
fn a_heavy_pack_raises_its_players_heap_where_its_floor_counts() {
    let host = |deck: bool, ram: u64| crate::host::HostInfo {
        is_steam_deck: deck,
        total_ram_mb: ram,
        ..crate::host::HostInfo::from_sources(|_| None, |_| None, |_| None)
    };
    let four = Some(4096);
    assert_eq!(player_heap_mb(3072, four, &host(false, 15_000)), 4096);
    assert_eq!(player_heap_mb(3072, None, &host(false, 15_000)), 3072);
    assert_eq!(player_heap_mb(4096, Some(2048), &host(false, 31_000)), 4096);
    assert_eq!(
        player_heap_mb(2560, four, &host(true, 15_000)),
        2560,
        "never on a Deck"
    );
    assert_eq!(
        player_heap_mb(2048, four, &host(false, 7_600)),
        2048,
        "below 12 GB"
    );
}

#[test]
fn a_session_fits_the_machine_or_the_setup_says_so() {
    // The TV PC (16 GB, ~15 000 MB reported): two Najlepsza grafika games at the 4 GB floor fit
    // (2 × (4096 + 1536) + 2048 = 13 312), three do not (18 944); three at the table's 2 GB with one heavy fit.
    assert!(session_fits(&[(4096, true), (4096, true)], 15_000));
    assert!(!session_fits(&[(4096, true); 3], 15_000));
    assert!(session_fits(
        &[(4096, true), (2048, false), (2048, false)],
        15_000
    ));
    // The table's four light games on 16 GB fit (4 × 3072 + 2048 = 14 336).
    assert!(session_fits(&[(2048, false); 4], 15_000));
    assert!(
        session_fits(&[(8192, true); 4], 0),
        "an unknown RAM says nothing"
    );
}

/// Follow-up batch 2: Steam's virtual pads key the account hint by the real pad's model behind their slot (Steam's
/// info file as read on the TV PC), only while that model is unique; a real pad keeps its port.
#[test]
fn a_steam_virtual_pad_is_keyed_by_the_model_behind_its_slot() {
    let pads = "[slot 0]\nname=Flydigi Apex 5\nVID=0x37d7\nPID=0x2501\nhandle=0x037d72501764e65c\ntype=unknown\n\
[slot 1]\nname=Flydigi Apex 5\nVID=0x37d7\nPID=0x2501\nhandle=0x137d72501764e65c\ntype=unknown\n\
[slot 2]\nname=Kontroler Xbox 360\nVID=0x045e\nPID=0x028e\nhandle=0x00245e28e764e65c\ntype=xbox360\n";
    assert_eq!(steam_slot("Microsoft X-Box 360 pad 2"), Some(2));
    assert_eq!(steam_slot("Flydigi Apex 5"), None);
    assert_eq!(steam_pad_models(pads).len(), 3);
    // Two identical pads: no key (Steam's deal of the slots is not the pad).
    assert_eq!(steam_pad_key("Microsoft X-Box 360 pad 0", pads), None);
    assert_eq!(steam_pad_key("Microsoft X-Box 360 pad 1", pads), None);
    assert_eq!(
        steam_pad_key("Microsoft X-Box 360 pad 2", pads).as_deref(),
        Some("steam:045e:028e")
    );
    assert_eq!(
        steam_pad_key("Microsoft X-Box 360 pad 3", pads),
        None,
        "no such slot"
    );
    let deck = "[slot 0]\nname=#SettingsController_SteamController\nVID=0x28de\nPID=0x1205\nhandle=0x000000ff351077c0\ntype=steam\n";
    let virt = PadNode {
        node: "/dev/input/event10".into(),
        name: "Microsoft X-Box 360 pad 0".into(),
        uniq: String::new(),
        phys: String::new(),
        steam_virtual: true,
    };
    assert_eq!(
        virt.hint_key(Some(deck)).as_deref(),
        Some("steam:28de:1205")
    );
    assert_eq!(virt.hint_key(None), None, "no info file");
    let real = PadNode {
        phys: "usb-0000:0a:00.3-2.3/input0".into(),
        steam_virtual: false,
        ..virt
    };
    assert_eq!(
        real.hint_key(Some(deck)).as_deref(),
        Some("usb-0000:0a:00.3-2.3")
    );
}

/// Windows: a split pad is SDL's name of an XInput slot, nothing else; the tile property is the tile in
/// the output.
#[test]
fn xinput_pins_and_the_tile_property() {
    for ok in ["XInput#0", "XInput#3"] {
        assert!(is_xinput_pin(Path::new(ok)), "{ok}");
    }
    for bad in [
        "XInput#4",
        "XInput#",
        "XInput#10",
        "xinput#0",
        "/dev/input/event3",
        "XInput#0 ",
    ] {
        assert!(!is_xinput_pin(Path::new(bad)), "{bad}");
    }
    let tile = Tile {
        player: 2,
        x: 640,
        y: 0,
        w: 640,
        h: 800,
    };
    assert_eq!(
        tile_prop(&tile, (1280, 800)),
        "-Dplayergency.split.tile=640,0,640,800,1280,800"
    );
}

#[cfg(windows)]
#[test]
fn windows_slots_hold_xinput_pins() {
    assert!(check_slots(&[slot(1, &["XInput#0"]), slot(2, &[])]).is_ok());
    assert!(check_slots(&[slot(1, &["XInput#0"]), slot(2, &["XInput#1"])]).is_ok());
    assert!(check_slots(&[slot(1, &["XInput#0"]), slot(2, &["XInput#0"])]).is_err());
    assert!(check_slots(&[slot(1, &["/dev/input/event3"]), slot(2, &[])]).is_err());
    // Every other pad by its SDL HID path (the pad bridge).
    let ds4 = r"\\?\HID#VID_054C&PID_05C4&REV_0100#2&130c1e12&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    assert!(check_slots(&[slot(1, &[ds4]), slot(2, &["XInput#0"])]).is_ok());
    assert!(check_slots(&[slot(1, &["\\\\?\\HID#a\nb"]), slot(2, &[])]).is_err());
    assert!(keyboard_slot_offered(Path::new("/nonexistent")));
}

#[test]
fn a_game_that_connects_too_early_joins_after_its_first_load_or_not_at_all() {
    let named = ["--gameDir".to_string(), "/g".to_string()];
    let s = QuickPlay::Server("192.168.1.5:25570".into());
    // 1.14–1.19 (pre-releases and release candidates too, the 1.14 ones spelled with spaces), 1.19.1-pre1–pre5 and
    // rc1, and the snapshots 18w43a–22w24a crash with `--server` (oldgui5, oldgui6: vanilla through
    // scripts/xver-join.sh without a hold, and javap for the 1.19.1 pre-releases).
    for id in [
        "1.14",
        "1.14 Pre-Release 1",
        "1.14.4",
        "1.15.2",
        "1.16.5",
        "1.16.5-rc1",
        "1.16-pre8",
        "18w43a",
        "19w14b",
        "20w14infinite",
        "20w45a",
        "21w11a",
        "21w18a",
        "21w19a",
        "1.17.1",
        "1.18.2",
        "22w13oneblockatatime",
        "1.19-pre1",
        "1.19",
        "22w24a",
        "1.19.1-pre1",
        "1.19.1-pre5",
        "1.19.1-rc1",
    ] {
        assert!(connects_too_early(id), "{id}");
        assert_eq!(
            join_args(2, Some(&s), id, &named, true),
            [LATE_JOIN_ARG, "192.168.1.5:25570"],
            "{id}"
        );
        // Without our jar (pad switched off, no loader): no join argument at all, never `--server`.
        assert!(join_args(2, Some(&s), id, &named, false).is_empty(), "{id}");
        // A world is still player 1's title screen (no world quick play before 1.20).
        let w = QuickPlay::World("Świat".into());
        assert!(join_args(1, Some(&w), id, &named, true).is_empty(), "{id}");
    }
    for id in [
        "1.13.2",
        "18w30a",
        "18w22c",
        "1.19.1-pre6",
        "1.19.1-rc2",
        "1.19.1",
        "1.19.2",
        "22w42a",
        "1.12.2",
        "1.19.4",
        "1.20.1",
        "26.3",
        "b1.7.3",
    ] {
        assert!(!connects_too_early(id), "{id}");
        assert_eq!(
            join_args(1, Some(&s), id, &named, true),
            quick_play_args(1, Some(&s), id, &named),
            "{id}"
        );
    }
    assert_eq!(
        join_args(1, Some(&s), "1.19.2", &named, false),
        ["--server", "192.168.1.5", "--port", "25570"]
    );
}
