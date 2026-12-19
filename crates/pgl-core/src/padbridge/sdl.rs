//! The bridge's reader on Windows: SDL3 (the `sdl3` crate, built from source and linked statically), on its own
//! thread for the process's whole life (the crate lets one thread own SDL). Background events are on, so pads are read
//! whatever window has the focus (measured on the Windows test machine with two virtual Xbox 360 pads and two DualShock:
//! paths `XInput#0/#1` as the games' SDL names them, DS4 HID paths with distinct serials, gyro at 250 Hz, rumble OK).

use super::{Axis, Cmd, DevInfo, Feed, State, Ui, bits};
use sdl3::event::Event;
use sdl3::gamepad::{Axis as SAxis, Button, Gamepad};
use sdl3::sensor::SensorType;
use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// The longest the thread sleeps between looks at its command queue (an event wakes it at once).
const WAIT: Duration = Duration::from_millis(4);

const BUTTONS: [(Button, u16); 15] = [
    (Button::South, bits::A),
    (Button::East, bits::B),
    (Button::West, bits::X),
    (Button::North, bits::Y),
    (Button::LeftShoulder, bits::LB),
    (Button::RightShoulder, bits::RB),
    (Button::Back, bits::SELECT),
    (Button::Start, bits::START),
    (Button::Guide, bits::GUIDE),
    (Button::LeftStick, bits::L3),
    (Button::RightStick, bits::R3),
    (Button::DPadUp, bits::UP),
    (Button::DPadDown, bits::DOWN),
    (Button::DPadLeft, bits::LEFT),
    (Button::DPadRight, bits::RIGHT),
];

struct Open {
    pad: Gamepad,
    path: String,
    last: Option<State>,
    gyro_readers: u32,
}

pub fn spawn(feed: Feed, cmds: Receiver<Cmd>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("pad-bridge-sdl".into())
        .spawn(move || run(&feed, &cmds))
        .map(|_| ())
}

fn bit_of(b: Button) -> Option<u16> {
    BUTTONS.iter().find(|(x, _)| *x == b).map(|(_, bit)| *bit)
}

fn axis_of(a: SAxis) -> Axis {
    match a {
        SAxis::LeftX => Axis::LeftX,
        SAxis::LeftY => Axis::LeftY,
        SAxis::RightX => Axis::RightX,
        SAxis::RightY => Axis::RightY,
        SAxis::TriggerLeft => Axis::LeftTrigger,
        SAxis::TriggerRight => Axis::RightTrigger,
    }
}

fn state_of(g: &Gamepad) -> State {
    let mut buttons = 0;
    for (b, bit) in BUTTONS {
        if g.button(b) {
            buttons |= bit;
        }
    }
    State {
        lx: g.axis(SAxis::LeftX),
        ly: g.axis(SAxis::LeftY),
        rx: g.axis(SAxis::RightX),
        ry: g.axis(SAxis::RightY),
        lt: g.axis(SAxis::TriggerLeft),
        rt: g.axis(SAxis::TriggerRight),
        buttons,
    }
}

fn kind_of(g: &Gamepad) -> String {
    format!("{:?}", g.r#type()).to_lowercase()
}

fn run(feed: &Feed, cmds: &Receiver<Cmd>) {
    // Pads keep reporting while another window has the focus (every game of a split, the launcher behind a game).
    sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    // Steam Input: one source per pad comes from SDL itself, so nothing here may clear or set these. A game
    // Steam starts (our shortcut starts the launcher, which hosts this reader) gets `SDL_GAMECONTROLLER_IGNORE_DEVICES`
    // (the physical pads Steam translates) and `SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD=1`; SDL 3.4's
    // `SDL_ShouldIgnoreGamepad` keeps a Steam virtual pad (raw 28de:11ff) only with the second and drops the listed
    // physical pads, so a player is never read twice. Outside Steam a virtual pad (Steam's desktop layout) is dropped
    // and the physical one read. The virtual pad then reports the physical pad's VID/PID and name (Steam's
    // `SteamVirtualGamepadInfo` file), so it cannot be told by its ids here. The ignore variable reaching this SDL is
    // proven on the Windows test machine (rig/windows/ignoretest.py); a run started by a signed-in Steam waits for the user.
    let Ok(sdl) = sdl3::init() else { return };
    let Ok(gp) = sdl.gamepad() else { return };
    let Ok(mut pump) = sdl.event_pump() else {
        return;
    };
    let mut open: HashMap<u32, Open> = HashMap::new();
    loop {
        let mut events = Vec::new();
        if let Some(e) = pump.wait_event_timeout(WAIT) {
            events.push(e);
            events.extend(pump.poll_iter());
        }
        for e in events {
            match e {
                Event::GamepadAdded { which, .. } => {
                    let id = u32::from(which);
                    if open.contains_key(&id) {
                        continue;
                    }
                    let Ok(pad) = gp.open(which) else { continue };
                    let Some(path) = pad.path() else { continue };
                    // `has_sensor` is `unsafe` in the crate: a gyro is known by switching it on (and off again until a game asks).
                    let gyro = pad.sensor_set_enabled(SensorType::Gyroscope, true).is_ok();
                    if gyro {
                        let _ = pad.sensor_set_enabled(SensorType::Gyroscope, false);
                    }
                    let info = DevInfo {
                        path: path.clone(),
                        name: pad.name().unwrap_or_else(|| "?".into()),
                        vendor: pad.vendor_id().unwrap_or(0),
                        product: pad.product_id().unwrap_or(0),
                        serial: pad.serial_number().filter(|s| !s.is_empty()),
                        kind: kind_of(&pad),
                        rumble: true,
                        gyro,
                        abs: String::new(),
                    };
                    open.insert(
                        id,
                        Open {
                            pad,
                            path,
                            last: None,
                            gyro_readers: 0,
                        },
                    );
                    feed.added(id, info);
                }
                Event::GamepadRemoved { which, .. } => {
                    let id = u32::from(which);
                    open.remove(&id);
                    feed.removed(id);
                }
                Event::GamepadButtonDown { which, button, .. }
                | Event::GamepadButtonUp { which, button, .. } => {
                    let down = matches!(e, Event::GamepadButtonDown { .. });
                    if let Some(bit) = bit_of(button) {
                        feed.ui(Ui::Button {
                            id: u32::from(which),
                            bit,
                            down,
                        });
                    }
                }
                Event::GamepadAxisMotion {
                    which, axis, value, ..
                } => {
                    let a = axis_of(axis);
                    let v = if matches!(a, Axis::LeftTrigger | Axis::RightTrigger) {
                        f32::from(value.max(0)) / 32767.0
                    } else {
                        (f32::from(value) / 32767.0).max(-1.0)
                    };
                    feed.ui(Ui::Axis {
                        id: u32::from(which),
                        axis: a,
                        value: v,
                    });
                }
                Event::GamepadSensorUpdated {
                    which,
                    sensor: SensorType::Gyroscope,
                    data,
                    ..
                } => {
                    if let Some(o) = open.get(&u32::from(which)) {
                        let deg = data.map(f32::to_degrees);
                        feed.gyro(&o.path, deg);
                    }
                }
                _ => {}
            }
        }
        for o in open.values_mut() {
            let s = state_of(&o.pad);
            if o.last != Some(s) {
                o.last = Some(s);
                feed.state(&o.path, s);
            }
        }
        while let Ok(c) = cmds.try_recv() {
            match c {
                Cmd::Rumble {
                    path,
                    low,
                    high,
                    ms,
                } => {
                    if let Some(o) = open.values_mut().find(|o| o.path == path) {
                        let _ = o.pad.set_rumble(low, high, ms);
                    }
                }
                Cmd::Gyro { path, on } => {
                    if let Some(o) = open.values_mut().find(|o| o.path == path) {
                        let before = o.gyro_readers;
                        o.gyro_readers = if on {
                            before + 1
                        } else {
                            before.saturating_sub(1)
                        };
                        if (before == 0) != (o.gyro_readers == 0) {
                            let _ = o
                                .pad
                                .sensor_set_enabled(SensorType::Gyroscope, o.gyro_readers > 0);
                        }
                    }
                }
            }
        }
    }
}
