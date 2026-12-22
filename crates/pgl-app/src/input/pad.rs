//! The gilrs thread and the pure state machine behind it.

use super::filter;
use super::repeat::{Repeat, Stick, StickEdge};
use super::{Dir, NavInput, PadEvent, PadInfo};
use crate::osk::controls::{self, Action, Control, Hold, OskInput};
use crate::osk::timing::{self as osk_timing, Repeating, StickNav};
use std::time::{Duration, Instant};

/// A button as navigation: South accepts, East goes back, the D-pad moves, Start opens the
/// menu, the bumpers (gilrs: `LeftTrigger` / `RightTrigger`) switch tabs.
pub fn map_button(b: gilrs::Button) -> Option<NavInput> {
    use gilrs::Button;
    Some(match b {
        Button::South => NavInput::Accept,
        Button::East => NavInput::Back,
        Button::DPadUp => NavInput::Move(Dir::Up),
        Button::DPadDown => NavInput::Move(Dir::Down),
        Button::DPadLeft => NavInput::Move(Dir::Left),
        Button::DPadRight => NavInput::Move(Dir::Right),
        Button::Start => NavInput::Menu,
        Button::North => NavInput::Options,
        Button::LeftTrigger => NavInput::PrevTab,
        Button::RightTrigger => NavInput::NextTab,
        _ => return None,
    })
}

/// The part of a gilrs event the state machine uses. (`gilrs::EventType` carries a `Code` that
/// only gilrs can construct, so tests could not build one.)
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Signal {
    Connected,
    Disconnected,
    Pressed(gilrs::Button),
    Released(gilrs::Button),
    Axis(gilrs::Axis, f32),
}

impl Signal {
    pub fn from_gilrs(e: gilrs::EventType) -> Option<Self> {
        use gilrs::EventType;
        Some(match e {
            EventType::Connected => Self::Connected,
            EventType::Disconnected => Self::Disconnected,
            EventType::ButtonPressed(b, _) => Self::Pressed(b),
            EventType::ButtonReleased(b, _) => Self::Released(b),
            EventType::AxisChanged(a, v, _) => Self::Axis(a, v),
            _ => return None,
        })
    }
}

/// What the thread feeds the state machine: one gilrs event. `info` is filled for
/// `Connected` only (reading names for every axis event would allocate for nothing).
#[derive(Debug, Clone)]
pub struct PadInput {
    pub id: usize,
    pub info: Option<PadInfo>,
    /// The pad's device node (`/dev/input/eventN`, gilrs's `devpath`), with `info`: what the split setup's cards
    /// are keyed by ([`PadEvent::NavOf`]).
    pub node: Option<String>,
    pub event: Signal,
}

/// The right stick's throw in steps ([`PadEvent::Look`]): fine enough for a smooth turn, coarse
/// enough that a pad reporting at 250 Hz sends a few events, not a stream.
pub const LOOK_STEPS: f32 = 20.0;
/// Inside this much of its throw the right stick counts as at rest (worn sticks drift).
pub const LOOK_DEAD_ZONE: f32 = 0.2;

/// One axis of the right stick in steps: 0 in the dead zone, then the rest of the throw
/// spread over 1..=20.
pub fn look_step(v: f32) -> i8 {
    if !v.is_finite() {
        return 0;
    }
    let a = v.abs().min(1.0);
    if a < LOOK_DEAD_ZONE {
        return 0;
    }
    // Less a hair, so a throw exactly on a step (0.6: 10) is not pushed past it by rounding.
    let step = ((a - LOOK_DEAD_ZONE) / (1.0 - LOOK_DEAD_ZONE) * LOOK_STEPS - 1e-3).ceil() as i8;
    step.clamp(1, LOOK_STEPS as i8) * if v < 0.0 { -1 } else { 1 }
}

#[derive(Debug)]
struct Known {
    id: usize,
    info: PadInfo,
    node: Option<String>,
    /// The acceptance last reported to the UI.
    reported: Option<bool>,
    stick: Stick,
    axes: (f32, f32),
    /// Hat D-pad as axes: horizontal, vertical.
    hat: [Option<Dir>; 2],
    /// The right stick, in [`look_step`]s, as last reported.
    look: [i8; 2],
    /// The left stick as the on-screen keyboard reads it (fed in both modes, so a push held
    /// when the keyboard opens is known and carried).
    nav: StickNav,
}

/// All the thread's decisions, free of `/dev/input`: which pads count, what they press, what
/// repeats.
#[derive(Debug)]
pub struct PadState {
    ignore: Vec<(u16, u16)>,
    pads: Vec<Known>,
    repeat: Repeat,
    /// Directions held, by pad, so a vanished pad lets go of them.
    holders: Vec<(usize, Dir)>,
    /// The on-screen keyboard is open: the pads speak its controls ([`PadEvent::Osk`]).
    osk: bool,
    /// The keyboard's held control that repeats (the newest), with the pad holding it.
    osk_held: Option<(usize, Control, Repeating<OskInput>)>,
}

impl PadState {
    pub fn new(ignore: Vec<(u16, u16)>) -> Self {
        Self {
            ignore,
            pads: Vec::new(),
            repeat: Repeat::new(Duration::from_millis(400), Duration::from_millis(120)),
            holders: Vec::new(),
            osk: false,
            osk_held: None,
        }
    }

    /// The on-screen keyboard opened or closed. Whatever is held then does nothing more until
    /// it is let go: a held direction does not move the keys on opening, a held B does not go
    /// back from the page after Select.
    pub fn set_osk(&mut self, open: bool) {
        if self.osk == open {
            return;
        }
        self.osk = open;
        self.drop_held();
        for p in &mut self.pads {
            p.nav.carry();
        }
    }

    /// When `tick` next has something to say; `None` while nothing is held.
    pub fn next_deadline(&self) -> Option<Instant> {
        if self.osk {
            let held = self.osk_held.as_ref().map(|(_, _, r)| r.next);
            let sticks = self.pads.iter().filter_map(|p| p.nav.next_deadline());
            return held.into_iter().chain(sticks).min();
        }
        self.repeat.next_deadline()
    }

    /// Repeats a held direction when its time has come. While `paused` nothing repeats.
    pub fn tick(&mut self, now: Instant, paused: bool) -> Vec<PadEvent> {
        if paused {
            self.drop_held();
            return Vec::new();
        }
        if self.osk {
            let mut out = Vec::new();
            if let Some((_, _, r)) = &mut self.osk_held {
                let what = r.what;
                out.extend((0..r.due(now)).map(|_| PadEvent::Osk(what)));
            }
            for p in &mut self.pads {
                if p.reported == Some(true) {
                    Self::stick_steps(&mut p.nav, now, &mut out);
                }
            }
            return out;
        }
        // The newest pad holding the direction is the one it repeats for (each card of the split setup moves
        // only by its own pad, a held D-pad included).
        self.repeat
            .due(now)
            .map(|d| {
                let holder = self.holders.iter().rev().find(|(_, hd)| *hd == d);
                let node = holder.and_then(|(id, _)| self.node(*id));
                nav_of(node, NavInput::Move(d))
            })
            .into_iter()
            .collect()
    }

    fn node(&self, id: usize) -> Option<&String> {
        self.pads.iter().find(|p| p.id == id)?.node.as_ref()
    }

    fn nav_of(&self, id: usize, nav: NavInput) -> PadEvent {
        nav_of(self.node(id), nav)
    }

    /// One gilrs event. While `paused` (the game runs) navigation is dropped and held
    /// directions are released, but hotplug is still tracked so the pad list stays right.
    pub fn handle(&mut self, input: PadInput, now: Instant, paused: bool) -> Vec<PadEvent> {
        use gilrs::Axis;
        if paused {
            self.drop_held();
        }
        let id = input.id;
        let mut out = Vec::new();
        if self.osk && self.handle_osk(&input, now, paused, &mut out) {
            return out;
        }
        match input.event {
            Signal::Connected => {
                let Some(info) = input.info else {
                    return out;
                };
                match self.pads.iter_mut().find(|p| p.id == id) {
                    Some(p) => {
                        p.info = info;
                        let old = std::mem::replace(&mut p.node, input.node);
                        if old != p.node && p.reported == Some(true) {
                            out.extend(old.map(|n| PadEvent::Drives(n, false)));
                            out.extend(p.node.clone().map(|n| PadEvent::Drives(n, true)));
                        }
                    }
                    None => self.pads.push(Known {
                        id,
                        info,
                        node: input.node,
                        reported: None,
                        stick: Stick::default(),
                        axes: (0.0, 0.0),
                        hat: [None, None],
                        look: [0, 0],
                        nav: StickNav::default(),
                    }),
                }
                self.refresh(&mut out);
            }
            Signal::Disconnected => {
                if let Some(i) = self.pads.iter().position(|p| p.id == id) {
                    let gone = self.pads.remove(i);
                    out.push(PadEvent::Disconnected(gone.info));
                    if gone.reported == Some(true) {
                        out.extend(gone.node.map(|n| PadEvent::Drives(n, false)));
                    }
                    self.release_pad(id);
                    self.refresh(&mut out);
                }
            }
            Signal::Pressed(b) => {
                if self.live(id, paused)
                    && let Some(nav) = map_button(b)
                {
                    out.push(self.nav_of(id, nav));
                    if let NavInput::Move(d) = nav {
                        self.hold(id, d, now);
                    }
                }
            }
            Signal::Released(b) => {
                if let Some(NavInput::Move(d)) = map_button(b) {
                    self.let_go(id, d);
                }
            }
            Signal::Axis(axis @ (Axis::LeftStickX | Axis::LeftStickY), v) => {
                let live = self.live(id, paused);
                let Some(p) = self.pads.iter_mut().find(|p| p.id == id) else {
                    return out;
                };
                if axis == Axis::LeftStickX {
                    p.axes.0 = v;
                } else {
                    p.axes.1 = v;
                }
                let (x, y) = p.axes;
                let node = p.node.clone();
                p.nav.set(now, x, y);
                for edge in p.stick.on_axis(x, y) {
                    match edge {
                        StickEdge::Pressed(d) if live => {
                            out.push(nav_of(node.as_ref(), NavInput::Move(d)));
                            self.hold(id, d, now);
                        }
                        StickEdge::Pressed(_) => {}
                        StickEdge::Released(d) => self.let_go(id, d),
                    }
                }
            }
            Signal::Axis(axis @ (Axis::RightStickX | Axis::RightStickY), v) => {
                let live = self.live(id, paused);
                let Some(p) = self.pads.iter_mut().find(|p| p.id == id) else {
                    return out;
                };
                let mut look = p.look;
                look[usize::from(axis == Axis::RightStickY)] = look_step(v);
                if look != p.look {
                    p.look = look;
                    if live {
                        out.push(PadEvent::Look(look));
                    }
                }
            }
            Signal::Axis(axis @ (Axis::DPadX | Axis::DPadY), v) => {
                // Pads whose mapping has no full hat mapping report the D-pad as axes
                // (+1 right / +1 up in gilrs); the default filter that turns them into
                // buttons is off (see `BUILDER_DEFAULT_FILTERS`), so do it here.
                let live = self.live(id, paused);
                let slot = usize::from(axis == Axis::DPadY);
                let new = match (slot, v) {
                    (0, v) if v > 0.5 => Some(Dir::Right),
                    (0, v) if v < -0.5 => Some(Dir::Left),
                    (_, v) if v > 0.5 => Some(Dir::Up),
                    (_, v) if v < -0.5 => Some(Dir::Down),
                    _ => None,
                };
                let Some(p) = self.pads.iter_mut().find(|p| p.id == id) else {
                    return out;
                };
                let old = std::mem::replace(&mut p.hat[slot], new);
                let node = p.node.clone();
                if old != new {
                    if let Some(d) = old {
                        self.let_go(id, d);
                    }
                    if let Some(d) = new
                        && live
                    {
                        out.push(nav_of(node.as_ref(), NavInput::Move(d)));
                        self.hold(id, d, now);
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// Whether input from this pad is used right now.
    fn live(&self, id: usize, paused: bool) -> bool {
        !paused
            && self
                .pads
                .iter()
                .find(|p| p.id == id)
                .is_some_and(|p| p.reported == Some(true))
    }

    /// Recomputes which pads count and reports every pad whose answer changed.
    fn refresh(&mut self, out: &mut Vec<PadEvent>) {
        let infos: Vec<PadInfo> = self.pads.iter().map(|p| p.info.clone()).collect();
        let accepted = filter::accepted(&infos, &self.ignore);
        let mut lost = Vec::new();
        for (p, ok) in self.pads.iter_mut().zip(accepted) {
            if p.reported != Some(ok) {
                if !ok {
                    lost.push(p.id);
                }
                let drove = p.reported.replace(ok) == Some(true);
                out.push(PadEvent::Connected(p.info.clone(), ok));
                if ok || drove {
                    out.extend(p.node.clone().map(|n| PadEvent::Drives(n, ok)));
                }
            }
        }
        for id in lost {
            self.release_pad(id);
        }
    }

    fn hold(&mut self, id: usize, d: Dir, now: Instant) {
        if !self.holders.contains(&(id, d)) {
            self.holders.push((id, d));
        }
        self.repeat.press(d, now);
    }

    fn let_go(&mut self, id: usize, d: Dir) {
        self.holders.retain(|h| *h != (id, d));
        // Another pad may still hold the same direction.
        if !self.holders.iter().any(|(_, hd)| *hd == d) {
            self.repeat.release(d);
        }
    }

    fn release_pad(&mut self, id: usize) {
        let mine: Vec<Dir> = self
            .holders
            .iter()
            .filter(|(pid, _)| *pid == id)
            .map(|(_, d)| *d)
            .collect();
        for d in mine {
            self.let_go(id, d);
        }
        if let Some(p) = self.pads.iter_mut().find(|p| p.id == id) {
            p.stick = Stick::default();
            p.axes = (0.0, 0.0);
            p.hat = [None, None];
            p.look = [0, 0];
            p.nav.reset();
        }
        if self.osk_held.is_some_and(|(pad, _, _)| pad == id) {
            self.osk_held = None;
        }
    }

    fn drop_held(&mut self) {
        self.holders.clear();
        self.repeat.release_all();
        self.osk_held = None;
    }

    /// The stick's keyboard steps due now.
    fn stick_steps(nav: &mut StickNav, now: Instant, out: &mut Vec<PadEvent>) {
        if let Some((d, n)) = nav.take(now) {
            out.extend((0..n).map(|_| PadEvent::Osk(OskInput::Move(d))));
        }
    }

    /// A press of `control` (a button or a D-pad direction) on the keyboard: its action now,
    /// and its repeat held.
    fn osk_press(
        &mut self,
        id: usize,
        control: Control,
        dir: Option<Dir>,
        now: Instant,
    ) -> Vec<PadEvent> {
        let action = controls::action(control);
        let input = match (action, dir) {
            (Action::Move, Some(d)) => OskInput::Move(d),
            (Action::Polish, _) => OskInput::Polish(true),
            (Action::Move | Action::Nothing, _) => return Vec::new(),
            (a, _) => OskInput::Act(a),
        };
        let repeat = match action.hold() {
            Hold::Menu => Some((osk_timing::DPAD_EVERY, osk_timing::DPAD_EVERY)),
            Hold::Key => Some((osk_timing::KEY_FIRST, osk_timing::KEY_EVERY)),
            Hold::Once | Hold::While => None,
        };
        if let Some((first, every)) = repeat {
            self.osk_held = Some((id, control, Repeating::new(input, now, first, every)));
        }
        vec![PadEvent::Osk(input)]
    }

    /// `control` let go on the keyboard (`dir`: which D-pad direction).
    fn osk_release(
        &mut self,
        id: usize,
        control: Control,
        dir: Option<Dir>,
        out: &mut Vec<PadEvent>,
    ) {
        if let Some((pad, c, r)) = &self.osk_held {
            let same_dir = match (dir, r.what) {
                (Some(d), OskInput::Move(m)) => d == m,
                _ => true,
            };
            if *pad == id && *c == control && same_dir {
                self.osk_held = None;
            }
        }
        if controls::action(control) == Action::Polish {
            out.push(PadEvent::Osk(OskInput::Polish(false)));
        }
    }

    /// One event while the keyboard is open. Returns whether it was the keyboard's (buttons,
    /// the D-pad, the left stick); hotplug and the right stick go the usual way.
    fn handle_osk(
        &mut self,
        input: &PadInput,
        now: Instant,
        paused: bool,
        out: &mut Vec<PadEvent>,
    ) -> bool {
        use gilrs::{Axis, Button};
        let id = input.id;
        let live = self.live(id, paused);
        let dpad = |b: Button| match b {
            Button::DPadUp => Some(Dir::Up),
            Button::DPadDown => Some(Dir::Down),
            Button::DPadLeft => Some(Dir::Left),
            Button::DPadRight => Some(Dir::Right),
            _ => None,
        };
        match input.event {
            Signal::Pressed(b) => {
                if live && let Some(c) = Control::of_button(b) {
                    out.extend(self.osk_press(id, c, dpad(b), now));
                }
                true
            }
            Signal::Released(b) => {
                if let Some(c) = Control::of_button(b) {
                    self.osk_release(id, c, dpad(b), out);
                }
                true
            }
            Signal::Axis(axis @ (Axis::LeftStickX | Axis::LeftStickY), v) => {
                let Some(p) = self.pads.iter_mut().find(|p| p.id == id) else {
                    return true;
                };
                if axis == Axis::LeftStickX {
                    p.axes.0 = v;
                } else {
                    p.axes.1 = v;
                }
                let (x, y) = p.axes;
                // The menu's stick follows too, so a push held when the keyboard closes is
                // still held for the menu (no step on closing).
                let _ = p.stick.on_axis(x, y);
                p.nav.set(now, x, y);
                if live {
                    Self::stick_steps(&mut p.nav, now, out);
                } else {
                    let _ = p.nav.take(now);
                }
                true
            }
            Signal::Axis(axis @ (Axis::DPadX | Axis::DPadY), v) => {
                let slot = usize::from(axis == Axis::DPadY);
                let new = match (slot, v) {
                    (0, v) if v > 0.5 => Some(Dir::Right),
                    (0, v) if v < -0.5 => Some(Dir::Left),
                    (_, v) if v > 0.5 => Some(Dir::Up),
                    (_, v) if v < -0.5 => Some(Dir::Down),
                    _ => None,
                };
                let Some(p) = self.pads.iter_mut().find(|p| p.id == id) else {
                    return true;
                };
                let old = std::mem::replace(&mut p.hat[slot], new);
                if old != new {
                    if let Some(d) = old {
                        self.osk_release(id, Control::DPad, Some(d), out);
                    }
                    if let Some(d) = new
                        && live
                    {
                        out.extend(self.osk_press(id, Control::DPad, Some(d), now));
                    }
                }
                true
            }
            _ => false,
        }
    }
}

/// Other systems: no name the game's pad mod would know.
#[cfg(not(any(target_os = "linux", windows)))]
fn node_of(_gilrs: &gilrs::Gilrs, _id: gilrs::GamepadId) -> Option<String> {
    None
}

/// The pad's device node as gilrs opened it (`/dev/input/eventN`).
#[cfg(target_os = "linux")]
fn node_of(gilrs: &gilrs::Gilrs, id: gilrs::GamepadId) -> Option<String> {
    use gilrs::LinuxGamepadExt as _;
    let path = gilrs.gamepad(id).devpath().to_str()?.to_string();
    (!path.is_empty()).then_some(path)
}

#[cfg(not(windows))]
fn info_of(gilrs: &gilrs::Gilrs, id: gilrs::GamepadId) -> PadInfo {
    let pad = gilrs.gamepad(id);
    PadInfo {
        name: pad.name().to_string(),
        vendor: pad.vendor_id(),
        product: pad.product_id(),
    }
}

/// A navigation input of the pad on `node`: [`PadEvent::NavOf`] when its node is known, else [`PadEvent::Nav`].
fn nav_of(node: Option<&String>, nav: NavInput) -> PadEvent {
    match node {
        Some(n) => PadEvent::NavOf(n.clone(), nav),
        None => PadEvent::Nav(nav),
    }
}

/// gilrs settings, in one place so a test can pin them.
///
/// `update_state(true)`: with `false`, gilrs's `axis_dpad_to_button` filter reads
/// `gamepad.state.is_pressed(BTN_DPAD_*)` to decide on a ButtonReleased, which then always
/// reads false, so hat D-pad releases (also the Steam Virtual Gamepad's) never arrive and the
/// direction repeats forever.
///
/// `default_filters(false)`: gilrs restarts the blocking timeout every time its jitter or
/// deadzone filter drops an event, so a noisy held stick could push the repeat tick far past
/// 120 ms. Without the filters `next_event_blocking` returns for every event; the hysteresis in
/// `Stick` replaces the deadzone and `PadState` turns hat axes into directions itself.
pub const BUILDER_UPDATE_STATE: bool = true;
pub const BUILDER_DEFAULT_FILTERS: bool = false;

/// The longest the thread blocks, so it notices a stop request or a closed receiver.
pub const MAX_WAIT: Duration = Duration::from_millis(500);

/// How long to block in gilrs: until the repeat deadline, never longer than [`MAX_WAIT`].
/// Computed from the wall clock on every pass, never a fixed timeout.
pub fn wait_time(next_deadline: Option<Instant>, now: Instant) -> Duration {
    next_deadline.map_or(MAX_WAIT, |d| d.saturating_duration_since(now).min(MAX_WAIT))
}

/// Starts the gilrs thread. It owns its `Gilrs` and blocks on it for at most [`MAX_WAIT`]
/// (less while a direction is held, until the repeat deadline). It ends when `stop` is set or
/// the receiver is gone, so joining it on quit returns within about 600 ms. While `paused` is
/// set (a game is running) it sends no navigation at all, whichever window is active (the launcher is not the pad's while the game runs), and a
/// press made then never acts after the game. While `raw` is set (the diagnostics screen
/// is open) every gilrs event is also sent as it arrived, as [`PadEvent::Raw`]; otherwise a
/// stick at rest would wake the UI for nothing.
pub fn spawn(
    tx: async_channel::Sender<PadEvent>,
    paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    raw: std::sync::Arc<std::sync::atomic::AtomicBool>,
    osk: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("gilrs".into())
        .spawn(move || run(&tx, &paused, &stop, &raw, &osk))
}

/// Which pad ids the launcher's own filter ([`filter::accepted`]) drops, from Steam's `SDL_GAMECONTROLLER_IGNORE_DEVICES`.
///
/// gilrs (Linux) sees every pad with its real ids, so Steam's list of the physical pads it translates is applied
/// here, and its virtual pad (`28de:11ff`) passes. The pad bridge's SDL (Windows, `sdl_filters`) has already applied
/// that list itself, and it reports Steam's virtual pad with the physical pad's ids (Steam's
/// `SteamVirtualGamepadInfo`): the same list applied again here dropped the one pad Steam Input gives, so a DualShock
/// 4 under Steam Input (on by Steam's default for PlayStation pads) moved nothing in the launcher (the W6
/// Big Picture run). So: no list of our own for the bridge's pads.
pub fn ignore_list(steam_env: Option<&str>, sdl_filters: bool) -> Vec<(u16, u16)> {
    match steam_env {
        Some(v) if !sdl_filters => filter::parse_ignore_list(v),
        _ => Vec::new(),
    }
}

/// A gilrs event as the diagnostics screen lists it: `#<pad> <event>`.
pub fn raw_line(pad: usize, event: &impl std::fmt::Debug) -> String {
    format!("#{pad} {event:?}")
}

#[cfg(not(windows))]
fn run(
    tx: &async_channel::Sender<PadEvent>,
    paused: &std::sync::atomic::AtomicBool,
    stop: &std::sync::atomic::AtomicBool,
    raw: &std::sync::atomic::AtomicBool,
    osk: &std::sync::atomic::AtomicBool,
) {
    use std::sync::atomic::Ordering;
    let mut gilrs = match gilrs::GilrsBuilder::new()
        .add_env_mappings(true)
        .set_update_state(BUILDER_UPDATE_STATE)
        .with_default_filters(BUILDER_DEFAULT_FILTERS)
        .build()
    {
        Ok(g) => g,
        Err(e) => {
            let _ = tx.send_blocking(PadEvent::Unavailable(e.to_string()));
            return;
        }
    };
    let steam = std::env::var("SDL_GAMECONTROLLER_IGNORE_DEVICES").ok();
    let mut state = PadState::new(ignore_list(steam.as_deref(), false));
    let send = |events: Vec<PadEvent>| events.into_iter().all(|e| tx.send_blocking(e).is_ok());

    // Pads already plugged in; gilrs may announce them again, which `handle` absorbs.
    let present: Vec<gilrs::GamepadId> = gilrs.gamepads().map(|(id, _)| id).collect();
    for id in present {
        let input = PadInput {
            id: usize::from(id),
            info: Some(info_of(&gilrs, id)),
            node: node_of(&gilrs, id),
            event: Signal::Connected,
        };
        let now = Instant::now();
        if !send(state.handle(input, now, paused.load(Ordering::Relaxed))) {
            return;
        }
    }
    while !stop.load(Ordering::Relaxed) && !tx.is_closed() {
        state.set_osk(osk.load(Ordering::Relaxed));
        let wait = wait_time(state.next_deadline(), Instant::now());
        let event = gilrs.next_event_blocking(Some(wait));
        let now = Instant::now();
        // The keyboard's state as the UI has it now, before the event is read by its controls.
        state.set_osk(osk.load(Ordering::Relaxed));
        let is_paused = paused.load(Ordering::Relaxed);
        if let Some(ev) = &event
            && !is_paused
            && raw.load(Ordering::Relaxed)
            && !send(vec![PadEvent::Raw(raw_line(usize::from(ev.id), &ev.event))])
        {
            return;
        }
        if let Some(ev) = event
            && let Some(event) = Signal::from_gilrs(ev.event)
        {
            let connected = event == Signal::Connected;
            let info = connected.then(|| info_of(&gilrs, ev.id));
            let node = connected.then(|| node_of(&gilrs, ev.id)).flatten();
            let input = PadInput {
                id: usize::from(ev.id),
                info,
                node,
                event,
            };
            if !send(state.handle(input, now, is_paused)) {
                return;
            }
        }
        if !send(state.tick(now, is_paused)) {
            return;
        }
    }
}

/// Windows: the pad bridge's reader (SDL3) instead of gilrs: every pad the games are served, a pad's node
/// its SDL path (`XInput#<slot>` or a HID path), so the join screen pins what the bridge serves ([`super::bridge`]).
/// The same pacing, pause gate, raw lines and keyboard state as gilrs's loop.
#[cfg(windows)]
fn run(
    tx: &async_channel::Sender<PadEvent>,
    paused: &std::sync::atomic::AtomicBool,
    stop: &std::sync::atomic::AtomicBool,
    raw: &std::sync::atomic::AtomicBool,
    osk: &std::sync::atomic::AtomicBool,
) {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::RecvTimeoutError;
    let Some(hub) = pgl_core::padbridge::global() else {
        let why = pgl_core::padbridge::start_error().unwrap_or_else(|| "pad bridge".into());
        let _ = tx.send_blocking(PadEvent::Unavailable(why));
        return;
    };
    let rx = hub.ui();
    let steam = std::env::var("SDL_GAMECONTROLLER_IGNORE_DEVICES").ok();
    let mut state = PadState::new(ignore_list(steam.as_deref(), true));
    let mut triggers = super::bridge::Triggers::default();
    let send = |events: Vec<PadEvent>| events.into_iter().all(|e| tx.send_blocking(e).is_ok());
    while !stop.load(Ordering::Relaxed) && !tx.is_closed() {
        state.set_osk(osk.load(Ordering::Relaxed));
        let wait = wait_time(state.next_deadline(), Instant::now());
        let event = match rx.recv_timeout(wait) {
            Ok(e) => Some(e),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let now = Instant::now();
        state.set_osk(osk.load(Ordering::Relaxed));
        let is_paused = paused.load(Ordering::Relaxed);
        if let Some(ev) = &event {
            let id = match ev {
                pgl_core::padbridge::Ui::Connected { id, .. }
                | pgl_core::padbridge::Ui::Disconnected { id }
                | pgl_core::padbridge::Ui::Button { id, .. }
                | pgl_core::padbridge::Ui::Axis { id, .. } => *id as usize,
            };
            if !is_paused
                && raw.load(Ordering::Relaxed)
                && !send(vec![PadEvent::Raw(raw_line(id, ev))])
            {
                return;
            }
            for input in super::bridge::inputs_of(ev, &mut triggers) {
                if !send(state.handle(input, now, is_paused)) {
                    return;
                }
            }
        }
        if !send(state.tick(now, is_paused)) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gilrs::{Axis, Button};

    fn info(name: &str, v: u16, p: u16) -> PadInfo {
        PadInfo {
            name: name.into(),
            vendor: Some(v),
            product: Some(p),
        }
    }
    fn xbox() -> PadInfo {
        info("Xbox", 0x045e, 0x028e)
    }
    fn virt() -> PadInfo {
        info("Steam Virtual Gamepad", 0x28de, 0x11ff)
    }
    fn connect(s: &mut PadState, id: usize, i: PadInfo, now: Instant) -> Vec<PadEvent> {
        s.handle(
            PadInput {
                id,
                info: Some(i),
                node: None,
                event: Signal::Connected,
            },
            now,
            false,
        )
    }
    fn ev(id: usize, event: Signal) -> PadInput {
        PadInput {
            id,
            info: None,
            node: None,
            event,
        }
    }
    fn press(b: Button) -> Signal {
        Signal::Pressed(b)
    }
    fn release(b: Button) -> Signal {
        Signal::Released(b)
    }
    fn axis(a: Axis, v: f32) -> Signal {
        Signal::Axis(a, v)
    }

    /// Which nodes drive the launcher: the split setup's cards are kept by them.
    #[test]
    fn a_node_that_stops_driving_is_reported() {
        let t = Instant::now();
        let mut s = PadState::new(Vec::new());
        let at = |id: usize, i: PadInfo, node: &str| PadInput {
            id,
            info: Some(i),
            node: Some(node.into()),
            event: Signal::Connected,
        };
        let drives = |n: &str, here| PadEvent::Drives(n.into(), here);
        assert_eq!(
            s.handle(at(0, xbox(), "event7"), t, false),
            [PadEvent::Connected(xbox(), true), drives("event7", true)]
        );
        // Announced again: nothing new.
        assert!(s.handle(at(0, xbox(), "event7"), t, false).is_empty());
        // Steam's virtual pad hides it: its node drives nothing any more.
        assert_eq!(
            s.handle(at(1, virt(), "event9"), t, false),
            [
                PadEvent::Connected(xbox(), false),
                drives("event7", false),
                PadEvent::Connected(virt(), true),
                drives("event9", true),
            ]
        );
        // The hidden pad goes: it drove nothing.
        assert_eq!(
            s.handle(ev(0, Signal::Disconnected), t, false),
            [PadEvent::Disconnected(xbox())]
        );
        // The same pad on another node, then gone (also while a game runs).
        assert_eq!(
            s.handle(at(1, virt(), "event4"), t, false),
            [drives("event9", false), drives("event4", true)]
        );
        assert_eq!(
            s.handle(ev(1, Signal::Disconnected), t, true),
            [PadEvent::Disconnected(virt()), drives("event4", false)]
        );
    }

    /// The right stick reports its throw in steps, only when a step changes, nothing inside
    /// its dead zone, and only for a pad whose input is used.
    #[test]
    fn the_right_stick_reports_steps_of_its_throw() {
        assert_eq!(look_step(0.1), 0);
        assert_eq!(look_step(-0.19), 0);
        assert_eq!(look_step(0.21), 1);
        assert_eq!(look_step(1.0), 20);
        assert_eq!(look_step(-1.5), -20);
        assert_eq!(look_step(-0.6), -10);
        assert_eq!(look_step(f32::NAN), 0);
        let t = Instant::now();
        let mut s = PadState::new(Vec::new());
        connect(&mut s, 0, virt(), t);
        assert_eq!(
            s.handle(ev(0, axis(Axis::RightStickX, 1.0)), t, false),
            vec![PadEvent::Look([20, 0])]
        );
        assert!(
            s.handle(ev(0, axis(Axis::RightStickX, 0.99)), t, false)
                .is_empty(),
            "same step"
        );
        assert_eq!(
            s.handle(ev(0, axis(Axis::RightStickY, -0.6)), t, false),
            vec![PadEvent::Look([20, -10])]
        );
        assert_eq!(
            s.handle(ev(0, axis(Axis::RightStickX, 0.05)), t, false),
            vec![PadEvent::Look([0, -10])]
        );
        // While the game runs nothing is sent; the stick is still tracked.
        assert!(
            s.handle(ev(0, axis(Axis::RightStickY, 0.0)), t, true)
                .is_empty()
        );
        // A pad Steam hides sends nothing.
        connect(&mut s, 1, xbox(), t);
        assert!(
            s.handle(ev(1, axis(Axis::RightStickX, 1.0)), t, false)
                .is_empty()
        );
        // The right stick never moves the focus.
        assert!(
            s.handle(ev(0, axis(Axis::RightStickY, 1.0)), t, false)
                .iter()
                .all(|e| matches!(e, PadEvent::Look(_)))
        );
    }

    #[test]
    fn buttons_map_to_navigation() {
        assert_eq!(map_button(Button::South), Some(NavInput::Accept));
        assert_eq!(map_button(Button::East), Some(NavInput::Back));
        assert_eq!(map_button(Button::DPadUp), Some(NavInput::Move(Dir::Up)));
        assert_eq!(
            map_button(Button::DPadDown),
            Some(NavInput::Move(Dir::Down))
        );
        assert_eq!(
            map_button(Button::DPadLeft),
            Some(NavInput::Move(Dir::Left))
        );
        assert_eq!(
            map_button(Button::DPadRight),
            Some(NavInput::Move(Dir::Right))
        );
        assert_eq!(map_button(Button::Start), Some(NavInput::Menu));
        assert_eq!(map_button(Button::LeftTrigger), Some(NavInput::PrevTab));
        assert_eq!(map_button(Button::RightTrigger), Some(NavInput::NextTab));
        assert_eq!(map_button(Button::North), Some(NavInput::Options));
        assert_eq!(map_button(Button::LeftTrigger2), None);
    }

    #[test]
    fn hotplug_events_reported() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        assert_eq!(
            connect(&mut s, 0, xbox(), t),
            vec![PadEvent::Connected(xbox(), true)]
        );
        // The same pad announced twice (startup scan and gilrs' own event) says nothing new.
        assert!(connect(&mut s, 0, xbox(), t).is_empty());
        assert_eq!(
            s.handle(ev(0, Signal::Disconnected), t, false),
            vec![PadEvent::Disconnected(xbox())]
        );
        assert!(s.handle(ev(0, Signal::Disconnected), t, false).is_empty());
    }

    /// The W6 Big Picture run's DualShock 4: Steam Input's virtual pad, as the bridge's SDL serves it on Windows, has
    /// the physical pad's ids (054c:05c4) and an XInput path, and Steam lists those ids as ignored. SDL already
    /// filtered, so the launcher must take it; filtering again (the gilrs rule) dropped every press.
    #[test]
    fn steam_input_pad_from_the_bridge_navigates() {
        use pgl_core::padbridge::{DevInfo, Ui};
        let steam = Some("0x054c/0x05c4,0x28de/0x1205");
        let connected = Ui::Connected {
            id: 3,
            info: DevInfo {
                path: "XInput#0".into(),
                name: "PS4 Controller".into(),
                vendor: 0x054c,
                product: 0x05c4,
                serial: None,
                kind: "ps4".into(),
                rumble: true,
                gyro: false,
                abs: String::new(),
            },
        };
        let accept = |sdl_filters: bool| {
            let t = Instant::now();
            let mut s = PadState::new(ignore_list(steam, sdl_filters));
            let mut trig = crate::input::bridge::Triggers::default();
            let mut out = Vec::new();
            for e in [
                connected.clone(),
                Ui::Button {
                    id: 3,
                    bit: pgl_core::padbridge::bits::A,
                    down: true,
                },
            ] {
                for input in crate::input::bridge::inputs_of(&e, &mut trig) {
                    out.extend(s.handle(input, t, false));
                }
            }
            out
        };
        let bridge = accept(true);
        assert!(
            bridge.contains(&PadEvent::NavOf("XInput#0".into(), NavInput::Accept)),
            "{bridge:?}"
        );
        // gilrs's rule on the same pad: rejected (what the launcher did before W7).
        let gilrs = accept(false);
        assert!(
            !gilrs
                .iter()
                .any(|e| matches!(e, PadEvent::NavOf(..) | PadEvent::Nav(_))),
            "{gilrs:?}"
        );
        // gilrs keeps Steam's list.
        assert_eq!(
            ignore_list(steam, false),
            vec![(0x054c, 0x05c4), (0x28de, 0x1205)]
        );
        assert!(ignore_list(None, false).is_empty());
    }

    #[test]
    fn accepted_pad_navigates_and_ignored_pad_does_not() {
        let t = Instant::now();
        let mut s = PadState::new(vec![(0x045e, 0x028e)]);
        assert_eq!(
            connect(&mut s, 0, xbox(), t),
            vec![PadEvent::Connected(xbox(), false)]
        );
        assert!(s.handle(ev(0, press(Button::South)), t, false).is_empty());
        connect(&mut s, 1, info("Other", 1, 2), t);
        assert_eq!(
            s.handle(ev(1, press(Button::South)), t, false),
            vec![PadEvent::Nav(NavInput::Accept)]
        );
        assert!(s.handle(ev(1, release(Button::South)), t, false).is_empty());
    }

    #[test]
    fn virtual_pad_arrives_after_physical() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        assert_eq!(
            s.handle(ev(0, press(Button::South)), t, false),
            vec![PadEvent::Nav(NavInput::Accept)]
        );
        // Steam's mirror shows up: the physical pad flips to rejected, the mirror is accepted.
        assert_eq!(
            connect(&mut s, 1, virt(), t),
            vec![
                PadEvent::Connected(xbox(), false),
                PadEvent::Connected(virt(), true)
            ]
        );
        assert!(s.handle(ev(0, press(Button::South)), t, false).is_empty());
        assert_eq!(
            s.handle(ev(1, press(Button::South)), t, false),
            vec![PadEvent::Nav(NavInput::Accept)]
        );
        // When the mirror leaves, the physical pad counts again.
        assert_eq!(
            s.handle(ev(1, Signal::Disconnected), t, false),
            vec![
                PadEvent::Disconnected(virt()),
                PadEvent::Connected(xbox(), true)
            ]
        );
    }

    fn osk(i: OskInput) -> Vec<PadEvent> {
        vec![PadEvent::Osk(i)]
    }

    #[test]
    fn the_keyboard_open_turns_buttons_into_its_controls() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        s.set_osk(true);
        let mut on = |b, pressed: bool| {
            let e = if pressed { press(b) } else { release(b) };
            s.handle(ev(0, e), t, false)
        };
        assert_eq!(on(Button::South, true), osk(OskInput::Act(Action::Press)));
        assert!(on(Button::South, false).is_empty());
        assert_eq!(on(Button::West, true), osk(OskInput::Act(Action::Space)));
        assert_eq!(on(Button::North, true), osk(OskInput::Act(Action::Shift)));
        assert_eq!(
            on(Button::LeftTrigger2, true),
            osk(OskInput::Act(Action::Page))
        );
        assert_eq!(on(Button::RightTrigger2, true), osk(OskInput::Polish(true)));
        assert_eq!(
            on(Button::RightTrigger2, false),
            osk(OskInput::Polish(false))
        );
        assert_eq!(on(Button::Start, true), osk(OskInput::Act(Action::Done)));
        assert_eq!(on(Button::Select, true), osk(OskInput::Act(Action::Hide)));
        assert!(on(Button::LeftThumb, true).is_empty(), "L3 does nothing");
        assert_eq!(on(Button::DPadLeft, true), osk(OskInput::Move(Dir::Left)));
        s.set_osk(false);
        assert_eq!(
            s.handle(ev(0, press(Button::South)), t, false),
            vec![PadEvent::Nav(NavInput::Accept)],
            "closed: menu navigation again"
        );
    }

    #[test]
    fn on_the_keyboard_the_dpad_repeats_every_225_and_b_after_400_then_80() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        s.set_osk(true);
        let down = osk(OskInput::Move(Dir::Down));
        assert_eq!(s.handle(ev(0, press(Button::DPadDown)), t, false), down);
        assert_eq!(s.next_deadline(), Some(t + ms(225)));
        assert!(s.tick(t + ms(224), false).is_empty());
        assert_eq!(s.tick(t + ms(225), false), down);
        assert_eq!(s.tick(t + ms(450), false), down);
        s.handle(ev(0, release(Button::DPadDown)), t + ms(460), false);
        assert!(s.tick(t + ms(2000), false).is_empty());
        let back = osk(OskInput::Act(Action::Backspace));
        let t = t + ms(3000);
        assert_eq!(s.handle(ev(0, press(Button::East)), t, false), back);
        assert!(s.tick(t + ms(399), false).is_empty());
        assert_eq!(s.tick(t + ms(400), false), back);
        assert!(s.tick(t + ms(479), false).is_empty());
        assert_eq!(s.tick(t + ms(480), false), back);
        // A and X never repeat.
        s.handle(ev(0, release(Button::East)), t + ms(500), false);
        s.handle(ev(0, press(Button::South)), t + ms(500), false);
        assert!(s.tick(t + ms(5000), false).is_empty());
    }

    #[test]
    fn on_the_keyboard_the_stick_follows_bedrocks_curve() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        s.set_osk(true);
        let right = osk(OskInput::Move(Dir::Right));
        assert!(
            s.handle(ev(0, Signal::Axis(gilrs::Axis::LeftStickX, 0.45)), t, false)
                .is_empty()
        );
        assert_eq!(
            s.handle(ev(0, Signal::Axis(gilrs::Axis::LeftStickX, 0.55)), t, false),
            right
        );
        assert_eq!(s.next_deadline(), None, "under 0.85 no repeat");
        s.handle(
            ev(0, Signal::Axis(gilrs::Axis::LeftStickX, 0.9)),
            t + ms(100),
            false,
        );
        assert_eq!(s.next_deadline(), Some(t + ms(356)));
        assert_eq!(s.tick(t + ms(356), false), right);
        assert_eq!(s.tick(t + ms(516), false), right);
        assert_eq!(s.tick(t + ms(596), false), right);
    }

    #[test]
    fn what_is_held_when_the_keyboard_opens_or_closes_does_nothing_more() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        // A direction held from the menu into the keyboard.
        s.handle(ev(0, press(Button::DPadRight)), t, false);
        s.handle(ev(0, Signal::Axis(gilrs::Axis::LeftStickY, 1.0)), t, false);
        s.set_osk(true);
        assert!(s.tick(t + ms(1000), false).is_empty());
        assert!(
            s.handle(
                ev(0, Signal::Axis(gilrs::Axis::LeftStickY, 0.95)),
                t + ms(1100),
                false
            )
            .is_empty(),
            "the stick held at the opening is carried"
        );
        assert!(s.tick(t + ms(3000), false).is_empty());
        s.handle(ev(0, release(Button::DPadRight)), t + ms(3000), false);
        s.handle(
            ev(0, Signal::Axis(gilrs::Axis::LeftStickY, 0.0)),
            t + ms(3000),
            false,
        );
        assert_eq!(
            s.handle(
                ev(0, Signal::Axis(gilrs::Axis::LeftStickY, 0.7)),
                t + ms(3100),
                false
            ),
            osk(OskInput::Move(Dir::Up)),
            "let go and pushed again: a step"
        );
        // B held from the keyboard into the menu: no Back on the page.
        let t = t + ms(4000);
        s.handle(ev(0, press(Button::East)), t, false);
        s.set_osk(false);
        assert_eq!(s.next_deadline(), None);
        assert!(s.tick(t + ms(1000), false).is_empty());
        assert!(
            s.handle(ev(0, release(Button::East)), t + ms(1000), false)
                .is_empty()
        );
    }

    #[test]
    fn dpad_repeats_until_released() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        assert_eq!(
            s.handle(ev(0, press(Button::DPadDown)), t, false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Down))]
        );
        assert_eq!(s.next_deadline(), Some(t + ms(400)));
        assert!(s.tick(t + ms(399), false).is_empty());
        assert_eq!(
            s.tick(t + ms(400), false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Down))]
        );
        s.handle(ev(0, release(Button::DPadDown)), t + ms(450), false);
        assert_eq!(s.next_deadline(), None);
        assert!(s.tick(t + ms(2000), false).is_empty());
    }

    #[test]
    fn stick_navigates_and_repeats() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        assert!(
            s.handle(ev(0, axis(Axis::LeftStickY, 0.5)), t, false)
                .is_empty()
        );
        assert_eq!(
            s.handle(ev(0, axis(Axis::LeftStickY, 0.9)), t, false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Up))]
        );
        assert!(s.next_deadline().is_some());
        // Flick to the right: the repeat follows the new direction.
        assert_eq!(
            s.handle(ev(0, axis(Axis::LeftStickX, 0.95)), t, false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Right))]
        );
        // The stick is still pushed up, so letting go of X turns the hold back into Up.
        assert_eq!(
            s.handle(ev(0, axis(Axis::LeftStickX, 0.0)), t, false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Up))]
        );
        assert!(
            s.handle(ev(0, axis(Axis::LeftStickY, 0.0)), t, false)
                .is_empty()
        );
        assert_eq!(s.next_deadline(), None);
    }

    #[test]
    fn disconnect_releases_held_direction() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        s.handle(ev(0, press(Button::DPadRight)), t, false);
        assert!(s.next_deadline().is_some());
        s.handle(ev(0, Signal::Disconnected), t, false);
        assert_eq!(s.next_deadline(), None);
        assert!(s.tick(t + Duration::from_secs(5), false).is_empty());
    }

    #[test]
    fn paused_gate_drops_events() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        s.handle(ev(0, press(Button::DPadLeft)), t, false);
        assert!(s.next_deadline().is_some());
        // Paused: no navigation, and the held direction is released.
        assert!(s.handle(ev(0, press(Button::South)), t, true).is_empty());
        assert_eq!(s.next_deadline(), None);
        assert!(s.handle(ev(0, press(Button::DPadUp)), t, true).is_empty());
        assert_eq!(s.next_deadline(), None);
        assert!(s.tick(t + Duration::from_secs(5), true).is_empty());
        // Hotplug still reported while paused, so the pad list stays right after a game.
        assert_eq!(
            connect_paused(&mut s, 1, virt(), t),
            vec![
                PadEvent::Connected(xbox(), false),
                PadEvent::Connected(virt(), true)
            ]
        );
    }

    /// The Deck logged the stop question opened by the pad 15 times in one game; the pad
    /// is not the launcher's while the game runs. A burst of every kind of input during the game sends nothing;
    /// after it nothing pressed during the game (A, a held direction) acts, and a fresh press does.
    #[test]
    fn a_pad_burst_during_a_game_sends_nothing_and_leaves_nothing_after_it() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, virt(), t);
        let mut sent = Vec::new();
        for i in 0..200u64 {
            let now = t + Duration::from_millis(i * 20);
            for signal in [
                press(Button::South),
                press(Button::DPadLeft),
                release(Button::South),
                axis(Axis::LeftStickX, -1.0),
                axis(Axis::DPadY, 1.0),
                axis(Axis::RightStickX, 1.0),
                release(Button::DPadLeft),
                axis(Axis::LeftStickX, 0.0),
                axis(Axis::DPadY, 0.0),
                press(Button::Start),
                release(Button::Start),
            ] {
                sent.extend(s.handle(ev(0, signal), now, true));
            }
            sent.extend(s.tick(now, true));
        }
        assert_eq!(sent, Vec::<PadEvent>::new());
        // When the game ends A and a direction are still down; they went down during it.
        let end = t + Duration::from_secs(5);
        s.handle(ev(0, press(Button::South)), end, true);
        s.handle(ev(0, press(Button::DPadDown)), end, true);
        assert!(
            s.tick(end + Duration::from_secs(1), false).is_empty(),
            "no repeat"
        );
        assert!(
            s.handle(ev(0, release(Button::South)), end, false)
                .is_empty()
        );
        assert!(
            s.handle(ev(0, release(Button::DPadDown)), end, false)
                .is_empty()
        );
        assert_eq!(
            s.handle(ev(0, press(Button::South)), end, false),
            vec![PadEvent::Nav(NavInput::Accept)]
        );
    }

    fn connect_paused(s: &mut PadState, id: usize, i: PadInfo, now: Instant) -> Vec<PadEvent> {
        s.handle(
            PadInput {
                id,
                info: Some(i),
                node: None,
                event: Signal::Connected,
            },
            now,
            true,
        )
    }

    #[test]
    fn hat_axes_press_and_release() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        assert_eq!(
            s.handle(ev(0, axis(Axis::DPadX, 1.0)), t, false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Right))]
        );
        assert!(s.next_deadline().is_some());
        // Straight from right to left, no centre event in between.
        assert_eq!(
            s.handle(ev(0, axis(Axis::DPadX, -1.0)), t, false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Left))]
        );
        assert!(s.handle(ev(0, axis(Axis::DPadX, 0.0)), t, false).is_empty());
        assert_eq!(s.next_deadline(), None);
        assert_eq!(
            s.handle(ev(0, axis(Axis::DPadY, 1.0)), t, false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Up))]
        );
        assert!(s.handle(ev(0, axis(Axis::DPadY, 1.0)), t, false).is_empty());
        assert!(s.handle(ev(0, axis(Axis::DPadY, 0.0)), t, false).is_empty());
        assert_eq!(s.next_deadline(), None);
        assert_eq!(
            s.handle(ev(0, axis(Axis::DPadY, -1.0)), t, false),
            vec![PadEvent::Nav(NavInput::Move(Dir::Down))]
        );
        // Disconnect lets go of a held hat.
        s.handle(ev(0, Signal::Disconnected), t, false);
        assert_eq!(s.next_deadline(), None);
    }

    #[test]
    fn hat_axes_ignored_when_paused_or_rejected() {
        let t = Instant::now();
        let mut s = PadState::new(vec![]);
        connect(&mut s, 0, xbox(), t);
        assert!(s.handle(ev(0, axis(Axis::DPadX, 1.0)), t, true).is_empty());
        assert_eq!(s.next_deadline(), None);
    }

    #[test]
    fn gilrs_settings_are_pinned() {
        // update_state(false) loses hat D-pad releases; default filters restart the timeout.
        const { assert!(BUILDER_UPDATE_STATE) };
        const { assert!(!BUILDER_DEFAULT_FILTERS) };
    }

    #[test]
    fn wait_is_capped_and_follows_the_deadline() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(wait_time(None, t), MAX_WAIT);
        assert_eq!(wait_time(Some(t + ms(120)), t), ms(120));
        assert_eq!(wait_time(Some(t + ms(120)), t + ms(100)), ms(20));
        assert_eq!(wait_time(Some(t + ms(120)), t + ms(500)), Duration::ZERO);
        assert_eq!(wait_time(Some(t + ms(5000)), t), MAX_WAIT);
        // A held direction keeps its cadence however often events arrive in between.
        let mut r = Repeat::new(ms(400), ms(120));
        r.press(Dir::Up, t);
        assert_eq!(
            r.next_deadline().map(|d| wait_time(Some(d), t + ms(390))),
            Some(ms(10))
        );
    }

    #[test]
    fn loop_stops_when_asked_or_receiver_gone() {
        // Needs a gilrs backend; without udev `run` returns at once, which is also a stop.
        use std::sync::{Arc, atomic::AtomicBool};
        let (tx, rx) = async_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let off = || Arc::new(AtomicBool::new(false));
        let h = spawn(tx, off(), stop.clone(), off(), off()).unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let start = Instant::now();
        assert!(h.join().is_ok());
        assert!(start.elapsed() < Duration::from_millis(1000));
        drop(rx);
        let (tx, rx) = async_channel::unbounded();
        drop(rx);
        let h = spawn(tx, off(), off(), off(), off()).unwrap();
        let start = Instant::now();
        assert!(h.join().is_ok());
        assert!(start.elapsed() < Duration::from_millis(1000));
    }
}
