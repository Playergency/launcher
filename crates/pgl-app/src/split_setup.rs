//! The split setup after „Dalej” (steps 2–5): one card per slot, joined by pressing
//! A on a pad (or Enter on the keyboard, one slot at most), each card then driven only by its own pad – its account,
//! its pack („Jak gracz 1” by default), for player 1 also the world – and „Graj” (player 1's Start) once every
//! card is ready. Pure: the state reads pads by their device node (`PadEvent::NavOf`) and answers with what the
//! backend is to do.

use crate::backend::{PlayerSummary, SplitPlayer, SplitRequest, SplitWorld};
use crate::i18n::{self, Lang, Str};
use crate::input::{Dir, NavInput};

/// Who drives a card: a pad by its device node, or the keyboard and mouse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    Pad(String),
    /// The one keyboard-and-mouse player (the launcher's own keyboard input, sway's merged X11 keyboard in game).
    Keyboard,
    /// One keyboard by its device node, when every keyboard and mouse can be read (splitall step 2,
    /// `pgl_core::split::seats`): its player has it and the mouse he clicked with ([`Card::mouse`]) to himself.
    Keys(String),
}

impl Who {
    /// A keyboard-and-mouse player (either way).
    pub fn is_keys(&self) -> bool {
        matches!(self, Who::Keyboard | Who::Keys(_))
    }
}

/// Where a card is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Choosing the account: the focus is an index into [`Setup::entries`].
    Account { focus: usize },
    /// This card asked for a device code („Dodaj konto”); the code is the app's `login`.
    Login,
    /// The account is chosen (✓). Every card has „Paczka” (0); player 1's also „Świat” (1) and „Graj” (2).
    Ready { focus: usize },
    /// The card picks its pack: an index into [`Setup::pack_lines`].
    Pack { focus: usize },
    /// Player 1 picks the world: an index into [`Setup::worlds`].
    World { focus: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub who: Who,
    pub phase: Phase,
    /// The chosen account's uuid.
    pub pick: Option<String>,
    /// The pad's hint key (`pgl_core::split::PadNode::hint_key`: USB port, or a Steam virtual pad's real model):
    /// the key of the last-account hint. `None` for the keyboard and a Steam pad without a unique model.
    pub port: Option<String>,
    /// This card's own error (a refused sign-in, a failed start), as it is shown.
    pub error: Option<String>,
    /// The game this card plays: `None` follows player 1's („Jak gracz 1”, the default); player 1's own card
    /// keeps `None` and plays [`Setup::host_pack`].
    pub pack: Option<String>,
    /// The start installs or checks this card's game now (`SplitPreparing`): the card shows the progress.
    pub preparing: bool,
    /// A [`Who::Keys`] card's mouse, by its device node: the first mouse clicked while the card waits for one.
    pub mouse: Option<String>,
}

/// A game a card can play: one of the device's games (Moje gry), as the setup lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackEntry {
    /// The instance id.
    pub id: String,
    pub name: String,
    /// Its Minecraft version (empty while the default game is not made yet).
    pub minecraft: String,
    /// Our gamepad mod runs in it: a pad's card may take it. A game without („bez obsługi pada”: old versions until
    /// the old-versions stage, or the pad switched off in it) is the keyboard-and-mouse card's only.
    pub pad: bool,
    /// The least heap its ready pack asks for (`packs.toml` `heap_floor_mb`).
    pub heap_floor_mb: Option<u32>,
    /// A ready pack of the catalogue not installed yet: its id is [`INSTALL_PREFIX`] + the pack's
    /// id, and the start installs it first.
    pub install: bool,
}

/// The id prefix of a ready pack the start installs first ([`PackEntry::install`]).
pub const INSTALL_PREFIX: &str = "pack:";

/// A line of a card's pack list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackLine {
    /// „Jak gracz 1”: player 1's game, whatever it becomes (not on player 1's own card).
    Follow,
    /// A game, by its index in [`Choices::packs`].
    Pack(usize),
}

/// A line of a card's account list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// A stored account, by its index in the app's accounts.
    Account(usize),
    /// „Dodaj konto”: a device code inside the card.
    Add,
    /// „Zaloguj się jednorazowo”: a device code inside the card whose sign-in stays in the
    /// launcher's memory for this run only – never an account file, the index or a pad hint. Not for player 1, whose
    /// game folder and worlds are a stored account's.
    Guest,
}

/// A line of player 1's world list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldEntry {
    /// „Menu gry”: every player on their own title screen (the default).
    Menu,
    /// One of player 1's worlds: its folder and name.
    World { folder: String, name: String },
    /// „Nowy świat”: player 1's game opens vanilla's create-world screen (the pad mod).
    NewWorld,
    /// „Serwer”: everyone joins it.
    Server { name: String, address: String },
}

impl WorldEntry {
    pub fn to_request(&self) -> SplitWorld {
        match self {
            WorldEntry::Menu => SplitWorld::Menu,
            WorldEntry::World { folder, .. } => SplitWorld::World(folder.clone()),
            WorldEntry::NewWorld => SplitWorld::NewWorld,
            WorldEntry::Server { address, .. } => SplitWorld::Server(address.clone()),
        }
    }
}

/// What the app does after a press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    /// Card `n` asked for a device code (`Cmd::StartLogin`).
    Login(usize),
    /// Card `n` asked for a guest's device code (`Cmd::StartGuestLogin`).
    GuestLogin(usize),
    /// The card waiting for a code left it (`Cmd::CancelLogin`).
    CancelLogin,
    /// Every card is ready and player 1 started: `Cmd::SplitStart` with [`Setup::request`].
    Start,
    /// Player 1 picked this game: the Library follows it (its worlds and servers are player 1's list).
    HostPack(String),
    /// Back to the tab's first step („Gracze”, „Układ”).
    Leave,
}

/// What the cards choose from: the stored accounts (the primary first), player 1's worlds and the servers.
#[derive(Debug, Clone, Copy)]
pub struct Choices<'a> {
    pub accounts: &'a [PlayerSummary],
    pub worlds: &'a [WorldEntry],
    /// The games a card can play.
    pub packs: &'a [PackEntry],
    /// The launcher's language: a card's own error is written in it.
    pub lang: Lang,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    /// How many players („Gracze”, 2–4).
    pub slots: u8,
    pub layout: pgl_core::split::Layout,
    /// Joined, in slot order: card 0 is player 1 (the host).
    pub cards: Vec<Card>,
    /// Player 1's choice („Menu gry” unless picked).
    pub world: WorldEntry,
    /// Whether a keyboard that is no pad's dongle exists (`pgl_core::split::keyboard_slot_offered`).
    pub keyboard_offered: bool,
    /// The session was asked for: nothing moves until it starts or fails.
    pub starting: bool,
    /// Player 1's game (was the Library's chosen game): the session's, and every „Jak gracz 1” card's.
    pub host_pack: String,
    /// The guests signed in on this setup („Zaloguj się jednorazowo”): their names for the cards; their sign-ins are
    /// the backend's, in memory.
    pub guests: Vec<PlayerSummary>,
    /// „Otwórz na LAN” (alpha7): player 1 opened his pre-1.3 game to the network (left/right on „Świat”, offered
    /// only where [`lan_offered`]); other launchers on the LAN list it. Off by default: a split stays on loopback.
    pub lan: bool,
    /// Whether every keyboard and mouse can be read (`pgl_core::split::seats::access`): `Ready` gives each keyboard
    /// its own card ([`Who::Keys`]); otherwise one keyboard-and-mouse player, as before.
    pub access: pgl_core::split::seats::Access,
    /// „Zezwól” was pressed and the system's dialog is open (`Cmd::SplitAllowInput`).
    pub allowing: bool,
    /// „Zezwól” ended without the rule (the dialog closed, no `pkexec`).
    pub allow_failed: bool,
    /// Devices of the cards that went while the session was starting: their cards leave once it failed
    /// ([`Setup::drop_gone`]), unless they are back.
    gone: Vec<String>,
    /// The cards whose pad went with an account chosen: the pad back in the same place gets its choice back with A.
    away: Vec<Card>,
}

/// Whether player 1's game can be opened to the LAN by the launcher: a pre-1.3 id that plays on a server we start
/// (ours or Mojang's 1.2.5; `pgl_core::legacyserver`). 1.3+ games open themselves (their own „Otwórz w sieci LAN”).
pub fn lan_offered(c: &Choices, host_pack: &str) -> bool {
    (c.packs.iter().find(|p| p.id == host_pack))
        .is_some_and(|p| pgl_core::support::old_lan_hostable(&p.minecraft))
}

impl Setup {
    pub fn new(
        slots: u8,
        layout: pgl_core::split::Layout,
        keyboard_offered: bool,
        host_pack: &str,
    ) -> Self {
        Self {
            slots: slots.clamp(2, pgl_core::split::MAX_PLAYERS),
            layout,
            cards: Vec::new(),
            world: WorldEntry::Menu,
            keyboard_offered,
            starting: false,
            host_pack: host_pack.to_string(),
            guests: Vec::new(),
            lan: false,
            access: pgl_core::split::seats::Access::OneKeyboard,
            allowing: false,
            allow_failed: false,
            gone: Vec::new(),
            away: Vec::new(),
        }
    }

    /// The device `node` drives again (`here`) or went: unplugged, asleep, or hidden behind Steam's virtual pad. A
    /// card whose pad or keyboard went leaves its slot – nothing else could take it away –, a mouse is asked for
    /// again. While the session starts nothing moves (`gone` remembers it).
    pub fn device(&mut self, node: &str, here: bool, c: &Choices) -> Vec<Action> {
        if here {
            self.gone.retain(|n| n != node);
            return Vec::new();
        }
        if !self.gone.iter().any(|n| n == node) {
            self.gone.push(node.to_string());
        }
        self.drop_gone(c)
    }

    /// Takes the cards of the devices that went away ([`Setup::device`]); what the app does for it.
    pub fn drop_gone(&mut self, c: &Choices) -> Vec<Action> {
        let mut out = Vec::new();
        if self.starting {
            return out;
        }
        for node in std::mem::take(&mut self.gone) {
            for card in self.cards.iter_mut().chain(&mut self.away) {
                card.mouse.take_if(|m| *m == node);
            }
            let Some(i) = (self.cards.iter())
                .position(|c| matches!(&c.who, Who::Pad(n) | Who::Keys(n) if *n == node))
            else {
                continue;
            };
            let card = self.cards[i].clone();
            if card.phase == Phase::Login {
                out.push(Action::CancelLogin);
            } else {
                self.remember(card);
            }
            match self.leave(i, c) {
                Action::None => {}
                a => out.push(a),
            }
        }
        out
    }

    /// Keeps a card's choice for when its pad joins again ([`Setup::give_back`]).
    fn remember(&mut self, card: Card) {
        self.away.retain(|a| a.who != card.who);
        if card.pick.is_some() {
            self.away.push(card);
        }
    }

    /// Card `i` just joined: the choice it had before its pad went, or before player 1's place took a guest's, when
    /// its pad is in the same place and the account is still free.
    fn give_back(&mut self, i: usize, c: &Choices) {
        let (who, port) = (&self.cards[i].who, &self.cards[i].port);
        let Some(at) = (self.away.iter()).position(|a| a.who == *who && a.port == *port) else {
            return;
        };
        let free = self.away[at].pick.as_deref().is_some_and(|u| {
            self.taken_by(u, i).is_none()
                && if self.is_guest(u) {
                    i > 0
                } else {
                    c.accounts.iter().any(|a| a.uuid == u && !a.needs_sign_in)
                }
        });
        if !free {
            return;
        }
        let old = self.away.remove(at);
        let mouse = old
            .mouse
            .filter(|m| !self.cards.iter().any(|c| c.mouse.as_ref() == Some(m)));
        let pack = old.pack.filter(|p| i > 0 && self.plays(i, p, c));
        let card = &mut self.cards[i];
        card.pick = old.pick;
        card.phase = Self::ready_phase(i);
        card.pack = pack;
        card.mouse = mouse;
        self.settle(c);
    }

    /// Whether pads can play player 1's game (our pad mod in it): else the setup says this version has no pads and
    /// only keyboards and mice join. A game not listed yet is not refused, as [`Setup::packs_ok`].
    pub fn pads_offered(&self, c: &Choices) -> bool {
        (c.packs.iter().find(|p| p.id == self.host_pack)).is_none_or(|p| p.pad)
    }

    /// Several keyboards, each its own player's.
    pub fn seats(&self) -> bool {
        self.access == pgl_core::split::seats::Access::Ready
    }

    /// A left click of mouse `node` (`PadEvent::ClickOf`): the first keyboard card without a mouse takes it, unless
    /// another card has it already. Whether it was taken.
    pub fn click(&mut self, node: &str) -> bool {
        if self.starting || self.cards.iter().any(|c| c.mouse.as_deref() == Some(node)) {
            return false;
        }
        match (self.cards.iter_mut()).find(|c| matches!(c.who, Who::Keys(_)) && c.mouse.is_none()) {
            Some(c) => {
                c.mouse = Some(node.to_string());
                true
            }
            None => false,
        }
    }

    /// The game card `i` plays: its own pick, else player 1's.
    pub fn pack_of(&self, i: usize) -> &str {
        match self.cards.get(i).and_then(|c| c.pack.as_deref()) {
            Some(p) if i > 0 => p,
            _ => &self.host_pack,
        }
    }

    /// A card's pack list: „Jak gracz 1” first (not on player 1's card), then every game.
    pub fn pack_lines(i: usize, c: &Choices) -> Vec<PackLine> {
        (i > 0)
            .then_some(PackLine::Follow)
            .into_iter()
            .chain((0..c.packs.len()).map(PackLine::Pack))
            .collect()
    }

    /// Whether card `i` can play game `id`: a pad's card only a game with our pad mod; the keyboard's any. A game
    /// not listed (Moje gry not read yet) is not refused: the start runs it as before S6.8.
    fn plays(&self, i: usize, id: &str, c: &Choices) -> bool {
        let keyboard = self.cards.get(i).is_some_and(|c| c.who.is_keys());
        keyboard || c.packs.iter().find(|p| p.id == id).is_none_or(|p| p.pad)
    }

    /// Whether card `i` can take pack line `l` now. „Jak gracz 1” only while player 1's game is one its pad plays.
    pub fn can_pick(&self, i: usize, l: PackLine, c: &Choices) -> bool {
        match l {
            PackLine::Follow => self.plays(i, &self.host_pack, c),
            PackLine::Pack(p) => c.packs.get(p).is_some_and(|p| self.plays(i, &p.id, c)),
        }
    }

    /// Every card's game is one it can play (a pad's card on „Jak gracz 1” after a keyboard player 1 picked a
    /// game without pad support is not).
    pub fn packs_ok(&self, c: &Choices) -> bool {
        (0..self.cards.len()).all(|i| self.plays(i, self.pack_of(i), c))
    }

    /// The cards whose game the start cannot run (drawn in the card).
    pub fn pack_refused(&self, i: usize, c: &Choices) -> bool {
        i < self.cards.len() && !self.plays(i, self.pack_of(i), c)
    }

    /// Whether the players run different Minecraft versions: then they meet only on a server – no world of
    /// player 1's, no LAN join (`pgl_core::split::lan_join`, which the backend applies to the games themselves).
    pub fn versions_differ(&self, c: &Choices) -> bool {
        let versions: Vec<&str> = (0..self.cards.len().max(1))
            .filter_map(|i| {
                let id = self.pack_of(i);
                c.packs
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.minecraft.as_str())
            })
            .filter(|v| !v.is_empty())
            .collect();
        !pgl_core::split::lan_join(&versions)
    }

    /// Every card's `(heap, heavy)` for the memory check (`pgl_core::split::session_fits`): the §7 table's
    /// `table_mb`, raised to each card's pack floor where `host` lets it count – the backend's own rule
    /// (`pgl_core::split::player_heap_mb`). Free slots count as player 1's game.
    pub fn heaps(&self, c: &Choices, table_mb: u32, host: &pgl_core::HostInfo) -> Vec<(u32, bool)> {
        (0..usize::from(self.slots))
            .map(|i| {
                let id = if i < self.cards.len() {
                    self.pack_of(i)
                } else {
                    &self.host_pack
                };
                let floor = c
                    .packs
                    .iter()
                    .find(|p| p.id == id)
                    .and_then(|p| p.heap_floor_mb);
                (
                    pgl_core::split::player_heap_mb(table_mb, floor, host),
                    floor.is_some(),
                )
            })
            .collect()
    }

    /// After a pack change: a world of player 1's is no choice once the versions differ.
    fn settle(&mut self, c: &Choices) {
        if self.versions_differ(c)
            && matches!(self.world, WorldEntry::World { .. } | WorldEntry::NewWorld)
        {
            self.world = WorldEntry::Menu;
        }
    }

    /// The card `who` drives.
    pub fn card_of(&self, who: &Who) -> Option<usize> {
        self.cards.iter().position(|c| c.who == *who)
    }

    /// The card whose sign-in is open (one at a time).
    pub fn login_card(&self) -> Option<usize> {
        self.cards.iter().position(|c| c.phase == Phase::Login)
    }

    /// Which card plays as `uuid`, if any but `except`.
    pub fn taken_by(&self, uuid: &str, except: usize) -> Option<usize> {
        (self.cards.iter().enumerate())
            .find_map(|(i, c)| (i != except && c.pick.as_deref() == Some(uuid)).then_some(i))
    }

    /// A card's account list: every stored account (taken ones are drawn greyed, „gra jako Gracz N”), then
    /// „Dodaj konto”.
    pub fn entries(c: &Choices) -> Vec<Entry> {
        (0..c.accounts.len())
            .map(Entry::Account)
            .chain([Entry::Add, Entry::Guest])
            .collect()
    }

    /// Whether card `card` can take entry `e` now: an account nobody else plays as, whose sign-in is not refused
    /// (that one signs in again through „Dodaj konto”), or „Dodaj konto” while no other card signs in.
    pub fn can_take(&self, card: usize, e: Entry, c: &Choices) -> bool {
        match e {
            Entry::Account(a) => c
                .accounts
                .get(a)
                .is_some_and(|acc| !acc.needs_sign_in && self.taken_by(&acc.uuid, card).is_none()),
            Entry::Add => self.login_card().is_none_or(|l| l == card),
            Entry::Guest => card > 0 && self.login_card().is_none_or(|l| l == card),
        }
    }

    /// The name of the account or guest `uuid` (a card's pick).
    pub fn name_of<'a>(&'a self, uuid: &str, c: &'a Choices) -> Option<&'a str> {
        (c.accounts.iter().chain(&self.guests))
            .find(|a| a.uuid == uuid)
            .map(|a| a.name.as_str())
    }

    /// Whether `uuid` is a guest of this setup.
    pub fn is_guest(&self, uuid: &str) -> bool {
        self.guests.iter().any(|g| g.uuid == uuid)
    }

    /// Where a new card's focus starts: player 1 on the primary account, the others on the account last played
    /// with this pad (`hint`), else the first account free, else „Dodaj konto”.
    fn preselect(&self, card: usize, hint: Option<&str>, c: &Choices) -> usize {
        let entries = Self::entries(c);
        // Free: nobody plays as it and no other card's focus rests on it.
        let on_other = |e: &Entry| {
            (self.cards.iter().enumerate()).any(|(j, other)| {
                j != card && matches!(other.phase, Phase::Account { focus } if entries.get(focus) == Some(e))
            })
        };
        let free = |e: &Entry| self.can_take(card, *e, c) && !on_other(e);
        let at = |uuid: &str| {
            entries.iter().position(|e| {
                matches!(e, Entry::Account(a) if c.accounts[*a].uuid == uuid) && free(e)
            })
        };
        let first = (card == 0)
            .then(|| c.accounts.first().and_then(|a| at(&a.uuid)))
            .flatten();
        first
            .or_else(|| hint.and_then(at))
            .or_else(|| (entries.iter()).position(|e| matches!(e, Entry::Account(_)) && free(e)))
            .unwrap_or_else(|| Self::add_at(&entries))
    }

    /// Where „Dodaj konto” is in `entries` (the list's fallback focus).
    fn add_at(entries: &[Entry]) -> usize {
        (entries.iter()).position(|e| *e == Entry::Add).unwrap_or(0)
    }

    /// A press of `nav` by `who`. A pad (or the keyboard) with a card drives only that card; one without joins
    /// with A while a slot is free; B from someone without a card (or the keyboard's Esc while it has none) goes
    /// back to the first step only while nobody else has joined, so a stray pad cannot end everyone's setup.
    pub fn press(
        &mut self,
        who: Who,
        nav: NavInput,
        port: Option<String>,
        hint: Option<&str>,
        c: &Choices,
    ) -> Action {
        if self.starting {
            return Action::None;
        }
        // With several keyboards each one speaks for itself (`Who::Keys`): the launcher's own keyboard input,
        // which cannot tell them apart, drives nothing here.
        // „Wróć” by the mouse (or Esc) still leaves an empty setup.
        if who == Who::Keyboard && self.seats() && !(nav == NavInput::Back && self.cards.is_empty())
        {
            return Action::None;
        }
        if let Some(i) = self.card_of(&who) {
            // A keyboard of its own waits for its mouse's click; Esc still leaves.
            if self.cards[i].mouse.is_none() && matches!(who, Who::Keys(_)) && nav != NavInput::Back
            {
                return Action::None;
            }
            return self.card_press(i, nav, c);
        }
        match nav {
            NavInput::Accept if self.cards.len() < usize::from(self.slots) => {
                if who == Who::Keyboard && !self.keyboard_offered {
                    return Action::None;
                }
                // A version without pads: a pad does not join (its game could not use it).
                if matches!(who, Who::Pad(_)) && !self.pads_offered(c) {
                    return Action::None;
                }
                if matches!(who, Who::Keys(_)) && !self.seats() {
                    return Action::None;
                }
                let i = self.cards.len();
                let focus = self.preselect(i, hint, c);
                self.cards.push(Card {
                    who,
                    phase: Phase::Account { focus },
                    pick: None,
                    port,
                    error: None,
                    pack: None,
                    preparing: false,
                    mouse: None,
                });
                self.give_back(i, c);
                Action::None
            }
            NavInput::Back if self.cards.is_empty() => Action::Leave,
            _ => Action::None,
        }
    }

    fn card_press(&mut self, i: usize, nav: NavInput, c: &Choices) -> Action {
        let entries = Self::entries(c);
        let is_host = i == 0;
        let phase = self.cards[i].phase.clone();
        match (phase, nav) {
            (Phase::Account { focus }, NavInput::Move(d @ (Dir::Up | Dir::Down))) => {
                let n = entries.len();
                let next = if d == Dir::Down {
                    (focus + 1).min(n - 1)
                } else {
                    focus.saturating_sub(1)
                };
                self.cards[i].phase = Phase::Account { focus: next };
            }
            (Phase::Account { focus }, NavInput::Accept) => {
                let Some(&e) = entries.get(focus) else {
                    return Action::None;
                };
                if !self.can_take(i, e, c) {
                    return Action::None;
                }
                self.cards[i].error = None;
                match e {
                    Entry::Account(a) => {
                        self.cards[i].pick = Some(c.accounts[a].uuid.clone());
                        self.cards[i].phase = Self::ready_phase(i);
                    }
                    Entry::Add => {
                        self.cards[i].phase = Phase::Login;
                        return Action::Login(i);
                    }
                    Entry::Guest => {
                        self.cards[i].phase = Phase::Login;
                        return Action::GuestLogin(i);
                    }
                }
            }
            (Phase::Account { .. }, NavInput::Back) => {
                return self.leave(i, c);
            }
            (Phase::Login, NavInput::Back) => {
                self.cards[i].phase = Phase::Account {
                    focus: Self::add_at(&entries),
                };
                return Action::CancelLogin;
            }
            (Phase::Ready { .. }, NavInput::Back) => {
                let pick = self.cards[i].pick.take();
                let focus = (entries.iter())
                    .position(|e| {
                        matches!(e, Entry::Account(a) if Some(&c.accounts[*a].uuid) == pick.as_ref())
                    })
                    .unwrap_or(0);
                self.cards[i].phase = Phase::Account { focus };
            }
            (Phase::Ready { focus }, NavInput::Move(d @ (Dir::Up | Dir::Down))) if is_host => {
                self.cards[i].phase = Phase::Ready {
                    focus: if d == Dir::Down {
                        (focus + 1).min(2)
                    } else {
                        focus.saturating_sub(1)
                    },
                };
            }
            (Phase::Ready { focus: 0 }, NavInput::Accept) => {
                let lines = Self::pack_lines(i, c);
                let at = (lines.iter())
                    .position(|l| match *l {
                        PackLine::Follow => self.cards[i].pack.is_none(),
                        PackLine::Pack(p) => {
                            let current = if is_host {
                                Some(self.host_pack.as_str())
                            } else {
                                self.cards[i].pack.as_deref()
                            };
                            current == Some(c.packs[p].id.as_str())
                        }
                    })
                    .unwrap_or(0);
                self.cards[i].phase = Phase::Pack { focus: at };
            }
            (Phase::Ready { focus: 1 }, NavInput::Move(Dir::Left | Dir::Right))
                if is_host && lan_offered(c, &self.host_pack) =>
            {
                self.lan = !self.lan;
            }
            (Phase::Ready { focus: 1 }, NavInput::Accept) if is_host => {
                let at = (c.worlds.iter())
                    .position(|w| *w == self.world)
                    .unwrap_or(0);
                self.cards[i].phase = Phase::World { focus: at };
            }
            (Phase::Ready { focus: 2 }, NavInput::Accept)
            | (Phase::Ready { .. }, NavInput::Menu)
                if is_host =>
            {
                if self.ready() && self.packs_ok(c) {
                    self.starting = true;
                    return Action::Start;
                }
            }
            (Phase::Pack { focus }, NavInput::Move(d @ (Dir::Up | Dir::Down))) => {
                let n = Self::pack_lines(i, c).len().max(1);
                let next = if d == Dir::Down {
                    (focus + 1).min(n - 1)
                } else {
                    focus.saturating_sub(1)
                };
                self.cards[i].phase = Phase::Pack { focus: next };
            }
            (Phase::Pack { focus }, NavInput::Accept) => {
                let Some(&line) = Self::pack_lines(i, c).get(focus) else {
                    return Action::None;
                };
                if !self.can_pick(i, line, c) {
                    return Action::None;
                }
                self.cards[i].phase = Phase::Ready { focus: 0 };
                let picked = match line {
                    PackLine::Follow => None,
                    PackLine::Pack(p) => Some(c.packs[p].id.clone()),
                };
                if is_host {
                    let Some(id) = picked else {
                        return Action::None;
                    };
                    let changed = id != self.host_pack;
                    self.host_pack = id.clone();
                    if changed {
                        // Opened to the LAN was the old game's choice.
                        self.lan = false;
                        // Player 1's worlds were the old game's.
                        if matches!(self.world, WorldEntry::World { .. }) {
                            self.world = WorldEntry::Menu;
                        }
                        self.settle(c);
                        return Action::HostPack(id);
                    }
                } else {
                    self.cards[i].pack = picked;
                    self.settle(c);
                }
            }
            (Phase::Pack { .. }, NavInput::Back) => {
                self.cards[i].phase = Phase::Ready { focus: 0 };
            }
            (Phase::World { focus }, NavInput::Move(d @ (Dir::Up | Dir::Down))) => {
                let n = c.worlds.len().max(1);
                let next = if d == Dir::Down {
                    (focus + 1).min(n - 1)
                } else {
                    focus.saturating_sub(1)
                };
                self.cards[i].phase = Phase::World { focus: next };
            }
            (Phase::World { focus }, NavInput::Accept) => {
                if let Some(w) = c.worlds.get(focus) {
                    self.world = w.clone();
                }
                self.cards[i].phase = Phase::Ready { focus: 2 };
            }
            (Phase::World { .. }, NavInput::Back) => {
                self.cards[i].phase = Phase::Ready { focus: 1 };
            }
            _ => {}
        }
        Action::None
    }

    /// Card `i` leaves its slot. Player 1 left: the next one who is no guest hosts, and the world was theirs to pick.
    /// The new player 1 keeps the game it played (its own pick, or the old player 1's it followed).
    fn leave(&mut self, i: usize, c: &Choices) -> Action {
        self.cards.remove(i);
        if i > 0 {
            return Action::None;
        }
        self.world = WorldEntry::Menu;
        let guest = |c: &Card| c.pick.as_deref().is_some_and(|u| self.is_guest(u));
        // One whose code is open last: it may be a guest's.
        let next = (self.cards.iter())
            .position(|c| !guest(c) && c.phase != Phase::Login)
            .or_else(|| self.cards.iter().position(|c| !guest(c)));
        if let Some(next) = next {
            let host = self.cards.remove(next);
            self.cards.insert(0, host);
        } else if !self.cards.is_empty() {
            // Only guests are left: this one picks a stored account (or leaves, and joins again behind another).
            self.remember(self.cards[0].clone());
            let first = &mut self.cards[0];
            first.pick = None;
            first.phase = Phase::Account { focus: 0 };
            first.error = Some(i18n::t(c.lang, Str::SplitGuestHost).into());
        }
        if let Some(own) = self.cards.first_mut().and_then(|c| c.pack.take()) {
            self.host_pack = own;
        }
        for c in &mut self.cards {
            if let Phase::World { .. } | Phase::Pack { .. } = c.phase {
                c.phase = Phase::Ready { focus: 0 };
            }
        }
        self.settle(c);
        Action::HostPack(self.host_pack.clone())
    }

    /// Where a card lands once its account is chosen: player 1 on „Świat” (the next thing it is likely to want;
    /// „Paczka” is above it), the others on „Paczka”, their only line.
    fn ready_phase(i: usize) -> Phase {
        Phase::Ready {
            focus: usize::from(i == 0),
        }
    }

    /// Every slot taken and every card ready (a keyboard's card with its mouse).
    pub fn ready(&self) -> bool {
        self.cards.len() == usize::from(self.slots)
            && self.cards.iter().all(|c| {
                matches!(c.phase, Phase::Ready { .. } | Phase::Pack { .. })
                    && c.pick.is_some()
                    && (!matches!(c.who, Who::Keys(_)) || c.mouse.is_some())
            })
    }

    /// The card waiting for a code got its account (`LoginDone`): it plays as it, unless another card already
    /// does (then the card says so and stays on its list).
    pub fn login_done(&mut self, uuid: &str, lang: Lang) {
        let Some(i) = self.login_card() else {
            return;
        };
        if let Some(other) = self.taken_by(uuid, i) {
            self.cards[i].phase = Phase::Account { focus: 0 };
            self.cards[i].error = Some(i18n::fill(
                i18n::t(lang, Str::SplitAccountTaken),
                &[&(other + 1).to_string()],
            ));
            return;
        }
        self.cards[i].pick = Some(uuid.to_string());
        self.cards[i].phase = Self::ready_phase(i);
    }

    /// The card waiting for a guest's code got the guest (`GuestDone`): kept for its name, then picked as any sign-in.
    /// On player 1's card (the old player 1 left meanwhile) it is refused.
    pub fn guest_done(&mut self, guest: PlayerSummary, lang: Lang) {
        match self.login_card() {
            None => return,
            Some(0) => return self.login_failed(i18n::t(lang, Str::SplitGuestHost).into()),
            Some(_) => {}
        }
        let uuid = guest.uuid.clone();
        if !self.is_guest(&uuid) {
            self.guests.push(guest);
        }
        self.login_done(&uuid, lang);
    }

    /// The card's sign-in failed: back to its list with the reason.
    pub fn login_failed(&mut self, message: String) {
        if let Some(i) = self.login_card() {
            self.cards[i].phase = Phase::Account { focus: 0 };
            self.cards[i].error = Some(message);
        }
    }

    /// The session did not start: the player's card (or player 1's, for the device) shows why, and the
    /// cards can move again.
    pub fn start_failed(&mut self, player: Option<u8>, message: String) {
        self.starting = false;
        for c in &mut self.cards {
            c.preparing = false;
        }
        let i = player.map_or(0, |n| usize::from(n.saturating_sub(1)));
        if let Some(c) = self.cards.get_mut(i) {
            c.error = Some(message);
        }
    }

    /// The accounts changed (one removed, one signed out): a card whose account is gone goes back to its list.
    /// A guest is in no account list: its card stays.
    pub fn accounts_changed(&mut self, c: &Choices) {
        let guests = &self.guests;
        for card in &mut self.cards {
            let gone = card.pick.as_ref().is_some_and(|u| {
                !guests.iter().any(|g| g.uuid == *u)
                    && !c.accounts.iter().any(|a| a.uuid == *u && !a.needs_sign_in)
            });
            if gone {
                card.pick = None;
                card.phase = Phase::Account { focus: 0 };
            }
        }
    }

    /// The start installs or checks the game of these players (1-based) now: their cards show the progress.
    pub fn preparing(&mut self, players: &[u8]) {
        for (i, c) in self.cards.iter_mut().enumerate() {
            c.preparing = players.contains(&u8::try_from(i + 1).unwrap_or(u8::MAX));
        }
    }

    /// `Cmd::SplitStart`'s request: the pads' nodes as joined, the accounts and games as picked, the world as
    /// chosen. `None` while not [`Setup::ready`] or when two cards would play as one account (one token, one game
    /// folder).
    pub fn request(&self, outer: (u32, u32)) -> Option<SplitRequest> {
        if !self.ready() {
            return None;
        }
        let mut players = Vec::new();
        for (i, c) in self.cards.iter().enumerate() {
            let uuid = c.pick.clone()?;
            if self.taken_by(&uuid, i).is_some() {
                return None;
            }
            let guest = self.is_guest(&uuid);
            players.push(SplitPlayer {
                guest,
                uuid,
                instance: self.pack_of(i).to_string(),
                pad_nodes: match &c.who {
                    Who::Pad(n) => vec![n.into()],
                    Who::Keyboard | Who::Keys(_) => Vec::new(),
                },
                keyboard_mouse: c.who.is_keys(),
                kbm_nodes: match &c.who {
                    Who::Keys(k) => std::iter::once(k.into())
                        .chain(c.mouse.iter().map(Into::into))
                        .collect(),
                    _ => Vec::new(),
                },
                // A guest is remembered nowhere, also not as a pad's last account.
                pad_hint: c.port.clone().filter(|_| !guest),
            });
        }
        Some(SplitRequest {
            layout: self.layout,
            outer,
            players,
            world: self.world.to_request(),
            lan: self.lan && !matches!(self.world, WorldEntry::Server { .. }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use NavInput::{Accept, Back, Menu};

    fn acc(name: &str) -> PlayerSummary {
        PlayerSummary {
            name: name.into(),
            uuid: format!("u-{name}"),
            needs_sign_in: false,
        }
    }

    fn pad(n: u8) -> Who {
        Who::Pad(format!("/dev/input/event{n}"))
    }

    fn pack(id: &str, minecraft: &str, pad: bool, floor: Option<u32>) -> PackEntry {
        PackEntry {
            install: false,
            id: id.into(),
            name: id.into(),
            minecraft: minecraft.into(),
            pad,
            heap_floor_mb: floor,
        }
    }

    struct T {
        s: Setup,
        accounts: Vec<PlayerSummary>,
        worlds: Vec<WorldEntry>,
        packs: Vec<PackEntry>,
    }

    impl T {
        fn new(slots: u8) -> T {
            T {
                s: Setup::new(slots, pgl_core::split::Layout::TopBottom, true, "split"),
                packs: vec![
                    pack("split", "26.3", true, None),
                    pack("shadery", "26.3", true, Some(4096)),
                    pack("old", "1.12.2", false, None),
                    pack("next", "26.4", true, None),
                ],
                accounts: vec![acc("Ola"), acc("Kuba"), acc("Ania")],
                worlds: vec![
                    WorldEntry::Menu,
                    WorldEntry::World {
                        folder: "Nowy świat".into(),
                        name: "Nowy świat".into(),
                    },
                    WorldEntry::Server {
                        name: "Playergency".into(),
                        address: "mc.playergency.com".into(),
                    },
                ],
            }
        }
        fn c(&self) -> Choices<'_> {
            Choices {
                accounts: &self.accounts,
                worlds: &self.worlds,
                packs: &self.packs,
                lang: Lang::Pl,
            }
        }
        fn press(&mut self, who: Who, nav: NavInput) -> Action {
            let (accounts, worlds, packs) = (
                self.accounts.clone(),
                self.worlds.clone(),
                self.packs.clone(),
            );
            let c = Choices {
                accounts: &accounts,
                worlds: &worlds,
                packs: &packs,
                lang: Lang::Pl,
            };
            self.s.press(who, nav, None, None, &c)
        }
        /// Card `i` signs in as the guest `name`.
        fn guest_in(&mut self, i: usize, name: &str) {
            self.s.cards[i].phase = Phase::Login;
            self.s.guest_done(acc(name), Lang::Pl);
        }
        fn press_hint(&mut self, who: Who, nav: NavInput, port: &str, hint: &str) -> Action {
            let (accounts, worlds, packs) = (
                self.accounts.clone(),
                self.worlds.clone(),
                self.packs.clone(),
            );
            let c = Choices {
                accounts: &accounts,
                worlds: &worlds,
                packs: &packs,
                lang: Lang::Pl,
            };
            self.s.press(who, nav, Some(port.into()), Some(hint), &c)
        }
    }

    #[test]
    fn several_keyboards_each_join_by_enter_and_take_the_mouse_clicked_next() {
        let mut t = T::new(2);
        t.s.access = pgl_core::split::seats::Access::Ready;
        let k = |n: u8| Who::Keys(format!("/dev/input/event{n}"));
        // The launcher's own keyboard input cannot tell keyboards apart: it drives nothing here.
        assert_eq!(t.press(Who::Keyboard, Accept), Action::None);
        assert!(t.s.cards.is_empty());
        assert_eq!(t.press(Who::Keyboard, Back), Action::Leave, "„Wróć” leaves");
        t.press(k(3), Accept);
        t.press(k(5), Accept);
        assert_eq!(t.s.cards.len(), 2);
        // Without its mouse a keyboard's card waits: Enter does nothing yet.
        t.press(k(3), Accept);
        assert_eq!(t.s.cards[0].phase, Phase::Account { focus: 0 });
        assert!(
            t.s.click("/dev/input/event9"),
            "the first card without a mouse takes it"
        );
        assert!(!t.s.click("/dev/input/event9"), "a mouse is one player's");
        assert!(t.s.click("/dev/input/event10"));
        assert_eq!(t.s.cards[0].mouse.as_deref(), Some("/dev/input/event9"));
        assert_eq!(t.s.cards[1].mouse.as_deref(), Some("/dev/input/event10"));
        assert!(!t.s.click("/dev/input/event11"), "no card waits");
        // Each drives its own card now.
        t.press(k(5), NavInput::Move(Dir::Down));
        assert_eq!(t.s.cards[1].phase, Phase::Account { focus: 2 });
        assert_eq!(t.s.cards[0].phase, Phase::Account { focus: 0 });
    }

    #[test]
    fn a_version_without_pads_takes_only_keyboards() {
        let mut t = T::new(2);
        t.s.host_pack = "old".into();
        assert!(!t.s.pads_offered(&t.c()));
        assert_eq!(t.press(pad(1), Accept), Action::None);
        assert!(
            t.s.cards.is_empty(),
            "a pad does not join a game without our pad mod"
        );
        t.press(Who::Keyboard, Accept);
        assert_eq!(t.s.cards[0].who, Who::Keyboard);
        t.s.host_pack = "split".into();
        assert!(t.s.pads_offered(&t.c()));
    }

    #[test]
    fn without_access_a_keyboard_of_its_own_does_not_join() {
        let mut t = T::new(2);
        t.s.access = pgl_core::split::seats::Access::Missing;
        assert_eq!(
            t.press(Who::Keys("/dev/input/event3".into()), Accept),
            Action::None
        );
        assert!(t.s.cards.is_empty());
        t.press(Who::Keyboard, Accept);
        assert_eq!(
            t.s.cards[0].who,
            Who::Keyboard,
            "the one keyboard player, as before"
        );
    }

    /// The accounts are sent again (a refresh, another card's sign-in): a guest is in no account list and stays.
    #[test]
    fn a_guest_stays_when_the_accounts_are_sent_again() {
        let mut t = T::new(2);
        t.press(pad(1), Accept);
        t.press(pad(2), Accept);
        t.press(pad(1), Accept);
        t.guest_in(1, "Gosia");
        let c = t.accounts.clone();
        let c = Choices {
            accounts: &c,
            worlds: &[],
            packs: &[],
            lang: Lang::Pl,
        };
        t.s.accounts_changed(&c);
        assert_eq!(t.s.cards[1].pick.as_deref(), Some("u-Gosia"));
        assert_eq!(t.s.cards[1].phase, Phase::Ready { focus: 0 });
        assert!(t.s.ready());
        // A stored account that went still sends its card back.
        t.s.accounts_changed(&Choices { accounts: &[], ..c });
        assert_eq!(t.s.cards[0].pick, None);
        assert_eq!(t.s.cards[1].pick.as_deref(), Some("u-Gosia"));
    }

    /// Player 1 backs out: his place goes to a player on a stored account, never to a guest.
    #[test]
    fn a_guest_never_becomes_player_one() {
        let mut t = T::new(3);
        for n in 1..=3 {
            t.press(pad(n), Accept);
        }
        t.guest_in(1, "Gosia");
        t.press(pad(3), Accept);
        t.press(pad(1), Back);
        assert_eq!(t.s.cards.len(), 2);
        assert_eq!(t.s.cards[0].who, pad(3), "the stored account hosts");
        assert_eq!(t.s.cards[1].who, pad(2));
        assert_eq!(t.s.cards[1].pick.as_deref(), Some("u-Gosia"));
        // Only the guest is left: it goes back to its account list, with the reason.
        t.press(pad(3), Back);
        t.press(pad(3), Back);
        assert_eq!(t.s.cards.len(), 1);
        assert_eq!(t.s.cards[0].who, pad(2));
        assert_eq!(t.s.cards[0].pick, None);
        assert!(matches!(t.s.cards[0].phase, Phase::Account { .. }));
        assert!(t.s.cards[0].error.is_some());
    }

    /// The host leaves while the guest's code is still open: the sign-in that ends then gives no guest host.
    #[test]
    fn a_guest_code_that_ends_on_player_ones_card_is_refused() {
        let mut t = T::new(2);
        t.press(pad(1), Accept);
        t.press(pad(2), Accept);
        t.press(pad(2), NavInput::Move(Dir::Down));
        t.press(pad(2), NavInput::Move(Dir::Down));
        t.press(pad(2), NavInput::Move(Dir::Down));
        assert_eq!(t.press(pad(2), Accept), Action::GuestLogin(1));
        t.press(pad(1), Back);
        t.s.guest_done(acc("Gosia"), Lang::Pl);
        assert_eq!(t.s.cards[0].pick, None);
        assert!(matches!(t.s.cards[0].phase, Phase::Account { .. }));
        assert!(t.s.cards[0].error.is_some());
        // With another player there, he hosts and the guest's code goes on.
        let mut t = T::new(3);
        for n in 1..=3 {
            t.press(pad(n), Accept);
        }
        t.s.cards[1].phase = Phase::Login;
        t.press(pad(1), Back);
        assert_eq!(t.s.cards[0].who, pad(3));
        t.s.guest_done(acc("Gosia"), Lang::Pl);
        assert_eq!(t.s.cards[1].pick.as_deref(), Some("u-Gosia"));
    }

    #[test]
    fn the_first_pad_to_press_a_is_player_one_and_each_pad_moves_only_its_own_card() {
        let mut t = T::new(2);
        assert_eq!(t.press(pad(9), Accept), Action::None);
        assert_eq!(t.press(pad(4), Accept), Action::None);
        assert_eq!(t.s.cards[0].who, pad(9), "the first press takes slot 1");
        assert_eq!(t.s.cards[1].who, pad(4));
        // Player 1 on the primary, player 2 on the first account free.
        assert_eq!(t.s.cards[0].phase, Phase::Account { focus: 0 });
        assert_eq!(t.s.cards[1].phase, Phase::Account { focus: 1 });
        t.press(pad(4), NavInput::Move(Dir::Down));
        assert_eq!(t.s.cards[1].phase, Phase::Account { focus: 2 });
        assert_eq!(
            t.s.cards[0].phase,
            Phase::Account { focus: 0 },
            "pad 4's press moved only card 2"
        );
        // A third pad finds no free slot: nothing happens.
        assert_eq!(t.press(pad(7), Accept), Action::None);
        assert_eq!(t.s.cards.len(), 2);
        // A pad that never joined cannot leave for everyone.
        assert_eq!(t.press(pad(7), Back), Action::None);
    }

    #[test]
    fn a_taken_account_cannot_be_picked_twice_and_b_leaves_the_slot() {
        let mut t = T::new(2);
        t.press(pad(1), Accept);
        t.press(pad(1), Accept); // Ola
        t.press(pad(2), Accept);
        t.press(pad(2), NavInput::Move(Dir::Up));
        assert_eq!(t.s.cards[1].phase, Phase::Account { focus: 0 });
        t.press(pad(2), Accept);
        assert_eq!(t.s.cards[1].pick, None, "Ola plays as Gracz 1 already");
        t.press(pad(2), NavInput::Move(Dir::Down));
        t.press(pad(2), Accept);
        assert_eq!(t.s.cards[1].pick.as_deref(), Some("u-Kuba"));
        assert!(t.s.ready());
        // B on a ready card goes back to its list; B again leaves the slot.
        t.press(pad(2), Back);
        assert_eq!(t.s.cards[1].phase, Phase::Account { focus: 1 });
        t.press(pad(2), Back);
        assert_eq!(t.s.cards.len(), 1);
        assert!(!t.s.ready());
    }

    #[test]
    fn the_keyboard_takes_one_slot_only_where_a_real_keyboard_exists() {
        let mut t = T::new(2);
        t.s.keyboard_offered = false;
        t.press(Who::Keyboard, Accept);
        assert!(t.s.cards.is_empty(), "only a dongle's keyboard: no slot");
        assert_eq!(t.press(Who::Keyboard, Back), Action::Leave);
        t.s.keyboard_offered = true;
        t.press(Who::Keyboard, Accept);
        t.press(pad(3), Accept);
        assert_eq!(t.s.cards[0].who, Who::Keyboard);
        t.press(Who::Keyboard, Accept);
        t.press(pad(3), Accept);
        let r = t.s.request((1280, 800)).unwrap();
        assert!(r.players[0].keyboard_mouse && r.players[0].pad_nodes.is_empty());
        assert_eq!(
            r.players[1].pad_nodes,
            [std::path::PathBuf::from("/dev/input/event3")]
        );
    }

    /// Follow-up batch 2: „Zaloguj się jednorazowo” is the last line of every card but player 1's; it asks for a
    /// guest's code, the guest plays under its name and goes into the request as a guest without a pad hint.
    #[test]
    fn a_guest_plays_without_being_remembered() {
        let mut t = T::new(2);
        t.press(pad(1), Accept);
        t.press(pad(1), Accept);
        t.press_hint(Who::Pad("/dev/input/event2".into()), Accept, "usb-2", "x");
        let entries = Setup::entries(&t.c());
        assert_eq!(entries.last(), Some(&Entry::Guest));
        assert!(!t.s.can_take(0, Entry::Guest, &t.c()));
        assert!(t.s.can_take(1, Entry::Guest, &t.c()));
        t.s.cards[1].phase = Phase::Account {
            focus: entries.len() - 1,
        };
        assert_eq!(t.press(pad(2), Accept), Action::GuestLogin(1));
        assert_eq!(t.s.login_card(), Some(1));
        t.s.guest_done(
            PlayerSummary {
                name: "Gosia".into(),
                uuid: "g-1".into(),
                needs_sign_in: false,
            },
            Lang::Pl,
        );
        assert_eq!(t.s.cards[1].pick.as_deref(), Some("g-1"));
        assert_eq!(t.s.name_of("g-1", &t.c()), Some("Gosia"));
        let req = t.s.request((1920, 1080)).expect("ready");
        assert!(!req.players[0].guest);
        assert!(req.players[1].guest);
        assert_eq!(
            req.players[1].pad_hint, None,
            "a guest is no pad's last account"
        );
    }

    #[test]
    fn the_last_account_of_a_pad_port_is_preselected_for_players_after_the_first() {
        let mut t = T::new(3);
        t.press_hint(pad(1), Accept, "usb-1", "u-Ania");
        assert_eq!(
            t.s.cards[0].phase,
            Phase::Account { focus: 0 },
            "player 1 starts on the primary whatever the hint"
        );
        t.press_hint(pad(2), Accept, "usb-2", "u-Ania");
        assert_eq!(t.s.cards[1].phase, Phase::Account { focus: 2 });
        assert_eq!(t.s.cards[1].port.as_deref(), Some("usb-2"));
    }

    #[test]
    fn one_sign_in_at_a_time_and_its_account_goes_to_the_card_that_asked() {
        let mut t = T::new(2);
        t.accounts.truncate(1);
        t.press(pad(1), Accept);
        t.press(pad(1), Accept);
        t.press(pad(2), Accept);
        assert_eq!(
            t.s.cards[1].phase,
            Phase::Account { focus: 1 },
            "„Dodaj konto”"
        );
        assert_eq!(t.press(pad(2), Accept), Action::Login(1));
        t.s.login_done("u-Ola", Lang::En);
        assert_eq!(
            t.s.cards[1].error.as_deref(),
            Some("This account already plays as Player 1."),
            "the launcher's language"
        );
        assert_eq!(t.s.cards[1].pick, None);
        t.press(pad(2), NavInput::Move(Dir::Down));
        assert_eq!(t.press(pad(2), Accept), Action::Login(1));
        assert_eq!(t.press(pad(2), Back), Action::CancelLogin);
        assert_eq!(t.press(pad(2), Accept), Action::Login(1));
        t.accounts.push(acc("Kasia"));
        t.s.login_done("u-Kasia", Lang::Pl);
        assert_eq!(t.s.cards[1].pick.as_deref(), Some("u-Kasia"));
        assert!(t.s.ready());
    }

    #[test]
    fn a_second_card_cannot_open_a_sign_in_while_one_is_open() {
        let mut t = T::new(3);
        t.accounts.clear();
        t.press(pad(1), Accept);
        t.press(pad(2), Accept);
        assert_eq!(t.press(pad(1), Accept), Action::Login(0));
        assert_eq!(t.press(pad(2), Accept), Action::None);
        assert_eq!(t.s.cards[1].phase, Phase::Account { focus: 0 });
    }

    #[test]
    fn only_player_one_picks_the_world_and_starts_once_every_card_is_ready() {
        let mut t = T::new(2);
        t.press(pad(1), Accept);
        t.press(pad(1), Accept);
        assert_eq!(
            t.press(pad(1), Menu),
            Action::None,
            "player 2 has not joined"
        );
        t.press(pad(2), Accept);
        t.press(pad(2), Accept);
        // Player 2's Start does nothing; its A opens its pack list, B closes it.
        assert_eq!(t.press(pad(2), Menu), Action::None);
        assert_eq!(t.s.cards[1].phase, Phase::Ready { focus: 0 }, "on „Paczka”");
        t.press(pad(2), Accept);
        assert_eq!(
            t.s.cards[1].phase,
            Phase::Pack { focus: 0 },
            "on „Jak gracz 1”"
        );
        t.press(pad(2), Back);
        assert_eq!(t.s.cards[1].phase, Phase::Ready { focus: 0 });
        // Player 1 lands on „Świat”: A, down to the server, A.
        assert_eq!(t.s.cards[0].phase, Phase::Ready { focus: 1 });
        t.press(pad(1), Accept);
        assert_eq!(t.s.cards[0].phase, Phase::World { focus: 0 });
        t.press(pad(1), NavInput::Move(Dir::Down));
        t.press(pad(1), NavInput::Move(Dir::Down));
        t.press(pad(1), Accept);
        assert_eq!(t.s.cards[0].phase, Phase::Ready { focus: 2 }, "on „Graj”");
        assert_eq!(t.press(pad(1), Accept), Action::Start);
        assert!(t.s.starting);
        assert_eq!(
            t.press(pad(2), Back),
            Action::None,
            "nothing moves while starting"
        );
        let r = t.s.request((2560, 1440)).unwrap();
        assert_eq!(r.world, SplitWorld::Server("mc.playergency.com".into()));
        assert_eq!(r.players[0].uuid, "u-Ola");
        assert_eq!(r.players[1].uuid, "u-Kuba");
        assert_eq!(r.outer, (2560, 1440));
        t.s.start_failed(Some(2), "Konto nie ma Javy.".into());
        assert!(!t.s.starting);
        assert_eq!(t.s.cards[1].error.as_deref(), Some("Konto nie ma Javy."));
    }

    #[test]
    fn a_refused_account_is_not_taken_and_a_removed_one_frees_its_card() {
        let mut t = T::new(2);
        t.accounts[0].needs_sign_in = true;
        t.press(pad(1), Accept);
        assert_eq!(
            t.s.cards[0].phase,
            Phase::Account { focus: 1 },
            "the refused primary is not preselected"
        );
        t.press(pad(1), Accept);
        assert_eq!(t.s.cards[0].pick.as_deref(), Some("u-Kuba"));
        t.accounts.remove(1);
        let (accounts, worlds, packs) = (t.accounts.clone(), t.worlds.clone(), t.packs.clone());
        t.s.accounts_changed(&Choices {
            accounts: &accounts,
            worlds: &worlds,
            packs: &packs,
            lang: Lang::Pl,
        });
        assert_eq!(t.s.cards[0].pick, None);
        assert_eq!(t.s.cards[0].phase, Phase::Account { focus: 0 });
    }

    #[test]
    fn no_request_with_one_account_twice() {
        let mut t = T::new(2);
        t.press(pad(1), Accept);
        t.press(pad(1), Accept);
        t.press(pad(2), Accept);
        t.press(pad(2), Accept);
        t.s.cards[1].pick = Some("u-Ola".into());
        assert_eq!(t.s.request((1, 1)), None);
    }

    /// Both join on pads and take their preselected accounts.
    fn two_ready(t: &mut T) {
        for n in [1, 2] {
            t.press(pad(n), Accept);
        }
        for n in [1, 2] {
            t.press(pad(n), Accept);
        }
        assert!(t.s.ready());
    }

    #[test]
    fn lan_opens_only_by_player_one_on_a_pre_1_3_game_and_closes_with_another_game() {
        // Needs the unreleased modules' jars: runs in the `all-jars` build (the private workspace's tests).
        if !pgl_core::pad::ALL_JARS {
            return;
        }
        // A module not released in 1.0: its code stays and is tested with every module on (pgl_core::modules).
        pgl_core::modules::scoped(true, || {
            let mut t = T::new(2);
            t.packs.push(pack("beta", "b1.7.3", true, None));
            two_ready(&mut t);
            assert_eq!(t.s.cards[0].phase, Phase::Ready { focus: 1 });
            // 26.3 opens itself (its own „Otwórz w sieci LAN”): left/right on „Świat” changes nothing.
            t.press(pad(1), NavInput::Move(Dir::Right));
            assert!(
                !t.s.lan && !t.s.request((1, 1)).unwrap().lan,
                "off by default, a split stays on loopback"
            );
            t.s.host_pack = "beta".into();
            assert!(lan_offered(&t.c(), "beta") && !lan_offered(&t.c(), "split"));
            // Player 2 cannot open player 1's game.
            t.press(pad(2), NavInput::Move(Dir::Right));
            assert!(!t.s.lan);
            t.press(pad(1), NavInput::Move(Dir::Right));
            assert!(t.s.lan && t.s.request((1, 1)).unwrap().lan);
            // Joining someone's server opens nothing of ours.
            t.s.world = WorldEntry::Server {
                name: "LAN".into(),
                address: "192.168.1.152:25601".into(),
            };
            assert!(!t.s.request((1, 1)).unwrap().lan);
            t.s.world = WorldEntry::Menu;
            t.press(pad(1), NavInput::Move(Dir::Left));
            assert!(!t.s.lan);
            // Open, then player 1 picks another game: closed again.
            t.press(pad(1), NavInput::Move(Dir::Left));
            assert!(t.s.lan);
            t.press(pad(1), NavInput::Move(Dir::Up));
            t.press(pad(1), Accept);
            let mut picked = Action::None;
            for _ in 0..4 {
                t.press(pad(1), NavInput::Move(Dir::Up));
            }
            if let a @ Action::HostPack(_) = t.press(pad(1), Accept) {
                picked = a;
            }
            assert_eq!(picked, Action::HostPack("split".into()));
            assert!(!t.s.lan);
        });
    }

    #[test]
    fn each_player_plays_his_own_pack_and_jak_gracz_1_follows_player_one() {
        let mut t = T::new(2);
        two_ready(&mut t);
        let r = t.s.request((1280, 800)).unwrap();
        assert_eq!(
            (
                r.players[0].instance.as_str(),
                r.players[1].instance.as_str()
            ),
            ("split", "split"),
            "„Jak gracz 1” by default"
        );
        // Player 2: A on „Paczka”, down to Najlepsza grafika (Jak gracz 1, split, shadery), A.
        t.press(pad(2), Accept);
        t.press(pad(2), NavInput::Move(Dir::Down));
        t.press(pad(2), NavInput::Move(Dir::Down));
        assert_eq!(t.press(pad(2), Accept), Action::None);
        assert_eq!(t.s.cards[1].pack.as_deref(), Some("shadery"));
        // Player 1: up to „Paczka”, A, down to Najlepsza grafika too: the Library follows player 1.
        t.press(pad(1), NavInput::Move(Dir::Up));
        assert_eq!(t.s.cards[0].phase, Phase::Ready { focus: 0 });
        t.press(pad(1), Accept);
        assert_eq!(
            t.s.cards[0].phase,
            Phase::Pack { focus: 0 },
            "player 1's own game, no „Jak gracz 1”"
        );
        t.press(pad(1), NavInput::Move(Dir::Down));
        assert_eq!(t.press(pad(1), Accept), Action::HostPack("shadery".into()));
        // Player 2 back on „Jak gracz 1” follows player 1's new game.
        t.press(pad(2), Accept);
        assert_eq!(
            t.s.cards[1].phase,
            Phase::Pack { focus: 2 },
            "the focus starts on its pick"
        );
        for _ in 0..2 {
            t.press(pad(2), NavInput::Move(Dir::Up));
        }
        t.press(pad(2), Accept);
        assert_eq!(t.s.cards[1].pack, None);
        let r = t.s.request((1280, 800)).unwrap();
        assert_eq!(r.players[0].instance, "shadery");
        assert_eq!(r.players[1].instance, "shadery");
        assert!(!t.s.versions_differ(&t.c()));
    }

    #[test]
    fn a_game_without_pad_support_is_only_the_keyboard_players() {
        let mut t = T::new(2);
        two_ready(&mut t);
        // Player 2 on a pad: „bez obsługi pada” cannot be taken.
        t.press(pad(2), Accept);
        for _ in 0..3 {
            t.press(pad(2), NavInput::Move(Dir::Down));
        }
        assert_eq!(t.s.cards[1].phase, Phase::Pack { focus: 3 });
        assert!(!t.s.can_pick(1, PackLine::Pack(2), &t.c()));
        t.press(pad(2), Accept);
        assert_eq!(t.s.cards[1].pack, None, "refused");
        // A keyboard player 1 may take it; then a pad's „Jak gracz 1” is refused and nothing starts.
        let mut t = T::new(2);
        t.press(Who::Keyboard, Accept);
        t.press(Who::Keyboard, Accept);
        t.press(pad(2), Accept);
        t.press(pad(2), Accept);
        t.press(Who::Keyboard, NavInput::Move(Dir::Up));
        t.press(Who::Keyboard, Accept);
        t.press(Who::Keyboard, NavInput::Move(Dir::Down));
        t.press(Who::Keyboard, NavInput::Move(Dir::Down));
        assert_eq!(
            t.press(Who::Keyboard, Accept),
            Action::HostPack("old".into())
        );
        assert!(t.s.pack_refused(1, &t.c()));
        assert!(!t.s.packs_ok(&t.c()));
        assert!(!t.s.can_pick(1, PackLine::Follow, &t.c()));
        assert_eq!(
            t.press(Who::Keyboard, Menu),
            Action::None,
            "no start while a card cannot play"
        );
        // Player 2 picks a pad game of its own: the start is allowed, and the versions differ.
        t.press(pad(2), Accept);
        t.press(pad(2), NavInput::Move(Dir::Down));
        t.press(pad(2), Accept);
        assert_eq!(t.s.cards[1].pack.as_deref(), Some("split"));
        assert!(t.s.packs_ok(&t.c()));
        assert!(t.s.versions_differ(&t.c()));
        assert_eq!(t.press(Who::Keyboard, Menu), Action::Start);
        let r = t.s.request((1280, 800)).unwrap();
        assert_eq!(r.players[0].instance, "old");
        assert_eq!(r.players[1].instance, "split");
    }

    /// „Nowy świat” goes into the request as itself; a game of another version drops it as it
    /// drops a world of player 1's.
    #[test]
    fn a_new_world_is_asked_for_and_dropped_when_the_versions_differ() {
        let mut t = T::new(2);
        t.worlds = vec![
            WorldEntry::Menu,
            WorldEntry::NewWorld,
            WorldEntry::Server {
                name: "Playergency".into(),
                address: "mc.playergency.com".into(),
            },
        ];
        two_ready(&mut t);
        t.press(pad(1), Accept);
        t.press(pad(1), NavInput::Move(Dir::Down));
        t.press(pad(1), Accept);
        assert_eq!(t.s.world, WorldEntry::NewWorld);
        assert_eq!(
            t.s.request((1280, 800)).unwrap().world,
            SplitWorld::NewWorld
        );
        t.press(pad(2), Accept);
        for _ in 0..4 {
            t.press(pad(2), NavInput::Move(Dir::Down));
        }
        t.press(pad(2), Accept);
        assert!(t.s.versions_differ(&t.c()));
        assert_eq!(t.s.world, WorldEntry::Menu);
    }

    #[test]
    fn different_versions_drop_player_ones_world() {
        let mut t = T::new(2);
        two_ready(&mut t);
        // Player 1 picks its world (on „Świat”: A, down, A).
        t.press(pad(1), Accept);
        t.press(pad(1), NavInput::Move(Dir::Down));
        t.press(pad(1), Accept);
        assert!(matches!(t.s.world, WorldEntry::World { .. }));
        // Player 2 picks a game of another version: the world goes, „Menu gry” stands.
        t.press(pad(2), Accept);
        for _ in 0..4 {
            t.press(pad(2), NavInput::Move(Dir::Down));
        }
        t.press(pad(2), Accept);
        assert_eq!(t.s.cards[1].pack.as_deref(), Some("next"));
        assert!(t.s.versions_differ(&t.c()));
        assert_eq!(t.s.world, WorldEntry::Menu);
    }

    #[test]
    fn the_memory_check_counts_each_players_pack() {
        let mut t = T::new(2);
        two_ready(&mut t);
        let host = pgl_core::HostInfo {
            total_ram_mb: 15_000,
            ..pgl_core::HostInfo::from_sources(|_| None, |_| None, |_| None)
        };
        assert_eq!(
            t.s.heaps(&t.c(), 3072, &host),
            [(3072, false), (3072, false)]
        );
        t.s.cards[1].pack = Some("shadery".into());
        assert_eq!(
            t.s.heaps(&t.c(), 3072, &host),
            [(3072, false), (4096, true)]
        );
        assert!(pgl_core::split::session_fits(
            &t.s.heaps(&t.c(), 3072, &host),
            15_000
        ));
    }

    #[test]
    fn when_player_one_leaves_the_next_keeps_the_game_it_played() {
        let mut t = T::new(2);
        two_ready(&mut t);
        t.s.cards[1].pack = Some("shadery".into());
        t.press(pad(1), Back);
        assert_eq!(t.press(pad(1), Back), Action::HostPack("shadery".into()));
        assert_eq!(t.s.host_pack, "shadery");
        assert_eq!(t.s.cards[0].pack, None);
    }
}
