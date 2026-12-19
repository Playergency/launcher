//! Pads that sleep and wake during a split session (a pad that slept did not
//! come back to its own window). The pure part of the agent's pad watch: which player lost its pad, and which new
//! pad goes back to which player. The agent feeds it what `/sys/class/input` shows every 250 ms and the presses it
//! read from the new pads; it answers with [`Action`]s (unbind a lost player's node, bind a pad for a player), which
//! the agent carries out inside that player's sandbox (`--split-ns-bind`).
//!
//! **What a sleep looks like (measured on the Deck):** when a pad's source device goes, Steam destroys
//! its virtual pad (28de:11ff); when the source comes back, Steam makes a **new** virtual pad – a new input device
//! (`input30` → `input32`), on whatever `eventN` number is free (the same one when nothing else took it, another
//! player's old number when two pads slept). So a pad is told apart by its kernel input device (`inputN`, never
//! reused while the machine runs), never by its node name.
//!
//! **Matching, in order:**
//! 1. The same pad: a non-empty `phys` (the USB port, desktop mode) or `uniq` equal to the lost pad's.
//! 2. The same pad behind Steam: a Steam virtual pad carries no `phys`, but the physical pad behind it goes and comes
//!    with it. When exactly one physical pad went within [`NEAR`] of the player's loss and exactly one came within
//!    [`NEAR`] of the new virtual pad, and both have the same `phys`, it is the same pad.
//! 3. The only new pad, when exactly one player has lost its pad.
//! 4. Otherwise the player with the lowest number among those without a pad gets the first new pad on which a button
//!    is pressed (each of their screens says „naciśnij przycisk na padzie”).
//!
//! A new pad is one that appeared during the session: pads that were there at the start (the Deck's own controls, a
//! pad nobody joined with) are never offered, nor one that appeared while every player had a pad and stayed
//! unclaimed for [`NEAR`]. A session that started on Steam's virtual pads only ever takes Steam virtual pads (the
//! physical node beside them reaches the game as well: binding it too would be input twice); one that started on
//! physical pads takes physical pads only.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// How close in time a physical pad's going (or coming) and its Steam virtual pad's must be to count as one pad;
/// also how long a new pad that appeared while nobody lost one stays on offer.
pub const NEAR: Duration = Duration::from_secs(3);

/// One pad as `/sys/class/input` shows it now (an `eventN` with a joystick sibling).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dev {
    /// `eventN`.
    pub event: String,
    /// The kernel's input device (`inputN`): a new device gets a new one, even on a re-used `eventN`.
    pub input: String,
    pub phys: String,
    pub uniq: String,
    pub steam_virtual: bool,
    /// Its node is in the agent's `/dev/input` (in the rig only the session's own pads are; elsewhere every pad).
    pub reachable: bool,
}

/// Why a pad went back to a player (the agent's log line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    SamePad,
    SamePadBehindSteam,
    OnlyNewPad,
    Pressed,
}

impl Reason {
    pub fn word(self) -> &'static str {
        match self {
            Reason::SamePad => "the same pad",
            Reason::SamePadBehindSteam => "the same pad behind Steam's virtual pad",
            Reason::OnlyNewPad => "the only new pad",
            Reason::Pressed => "a button pressed on it",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// The player's pad is gone: take its node(s) out of the player's sandbox now (a freed `eventN` number goes to
    /// the next device, which a stale bind would then hand to this player).
    Lost { player: u8, dev: Dev },
    /// Bind `dev` into the player's sandbox under the player's own node name.
    Bind {
        player: u8,
        dev: Dev,
        reason: Reason,
    },
}

#[derive(Debug, Clone)]
struct LostPad {
    since: Duration,
    phys: String,
    uniq: String,
    steam_virtual: bool,
    behind: Option<String>,
}

#[derive(Debug, Clone)]
struct Player {
    player: u8,
    bound: Option<Dev>,
    lost: Option<LostPad>,
}

/// The session's pad watch. Players without a pad slot (keyboard and mouse) are not in it.
#[derive(Debug, Clone)]
pub struct Tracker {
    steam: bool,
    players: Vec<Player>,
    /// Input devices never offered: there at the start, bound once, or left unclaimed.
    known: BTreeSet<String>,
    /// When each unknown device was first seen.
    first_seen: BTreeMap<String, Duration>,
    last: Vec<Dev>,
    /// Physical pads (`phys` set, not Steam's) that went, and that came, with the time.
    phys_gone: Vec<(String, Duration)>,
    phys_new: Vec<(String, Duration)>,
}

/// The one distinct `phys` among `events` within [`NEAR`] of `at`, if exactly one.
fn only_near(events: &[(String, Duration)], at: Duration) -> Option<String> {
    let near: BTreeSet<&String> = events
        .iter()
        .filter(|(_, t)| t.abs_diff(at) <= NEAR)
        .map(|(p, _)| p)
        .collect();
    match near.len() {
        1 => near.into_iter().next().cloned(),
        _ => None,
    }
}

fn physical(d: &Dev) -> bool {
    !d.steam_virtual && !d.phys.is_empty()
}

impl Tracker {
    /// `slots`: each pad player and its node's `eventN` at the start; `now`: the snapshot at the start.
    pub fn new(slots: &[(u8, String)], now: &[Dev], at: Duration) -> Tracker {
        let mut players = Vec::new();
        for (player, event) in slots {
            let bound = now.iter().find(|d| &d.event == event).cloned();
            // A pad already gone before the watch began: lost, nothing known about it.
            let lost = bound.is_none().then(|| LostPad {
                since: at,
                phys: String::new(),
                uniq: String::new(),
                steam_virtual: false,
                behind: None,
            });
            players.push(Player {
                player: *player,
                bound,
                lost,
            });
        }
        let steam = players
            .iter()
            .filter_map(|p| p.bound.as_ref())
            .any(|d| d.steam_virtual);
        Tracker {
            steam,
            players,
            known: now.iter().map(|d| d.input.clone()).collect(),
            first_seen: BTreeMap::new(),
            last: now.to_vec(),
            phys_gone: Vec::new(),
            phys_new: Vec::new(),
        }
    }

    /// The players without a pad now, in number order.
    pub fn lost_players(&self) -> Vec<u8> {
        self.players
            .iter()
            .filter(|p| p.lost.is_some())
            .map(|p| p.player)
            .collect()
    }

    /// The pad bound to `player` now.
    pub fn bound(&self, player: u8) -> Option<&Dev> {
        self.players
            .iter()
            .find(|p| p.player == player)
            .and_then(|p| p.bound.as_ref())
    }

    /// A player whose game has exited: never matched again.
    pub fn retire(&mut self, player: u8) {
        self.players.retain(|p| p.player != player);
    }

    /// A [`Action::Bind`] the agent could not carry out: the player has no pad again, and that device is never
    /// offered again (so a failing bind is not retried every tick).
    pub fn unbind(&mut self, player: u8, at: Duration) {
        if let Some(p) = self.players.iter_mut().find(|p| p.player == player)
            && let Some(d) = p.bound.take()
        {
            p.lost = Some(LostPad {
                since: at,
                phys: d.phys,
                uniq: d.uniq,
                steam_virtual: d.steam_virtual,
                behind: None,
            });
        }
    }

    fn acceptable(&self, d: &Dev) -> bool {
        d.reachable && d.steam_virtual == self.steam && !self.known.contains(&d.input)
    }

    /// The new pads the agent should read presses from: only while some player has no pad.
    pub fn watch(&self, now: &[Dev]) -> Vec<Dev> {
        if self.players.iter().all(|p| p.lost.is_none()) {
            return Vec::new();
        }
        now.iter().filter(|d| self.acceptable(d)).cloned().collect()
    }

    /// One look: `now` is what `/sys/class/input` shows, `pressed` the input devices (of [`Tracker::watch`]'s) on
    /// which a button was pressed since the last look.
    pub fn step(&mut self, now: &[Dev], pressed: &BTreeSet<String>, at: Duration) -> Vec<Action> {
        let mut out = Vec::new();
        let here: BTreeSet<&String> = now.iter().map(|d| &d.input).collect();
        let before: BTreeSet<&String> = self.last.iter().map(|d| &d.input).collect();
        for d in self
            .last
            .iter()
            .filter(|d| physical(d) && !here.contains(&d.input))
        {
            self.phys_gone.push((d.phys.clone(), at));
        }
        for d in now
            .iter()
            .filter(|d| physical(d) && !before.contains(&d.input))
        {
            self.phys_new.push((d.phys.clone(), at));
        }
        let keep = NEAR * 4;
        self.phys_gone
            .retain(|(_, t)| at.saturating_sub(*t) <= keep);
        self.phys_new.retain(|(_, t)| at.saturating_sub(*t) <= keep);

        // Lost pads.
        for p in &mut self.players {
            let Some(dev) = p.bound.take_if(|b| !here.contains(&b.input)) else {
                continue;
            };
            p.lost = Some(LostPad {
                since: at,
                phys: dev.phys.clone(),
                uniq: dev.uniq.clone(),
                steam_virtual: dev.steam_virtual,
                behind: None,
            });
            out.push(Action::Lost {
                player: p.player,
                dev,
            });
        }
        // The physical pad behind a lost Steam virtual pad (it may go a moment before or after).
        let claimed: BTreeSet<String> = self
            .players
            .iter()
            .filter_map(|p| p.lost.as_ref().and_then(|l| l.behind.clone()))
            .collect();
        let gone = self.phys_gone.clone();
        let ambiguous_loss = {
            // Two Steam pads lost within NEAR of each other: which physical pad was whose is not known.
            let since: Vec<Duration> = self
                .players
                .iter()
                .filter_map(|p| p.lost.as_ref())
                .filter(|l| l.steam_virtual)
                .map(|l| l.since)
                .collect();
            move |at: Duration| since.iter().filter(|t| t.abs_diff(at) <= NEAR).count() > 1
        };
        for p in &mut self.players {
            if let Some(l) = &mut p.lost
                && l.steam_virtual
                && l.behind.is_none()
                && !ambiguous_loss(l.since)
            {
                l.behind = only_near(&gone, l.since).filter(|ph| !claimed.contains(ph));
            }
        }

        // New pads, in node order.
        for d in now {
            if self.acceptable(d) {
                self.first_seen.entry(d.input.clone()).or_insert(at);
            }
        }
        self.first_seen.retain(|i, _| here.contains(i));
        let nobody_lost = self.players.iter().all(|p| p.lost.is_none());
        if nobody_lost {
            // A pad that came while every player had one, and stayed unclaimed for NEAR: not offered later.
            let stale: Vec<String> = self
                .first_seen
                .iter()
                .filter(|(_, t)| at.saturating_sub(**t) >= NEAR)
                .map(|(i, _)| i.clone())
                .collect();
            for i in stale {
                self.first_seen.remove(&i);
                self.known.insert(i);
            }
        }
        let mut fresh: Vec<Dev> = now.iter().filter(|d| self.acceptable(d)).cloned().collect();
        fresh.sort_by_key(|d| {
            d.event
                .strip_prefix("event")
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(u32::MAX)
        });
        let behind_of = |d: &Dev| -> Option<String> {
            if !d.steam_virtual {
                return None;
            }
            let seen = *self.first_seen.get(&d.input)?;
            only_near(&self.phys_new, seen)
        };
        let fresh_behind: Vec<Option<String>> = fresh.iter().map(behind_of).collect();
        let mut taken = vec![false; fresh.len()];
        let mut binds: Vec<(usize, usize, Reason)> = Vec::new();
        let lost_idx: Vec<usize> = (0..self.players.len())
            .filter(|&i| self.players[i].lost.is_some())
            .collect();
        let mut open: Vec<usize> = Vec::new();
        for &pi in &lost_idx {
            let Some(l) = self.players[pi].lost.as_ref() else {
                continue;
            };
            let same = fresh.iter().enumerate().position(|(fi, f)| {
                !taken[fi]
                    && ((!l.phys.is_empty() && f.phys == l.phys)
                        || (!l.uniq.is_empty() && f.uniq == l.uniq))
            });
            let behind = l.behind.as_ref().and_then(|b| {
                (0..fresh.len()).find(|&fi| !taken[fi] && fresh_behind[fi].as_ref() == Some(b))
            });
            match (same, behind) {
                (Some(fi), _) => {
                    taken[fi] = true;
                    binds.push((pi, fi, Reason::SamePad));
                }
                (None, Some(fi)) => {
                    taken[fi] = true;
                    binds.push((pi, fi, Reason::SamePadBehindSteam));
                }
                (None, None) => open.push(pi),
            }
        }
        let left: Vec<usize> = (0..fresh.len()).filter(|&fi| !taken[fi]).collect();
        if open.len() == 1 && left.len() == 1 {
            binds.push((open[0], left[0], Reason::OnlyNewPad));
            open.clear();
        } else {
            for fi in left {
                if open.is_empty() {
                    break;
                }
                if pressed.contains(&fresh[fi].input) {
                    binds.push((open.remove(0), fi, Reason::Pressed));
                }
            }
        }
        binds.sort_by_key(|(pi, _, _)| self.players[*pi].player);
        for (pi, fi, reason) in binds {
            let dev = fresh[fi].clone();
            self.known.insert(dev.input.clone());
            self.first_seen.remove(&dev.input);
            let p = &mut self.players[pi];
            p.lost = None;
            p.bound = Some(dev.clone());
            out.push(Action::Bind {
                player: p.player,
                dev,
                reason,
            });
        }
        self.last = now.to_vec();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steam(event: u32, input: u32) -> Dev {
        Dev {
            event: format!("event{event}"),
            input: format!("input{input}"),
            phys: String::new(),
            uniq: String::new(),
            steam_virtual: true,
            reachable: true,
        }
    }
    fn phys(event: u32, input: u32, port: &str) -> Dev {
        Dev {
            event: format!("event{event}"),
            input: format!("input{input}"),
            phys: format!("usb-0000:0a:00.3-{port}/input0"),
            uniq: String::new(),
            steam_virtual: false,
            reachable: true,
        }
    }
    fn s(secs: f64) -> Duration {
        Duration::from_secs_f64(secs)
    }
    fn none() -> BTreeSet<String> {
        BTreeSet::new()
    }
    fn pressed(input: u32) -> BTreeSet<String> {
        [format!("input{input}")].into_iter().collect()
    }
    fn binds(a: &[Action]) -> Vec<(u8, String, Reason)> {
        a.iter()
            .filter_map(|a| match a {
                Action::Bind {
                    player,
                    dev,
                    reason,
                } => Some((*player, dev.event.clone(), *reason)),
                Action::Lost { .. } => None,
            })
            .collect()
    }
    fn lost(a: &[Action]) -> Vec<u8> {
        a.iter()
            .filter_map(|a| match a {
                Action::Lost { player, .. } => Some(*player),
                Action::Bind { .. } => None,
            })
            .collect()
    }

    /// The TV PC: two physical Flydigi (identical but for the port) and Steam's virtual pads for them.
    fn tv() -> (Vec<Dev>, Tracker) {
        let start = vec![
            phys(17, 40, "2.3"),
            phys(19, 42, "3.3"),
            steam(23, 50),
            steam(24, 51),
        ];
        let t = Tracker::new(
            &[(1, "event23".into()), (2, "event24".into())],
            &start,
            s(0.0),
        );
        (start, t)
    }

    #[test]
    fn a_steady_session_does_nothing() {
        let (start, mut t) = tv();
        assert!(t.step(&start, &none(), s(0.25)).is_empty());
        assert!(t.lost_players().is_empty());
        assert!(t.watch(&start).is_empty());
    }

    #[test]
    fn a_node_number_reused_by_a_new_device_is_a_lost_pad() {
        // Steam destroyed player 2's virtual pad and made a new one on the same event24 between two looks.
        let (_, mut t) = tv();
        let now = vec![
            phys(17, 40, "2.3"),
            phys(19, 42, "3.3"),
            steam(23, 50),
            steam(24, 55),
        ];
        let a = t.step(&now, &none(), s(0.25));
        assert_eq!(lost(&a), vec![2]);
        // ... and, being the only new pad with one player lost, it goes straight back.
        assert_eq!(binds(&a), vec![(2, "event24".into(), Reason::OnlyNewPad)]);
    }

    #[test]
    fn one_sleeping_pad_comes_back_to_its_player_on_a_new_node() {
        let (_, mut t) = tv();
        // Player 2's pad sleeps: Steam's virtual pad goes (the dongle's node stays).
        let asleep = vec![phys(17, 40, "2.3"), phys(19, 42, "3.3"), steam(23, 50)];
        assert_eq!(lost(&t.step(&asleep, &none(), s(1.0))), vec![2]);
        assert_eq!(t.lost_players(), vec![2]);
        assert!(t.step(&asleep, &none(), s(20.0)).is_empty());
        // It wakes: a new virtual pad on event25.
        let awake = vec![
            phys(17, 40, "2.3"),
            phys(19, 42, "3.3"),
            steam(23, 50),
            steam(25, 60),
        ];
        let a = t.step(&awake, &none(), s(30.0));
        assert_eq!(binds(&a), vec![(2, "event25".into(), Reason::OnlyNewPad)]);
        assert!(t.lost_players().is_empty());
        assert_eq!(t.bound(1).map(|d| d.event.as_str()), Some("event23"));
    }

    #[test]
    fn two_sleeping_pads_wait_for_a_press_and_the_lowest_player_is_offered_first() {
        let (_, mut t) = tv();
        let asleep = vec![phys(17, 40, "2.3"), phys(19, 42, "3.3")];
        assert_eq!(lost(&t.step(&asleep, &none(), s(1.0))), vec![1, 2]);
        // One wakes; with two players lost it is not given away unpressed.
        let one = vec![phys(17, 40, "2.3"), phys(19, 42, "3.3"), steam(23, 61)];
        assert!(binds(&t.step(&one, &none(), s(30.0))).is_empty());
        assert_eq!(t.watch(&one), vec![steam(23, 61)]);
        let a = t.step(&one, &pressed(61), s(30.25));
        assert_eq!(binds(&a), vec![(1, "event23".into(), Reason::Pressed)]);
        // The other wakes: the only new pad for the only lost player.
        let both = vec![
            phys(17, 40, "2.3"),
            phys(19, 42, "3.3"),
            steam(23, 61),
            steam(24, 62),
        ];
        assert_eq!(
            binds(&t.step(&both, &none(), s(40.0))),
            vec![(2, "event24".into(), Reason::OnlyNewPad)]
        );
    }

    #[test]
    fn a_re_enumerated_physical_pad_carries_its_player_through_steam() {
        // Both pads sleep at once and their dongles re-enumerate: which virtual pad is whose is known only from
        // the physical pad that comes back with it.
        let (_, mut t) = tv();
        let a = t.step(&[phys(17, 40, "2.3"), steam(23, 50)], &none(), s(10.0));
        assert_eq!(lost(&a), vec![2]);
        let a = t.step(&[], &none(), s(40.0));
        assert_eq!(lost(&a), vec![1]);
        // Player 2's pad (port 3.3) wakes first and takes event17 and Steam's event18.
        let a = t.step(&[phys(17, 70, "3.3")], &none(), s(60.0));
        assert!(binds(&a).is_empty());
        let now = vec![phys(17, 70, "3.3"), steam(18, 71)];
        let a = t.step(&now, &none(), s(60.5));
        assert_eq!(
            binds(&a),
            vec![(2, "event18".into(), Reason::SamePadBehindSteam)]
        );
        // Player 1's (port 2.3) next.
        let now = vec![
            phys(17, 70, "3.3"),
            steam(18, 71),
            phys(19, 72, "2.3"),
            steam(20, 73),
        ];
        let a = t.step(&now, &none(), s(70.0));
        assert_eq!(
            binds(&a),
            vec![(1, "event20".into(), Reason::SamePadBehindSteam)]
        );
    }

    #[test]
    fn pads_lost_together_behind_steam_are_not_guessed_from_the_ports() {
        let (_, mut t) = tv();
        assert_eq!(lost(&t.step(&[], &none(), s(10.0))), vec![1, 2]);
        let now = vec![phys(17, 70, "3.3"), steam(18, 71)];
        assert!(binds(&t.step(&now, &none(), s(30.0))).is_empty());
        assert_eq!(
            binds(&t.step(&now, &pressed(71), s(30.25))),
            vec![(1, "event18".into(), Reason::Pressed)]
        );
    }

    #[test]
    fn desktop_mode_matches_by_port_at_once() {
        let start = vec![phys(17, 40, "2.3"), phys(19, 42, "3.3")];
        let mut t = Tracker::new(
            &[(1, "event17".into()), (2, "event19".into())],
            &start,
            s(0.0),
        );
        assert_eq!(lost(&t.step(&[], &none(), s(1.0))), vec![1, 2]);
        // Player 2's pad back first, on player 1's old number: still player 2's.
        let a = t.step(&[phys(17, 80, "3.3")], &none(), s(5.0));
        assert_eq!(binds(&a), vec![(2, "event17".into(), Reason::SamePad)]);
        let a = t.step(&[phys(17, 80, "3.3"), phys(18, 81, "2.3")], &none(), s(6.0));
        assert_eq!(binds(&a), vec![(1, "event18".into(), Reason::SamePad)]);
    }

    #[test]
    fn a_steam_session_never_takes_the_physical_node() {
        let (_, mut t) = tv();
        let a = t.step(&[phys(17, 40, "2.3"), steam(23, 50)], &none(), s(1.0));
        assert_eq!(lost(&a), vec![2]);
        // Player 2's dongle comes back without its Steam pad yet: nothing to bind.
        let now = vec![phys(17, 40, "2.3"), steam(23, 50), phys(19, 90, "3.3")];
        assert!(binds(&t.step(&now, &pressed(90), s(2.0))).is_empty());
        assert!(t.watch(&now).is_empty());
    }

    #[test]
    fn pads_there_at_the_start_or_unreachable_are_never_offered() {
        // The Deck's own controls (a Steam pad nobody joined with) stay put; another rig lane's pad is visible in
        // sysfs but not in the agent's /dev/input.
        let start = vec![steam(10, 26), steam(18, 30), steam(19, 31)];
        let mut t = Tracker::new(
            &[(1, "event18".into()), (2, "event19".into())],
            &start,
            s(0.0),
        );
        let mut other = steam(30, 99);
        other.reachable = false;
        let now = vec![steam(10, 26), steam(18, 30), other];
        let a = t.step(&now, &pressed(26), s(1.0));
        assert_eq!(lost(&a), vec![2]);
        assert!(binds(&a).is_empty());
        assert!(t.watch(&now).is_empty());
    }

    #[test]
    fn a_pad_that_came_while_nobody_lost_one_is_offered_only_for_a_moment() {
        let (start, mut t) = tv();
        let mut now = start.clone();
        now.push(steam(25, 60));
        assert!(t.step(&now, &none(), s(1.0)).is_empty());
        assert!(t.step(&now, &none(), s(1.0) + NEAR).is_empty());
        // Player 2's pad goes later: the guest's idle pad is not handed over.
        now.retain(|d| d.event != "event24");
        let a = t.step(&now, &none(), s(30.0));
        assert_eq!(lost(&a), vec![2]);
        assert!(binds(&a).is_empty());
    }

    #[test]
    fn a_failed_bind_leaves_the_player_lost_and_the_pad_not_retried() {
        let (_, mut t) = tv();
        let now = vec![phys(17, 40, "2.3"), phys(19, 42, "3.3"), steam(23, 50)];
        t.step(&now, &none(), s(1.0));
        let now = vec![
            phys(17, 40, "2.3"),
            phys(19, 42, "3.3"),
            steam(23, 50),
            steam(25, 60),
        ];
        assert_eq!(binds(&t.step(&now, &none(), s(2.0))).len(), 1);
        t.unbind(2, s(2.1));
        assert_eq!(t.lost_players(), vec![2]);
        assert!(t.step(&now, &none(), s(3.0)).is_empty());
    }

    #[test]
    fn a_retired_player_is_never_matched() {
        let (_, mut t) = tv();
        t.retire(2);
        let now = vec![phys(17, 40, "2.3"), phys(19, 42, "3.3"), steam(23, 50)];
        assert!(t.step(&now, &none(), s(1.0)).is_empty());
    }

    #[test]
    fn a_pad_gone_before_the_watch_began_is_lost_from_the_start() {
        let start = vec![steam(23, 50)];
        let mut t = Tracker::new(
            &[(1, "event23".into()), (2, "event24".into())],
            &start,
            s(0.0),
        );
        assert_eq!(t.lost_players(), vec![2]);
        let a = t.step(&[steam(23, 50), steam(24, 77)], &none(), s(1.0));
        assert_eq!(binds(&a), vec![(2, "event24".into(), Reason::OnlyNewPad)]);
    }
}
