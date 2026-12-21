//! Which version of its pack a game is offered („Aktualizuj paczkę”, the mark on its card), for every source
//! (Modrinth, CurseForge, ATLauncher).
//!
//! - **Releases only, the game's own loader only** (the caller says which listed versions are those).
//! - **Never back:** a version for an older Minecraft than the game's is never offered ([`pgl_core::packmove::newer`]:
//!   dotted release numbers only, so a game on a snapshot is offered its own Minecraft's versions alone).
//! - **The game's own Minecraft:** only a version published after the installed one.
//! - **A newer Minecraft:** the pack's newest release there, whenever it was published (a pack that still patches
//!   its older line after the newer one came out offers the newer line too).
//! - **The offer is the newest overall:** the highest Minecraft, then the latest date. When that moves the game to a
//!   newer Minecraft and its own Minecraft has an update too, that one is kept beside it ([`Offer::stay`]): the
//!   question lets the player take it and stay.

use pgl_core::packmove::newer;

/// One listed version of the pack, as its source says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Candidate {
    pub id: String,
    /// The Minecraft versions it lists.
    pub minecraft: Vec<String>,
    /// When it was published: any text that sorts by time (an ISO date, zero-padded seconds).
    pub date: String,
    pub release: bool,
    /// It is for the game's loader.
    pub loader: bool,
}

/// What a game is offered: indexes into the list given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub best: usize,
    /// The newer Minecraft `best` moves the game to (`None`: it stays on its own).
    pub moves: Option<String>,
    /// With a move: the update on the game's own Minecraft, when there is one.
    pub stay: Option<usize>,
}

/// The offer for a game on Minecraft `game` that has version `have` of the pack.
pub fn pick(have: &str, game: &str, list: &[Candidate]) -> Option<Offer> {
    let have_date = (list.iter().find(|c| c.id == have)).map(|c| c.date.as_str());
    let usable =
        || (list.iter().enumerate()).filter(|(_, c)| c.release && c.loader && c.id != have);
    // On the game's own Minecraft: the newest published after the installed one (the first on a tie: the lists
    // come newest first).
    let stay = usable()
        .filter(|(_, c)| c.minecraft.iter().any(|m| m == game))
        .filter(|(_, c)| have_date.is_none_or(|d| c.date.as_str() > d))
        .fold(None::<(usize, &Candidate)>, |best, (i, c)| match best {
            Some((_, b)) if b.date >= c.date => best,
            _ => Some((i, c)),
        })
        .map(|(i, _)| i);
    // On a newer Minecraft: the highest one a version lists, then the latest date.
    let moved = usable()
        .filter(|(_, c)| !c.minecraft.iter().any(|m| m == game))
        .filter_map(|(i, c)| {
            let to = (c.minecraft.iter()).filter(|m| newer(m, game)).fold(
                None::<&String>,
                |top, m| match top {
                    Some(t) if !newer(m, t) => top,
                    _ => Some(m),
                },
            )?;
            Some((i, to, c))
        })
        .fold(
            None::<(usize, &String, &Candidate)>,
            |best, (i, to, c)| match best {
                Some((_, b_to, b)) if newer(b_to, to) || (b_to == to && b.date >= c.date) => best,
                _ => Some((i, to, c)),
            },
        );
    match (moved, stay) {
        (Some((best, to, _)), stay) => Some(Offer {
            best,
            moves: Some(to.clone()),
            stay,
        }),
        (None, Some(best)) => Some(Offer {
            best,
            moves: None,
            stay: None,
        }),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (id, Minecraft versions, date, release, the game's loader), newest first as the sources list them.
    fn list(rows: &[(&str, &[&str], &str, bool, bool)]) -> Vec<Candidate> {
        (rows.iter())
            .map(|(id, mc, date, release, loader)| Candidate {
                id: (*id).into(),
                minecraft: mc.iter().map(|m| (*m).to_string()).collect(),
                date: (*date).into(),
                release: *release,
                loader: *loader,
            })
            .collect()
    }

    fn offered(
        have: &str,
        game: &str,
        l: &[Candidate],
    ) -> Option<(String, Option<String>, Option<String>)> {
        pick(have, game, l).map(|o| {
            (
                l[o.best].id.clone(),
                o.moves,
                o.stay.map(|i| l[i].id.clone()),
            )
        })
    }

    #[test]
    fn the_same_minecraft_offers_only_what_came_after_the_installed_one() {
        let l = list(&[
            ("c", &["26.3"], "2026-12-05", true, true),
            ("b", &["26.3"], "2026-12-03", true, true),
            ("a", &["26.3"], "2026-12-01", true, true),
        ]);
        assert_eq!(offered("a", "26.3", &l), Some(("c".into(), None, None)));
        assert_eq!(offered("b", "26.3", &l), Some(("c".into(), None, None)));
        assert_eq!(offered("c", "26.3", &l), None);
        // The installed one is no longer listed: the newest is offered.
        assert_eq!(offered("gone", "26.3", &l), Some(("c".into(), None, None)));
        assert_eq!(pick("a", "26.3", &[]), None);
    }

    #[test]
    fn a_newer_minecraft_is_offered_and_wins_with_the_same_one_kept_beside_it() {
        let l = list(&[
            ("n2", &["26.4"], "2026-12-10", true, true),
            ("s2", &["26.3"], "2026-12-08", true, true),
            ("n1", &["26.4"], "2026-12-06", true, true),
            ("s1", &["26.3"], "2026-12-01", true, true),
        ]);
        assert_eq!(
            offered("s1", "26.3", &l),
            Some(("n2".into(), Some("26.4".into()), Some("s2".into())))
        );
        // Nothing newer on its own Minecraft: the move alone.
        assert_eq!(
            offered("s2", "26.3", &l),
            Some(("n2".into(), Some("26.4".into()), None))
        );
        // On the newest Minecraft already: its own updates only.
        assert_eq!(offered("n1", "26.4", &l), Some(("n2".into(), None, None)));
        assert_eq!(offered("n2", "26.4", &l), None);
    }

    #[test]
    fn the_newer_line_is_offered_even_when_the_older_one_was_patched_after_it() {
        let l = list(&[
            ("s2", &["1.20.1"], "2026-12-08", true, true),
            ("n1", &["1.21.1"], "2026-11-06", true, true),
            ("s1", &["1.20.1"], "2026-10-01", true, true),
        ]);
        assert_eq!(
            offered("s2", "1.20.1", &l),
            Some(("n1".into(), Some("1.21.1".into()), None))
        );
        assert_eq!(
            offered("s1", "1.20.1", &l),
            Some(("n1".into(), Some("1.21.1".into()), Some("s2".into())))
        );
    }

    #[test]
    fn the_highest_minecraft_wins_then_the_latest_date() {
        let l = list(&[
            ("mid-late", &["26.4"], "2026-12-20", true, true),
            ("top-old", &["26.4.1"], "2026-12-10", true, true),
            ("top-new", &["26.4.1", "26.4"], "2026-12-15", true, true),
            ("s1", &["26.3"], "2026-12-01", true, true),
        ]);
        assert_eq!(
            offered("s1", "26.3", &l),
            Some(("top-new".into(), Some("26.4.1".into()), None))
        );
        // A version that lists the game's Minecraft among others is an update of that one, not a move.
        let l = list(&[
            ("both", &["26.3", "26.4"], "2026-12-15", true, true),
            ("s1", &["26.3"], "2026-12-01", true, true),
        ]);
        assert_eq!(offered("s1", "26.3", &l), Some(("both".into(), None, None)));
        // 1.9 is older than 1.10, compared by numbers.
        let l = list(&[
            ("ten", &["1.10"], "2026-12-15", true, true),
            ("nine", &["1.9"], "2026-12-01", true, true),
        ]);
        assert_eq!(
            offered("nine", "1.9", &l),
            Some(("ten".into(), Some("1.10".into()), None))
        );
        assert_eq!(offered("ten", "1.10", &l), None);
    }

    #[test]
    fn never_a_downgrade() {
        let l = list(&[
            ("old-line", &["26.3"], "2026-12-20", true, true),
            ("n1", &["26.4"], "2026-12-01", true, true),
        ]);
        assert_eq!(offered("n1", "26.4", &l), None);
        // A game on a snapshot or an old id is offered its own Minecraft's versions only.
        let l = list(&[
            ("rel", &["26.4"], "2026-12-20", true, true),
            ("snap2", &["26w50a"], "2026-12-10", true, true),
            ("snap1", &["26w50a"], "2026-12-01", true, true),
        ]);
        assert_eq!(
            offered("snap1", "26w50a", &l),
            Some(("snap2".into(), None, None))
        );
        // And a release game never a snapshot's version.
        let l = list(&[
            ("snap", &["27w01a"], "2026-12-20", true, true),
            ("rel", &["26.4"], "2026-12-01", true, true),
        ]);
        assert_eq!(offered("rel", "26.4", &l), None);
    }

    #[test]
    fn prereleases_and_other_loaders_are_skipped() {
        let l = list(&[
            ("beta-new-mc", &["26.4"], "2026-12-20", false, true),
            ("forge-new-mc", &["26.4"], "2026-12-19", true, false),
            ("beta-same", &["26.3"], "2026-12-18", false, true),
            ("forge-same", &["26.3"], "2026-12-17", true, false),
            ("have", &["26.3"], "2026-12-01", true, true),
        ]);
        assert_eq!(offered("have", "26.3", &l), None);
        let l = list(&[
            ("beta-new-mc", &["26.4"], "2026-12-20", false, true),
            ("rel-new-mc", &["26.4"], "2026-12-10", true, true),
            ("beta-same", &["26.3"], "2026-12-18", false, true),
            ("rel-same", &["26.3"], "2026-12-05", true, true),
            ("have", &["26.3"], "2026-12-01", true, true),
        ]);
        assert_eq!(
            offered("have", "26.3", &l),
            Some((
                "rel-new-mc".into(),
                Some("26.4".into()),
                Some("rel-same".into())
            ))
        );
    }
}
