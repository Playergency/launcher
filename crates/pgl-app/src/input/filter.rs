//! Which pads count. Under Steam every physical pad is mirrored by "Steam Virtual Gamepad"
//! (`28de:11ff`); listening to both doubles every press, so when it is present only virtual
//! pads are used. Steam also lists the physical ids it hides in `SDL_GAMECONTROLLER_IGNORE_DEVICES`.

use super::PadInfo;

/// Vendor and product id of Steam's virtual pad.
pub const STEAM_VIRTUAL: (u16, u16) = (0x28de, 0x11ff);

/// Parses `0x28de/0x1205,0x045e/0x028e`; spaces are tolerated, bad items are skipped.
pub fn parse_ignore_list(s: &str) -> Vec<(u16, u16)> {
    fn hex(part: &str) -> Option<u16> {
        let part = part.trim();
        let digits = part
            .strip_prefix("0x")
            .or_else(|| part.strip_prefix("0X"))
            .unwrap_or(part);
        u16::from_str_radix(digits, 16).ok()
    }
    s.split(',')
        .filter_map(|item| {
            let (v, p) = item.split_once('/')?;
            Some((hex(v)?, hex(p)?))
        })
        .collect()
}

fn id_of(p: &PadInfo) -> Option<(u16, u16)> {
    Some((p.vendor?, p.product?))
}

/// For each pad, whether its input is used: ignored ids are rejected, and while any
/// [`STEAM_VIRTUAL`] pad is present only virtual pads are accepted.
pub fn accepted(pads: &[PadInfo], ignore: &[(u16, u16)]) -> Vec<bool> {
    let ignored = |p: &PadInfo| id_of(p).is_some_and(|id| ignore.contains(&id));
    let virtual_pad = |p: &PadInfo| id_of(p) == Some(STEAM_VIRTUAL);
    let any_virtual = pads.iter().any(|p| !ignored(p) && virtual_pad(p));
    pads.iter()
        .map(|p| !ignored(p) && (!any_virtual || virtual_pad(p)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(name: &str, v: u16, p: u16) -> PadInfo {
        PadInfo {
            name: name.into(),
            vendor: Some(v),
            product: Some(p),
        }
    }

    #[test]
    fn ignore_list_from_env() {
        assert_eq!(
            parse_ignore_list(" 0x28de/0x1205 ,bad,0x045e/0x028e"),
            vec![(0x28de, 0x1205), (0x045e, 0x028e)]
        );
        assert!(parse_ignore_list("").is_empty());
        assert!(parse_ignore_list("0x1/0xzz,0x10000/0x1").is_empty());
    }

    #[test]
    fn steam_virtual_pad_hides_physical() {
        let pads = [
            pad("Xbox", 0x045e, 0x028e),
            pad("Steam Virtual Gamepad", 0x28de, 0x11ff),
        ];
        assert_eq!(accepted(&pads, &[]), vec![false, true]);
        // Order does not matter.
        let rev = [pads[1].clone(), pads[0].clone()];
        assert_eq!(accepted(&rev, &[]), vec![true, false]);
    }

    #[test]
    fn lone_physical_pad_accepted() {
        let pads = [pad("Xbox", 0x045e, 0x028e)];
        assert_eq!(accepted(&pads, &[]), vec![true]);
        assert_eq!(accepted(&pads, &[(0x045e, 0x028e)]), vec![false]);
        let unknown = [PadInfo {
            name: "x".into(),
            vendor: None,
            product: None,
        }];
        assert_eq!(accepted(&unknown, &[(0, 0)]), vec![true]);
    }

    /// The cases shared with the rig's copy of this rule (`pgl_rig::dev::pad_nodes`), which runs the same file.
    const CASES: &str = include_str!("filter-cases.txt");

    #[test]
    fn the_shared_cases_hold() {
        let mut n = 0;
        for line in CASES
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        {
            let parts: Vec<&str> = line.split('|').map(str::trim).collect();
            assert_eq!(parts.len(), 3, "{line}");
            let ignore = if parts[0] == "-" {
                vec![]
            } else {
                parse_ignore_list(parts[0])
            };
            let pads: Vec<PadInfo> = parts[1]
                .split_whitespace()
                .filter(|p| *p != "-")
                .map(|p| match p.split_once(':') {
                    Some((v, d)) => pad(
                        p,
                        u16::from_str_radix(v, 16).unwrap_or_else(|e| panic!("{line}: {e}")),
                        u16::from_str_radix(d, 16).unwrap_or_else(|e| panic!("{line}: {e}")),
                    ),
                    None => PadInfo {
                        name: p.into(),
                        vendor: None,
                        product: None,
                    },
                })
                .collect();
            let want: Vec<bool> = parts[2]
                .split_whitespace()
                .filter(|p| *p != "-")
                .map(|b| b == "1")
                .collect();
            assert_eq!(accepted(&pads, &ignore), want, "{line}");
            n += 1;
        }
        assert!(n >= 10, "{n} cases");
    }

    #[test]
    fn ignored_virtual_pad_does_not_hide_physical() {
        let pads = [
            pad("Xbox", 0x045e, 0x028e),
            pad("Steam Virtual Gamepad", 0x28de, 0x11ff),
        ];
        assert_eq!(accepted(&pads, &[STEAM_VIRTUAL]), vec![true, false]);
    }
}
