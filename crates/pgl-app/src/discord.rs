//! Discord Rich Presence: what the player's Discord profile shows while the launcher runs (`pgl_core::discord` is the
//! client and its socket search). The shell knows what was started (it sees every Play command go out) and when the
//! game is up and down (`GameStarted`, `GameExited`); after every update it hands [`activity`]'s answer to the
//! worker, which shows it, or with „Status na Discordzie” off closes the connection.
//!
//! What may be shown: the game's Minecraft version, the game's display name (a ready pack's, a Modrinth / CurseForge /
//! ATLauncher / MultiMC game's, the player's own name for his game), split screen with its player count, a pad, VR
//! or LAN game as the small picture. Never the Minecraft name, the account or a server's address (a LAN game's
//! address stays out: only „Gra w sieci LAN” is said).

use std::path::PathBuf;

use pgl_core::discord::{Activity, image};
use tokio::sync::watch;

use crate::backend::{Cmd, SplitWorld};
use crate::i18n::{Lang, Str, t};
use crate::state::AppState;

/// The site in the launcher's language (its Polish pages at `/`, English at `/en/`).
pub fn site(lang: Lang) -> &'static str {
    match lang {
        Lang::Pl => "https://playergency.com/",
        Lang::En => "https://playergency.com/en/",
    }
}

/// The launcher's page: what „Pobierz launcher” opens.
pub fn launcher_page(lang: Lang) -> String {
    format!("{}launcher", site(lang))
}

/// The server page on the site, in the launcher's language (the second button, on our server only).
pub fn server_page(lang: Lang) -> String {
    format!("{}minecraft", site(lang))
}

/// Whether `address` (`host` or `host:port`) is our Playergency server: `playergency.com` or a name under it. Only
/// then may a server be named; any other address is never looked at again.
pub fn playergency_server(address: &str) -> bool {
    let host = address
        .trim()
        .rsplit_once(':')
        .map_or(address.trim(), |(h, port)| {
            if port.chars().all(|c| c.is_ascii_digit()) {
                h
            } else {
                address.trim()
            }
        });
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "playergency.com" || host.ends_with(".playergency.com")
}

/// What a start command started, as the presence tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// One game (Play, offline Play, „Dołącz” on a server); `lan`: opened to or joined on the LAN; `ours`: joined
    /// straight into our Playergency server.
    Game {
        instance: String,
        lan: bool,
        ours: bool,
    },
    /// A split session: player 1's game, how many play, and whether every game goes to our Playergency server.
    Split {
        instance: String,
        players: usize,
        ours: bool,
    },
    /// The screen hand-over probe: no game, the launcher is still what shows.
    Probe,
}

impl Started {
    /// What `cmd` starts, when it starts something.
    pub fn of(cmd: &Cmd) -> Option<Started> {
        let game = |instance: &String, lan| Started::Game {
            instance: instance.clone(),
            lan,
            ours: false,
        };
        Some(match cmd {
            Cmd::Play { instance } | Cmd::PlayOffline { instance } => game(instance, false),
            Cmd::PlayLan { instance, .. } | Cmd::JoinLan { instance, .. } => game(instance, true),
            Cmd::JoinServer { instance, address } => Started::Game {
                instance: instance.clone(),
                lan: false,
                ours: playergency_server(address),
            },
            Cmd::SplitStart(req) => Started::Split {
                instance: req
                    .players
                    .first()
                    .map(|p| p.instance.clone())
                    .unwrap_or_default(),
                players: req.players.len(),
                ours: matches!(&req.world, SplitWorld::Server(a) if playergency_server(a)),
            },
            Cmd::HandoverProbe => Started::Probe,
            _ => return None,
        })
    }
}

/// The game that runs, as the activity shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    /// Its Minecraft version; empty: not known.
    pub minecraft: String,
    /// Its display name in the launcher's language.
    pub name: String,
    /// A split session's player count.
    pub split: Option<usize>,
    /// The game plays on our Playergency server (the second button opens its page).
    pub ours: bool,
    pub vr: bool,
    pub lan: bool,
    /// Played with a pad: our pad mod is in the game (and on) and a pad is connected to the launcher.
    pub pad: bool,
    /// When it started (Unix milliseconds).
    pub start_ms: u64,
}

/// The activity: in the launcher, or the game that runs. Large picture the logo; the small one by what matters most
/// (split, VR, LAN, pad), else the badge.
pub fn activity(lang: Lang, game: Option<&Game>) -> Activity {
    let mut a = Activity {
        large_image: Some(image::LOGO),
        large_text: Some(crate::APP_TITLE.to_string()),
        buttons: vec![(t(lang, Str::DiscordButton).to_string(), launcher_page(lang))],
        ..Activity::default()
    };
    let Some(g) = game else {
        a.details = Some(t(lang, Str::DiscordInLauncher).to_string());
        a.small_image = Some(image::BADGE);
        a.small_text = Some(crate::APP_TITLE.to_string());
        return a;
    };
    a.details = Some(if g.minecraft.is_empty() {
        "Minecraft".to_string()
    } else {
        format!("Minecraft {}", g.minecraft)
    });
    a.start_ms = Some(g.start_ms);
    if g.ours {
        a.buttons.push((
            t(lang, Str::DiscordOurServer).to_string(),
            server_page(lang),
        ));
    }
    let (small, text) = match g.split {
        Some(n) => {
            let split = t(lang, Str::DiscordSplit).to_string();
            a.state = Some(split.clone());
            // „2 z 4”: the players on this PC of the most a split takes. Nothing to join by (no secrets).
            a.party = Some((
                format!("pgl-split-{}", g.start_ms),
                n as u32,
                u32::from(pgl_core::split::MAX_PLAYERS),
            ));
            (image::SPLIT, split)
        }
        None => {
            a.state = Some(g.name.clone());
            if g.vr {
                (image::VR, t(lang, Str::DiscordVr).to_string())
            } else if g.lan {
                (image::LAN, t(lang, Str::DiscordLan).to_string())
            } else if g.pad {
                (image::PAD, t(lang, Str::DiscordPad).to_string())
            } else {
                (image::BADGE, crate::APP_TITLE.to_string())
            }
        }
    };
    a.small_image = Some(small);
    a.small_text = Some(text);
    a
}

/// The game `started` names, as the state knows it now (its version after a pack's sync, its name in the
/// language); `None` for the probe.
pub fn game_of(state: &AppState, started: &Started, start_ms: u64) -> Option<Game> {
    let (instance, split, lan, ours) = match started {
        Started::Game {
            instance,
            lan,
            ours,
        } => (instance, None, *lan, *ours),
        Started::Split {
            instance,
            players,
            ours,
        } => (instance, Some(*players), false, *ours),
        Started::Probe => return None,
    };
    let inst = state.library.instance_of(instance);
    let pad_connected = state.pads.iter().any(|(_, used)| *used);
    Some(Game {
        minecraft: inst.map(|i| i.minecraft.clone()).unwrap_or_default(),
        name: inst.map_or_else(|| instance.clone(), |i| i.name.get(state.lang).to_string()),
        split,
        ours,
        vr: inst.is_some_and(|i| i.is_vr()),
        lan,
        pad: state.library.pad_support
            && inst.is_some_and(|i| i.pad == Some(true))
            && pad_connected,
        start_ms,
    })
}

/// What the worker is to show now: nothing (no connection) with the switch off.
pub fn wanted(state: &AppState, game: Option<&Game>) -> Option<Activity> {
    state.discord.then(|| activity(state.lang, game))
}

/// The worker's end: [`Handle::show`] never waits, and an unchanged activity is not sent again.
pub struct Handle {
    tx: watch::Sender<Option<Activity>>,
}

impl Handle {
    /// Shows `activity`; `None` closes the connection.
    pub fn show(&self, activity: Option<Activity>) {
        self.tx.send_if_modified(|now| {
            let changed = *now != activity;
            if changed {
                *now = activity;
            }
            changed
        });
    }
}

/// Starts the worker on a thread of its own (its own small runtime): `paths` are the sockets to try
/// (`pgl_core::discord::candidates`), `log` gets a line per connection made or lost. Nothing is tried before the
/// first [`Handle::show`] of an activity.
pub fn spawn(paths: Vec<PathBuf>, app_id: String, log: impl Fn(&str) + Send + 'static) -> Handle {
    let (tx, rx) = watch::channel(None);
    let spawned = std::thread::Builder::new()
        .name("pgl-discord".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .enable_time()
                .build();
            match rt {
                Ok(rt) => rt.block_on(pgl_core::discord::run(rx, paths, app_id, log)),
                Err(e) => log(&format!("discord: no runtime: {e}")),
            }
        });
    if let Err(e) = spawned {
        eprintln!("discord: worker thread: {e}");
    }
    Handle { tx }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
