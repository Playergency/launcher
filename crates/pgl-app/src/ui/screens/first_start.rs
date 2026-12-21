//! The first start's setup („Pierwsze uruchomienie”, `Screen::FirstStart`) held in each of its states, by name: one
//! list for the shell's layout tests and for the `home` example that holds a state still for a shot (`scripts/ui-shots`).
//! The shell draws the screen (`Shell::first_start`); the steps and their order are the reducer's (`state::Setup`).

use std::time::{Duration, Instant};

use pgl_core::{ErrorKind, QrMatrix};

use crate::backend::{BackendEvent, Failure, JavaTile, PlayerSummary};
use crate::focus::FocusId;
use crate::settings::{AppSettings, SetupStep};
use crate::state::{AppState, Msg, SteamStart, ids};

/// How long the showcase's sign-in code claims to work (the sign-in's showcases use the same).
const CODE_LIFETIME: Duration = super::login::SHOWCASE_CODE_LIFETIME;

/// Every state of the setup the showcase holds: a desktop start with its three steps (each step, the sign-in's code,
/// its wait, a failure and the account signed in), the VR step of a start where VR can run (four steps), and Steam's
/// gaming mode, where the setup has two (no Steam step, no copy buttons by the code).
pub const NAMES: [&str; 10] = [
    "first-start-language",
    "first-start-steam",
    "first-start-vr",
    "first-start-account",
    "first-start-account-wait",
    "first-start-account-code",
    "first-start-account-failed",
    "first-start-account-done",
    "first-start-gaming-language",
    "first-start-gaming-account-code",
];

/// A fresh install's first start in `settings`' language (the system's guess), from the desktop or in gaming mode,
/// with VR possible here or not, the backend's first words said (nobody signed in, the game not installed).
pub fn fresh(settings: &AppSettings, gaming: bool, vr: bool) -> AppState {
    let mut state = AppState::new(&AppSettings {
        first_start: Some(SetupStep::Language),
        ..settings.clone()
    });
    state.steam_start = SteamStart::Desktop;
    state.gaming_mode = gaming;
    state.vr_possible = vr;
    state.settle_first_start();
    for event in [
        BackendEvent::Accounts(vec![]),
        BackendEvent::Home(JavaTile::NeedsLogin),
    ] {
        state.update(Msg::Backend(event));
    }
    state
}

/// The showcase state named `name` (one of [`NAMES`]); `None` for any other name.
pub fn showcase(name: &str, settings: &AppSettings) -> Option<AppState> {
    if !NAMES.contains(&name) {
        return None;
    }
    let gaming = name.starts_with("first-start-gaming-");
    let mut state = fresh(settings, gaming, name.starts_with("first-start-vr"));
    let click = |id: FocusId| Msg::Pointer { id, click: true };
    let event = Msg::Backend;
    let lang = if settings.lang == crate::i18n::Lang::Pl {
        ids::LANG_PL
    } else {
        ids::LANG_EN
    };
    let code = || {
        use crate::backend::demo::{DEMO_USER_CODE, DEMO_VERIFICATION_URI};
        event(BackendEvent::DeviceCode {
            uri: DEMO_VERIFICATION_URI.into(),
            user_code: DEMO_USER_CODE.into(),
            qr: pgl_core::qr_matrix(DEMO_VERIFICATION_URI).unwrap_or(QrMatrix {
                width: 0,
                dark: Vec::new(),
            }),
            expires_at: Instant::now() + CODE_LIFETIME,
        })
    };
    let step = name
        .trim_start_matches("first-start-")
        .trim_start_matches("gaming-");
    let mut msgs = Vec::new();
    if step != "language" {
        msgs.push(click(lang));
    }
    if (step.starts_with("account") || step.starts_with("vr")) && !gaming {
        msgs.push(click(ids::SETUP_STEAM_LATER));
    }
    if step.starts_with("account-") {
        msgs.push(click(ids::SETUP_SIGN_IN));
    }
    match step {
        "account-code" => msgs.push(code()),
        "account-failed" => msgs.push(event(BackendEvent::LoginFailed(Failure {
            kind: ErrorKind::Network,
            auth: None,
            service: Some(pgl_core::Service::SignIn),
        }))),
        "account-done" => msgs.extend([
            code(),
            event(BackendEvent::LoginDone(PlayerSummary {
                name: "Gracz_Demo".into(),
                uuid: "0".into(),
                needs_sign_in: false,
            })),
        ]),
        _ => {}
    }
    for msg in msgs {
        state.update(msg);
    }
    // As the start leaves it: no input yet (the hints in the keys' or the pad's glyphs by the device), the focus on
    // the step's recommended answer.
    state.last_input = None;
    state.pointer_live = false;
    Some(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::state::{LoginView, Screen};

    /// Each showcase is the setup on the step its name says, at the place its count says.
    #[test]
    fn every_showcase_shows_its_step() {
        for lang in [Lang::Pl, Lang::En] {
            let settings = AppSettings {
                lang,
                ..AppSettings::default()
            };
            for name in NAMES {
                let s = showcase(name, &settings).unwrap_or_else(|| panic!("{name}"));
                assert_eq!(s.screen(), Screen::FirstStart, "{name}");
                assert_eq!(s.lang, lang, "{name}");
                let setup = s.setup().expect("the setup");
                let want = if name.contains("language") {
                    SetupStep::Language
                } else if name.contains("steam") {
                    SetupStep::Steam
                } else if name.contains("-vr") {
                    SetupStep::Vr
                } else {
                    SetupStep::Account
                };
                assert_eq!(setup.at, want, "{name}");
                let of = if name.contains("gaming") {
                    2
                } else if name.contains("-vr") {
                    4
                } else {
                    3
                };
                assert_eq!(setup.position().1, of, "{name}");
                assert_eq!(
                    matches!(s.login, LoginView::Code { .. }),
                    name.ends_with("code"),
                    "{name}"
                );
                assert_eq!(setup.signed_in.is_some(), name.ends_with("done"), "{name}");
            }
        }
        assert!(showcase("ready", &AppSettings::default()).is_none());
    }
}
