use super::*;

use crate::backend::{SplitPlayer, SplitRequest, SplitWorld};
use crate::input::PadInfo;
use crate::library;
use crate::settings::AppSettings;
use crate::state::Msg;

fn game(name: &str) -> Game {
    Game {
        minecraft: "26.3".into(),
        name: name.into(),
        split: None,
        ours: false,
        vr: false,
        lan: false,
        pad: false,
        start_ms: 1_796_076_090_000,
    }
}

/// A state with the sample games (ours and ready packs'), the VR pack's game among them, a signed-in Steve.
fn state(lang: Lang) -> AppState {
    let mut s = AppState::new(&AppSettings {
        lang,
        ..AppSettings::default()
    });
    let mut games = library::fake::instances();
    let mut vr = games[1].clone();
    vr.id = "gogle".into();
    vr.name = library::Text::new("Gogle", "Goggles");
    vr.pack = Some("vr".into());
    games.push(vr);
    // „Wsparcie VR” on with a runtime: the VR game is listed.
    s.library.vr_probe = library::VrProbe(|| true);
    s.library.set_vr_support(true);
    s.update(Msg::Library(library::Event::Instances(Ok(games))));
    s.update(Msg::Backend(crate::backend::BackendEvent::Accounts(vec![
        crate::backend::PlayerSummary {
            name: "SekretnyNick".into(),
            uuid: "00000000-1111-2222-3333-444444444444".into(),
            needs_sign_in: false,
        },
    ])));
    s
}

fn split(players: usize) -> Cmd {
    split_to(players, SplitWorld::Menu)
}

fn split_to(players: usize, world: SplitWorld) -> Cmd {
    let player = |i: usize| SplitPlayer {
        uuid: format!("uuid-{i}"),
        instance: if i == 0 { "optymalizacja" } else { "main" }.into(),
        pad_nodes: Vec::new(),
        keyboard_mouse: false,
        kbm_nodes: Vec::new(),
        guest: false,
        pad_hint: None,
    };
    Cmd::SplitStart(SplitRequest {
        layout: pgl_core::split::Layout::default(),
        outer: (1280, 800),
        players: (0..players).map(player).collect(),
        world,
        lan: false,
    })
}

#[test]
fn in_the_launcher_it_says_so_with_the_button_in_the_launchers_language() {
    let v = activity(Lang::Pl, None).to_json();
    assert_eq!(v["details"], "W launcherze");
    assert!(v.get("state").is_none() && v.get("timestamps").is_none());
    assert_eq!(v["assets"]["large_image"], "logo");
    assert_eq!(v["assets"]["small_image"], "badge");
    assert_eq!(
        v["buttons"],
        serde_json::json!([{ "label": "Pobierz launcher", "url": "https://playergency.com/launcher" }])
    );
    let v = activity(Lang::En, None).to_json();
    assert_eq!(v["details"], "In the launcher");
    assert_eq!(v["buttons"][0]["label"], "Get the launcher");
    assert_eq!(
        v["buttons"][0]["url"],
        "https://playergency.com/en/launcher"
    );
}

#[test]
fn a_game_shows_its_version_name_and_time_and_the_small_picture_by_what_matters_most() {
    let v = activity(Lang::Pl, Some(&game("Szybka gra"))).to_json();
    assert_eq!(v["details"], "Minecraft 26.3");
    assert_eq!(v["state"], "Szybka gra");
    assert_eq!(v["timestamps"]["start"], 1_796_076_090_000u64);
    assert_eq!(v["assets"]["large_image"], "logo");
    assert_eq!(v["assets"]["small_image"], "badge");
    let small = |g: Game| activity(Lang::Pl, Some(&g)).to_json()["assets"]["small_image"].clone();
    let pad = Game {
        pad: true,
        ..game("x")
    };
    assert_eq!(small(pad.clone()), "pad");
    let lan = Game { lan: true, ..pad };
    assert_eq!(small(lan.clone()), "lan");
    let vr = Game { vr: true, ..lan };
    assert_eq!(small(vr.clone()), "vr");
    let v = activity(
        Lang::Pl,
        Some(&Game {
            split: Some(3),
            ..vr
        }),
    )
    .to_json();
    assert_eq!(v["assets"]["small_image"], "split");
    assert_eq!(v["state"], "Podzielony ekran");
    assert_eq!(v["party"]["size"], serde_json::json!([3, 4]), "3 z 4");
    assert!(v.get("secrets").is_none(), "nothing to join by");
    assert_eq!(v["buttons"].as_array().unwrap().len(), 1);
    // On our server: the second button opens its page.
    let ours = activity(
        Lang::Pl,
        Some(&Game {
            split: Some(2),
            ours: true,
            ..game("x")
        }),
    )
    .to_json();
    assert_eq!(
        ours["buttons"],
        serde_json::json!([
            { "label": "Pobierz launcher", "url": "https://playergency.com/launcher" },
            { "label": "Zagraj na Playergency", "url": "https://playergency.com/minecraft" }
        ])
    );
    assert!(
        activity(Lang::Pl, Some(&game("x")))
            .to_json()
            .get("party")
            .is_none(),
        "one game: no party"
    );
    let v = activity(
        Lang::En,
        Some(&Game {
            split: Some(2),
            ..game("x")
        }),
    )
    .to_json();
    assert_eq!(v["state"], "Split screen");
    assert_eq!(v["assets"]["small_text"], "Split screen");
    // A game not made yet: no version to name.
    let unknown = Game {
        minecraft: String::new(),
        ..game("x")
    };
    assert_eq!(
        activity(Lang::Pl, Some(&unknown)).details.unwrap(),
        "Minecraft"
    );
}

#[test]
fn every_start_command_is_known_and_nothing_else() {
    let play = |instance: &str| Cmd::Play {
        instance: instance.into(),
    };
    assert_eq!(
        Started::of(&play("main")),
        Some(Started::Game {
            instance: "main".into(),
            lan: false,
            ours: false
        })
    );
    assert_eq!(
        Started::of(&Cmd::PlayOffline {
            instance: "main".into()
        }),
        Some(Started::Game {
            instance: "main".into(),
            lan: false,
            ours: false
        })
    );
    for cmd in [
        Cmd::PlayLan {
            instance: "klasyka".into(),
            world: "w".into(),
        },
        Cmd::JoinLan {
            instance: "klasyka".into(),
            address: "192.168.1.7:25565".into(),
        },
    ] {
        assert_eq!(
            Started::of(&cmd),
            Some(Started::Game {
                instance: "klasyka".into(),
                lan: true,
                ours: false
            })
        );
    }
    assert_eq!(
        Started::of(&split(3)),
        Some(Started::Split {
            instance: "optymalizacja".into(),
            players: 3,
            ours: false
        })
    );
    // Our server: its name is ours to say; another server's is never looked at.
    for (addr, ours) in [
        ("mc.playergency.com", true),
        ("MC.Playergency.com:25565", true),
        ("playergency.com.", true),
        ("playergency.com.evil.net", false),
        ("notplayergency.com", false),
        ("192.168.1.7:25565", false),
    ] {
        let Some(Started::Split { ours: got, .. }) =
            Started::of(&split_to(2, SplitWorld::Server(addr.into())))
        else {
            panic!("a split");
        };
        assert_eq!(got, ours, "{addr}");
    }
    // „Dołącz” on a server: one game, not LAN; ours only on our server, by the same rule as split's.
    for (addr, ours) in [
        ("mc.playergency.com", true),
        ("playergency.com.evil.net", false),
        ("mc.zosia.pl:25570", false),
    ] {
        assert_eq!(
            Started::of(&Cmd::JoinServer {
                instance: "main".into(),
                address: addr.into(),
            }),
            Some(Started::Game {
                instance: "main".into(),
                lan: false,
                ours
            }),
            "{addr}"
        );
    }
    assert_eq!(Started::of(&Cmd::HandoverProbe), Some(Started::Probe));
    assert_eq!(Started::of(&Cmd::Refresh), None);
    assert_eq!(Started::of(&Cmd::StopGame), None);
}

#[test]
fn the_game_is_read_from_the_library_and_the_pad_needs_one_connected() {
    let mut s = state(Lang::En);
    let started = |instance: &str, lan| Started::Game {
        instance: instance.into(),
        lan,
        ours: false,
    };
    let g = game_of(&s, &started("optymalizacja", false), 5).unwrap();
    assert_eq!(
        g,
        Game {
            minecraft: "26.3".into(),
            name: "Fast game".into(),
            split: None,
            ours: false,
            vr: false,
            lan: false,
            pad: false,
            start_ms: 5,
        }
    );
    // A pad connected and used: the pad mod's game is played on it; a game without our mod is not.
    s.pads.push((
        PadInfo {
            name: "Xbox".into(),
            vendor: Some(0x045e),
            product: Some(0x028e),
        },
        true,
    ));
    assert!(
        game_of(&s, &started("optymalizacja", false), 5)
            .unwrap()
            .pad
    );
    assert!(!game_of(&s, &started("klasyka", false), 5).unwrap().pad);
    // „Wsparcie pada” off: no pad mod anywhere.
    s.library.pad_support = false;
    assert!(
        !game_of(&s, &started("optymalizacja", false), 5)
            .unwrap()
            .pad
    );
    let vr = game_of(&s, &started("gogle", false), 5).unwrap();
    assert!(vr.vr && vr.name == "Goggles");
    let lan = game_of(&s, &started("klasyka", true), 5).unwrap();
    assert!(lan.lan && lan.minecraft == "1.8.9");
    let started_split = Started::of(&split(4)).unwrap();
    let sp = game_of(&s, &started_split, 5).unwrap();
    assert_eq!((sp.split, sp.name.as_str()), (Some(4), "Fast game"));
    // A game the library does not list (yet): its id, no version.
    let gone = game_of(&s, &started("nowa", false), 5).unwrap();
    assert_eq!((gone.name.as_str(), gone.minecraft.as_str()), ("nowa", ""));
    assert_eq!(game_of(&s, &Started::Probe, 5), None);
}

/// Privacy: the account's name and id, and a LAN game's address, are never in what Discord gets; off is nothing.
#[test]
fn never_the_account_nor_an_address_and_off_is_nothing() {
    let mut s = state(Lang::Pl);
    for cmd in [
        Cmd::JoinLan {
            instance: "klasyka".into(),
            address: "192.168.1.7:25565".into(),
        },
        split(2),
        Cmd::Play {
            instance: "main".into(),
        },
        Cmd::JoinServer {
            instance: "main".into(),
            address: "192.168.1.7:25565".into(),
        },
    ] {
        let started = Started::of(&cmd).unwrap();
        let g = game_of(&s, &started, 5);
        let cmd = pgl_core::discord::set_activity(1, wanted(&s, g.as_ref()).as_ref(), "1");
        let text = cmd.to_string();
        for secret in [
            "SekretnyNick",
            "00000000-1111-2222-3333-444444444444",
            "192.168.1.7",
            "uuid-",
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
    s.discord = false;
    assert_eq!(wanted(&s, None), None);
}

/// The worker shows what it is handed and, handed the same again, sends nothing more; off closes the socket.
#[cfg(unix)]
#[test]
fn the_worker_shows_changes_once_and_off_closes() {
    use std::io::{Read as _, Write as _};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("discord-ipc-0");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let handle = spawn(vec![path], "77".into(), |_| {});
    handle.show(Some(activity(Lang::Pl, None)));
    let (mut sock, _) = listener.accept().unwrap();
    sock.set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    // One frame from the launcher: (opcode, JSON); an error at the end of the stream or after the timeout.
    let frame = |sock: &mut std::os::unix::net::UnixStream| {
        let mut head = [0u8; 8];
        sock.read_exact(&mut head)?;
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let mut body = vec![0u8; len];
        sock.read_exact(&mut body)?;
        let v: serde_json::Value = serde_json::from_slice(&body)?;
        std::io::Result::Ok((head[0], v))
    };
    let (op, hello) = frame(&mut sock).unwrap();
    assert_eq!((op, hello["client_id"].as_str()), (0, Some("77")));
    let ready = serde_json::json!({ "evt": "READY" }).to_string();
    let mut out = 1u32.to_le_bytes().to_vec();
    out.extend((ready.len() as u32).to_le_bytes());
    out.extend(ready.as_bytes());
    sock.write_all(&out).unwrap();
    let (_, cmd) = frame(&mut sock).unwrap();
    assert_eq!(cmd["args"]["activity"]["details"], "W launcherze");
    // The same again: nothing; a game: sent.
    handle.show(Some(activity(Lang::Pl, None)));
    handle.show(Some(activity(Lang::Pl, Some(&game("Szybka gra")))));
    let (_, cmd) = frame(&mut sock).unwrap();
    assert_eq!(cmd["args"]["activity"]["state"], "Szybka gra");
    // Off: the socket closes, nothing else came before.
    handle.show(None);
    let mut rest = Vec::new();
    sock.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty(), "{} more bytes", rest.len());
}
