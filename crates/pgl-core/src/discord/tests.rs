use super::*;

/// Discord's side of a connection on any stream: reads the HANDSHAKE, answers READY, then hands every frame it gets
/// to `frames` (a PING it is told to send goes out first).
async fn fake_discord<S>(stream: S, frames: mpsc::UnboundedSender<(u32, Value)>, ping: bool)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut stream = stream;
    let Ok((op, body)) = read_frame(&mut stream).await else {
        return;
    };
    let _ = frames.send((op, serde_json::from_slice(&body).unwrap_or(Value::Null)));
    let ready = json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }).to_string();
    if stream
        .write_all(&encode(OP_FRAME, ready.as_bytes()))
        .await
        .is_err()
    {
        return;
    }
    if ping {
        let _ = stream.write_all(&encode(OP_PING, b"{\"p\":1}")).await;
    }
    while let Ok((op, body)) = read_frame(&mut stream).await {
        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if op == OP_FRAME {
            let reply = json!({ "cmd": v["cmd"], "evt": null, "nonce": v["nonce"], "data": {} });
            let _ = stream
                .write_all(&encode(OP_FRAME, reply.to_string().as_bytes()))
                .await;
        }
        if frames.send((op, v)).is_err() {
            return;
        }
    }
    // The end of the stream: the client closed it.
    let _ = frames.send((u32::MAX, Value::Null));
}

fn game() -> Activity {
    Activity {
        details: Some("Minecraft 26.3".into()),
        state: Some("Wydajność".into()),
        start_ms: Some(1_796_076_090_000),
        large_image: Some(image::LOGO),
        large_text: Some("Playergency Launcher".into()),
        small_image: Some(image::PAD),
        small_text: Some("Gra na padzie".into()),
        buttons: vec![("Pobierz launcher".into(), "https://playergency.com/".into())],
        party: None,
    }
}

async fn recv(rx: &mut mpsc::UnboundedReceiver<(u32, Value)>) -> (u32, Value) {
    tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .expect("a frame in time")
        .expect("the fake is there")
}

#[test]
fn the_app_id_is_compiled_in_and_overridable() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    assert_eq!(app_id_from(None, &layout), DEFAULT_APP_ID);
    assert_eq!(app_id_from(Some("  ".into()), &layout), DEFAULT_APP_ID);
    std::fs::write(layout.config_file(), "discord_app_id = \" 42 \"\n").unwrap();
    assert_eq!(app_id_from(None, &layout), "42");
    assert_eq!(app_id_from(Some("7".into()), &layout), "7");
    std::fs::write(layout.config_file(), "discord_app_id = \"\"\n").unwrap();
    assert_eq!(app_id_from(None, &layout), DEFAULT_APP_ID);
}

#[test]
fn sockets_are_looked_for_in_the_runtime_and_temp_folders_and_the_sandboxes() {
    let env = |k: &str| match k {
        "XDG_RUNTIME_DIR" => Some("/run/user/1000".to_string()),
        "TMPDIR" => Some("/tmp/".to_string()),
        "TEMP" => Some("/var/tmp".to_string()),
        _ => None,
    };
    let paths = unix_candidates(env);
    let s = |p: &str| PathBuf::from(p);
    // The runtime folder first, then TMPDIR (/tmp, the same as the fallback: once), then TEMP.
    assert_eq!(paths[0], s("/run/user/1000/discord-ipc-0"));
    assert_eq!(paths[9], s("/run/user/1000/discord-ipc-9"));
    for p in [
        "/run/user/1000/app/com.discordapp.Discord/discord-ipc-0",
        "/run/user/1000/.flatpak/com.discordapp.Discord/xdg-run/discord-ipc-3",
        "/run/user/1000/snap.discord/discord-ipc-9",
        "/tmp/discord-ipc-0",
        "/var/tmp/discord-ipc-5",
    ] {
        assert!(paths.contains(&s(p)), "{p}");
    }
    assert_eq!(
        paths.len(),
        3 * 4 * 10,
        "three folders, four places, ten sockets"
    );
    let tmp = paths.iter().position(|p| p == &s("/tmp/discord-ipc-0"));
    let var = paths.iter().position(|p| p == &s("/var/tmp/discord-ipc-0"));
    assert!(tmp < var, "the order of the variables");
    // Nothing set: /tmp alone.
    assert_eq!(unix_candidates(|_| None).len(), 40);
    // The override replaces the search.
    let one = candidates(|k| (k == IPC_ENV).then(|| "/x/fake-ipc".to_string()));
    assert_eq!(one, [s("/x/fake-ipc")]);
}

#[cfg(windows)]
#[test]
fn windows_looks_for_discords_pipes() {
    let paths = candidates(|_| None);
    assert_eq!(paths.len(), 10);
    assert_eq!(paths[0], PathBuf::from(r"\\.\pipe\discord-ipc-0"));
    assert_eq!(paths[9], PathBuf::from(r"\\.\pipe\discord-ipc-9"));
}

#[test]
fn the_activity_keeps_to_discords_bounds() {
    let v = game().to_json();
    assert_eq!(v["type"], 0);
    assert_eq!(v["details"], "Minecraft 26.3");
    assert_eq!(v["state"], "Wydajność");
    assert_eq!(v["timestamps"]["start"], 1_796_076_090_000u64);
    assert_eq!(v["assets"]["large_image"], "logo");
    assert_eq!(v["assets"]["small_image"], "pad");
    assert_eq!(v["assets"]["small_text"], "Gra na padzie");
    assert_eq!(
        v["buttons"],
        json!([{ "label": "Pobierz launcher", "url": "https://playergency.com/" }])
    );
    // A one-letter name is quoted (Discord refuses a text under two characters), a long one cut with an ellipsis,
    // an empty one left out; a long label cut to 32; no address but https.
    let odd = Activity {
        details: Some("x".repeat(300)),
        state: Some(" A ".into()),
        small_image: None,
        small_text: Some("no picture, no text".into()),
        buttons: vec![("L".repeat(40), "http://playergency.com".into())],
        party: Some(("p".into(), 5, 4)),
        ..Activity::default()
    };
    let v = odd.to_json();
    let details = v["details"].as_str().unwrap();
    assert_eq!(details.chars().count(), 128);
    assert!(details.ends_with('…'));
    assert_eq!(v["state"], "„A”");
    assert!(v.get("assets").is_none());
    assert!(v.get("buttons").is_none());
    assert!(v.get("party").is_none(), "more here than at most");
    let blank = Activity {
        details: Some("   ".into()),
        buttons: vec![
            ("L".repeat(40), "https://playergency.com/en/".into()),
            ("Two".into(), "https://playergency.com/en/minecraft".into()),
            ("Three".into(), "https://playergency.com/".into()),
        ],
        party: Some(("split-1".into(), 2, 4)),
        ..Activity::default()
    }
    .to_json();
    assert!(blank.get("details").is_none());
    let nbsp = Activity {
        details: Some("W\u{a0}launcherze".into()),
        ..Activity::default()
    };
    assert_eq!(
        nbsp.to_json()["details"],
        "W launcherze",
        "a plain space for Discord"
    );
    assert_eq!(blank["buttons"][0]["label"].as_str().unwrap().len(), 32);
    assert_eq!(blank["buttons"].as_array().unwrap().len(), 2, "two at most");
    assert_eq!(blank["party"], json!({ "id": "split-1", "size": [2, 4] }));
    // The command carries this process and the nonce; no activity clears it.
    let cmd = set_activity(42, Some(&game()), "7");
    assert_eq!(cmd["cmd"], "SET_ACTIVITY");
    assert_eq!(cmd["args"]["pid"], 42);
    assert_eq!(cmd["nonce"], "7");
    assert_eq!(cmd["args"]["activity"]["details"], "Minecraft 26.3");
    assert!(
        set_activity(42, None, "8")["args"]
            .get("activity")
            .is_none()
    );
}

#[tokio::test]
async fn frames_round_trip_and_a_huge_one_is_refused() {
    let (mut a, mut b) = tokio::io::duplex(1 << 20);
    a.write_all(&encode(OP_FRAME, b"{\"x\":1}")).await.unwrap();
    assert_eq!(
        read_frame(&mut b).await.unwrap(),
        (OP_FRAME, b"{\"x\":1}".to_vec())
    );
    // The bytes on the wire: opcode and length little-endian.
    assert_eq!(&encode(OP_HANDSHAKE, b"ab")[..8], &[0, 0, 0, 0, 2, 0, 0, 0]);
    let mut huge = Vec::new();
    huge.extend_from_slice(&OP_FRAME.to_le_bytes());
    huge.extend_from_slice(&((MAX_FRAME + 1) as u32).to_le_bytes());
    a.write_all(&huge).await.unwrap();
    let err = read_frame(&mut b).await.unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    drop(a);
    assert_eq!(
        read_frame(&mut b).await.unwrap_err().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
}

/// The protocol on an in-memory stream (every platform): the handshake names the application, SET_ACTIVITY carries
/// the activity, a PING is answered by a PONG with its payload, an ERROR event is a refusal, CLOSE ends it.
#[tokio::test]
async fn handshake_set_activity_ping_and_close() {
    let (client, server) = tokio::io::duplex(1 << 16);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let fake = tokio::spawn(fake_discord(server, tx, true));
    let mut conn = Conn::handshake(client, "1234").await.unwrap();
    let (op, hello) = recv(&mut rx).await;
    assert_eq!(
        (op, hello),
        (OP_HANDSHAKE, json!({ "v": 1, "client_id": "1234" }))
    );
    assert_eq!(conn.next().await, Incoming::Ping(b"{\"p\":1}".to_vec()));
    conn.pong(b"{\"p\":1}").await.unwrap();
    assert_eq!(recv(&mut rx).await.0, OP_PONG);
    conn.set(Some(&game())).await.unwrap();
    let (op, cmd) = recv(&mut rx).await;
    assert_eq!(op, OP_FRAME);
    assert_eq!(cmd["cmd"], "SET_ACTIVITY");
    assert_eq!(cmd["args"]["pid"], std::process::id());
    assert_eq!(cmd["args"]["activity"], game().to_json());
    assert_eq!(conn.next().await, Incoming::Reply);
    drop(conn);
    assert_eq!(
        recv(&mut rx).await.0,
        u32::MAX,
        "dropped: the socket closed"
    );
    fake.await.unwrap();

    // Discord's refusal and its CLOSE.
    let (client, mut server) = tokio::io::duplex(1 << 16);
    let side = tokio::spawn(async move {
        let _ = read_frame(&mut server).await.unwrap();
        let ready = json!({ "evt": "READY" }).to_string();
        server
            .write_all(&encode(OP_FRAME, ready.as_bytes()))
            .await
            .unwrap();
        let err = json!({ "evt": "ERROR", "data": { "code": 4000, "message": "bad" } });
        (server
            .write_all(&encode(OP_FRAME, err.to_string().as_bytes()))
            .await)
            .unwrap();
        server.write_all(&encode(OP_CLOSE, b"{}")).await.unwrap();
        // Held open: the CLOSE alone must end the connection.
        let mut rest = Vec::new();
        let _ = server.read_to_end(&mut rest).await;
    });
    let mut conn = Conn::handshake(client, "1").await.unwrap();
    assert_eq!(conn.next().await, Incoming::Refused("bad".into()));
    assert_eq!(conn.next().await, Incoming::Closed);
    assert_eq!(conn.next().await, Incoming::Closed, "and stays closed");
    drop(conn);
    side.await.unwrap();

    // A CLOSE in place of READY (an unknown application) refuses the handshake.
    let (client, mut server) = tokio::io::duplex(1 << 16);
    tokio::spawn(async move {
        let _ = read_frame(&mut server).await;
        let _ = server
            .write_all(&encode(OP_CLOSE, b"{\"code\":4000}"))
            .await;
    });
    let err = Conn::handshake(client, "0").await.err().unwrap();
    assert_eq!(err.kind(), std::io::ErrorKind::ConnectionRefused);
}

#[cfg(unix)]
mod unix {
    use super::*;

    /// A fake Discord listening at `path`: each connection served by [`fake_discord`], every accept counted.
    fn listen(
        path: &Path,
    ) -> (
        mpsc::UnboundedReceiver<(u32, Value)>,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = tokio::net::UnixListener::bind(path).unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let accepts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = accepts.clone();
        // The connections live in the listener's task: aborting it is Discord quitting (every socket closed).
        let task = tokio::spawn(async move {
            let mut conns = tokio::task::JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                conns.spawn(fake_discord(stream, tx.clone(), false));
            }
        });
        (rx, accepts, task)
    }

    /// The whole client against a socket: the socket is found among the candidates (the ones before it missing),
    /// the activity is shown and changed, off closes the connection, on again connects again.
    #[tokio::test]
    async fn run_shows_changes_and_switches_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord-ipc-1");
        let (mut frames, accepts, _server) = listen(&path);
        let (tx, rx) = watch::channel(Some(game()));
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let logged = lines.clone();
        let paths = vec![dir.path().join("discord-ipc-0"), path.clone()];
        let worker = tokio::spawn(run(rx, paths, "99".into(), move |l| {
            logged.lock().unwrap().push(l.to_string())
        }));
        assert_eq!(recv(&mut frames).await.1["client_id"], "99");
        let (_, cmd) = recv(&mut frames).await;
        assert_eq!(cmd["args"]["activity"]["state"], "Wydajność");
        let launcher = Activity {
            details: Some("W launcherze".into()),
            ..Activity::default()
        };
        tx.send(Some(launcher.clone())).unwrap();
        let (_, cmd) = recv(&mut frames).await;
        assert_eq!(cmd["args"]["activity"], launcher.to_json());
        // Off: the socket is closed (Discord then clears the activity by itself) and nothing more is sent.
        tx.send(None).unwrap();
        assert_eq!(recv(&mut frames).await.0, u32::MAX);
        assert_eq!(accepts.load(std::sync::atomic::Ordering::SeqCst), 1);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(accepts.load(std::sync::atomic::Ordering::SeqCst), 1);
        // On again: a new connection at once (no backoff after a switch).
        tx.send(Some(game())).unwrap();
        assert_eq!(recv(&mut frames).await.0, OP_HANDSHAKE);
        assert_eq!(
            recv(&mut frames).await.1["args"]["activity"],
            game().to_json()
        );
        drop(tx);
        tokio::time::timeout(Duration::from_secs(5), worker)
            .await
            .unwrap()
            .unwrap();
        let lines = lines.lock().unwrap().clone();
        assert_eq!(
            lines,
            [
                "discord: connected",
                "discord: off, connection closed",
                "discord: connected"
            ]
        );
    }

    /// Off from the start: nothing ever connects. No Discord: nothing logged; Discord appearing later (or coming
    /// back after it closed) is found after the backoff and shown the activity wanted now.
    #[tokio::test]
    async fn off_never_connects_and_a_late_discord_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord-ipc-0");
        let (_frames, accepts, server) = listen(&path);
        let (tx, rx) = watch::channel(None);
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let logged = lines.clone();
        let worker = tokio::spawn(run(rx, vec![path.clone()], "1".into(), move |l| {
            logged.lock().unwrap().push(l.to_string())
        }));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(accepts.load(std::sync::atomic::Ordering::SeqCst), 0);
        // Discord not running: the socket's file is gone.
        server.abort();
        let _ = server.await;
        std::fs::remove_file(&path).unwrap();
        tx.send(Some(game())).unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(lines.lock().unwrap().is_empty(), "no line per attempt");
        // Discord starts: found within the backoff, with the activity wanted by then.
        let later = Activity {
            details: Some("later".into()),
            ..Activity::default()
        };
        tx.send(Some(later.clone())).unwrap();
        let (mut frames, _accepts, server) = listen(&path);
        assert_eq!(recv(&mut frames).await.0, OP_HANDSHAKE);
        assert_eq!(
            recv(&mut frames).await.1["args"]["activity"],
            later.to_json()
        );
        // Discord quits: lost once, said once.
        server.abort();
        let _ = server.await;
        drop(frames);
        std::fs::remove_file(&path).unwrap();
        let t0 = std::time::Instant::now();
        while lines.lock().unwrap().len() < 2 && t0.elapsed() < Duration::from_secs(5) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        drop(tx);
        tokio::time::timeout(Duration::from_secs(5), worker)
            .await
            .unwrap()
            .unwrap();
        let lines = lines.lock().unwrap().clone();
        assert_eq!(lines, ["discord: connected", "discord: connection lost"]);
    }
}

/// `os::ipc::connect` on Windows reaches a named pipe the way it reaches Discord's.
#[cfg(windows)]
#[tokio::test]
async fn a_named_pipe_carries_the_protocol() {
    use tokio::net::windows::named_pipe::ServerOptions;
    let name = format!(r"\\.\pipe\pgl-test-discord-{}", std::process::id());
    let server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&name)
        .unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let fake = tokio::spawn(async move {
        server.connect().await.unwrap();
        fake_discord(server, tx, false).await;
    });
    let paths = candidates(|k| (k == IPC_ENV).then(|| name.clone()));
    let mut conn = Conn::open(&paths, "5").await.unwrap();
    assert_eq!(recv(&mut rx).await.1["client_id"], "5");
    conn.set(Some(&game())).await.unwrap();
    assert_eq!(recv(&mut rx).await.1["args"]["activity"], game().to_json());
    drop(conn);
    assert_eq!(recv(&mut rx).await.0, u32::MAX);
    fake.await.unwrap();
}
