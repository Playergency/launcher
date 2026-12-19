//! The launcher's own pad navigation on Windows: the pad bridge's reader (`pgl_core::padbridge`, SDL3)
//! instead of gilrs, so the launcher sees every pad the games are served (XInput pads, DualShock 4, DualSense, Switch
//! Pro…) and a pad's node is its SDL path: the split join screen pins exactly what the bridge serves.
//! The bridge's events become the same [`PadInput`]s gilrs's do, so [`PadState`](super::pad::PadState) is unchanged.

use super::PadInfo;
use super::pad::{PadInput, Signal};
use pgl_core::padbridge::{Axis, Ui, bits};

/// A trigger counts as pressed above this (and released below [`TRIGGER_UP`]): gilrs's xinput backend presses
/// `LeftTrigger2` / `RightTrigger2` the same way.
pub const TRIGGER_DOWN: f32 = 0.5;
pub const TRIGGER_UP: f32 = 0.3;

const BUTTONS: [(u16, gilrs::Button); 15] = [
    (bits::A, gilrs::Button::South),
    (bits::B, gilrs::Button::East),
    (bits::X, gilrs::Button::West),
    (bits::Y, gilrs::Button::North),
    (bits::LB, gilrs::Button::LeftTrigger),
    (bits::RB, gilrs::Button::RightTrigger),
    (bits::SELECT, gilrs::Button::Select),
    (bits::START, gilrs::Button::Start),
    (bits::GUIDE, gilrs::Button::Mode),
    (bits::L3, gilrs::Button::LeftThumb),
    (bits::R3, gilrs::Button::RightThumb),
    (bits::UP, gilrs::Button::DPadUp),
    (bits::DOWN, gilrs::Button::DPadDown),
    (bits::LEFT, gilrs::Button::DPadLeft),
    (bits::RIGHT, gilrs::Button::DPadRight),
];

/// Which triggers are held, per pad id (left, right).
#[derive(Debug, Default)]
pub struct Triggers(std::collections::HashMap<u32, [bool; 2]>);

/// One bridge event as the inputs gilrs would have given (a trigger's travel becomes a press or a release, a stick's
/// Y turns to gilrs's up-positive).
pub fn inputs_of(e: &Ui, trig: &mut Triggers) -> Vec<PadInput> {
    let one = |id: u32, event: Signal| PadInput {
        id: id as usize,
        info: None,
        node: None,
        event,
    };
    match e {
        Ui::Connected { id, info } => vec![PadInput {
            id: *id as usize,
            info: Some(PadInfo {
                name: info.name.clone(),
                vendor: Some(info.vendor),
                product: Some(info.product),
            }),
            node: Some(info.path.clone()),
            event: Signal::Connected,
        }],
        Ui::Disconnected { id } => {
            trig.0.remove(id);
            vec![one(*id, Signal::Disconnected)]
        }
        Ui::Button { id, bit, down } => BUTTONS
            .iter()
            .find(|(b, _)| b == bit)
            .map(|(_, g)| {
                one(
                    *id,
                    if *down {
                        Signal::Pressed(*g)
                    } else {
                        Signal::Released(*g)
                    },
                )
            })
            .into_iter()
            .collect(),
        Ui::Axis { id, axis, value } => match axis {
            Axis::LeftX => vec![one(*id, Signal::Axis(gilrs::Axis::LeftStickX, *value))],
            Axis::LeftY => vec![one(*id, Signal::Axis(gilrs::Axis::LeftStickY, -*value))],
            Axis::RightX => vec![one(*id, Signal::Axis(gilrs::Axis::RightStickX, *value))],
            Axis::RightY => vec![one(*id, Signal::Axis(gilrs::Axis::RightStickY, -*value))],
            Axis::LeftTrigger | Axis::RightTrigger => {
                let right = *axis == Axis::RightTrigger;
                let held = &mut trig.0.entry(*id).or_default()[usize::from(right)];
                let button = if right {
                    gilrs::Button::RightTrigger2
                } else {
                    gilrs::Button::LeftTrigger2
                };
                if !*held && *value > TRIGGER_DOWN {
                    *held = true;
                    vec![one(*id, Signal::Pressed(button))]
                } else if *held && *value < TRIGGER_UP {
                    *held = false;
                    vec![one(*id, Signal::Released(button))]
                } else {
                    Vec::new()
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pgl_core::padbridge::DevInfo;

    #[test]
    fn bridge_events_become_gilrs_inputs() {
        let mut t = Triggers::default();
        let info = DevInfo {
            path: "\\\\?\\HID#VID_054C&PID_05C4".into(),
            name: "PS4 Controller".into(),
            vendor: 0x054c,
            product: 0x05c4,
            serial: Some("c0".into()),
            kind: "ps4".into(),
            rumble: true,
            gyro: true,
            abs: String::new(),
        };
        let c = inputs_of(&Ui::Connected { id: 4, info }, &mut t);
        assert_eq!(c[0].id, 4);
        assert_eq!(c[0].node.as_deref(), Some("\\\\?\\HID#VID_054C&PID_05C4"));
        assert_eq!(c[0].info.as_ref().unwrap().vendor, Some(0x054c));
        let b = |bit, down| {
            inputs_of(&Ui::Button { id: 4, bit, down }, &mut Triggers::default())[0].event
        };
        assert_eq!(b(bits::A, true), Signal::Pressed(gilrs::Button::South));
        assert_eq!(b(bits::B, false), Signal::Released(gilrs::Button::East));
        assert_eq!(
            b(bits::LB, true),
            Signal::Pressed(gilrs::Button::LeftTrigger)
        );
        assert_eq!(b(bits::UP, true), Signal::Pressed(gilrs::Button::DPadUp));
        // SDL's Y is down-positive, gilrs's up-positive.
        let up = inputs_of(
            &Ui::Axis {
                id: 4,
                axis: Axis::LeftY,
                value: -1.0,
            },
            &mut t,
        );
        assert_eq!(up[0].event, Signal::Axis(gilrs::Axis::LeftStickY, 1.0));
        // A trigger presses once past half, releases below 0.3, nothing in between.
        let mut tr = |v| {
            inputs_of(
                &Ui::Axis {
                    id: 4,
                    axis: Axis::RightTrigger,
                    value: v,
                },
                &mut t,
            )
            .into_iter()
            .map(|i| i.event)
            .collect::<Vec<_>>()
        };
        assert!(tr(0.4).is_empty());
        assert_eq!(tr(0.6), vec![Signal::Pressed(gilrs::Button::RightTrigger2)]);
        assert!(tr(0.9).is_empty());
        assert!(tr(0.4).is_empty());
        assert_eq!(
            tr(0.1),
            vec![Signal::Released(gilrs::Button::RightTrigger2)]
        );
    }
}
