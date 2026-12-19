//! Sample services for the shell screens: believable, deterministic, in memory. No file is
//! read or written, nothing goes over the network, nobody is signed in. What a real backend
//! would do and these cannot (back up, open a folder, apply a skin) answers as if done, with
//! nothing written; split screen's „Uruchom” stays disabled.

use std::sync::{Mutex, PoisonError};

use super::{
    ContentKind, GameMode, GameVersion, HitPage, Icon, InstalledMod, Instance, Loader, ModFix,
    ModHit, ModPlan, ModProgress, ModSource, ModUpdate, Modpack, Outcome, PackItem, PlanLine,
    RemoveInfo, Server, ServerList, Skin, SkinFile, SkinModel, SkinService, SkinsInfo, SplitScreen,
    SplitStatus, Text, VersionCatalog, VersionKind, World, WorldStore,
};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- mods ----

/// Fifteen mods of a tuned 26.3 Fabric instance, two of them switched off.
pub struct FakeMods {
    installed: Mutex<Vec<InstalledMod>>,
}

fn installed_mod(
    id: &str,
    name: &str,
    version: &str,
    enabled: bool,
    pl: &str,
    en: &str,
) -> InstalledMod {
    InstalledMod {
        id: id.into(),
        name: name.into(),
        version: version.into(),
        enabled,
        summary: Text::new(pl, en),
        kind: ContentKind::Mod,
        local: false,
        icon: Some(format!("{SAMPLE_ICON}{id}")),
        other_version: false,
        loaded: None,
        beta: false,
        previous: None,
        in_use: None,
        project: Some(sample_project(id).into()),
        pending: false,
    }
}

/// The Modrinth project of a sample mod: the ready packs' ids where the pack lists it (so a ready pack's view in the
/// samples has some of its items installed and the rest „jeszcze nie zainstalowane”), else the sample's own id.
fn sample_project(id: &str) -> &str {
    match id {
        "fabric-api" => "P7dR8mSH",
        "sodium" => "AANobbMI",
        "lithium" => "gvQqBUqZ",
        "iris" => "YL57xq9U",
        "modmenu" => "mOgUt4GM",
        "xaeros-minimap" => "1bokaNcj",
        "appleskin" => "EsAfCjCV",
        "jade" => "nvQzSEkH",
        "entityculling" => "NNAgCjsB",
        "immediatelyfast" => "5ZwdcRci",
        "ferritecore" => "uXXizFIs",
        "zoomify" => "w7ThoJFB",
        "voicechat" => "9eGKb6K1",
        other => other,
    }
}

/// The samples' icon addresses: [`FakeMods::icon`] draws a plain tile in a colour of the name.
pub const SAMPLE_ICON: &str = "sample:";

impl Default for FakeMods {
    fn default() -> Self {
        let m = installed_mod;
        Self {
            installed: Mutex::new(vec![
                m(
                    "fabric-api",
                    "Fabric API",
                    "0.139.4",
                    true,
                    "Biblioteka, której potrzebuje większość modów",
                    "The library most mods need",
                ),
                m(
                    "sodium",
                    "Sodium",
                    "0.7.3",
                    true,
                    "Znacznie szybsze renderowanie",
                    "Much faster rendering",
                ),
                m(
                    "lithium",
                    "Lithium",
                    "0.20.1",
                    true,
                    "Szybsza logika świata",
                    "Faster world logic",
                ),
                m(
                    "iris",
                    "Iris Shaders",
                    "1.10.2",
                    true,
                    "Shadery działające z Sodium",
                    "Shaders that work with Sodium",
                ),
                m(
                    "modmenu",
                    "Mod Menu",
                    "16.0.0",
                    true,
                    "Lista modów w menu gry",
                    "A list of mods in the game menu",
                ),
                // Made for the game version before a change: the row says so.
                InstalledMod {
                    other_version: true,
                    ..m(
                        "xaeros-minimap",
                        "Xaero's Minimap",
                        "25.3.1",
                        true,
                        "Minimapa w rogu ekranu",
                        "A minimap in the corner",
                    )
                },
                m(
                    "appleskin",
                    "AppleSkin",
                    "3.0.7",
                    true,
                    "Głód i nasycenie na pasku",
                    "Hunger and saturation on the bar",
                ),
                m(
                    "jade",
                    "Jade",
                    "20.1.0",
                    true,
                    "Podpowiedź, na co patrzysz",
                    "Shows what you are looking at",
                ),
                m(
                    "entityculling",
                    "Entity Culling",
                    "1.9.1",
                    true,
                    "Nie rysuje tego, czego nie widać",
                    "Skips what cannot be seen",
                ),
                m(
                    "immediatelyfast",
                    "ImmediatelyFast",
                    "1.6.8",
                    true,
                    "Szybsze rysowanie interfejsu",
                    "Faster interface drawing",
                ),
                m(
                    "ferritecore",
                    "FerriteCore",
                    "8.0.2",
                    true,
                    "Mniej zajętej pamięci",
                    "Less memory used",
                ),
                m(
                    "zoomify",
                    "Zoomify",
                    "2.15.0",
                    false,
                    "Przybliżenie widoku klawiszem",
                    "Zoom with a key",
                ),
                m(
                    "continuity",
                    "Continuity",
                    "3.0.1",
                    false,
                    "Połączone tekstury szkła",
                    "Connected glass textures",
                ),
                m(
                    "voicechat",
                    "Simple Voice Chat",
                    "2.6.4",
                    true,
                    "Czat głosowy w grze",
                    "Voice chat in game",
                ),
                m(
                    "krypton",
                    "Krypton",
                    "0.2.9",
                    true,
                    "Lżejszy ruch sieciowy",
                    "Lighter network traffic",
                ),
            ]),
        }
    }
}

fn hit(id: &str, name: &str, author: &str, downloads: u64, pl: &str, en: &str) -> ModHit {
    ModHit {
        id: id.into(),
        name: name.into(),
        author: author.into(),
        downloads,
        summary: Text::new(pl, en),
        installed: false,
        icon: Some(format!("{SAMPLE_ICON}{id}")),
    }
}

/// The browse tab's catalogue: the most popular first.
fn catalogue() -> Vec<ModHit> {
    vec![
        hit(
            "fabric-api",
            "Fabric API",
            "modmuss50",
            142_000_000,
            "Biblioteka, której potrzebuje większość modów",
            "The library most mods need",
        ),
        hit(
            "sodium",
            "Sodium",
            "jellysquid3",
            98_400_000,
            "Znacznie szybsze renderowanie",
            "Much faster rendering",
        ),
        hit(
            "iris",
            "Iris Shaders",
            "coderbot",
            61_200_000,
            "Shadery działające z Sodium",
            "Shaders that work with Sodium",
        ),
        hit(
            "voxy",
            "Voxy",
            "Cortex",
            18_900_000,
            "Widok na wiele kilometrów",
            "See for kilometres",
        ),
        hit(
            "waystones",
            "Waystones",
            "BlayTheNinth",
            15_300_000,
            "Kamienie do szybkiej podróży",
            "Stones for quick travel",
        ),
        hit(
            "farmers-delight",
            "Farmer's Delight",
            "vectorwing",
            12_700_000,
            "Gotowanie i nowe uprawy",
            "Cooking and new crops",
        ),
        hit(
            "chat-heads",
            "Chat Heads",
            "dzwdz",
            9_800_000,
            "Twarze graczy przy wiadomościach",
            "Player faces beside messages",
        ),
        hit(
            "betterf3",
            "BetterF3",
            "cominixo",
            7_100_000,
            "Czytelny ekran F3",
            "A readable F3 screen",
        ),
        hit(
            "puzzle",
            "Puzzle",
            "Motschen",
            4_400_000,
            "Ustawienia wyglądu w jednym miejscu",
            "Look settings in one place",
        ),
        hit(
            "debugify",
            "Debugify",
            "isXander",
            3_900_000,
            "Poprawki błędów gry",
            "Fixes for game bugs",
        ),
    ]
}

/// A shader pack and a resource pack beside the mods, one of them placed by hand.
fn other_kinds() -> Vec<InstalledMod> {
    vec![
        InstalledMod {
            kind: ContentKind::Shader,
            in_use: Some(1),
            ..installed_mod(
                "ComplementaryReimagined_r5.6.zip",
                "Complementary Reimagined",
                "r5.6",
                true,
                "Ciepłe światło i woda",
                "Warm light and water",
            )
        },
        InstalledMod {
            kind: ContentKind::ResourcePack,
            local: true,
            in_use: Some(1),
            ..installed_mod(
                "moj-pakiet.zip",
                "moj-pakiet.zip",
                "",
                true,
                "własny plik",
                "own file",
            )
        },
        // Two from Modrinth: one switched on below the player's own, one off (the order buttons' shots).
        InstalledMod {
            kind: ContentKind::ResourcePack,
            in_use: Some(2),
            ..installed_mod(
                "FreshAnimations_v1.11.2.zip",
                "Fresh Animations",
                "1.11.2",
                true,
                "Modrinth",
                "Modrinth",
            )
        },
        InstalledMod {
            kind: ContentKind::ResourcePack,
            ..installed_mod(
                "Stay_True_1.21.zip",
                "Stay True",
                "1.21",
                false,
                "Modrinth",
                "Modrinth",
            )
        },
    ]
}

/// The shader packs' catalogue.
fn shader_catalogue() -> Vec<ModHit> {
    vec![
        hit(
            "complementary-reimagined",
            "Complementary Reimagined",
            "EminGT",
            9_800_000,
            "Ciepłe światło i woda",
            "Warm light and water",
        ),
        hit(
            "bsl-shaders",
            "BSL Shaders",
            "capttatsu",
            8_100_000,
            "Klasyczne, jasne shadery",
            "Classic, bright shaders",
        ),
        hit(
            "makeup-ultra-fast-shaders",
            "MakeUp - Ultra Fast",
            "XavierFST",
            18_900_000,
            "Lekkie shadery na słabszy sprzęt",
            "Light shaders for weaker hardware",
        ),
    ]
}

impl FakeMods {
    fn all(&self) -> Vec<InstalledMod> {
        let mut all = lock(&self.installed).clone();
        all.extend(other_kinds());
        all
    }
}

impl ModSource for FakeMods {
    /// A mod that needs another Fabric: the change to the sample list's newest that fits (0.20.4); one that wants an
    /// older Fabric than another mod allows (a `<` range): the conflict's line.
    fn fixes(
        &self,
        _instance: &str,
        findings: &[pgl_core::modcheck::Finding],
    ) -> Result<Vec<ModFix>, String> {
        use pgl_core::modcheck::{Finding, GamePart};
        Ok((findings.iter())
            .find_map(|f| match f {
                Finding::Game {
                    part: GamePart::Loader,
                    predicate,
                    ..
                } if predicate.starts_with('<') => Some(ModFix::LoaderConflict(Text::new(
                    "Sodium wymaga Fabric co najmniej 0.20.0, a\u{a0}Starlight działa tylko do Fabric 0.19.5. \
                     Żadna wersja Fabric nie pasuje do obu.",
                    "Sodium needs Fabric 0.20.0 or newer, and Starlight works only up to Fabric 0.19.5. No Fabric \
                     version fits both.",
                ))),
                Finding::Game {
                    part: GamePart::Loader,
                    ..
                } => Some(ModFix::ChangeLoader {
                    loader: "Fabric".into(),
                    to: "0.20.4".into(),
                }),
                _ => None,
            })
            .into_iter()
            .collect())
    }

    fn installed(&self, _instance: &str, kind: ContentKind) -> Result<Vec<InstalledMod>, String> {
        Ok(self.all().into_iter().filter(|m| m.kind == kind).collect())
    }

    /// A sample file is added as an own file (the demo, the shots).
    fn add_file(&self, _instance: &str, path: &std::path::Path) -> Outcome {
        let name =
            (path.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if name.is_empty() || lock(&self.installed).iter().any(|m| m.id == name) {
            return Outcome::Failed(format!("„{name}” już jest w\u{a0}modach tej gry."));
        }
        let mut m = installed_mod(&name, &name, "", true, "własny plik", "own file");
        m.local = true;
        m.icon = None;
        lock(&self.installed).push(m);
        Outcome::Done
    }

    /// Two sample jars of a Downloads folder.
    fn mod_files(&self) -> Result<Vec<super::ModFile>, String> {
        let dir = std::path::Path::new("/home/gracz/Pobrane");
        Ok(vec![
            super::ModFile::of(dir.join("lithium-fabric-0.18.1.jar"), 734_003),
            super::ModFile::of(dir.join("moj-mod-1.0.jar"), 41_882),
        ])
    }

    fn set_enabled(&self, _instance: &str, id: &str, on: bool) -> Outcome {
        match lock(&self.installed).iter_mut().find(|m| m.id == id) {
            Some(m) => {
                m.enabled = on;
                Outcome::Done
            }
            None => Outcome::Failed(format!("{id}?")),
        }
    }

    /// The samples' switched-on resource packs swap places (in the game's order, top first).
    fn order_pack(&self, _instance: &str, id: &str, up: bool) -> Outcome {
        let mut all = lock(&self.installed);
        let Some(place) = (all.iter()).find(|m| m.id == id).and_then(|m| m.in_use) else {
            return Outcome::Failed(format!("{id}?"));
        };
        let other = if up {
            place.saturating_sub(1)
        } else {
            place + 1
        };
        let kind = ContentKind::ResourcePack;
        // At an end already: nothing moves (as the real list).
        if !all
            .iter()
            .any(|m| m.kind == kind && m.in_use == Some(other))
        {
            return Outcome::Done;
        }
        for m in all.iter_mut().filter(|m| m.kind == kind) {
            if m.id == id {
                m.in_use = Some(other);
            } else if m.in_use == Some(other) {
                m.in_use = Some(place);
            }
        }
        all.sort_by_key(|m| (m.kind != kind, m.in_use.unwrap_or(u32::MAX)));
        Outcome::Done
    }

    /// Fabric API is what the others need; Sodium leaves Indium behind.
    fn plan_remove(&self, _instance: &str, id: &str) -> Result<RemoveInfo, String> {
        let m = (self.all().into_iter())
            .find(|m| m.id == id)
            .ok_or_else(|| format!("{id}?"))?;
        Ok(RemoveInfo {
            needed_by: if id == "fabric-api" {
                vec!["Mod Menu".into(), "Simple Voice Chat".into()]
            } else {
                Vec::new()
            },
            orphans: if id == "sodium" {
                vec!["Indium".into()]
            } else {
                Vec::new()
            },
            id: m.id,
            name: m.name,
        })
    }

    fn remove(&self, _instance: &str, id: &str, _with_orphans: bool) -> Outcome {
        lock(&self.installed).retain(|m| m.id != id);
        Outcome::Done
    }

    fn updates(&self, _instance: &str) -> Result<Vec<ModUpdate>, String> {
        Ok(vec![ModUpdate {
            id: "sodium".into(),
            version: "0.7.4".into(),
            held: None,
        }])
    }

    fn update(&self, _instance: &str, _ids: &[String], progress: &dyn Fn(ModProgress)) -> Outcome {
        progress(ModProgress { done: 1, total: 1 });
        Outcome::Done
    }

    fn search(
        &self,
        _instance: &str,
        kind: ContentKind,
        query: &str,
        offset: u32,
    ) -> Result<HitPage, String> {
        let installed = self.all();
        let q = query.to_lowercase();
        let list = match kind {
            ContentKind::Mod => catalogue(),
            ContentKind::Shader => shader_catalogue(),
            ContentKind::ResourcePack => Vec::new(),
        };
        let hits: Vec<ModHit> = list
            .into_iter()
            .filter(|h| {
                q.is_empty()
                    || h.name.to_lowercase().contains(&q)
                    || h.summary.pl.to_lowercase().contains(&q)
                    || h.summary.en.to_lowercase().contains(&q)
            })
            .map(|h| ModHit {
                installed: installed.iter().any(|m| m.id == h.id || m.name == h.name),
                ..h
            })
            .collect();
        Ok(HitPage {
            total: hits.len() as u32,
            hits: hits.into_iter().skip(offset as usize).collect(),
        })
    }

    /// The hit with Fabric API beside it; a shader pack with the offer of Iris and Sodium.
    fn plan(&self, _instance: &str, kind: ContentKind, id: &str) -> Result<ModPlan, String> {
        let hit = (catalogue().into_iter().chain(shader_catalogue()))
            .find(|h| h.id == id)
            .ok_or_else(|| format!("{id}?"))?;
        let line = |name: &str, version: &str, dependency| PlanLine {
            name: name.into(),
            version: version.into(),
            dependency,
        };
        let shader = kind == ContentKind::Shader;
        Ok(ModPlan {
            token: 1,
            items: vec![line(&hit.name, "1.0.0", false)],
            already: if shader {
                Vec::new()
            } else {
                vec!["Fabric API".into()]
            },
            problems: Vec::new(),
            offer: shader.then(|| {
                vec![
                    line("Iris Shaders", "1.10.2", false),
                    line("Sodium", "0.7.3", true),
                ]
            }),
            name: hit.name,
            kind,
        })
    }

    fn install(
        &self,
        _instance: &str,
        _token: u64,
        _with_offer: bool,
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        progress(ModProgress { done: 1, total: 2 });
        progress(ModProgress { done: 2, total: 2 });
        Outcome::Done
    }

    fn install_pack(
        &self,
        _instance: &str,
        items: &[PackItem],
        progress: &dyn Fn(ModProgress),
    ) -> Outcome {
        progress(ModProgress {
            done: items.len(),
            total: items.len(),
        });
        Outcome::Done
    }

    /// The samples' packs are up to date already: nothing to do.
    fn sync_pack(&self, _: &str, _: &[PackItem], _: &dyn Fn(ModProgress)) -> Outcome {
        Outcome::Done
    }

    /// The samples have no pictures of their own: a plain tile in a colour made from the sample's name, a lighter
    /// square in its middle (`None` for any other address, as Modrinth's client refuses another host).
    fn icon(&self, url: &str) -> Option<Icon> {
        let name = url.strip_prefix(SAMPLE_ICON)?;
        let h = name.bytes().fold(0x811c_9dc5_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16_777_619)
        });
        let [r, g, b] = [
            (h >> 16) as u8 | 0x40,
            (h >> 8) as u8 | 0x40,
            h as u8 | 0x40,
        ];
        let side = super::ICON_PX;
        let mut bgra = Vec::with_capacity((side * side * 4) as usize);
        for y in 0..side {
            for x in 0..side {
                let inner = (12..36).contains(&x) && (12..36).contains(&y);
                let k = if inner { 1.3 } else { 1.0 };
                let lift = |c: u8| ((f32::from(c) * k).min(255.0)) as u8;
                bgra.extend([lift(b), lift(g), lift(r), 255]);
            }
        }
        Some(Icon { size: side, bgra })
    }
}

// ---- servers ----

/// Each game's list: „Moja gra” has two Playergency servers (listed in the middle, so the screen's ordering is
/// what puts them first) and the family's own, „Przygoda” one, the others none (Serwery lists every game).
pub struct FakeServers {
    servers: Mutex<std::collections::HashMap<String, Vec<Server>>>,
    /// How many servers of removed games are kept (a sample with „Dodaj z zachowanych”).
    kept: usize,
}

impl FakeServers {
    pub fn with_kept(mut self, kept: usize) -> Self {
        self.kept = kept;
        self
    }
}

fn server(
    id: &str,
    name: &str,
    address: &str,
    pinned: bool,
    ping: Option<u32>,
    players: Option<(u32, u32)>,
) -> Server {
    Server {
        id: id.into(),
        name: name.into(),
        address: address.into(),
        pinned,
        ping_ms: ping,
        players,
        pinging: false,
    }
}

impl Default for FakeServers {
    fn default() -> Self {
        let main = vec![
            server(
                "home",
                "Serwer domowy",
                "192.168.1.20:25565",
                false,
                Some(2),
                Some((1, 8)),
            ),
            server(
                "pg-survival",
                "Playergency – Survival",
                "mc.playergency.com",
                true,
                Some(18),
                Some((37, 200)),
            ),
            server(
                "pg-lobby",
                "Playergency – Lobby",
                "lobby.playergency.com",
                true,
                Some(19),
                Some((12, 100)),
            ),
            server(
                "creative",
                "Kreatywny u Kuby",
                "kuba.example.org",
                false,
                Some(41),
                Some((0, 10)),
            ),
            server(
                "old",
                "Stary świat z wakacji",
                "wakacje.example.net:25570",
                false,
                None,
                None,
            ),
        ];
        let friends = vec![server(
            "pg-survival",
            "Playergency – Survival",
            "mc.playergency.com",
            true,
            Some(18),
            Some((37, 200)),
        )];
        Self {
            kept: 0,
            servers: Mutex::new(
                [
                    ("main".to_string(), main),
                    ("przygoda".to_string(), friends),
                ]
                .into_iter()
                .collect(),
            ),
        }
    }
}

/// Each game's sample list (none for a game not named).
impl ServerList for FakeServers {
    fn kept(&self) -> Vec<(String, String)> {
        (0..self.kept)
            .map(|i| (format!("Zachowany {i}"), format!("kept{i}.example.com")))
            .collect()
    }
    fn servers(&self, instance: &str) -> Result<Vec<Server>, String> {
        Ok(lock(&self.servers)
            .get(instance)
            .cloned()
            .unwrap_or_default())
    }
    fn add(&self, instance: &str, name: &str, address: &str) -> Outcome {
        let mut all = lock(&self.servers);
        let servers = all.entry(instance.to_string()).or_default();
        let id = (servers.len()..)
            .map(|n| format!("added-{n}"))
            .find(|id| !servers.iter().any(|s| s.id == *id))
            .unwrap_or_default();
        servers.push(server(
            &id,
            name,
            address,
            crate::library::servers::pinned(address),
            None,
            None,
        ));
        Outcome::Done
    }
    fn edit(&self, instance: &str, id: &str, name: &str, address: &str) -> Outcome {
        let mut all = lock(&self.servers);
        match (all.get_mut(instance).into_iter().flatten()).find(|s| s.id == id) {
            Some(s) => {
                (s.name, s.address) = (name.into(), address.into());
                Outcome::Done
            }
            None => Outcome::Failed("Nie ma takiego serwera.".into()),
        }
    }
    fn remove(&self, instance: &str, id: &str) -> Outcome {
        if let Some(list) = lock(&self.servers).get_mut(instance) {
            list.retain(|s| s.id != id);
        }
        Outcome::Done
    }
}

// ---- worlds ----

/// Each game's worlds: „Moja gra” has the samples, the others none until one is copied there.
pub struct FakeWorlds {
    worlds: Mutex<std::collections::HashMap<String, Vec<World>>>,
}

fn world(id: &str, name: &str, mode: GameMode, days: Option<u32>, size_mb: u32) -> World {
    World {
        id: id.into(),
        name: name.into(),
        mode,
        last_played_days: days,
        size_mb,
        minecraft: "26.3".into(),
        linked: false,
        storage: Some(19133),
    }
}

/// The sample instances: ours (where the worlds are) and three of ready packs, older ones
/// among them, so the warning before an older version can be seen.
pub fn instances() -> Vec<Instance> {
    let instance = |id: &str, pl: &str, en: &str, minecraft: &str, loader| Instance {
        id: id.into(),
        name: Text::new(pl, en),
        minecraft: minecraft.into(),
        loader,
        mods: 3,
        last_played: None,
        pack: None,
        own: false,
        pad: (minecraft == "26.3").then_some(true),
        split: (minecraft == "26.3").then_some(true),
        voice_chat: false,
        retired_note: false,
        follows: None,
        neoforge_beta: false,
        moved_note: None,
        made: true,
        icon: Default::default(),
    };
    vec![
        instance("main", "Moja gra", "My game", "26.3", Loader::Fabric),
        instance(
            "optymalizacja",
            "Szybka gra",
            "Fast game",
            "26.3",
            Loader::Fabric,
        ),
        instance(
            "przygoda",
            "Przygoda z\u{a0}przyjaciółmi",
            "Adventure with friends",
            "1.21.4",
            Loader::Fabric,
        ),
        instance(
            "klasyka",
            "Klasyka 1.8",
            "Classic 1.8",
            "1.8.9",
            Loader::Vanilla,
        ),
    ]
}

impl Default for FakeWorlds {
    fn default() -> Self {
        let main = vec![
            world("nowy-swiat", "Nowy świat", GameMode::Survival, Some(0), 312),
            world(
                "zamek",
                "Zamek nad rzeką",
                GameMode::Creative,
                Some(2),
                1_480,
            ),
            world(
                "hardcore-3",
                "Hardcore #3",
                GameMode::Hardcore,
                Some(14),
                96,
            ),
            World {
                minecraft: "1.21.4".into(),
                ..world(
                    "labirynt",
                    "Mapa przygodowa – Labirynt",
                    GameMode::Adventure,
                    None,
                    88,
                )
            },
            world(
                "redstone",
                "Test redstone",
                GameMode::Creative,
                Some(40),
                24,
            ),
        ];
        Self {
            worlds: Mutex::new([("main".to_string(), main)].into_iter().collect()),
        }
    }
}

impl WorldStore for FakeWorlds {
    /// Four screenshots of every game, drawn as sky over grass (the demo, the shots).
    fn shots(&self, _instance: &str) -> Result<Vec<super::Shot>, String> {
        Ok([
            ("2026-12-12_18.45.02.png", "2026-12-12 18:45"),
            ("2026-12-10_21.03.40.png", "2026-12-10 21:03"),
            ("2026-12-05_09.12.33.png", "2026-12-05 09:12"),
            ("2026-11-28_16.30.11.png", "2026-11-28 16:30"),
        ]
        .into_iter()
        .map(|(name, made)| super::Shot {
            name: name.to_string(),
            size: 3_412_118,
            made: made.to_string(),
        })
        .collect())
    }
    fn shot_picture(
        &self,
        _instance: &str,
        name: &str,
        w: u32,
        h: u32,
    ) -> Option<super::addgame::Picture> {
        // Each its own hour of the day: the sky's colour from the name.
        let tint = name
            .bytes()
            .fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)))
            % 96;
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for _ in 0..w {
                let (r, g, b) = if y * 3 < h * 2 {
                    (90 + tint, 150 + tint / 2, 230)
                } else {
                    (70, 140 + tint / 3, 50)
                };
                bgra.extend_from_slice(&[b as u8, g as u8, r as u8, 255]);
            }
        }
        Some(super::addgame::Picture { w, h, bgra })
    }
    fn delete_shot(&self, _instance: &str, _name: &str) -> Outcome {
        Outcome::Done
    }
    fn open_shots(&self, _instance: &str) -> Outcome {
        Outcome::Done
    }
    fn open_game(&self, _instance: &str) -> Outcome {
        Outcome::Done
    }
    /// Two copies of every world (the demo, the shots).
    fn backups(&self, instance: &str, world: &str) -> Result<Vec<super::Backup>, String> {
        let dir =
            std::path::Path::new("/home/gracz/.local/share/playergency/backups").join(instance);
        Ok([
            ("20261212-184502", "2026-12-12 18:45", 48_234_112),
            ("20261205-091233", "2026-12-05 09:12", 45_100_877),
        ]
        .into_iter()
        .map(|(stamp, made, size)| {
            let name = format!("{world}-{stamp}.zip");
            super::Backup {
                path: dir.join(&name),
                name,
                world: world.to_string(),
                size,
                made: made.to_string(),
            }
        })
        .collect())
    }
    fn restore_backup(&self, _instance: &str, _path: &std::path::Path) -> Outcome {
        Outcome::Done
    }
    fn delete_backup(&self, _instance: &str, _path: &std::path::Path) -> Outcome {
        Outcome::Done
    }

    fn worlds(&self, instance: &str) -> Result<Vec<World>, String> {
        Ok(lock(&self.worlds)
            .get(instance)
            .cloned()
            .unwrap_or_default())
    }
    fn open_folder(&self, _instance: &str, _id: &str) -> Outcome {
        Outcome::Done
    }
    /// Says where a real backup would go; nothing is written.
    fn back_up(&self, instance: &str, id: &str) -> Outcome {
        Outcome::Saved(format!("instances/{instance}/backups/{id}.zip").into())
    }
    /// A world that is there is "kept" under its id (the samples list no kept worlds); one that is not fails, as the
    /// real one does.
    fn keep(&self, instance: &str, id: &str) -> Result<String, String> {
        let there = (lock(&self.worlds).get(instance).into_iter().flatten()).any(|w| w.id == id);
        there
            .then(|| id.to_string())
            .ok_or_else(|| "Nie ma takiego świata.".to_string())
    }
    fn delete(&self, instance: &str, id: &str) -> Outcome {
        if let Some(list) = lock(&self.worlds).get_mut(instance) {
            list.retain(|w| w.id != id);
        }
        Outcome::Done
    }
    fn copy_to(&self, instance: &str, id: &str, target: &str) -> Outcome {
        let mut all = lock(&self.worlds);
        let found = (all.get(instance).into_iter().flatten())
            .find(|w| w.id == id)
            .cloned();
        match found {
            Some(w) => {
                all.entry(target.to_string()).or_default().push(w);
                Outcome::Done
            }
            None => Outcome::Failed("Nie ma takiego świata.".into()),
        }
    }
    fn move_to(&self, instance: &str, id: &str, target: &str) -> Outcome {
        match self.copy_to(instance, id, target) {
            Outcome::Done => self.delete(instance, id),
            other => other,
        }
    }
    fn rename(&self, instance: &str, id: &str, name: &str) -> Outcome {
        let mut all = lock(&self.worlds);
        match (all.get_mut(instance).into_iter().flatten()).find(|w| w.id == id) {
            Some(w) => {
                w.name = name.to_string();
                Outcome::Done
            }
            None => Outcome::Failed("Nie ma takiego świata.".into()),
        }
    }
}

// ---- instances ----

/// The sample instances; a pack installed adds one, a removal takes it away.
pub struct FakeInstances {
    list: Mutex<Vec<Instance>>,
    /// The kept Modrinth icons by game, as the real store keeps them apart from the player's pick.
    modrinth: Mutex<std::collections::HashMap<String, super::IconPixels>>,
}

impl Default for FakeInstances {
    fn default() -> Self {
        Self::with(instances())
    }
}

impl FakeInstances {
    /// These instances instead of the samples (none: every game removed).
    pub fn with(list: Vec<Instance>) -> Self {
        Self {
            list: Mutex::new(list),
            modrinth: Mutex::default(),
        }
    }
}

impl crate::library::instances::InstanceStore for FakeInstances {
    fn instances(&self) -> Result<Vec<Instance>, String> {
        Ok(lock(&self.list).clone())
    }
    fn create(&self, pack: &Modpack, _: Option<String>) -> Result<String, String> {
        let mut list = lock(&self.list);
        let taken: Vec<String> = list.iter().map(|i| i.id.clone()).collect();
        let id = pgl_core::instance::new_id(&pack.id, &taken);
        list.push(Instance {
            id: id.clone(),
            name: pack.title.clone(),
            minecraft: pack.minecraft.clone(),
            loader: pack.loader,
            mods: pack.mods,
            last_played: None,
            pack: Some(pack.id.clone()),
            own: false,
            pad: (pack.minecraft == "26.3").then_some(true),
            split: (pack.minecraft == "26.3").then_some(true),
            voice_chat: true,
            retired_note: false,
            follows: None,
            neoforge_beta: false,
            moved_note: None,
            made: true,
            icon: Default::default(),
        });
        Ok(id)
    }
    fn create_own(
        &self,
        title: &str,
        minecraft: &str,
        loader: Loader,
        version: Option<String>,
    ) -> Result<String, String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("Podaj nazwę gry.".into());
        }
        let mut list = lock(&self.list);
        let taken: Vec<String> = list.iter().map(|i| i.id.clone()).collect();
        let id = pgl_core::instance::new_id(title, &taken);
        let fits = matches!(loader, Loader::Fabric | Loader::Vanilla)
            && pgl_core::pad::applies(minecraft, version.as_deref());
        // As the real store: the loader with its version (Ornithe's before 1.14 is Fabric's), vanilla without.
        let loader = match (loader, &version) {
            (_, None) => Loader::Vanilla,
            (
                Loader::Quilt
                | Loader::NeoForge
                | Loader::Forge
                | Loader::LegacyFabric
                | Loader::Babric,
                Some(_),
            ) => loader,
            (_, Some(_)) => Loader::Fabric,
        };
        list.push(Instance {
            id: id.clone(),
            name: Text::new(title, title),
            minecraft: minecraft.into(),
            loader,
            mods: 0,
            last_played: None,
            pack: None,
            own: true,
            pad: fits.then_some(true),
            split: fits.then_some(true),
            voice_chat: true,
            retired_note: false,
            follows: None,
            neoforge_beta: false,
            moved_note: None,
            made: true,
            icon: Default::default(),
        });
        Ok(id)
    }
    fn set_pad(&self, id: &str, on: bool) -> Outcome {
        let mut list = lock(&self.list);
        match list.iter_mut().find(|i| i.id == id) {
            Some(Instance { pad: Some(p), .. }) => {
                *p = on;
                Outcome::Done
            }
            _ => Outcome::Failed("Playergency Pad nie działa w tej grze.".into()),
        }
    }
    /// A colour as the real store keeps it; a picture read as the real store reads it (cropped and scaled), kept in
    /// memory.
    fn set_icon(&self, id: &str, icon: &super::IconPick) -> Outcome {
        let made = match icon {
            super::IconPick::Colour(c) => match crate::theme::icon_colour(c) {
                Some(colour) => super::PackIcon::Colour(colour.id),
                None => return Outcome::Failed(format!("Nie ma koloru {c}.")),
            },
            super::IconPick::File(path) => match super::instances::logo_from_file(path) {
                Ok(img) => {
                    super::PackIcon::Custom(super::IconPixels(std::sync::Arc::new(img.into_raw())))
                }
                Err(why) => return Outcome::Failed(format!("Nie udało się zmienić ikony: {why}")),
            },
            super::IconPick::Modrinth => match lock(&self.modrinth).get(id) {
                Some(px) => super::PackIcon::Custom(px.clone()),
                None => {
                    return Outcome::Failed("Nie udało się zmienić ikony: no Modrinth icon".into());
                }
            },
        };
        let mut list = lock(&self.list);
        match list.iter_mut().find(|i| i.id == id && i.pack.is_none()) {
            Some(inst) => {
                inst.icon = made;
                Outcome::Done
            }
            None => Outcome::Failed("Ikonę mają tylko własne gry.".into()),
        }
    }
    /// Kept apart; worn while the game has no pick of its own (the default icon, or the Modrinth one before).
    fn keep_modrinth_icon(&self, id: &str, icon: &super::instances::ModrinthIcon) -> Outcome {
        let old = lock(&self.modrinth).insert(id.to_string(), icon.pixels.clone());
        let mut list = lock(&self.list);
        match list.iter_mut().find(|i| i.id == id) {
            Some(inst) => {
                let worn = match &inst.icon {
                    super::PackIcon::Default => true,
                    super::PackIcon::Custom(px) => old.as_ref() == Some(px),
                    super::PackIcon::Colour(_) => false,
                };
                if worn {
                    inst.icon = super::PackIcon::Custom(icon.pixels.clone());
                }
                Outcome::Done
            }
            None => Outcome::Failed("Nie ma takiej gry.".into()),
        }
    }
    fn modrinth_icon(&self, id: &str) -> Option<(super::IconPixels, bool)> {
        let px = lock(&self.modrinth).get(id).cloned()?;
        let worn = (lock(&self.list).iter())
            .any(|i| i.id == id && i.icon == super::PackIcon::Custom(px.clone()));
        Some((px, worn))
    }
    fn set_split(&self, id: &str, on: bool) -> Outcome {
        let mut list = lock(&self.list);
        match list.iter_mut().find(|i| i.id == id) {
            Some(Instance { split: Some(p), .. }) => {
                *p = on;
                Outcome::Done
            }
            _ => Outcome::Failed("Podzielony ekran nie działa w tej grze.".into()),
        }
    }
    fn remove(&self, id: &str) -> Outcome {
        lock(&self.list).retain(|i| i.id != id);
        Outcome::Done
    }
    fn duplicate(&self, id: &str, _worlds: bool) -> Result<String, String> {
        let mut list = lock(&self.list);
        let from = (list.iter().find(|i| i.id == id).cloned()).ok_or("Nie ma takiej gry.")?;
        let title = format!("{} (kopia)", from.name.pl);
        let taken: Vec<String> = list.iter().map(|i| i.id.clone()).collect();
        let new = pgl_core::instance::new_id(&title, &taken);
        list.push(Instance {
            id: new.clone(),
            name: Text::new(&title, format!("{} (copy)", from.name.en)),
            own: true,
            pack: None,
            last_played: None,
            ..from
        });
        Ok(new)
    }

    fn copy_own(&self, id: &str) -> Result<String, String> {
        let mut list = lock(&self.list);
        let from = (list.iter().find(|i| i.id == id).cloned()).ok_or("Nie ma takiej gry.")?;
        let title = format!("{} (moja)", from.name.pl);
        let taken: Vec<String> = list.iter().map(|i| i.id.clone()).collect();
        let new = pgl_core::instance::new_id(&title, &taken);
        list.push(Instance {
            id: new.clone(),
            name: Text::new(&title, format!("{} (mine)", from.name.en)),
            own: true,
            pack: None,
            last_played: None,
            ..from
        });
        Ok(new)
    }
}

// ---- versions ----

/// The instance starts on 26.3 with Fabric, as the real default instance does.
pub struct FakeVersions {
    current: Mutex<(String, Loader)>,
}

impl Default for FakeVersions {
    fn default() -> Self {
        Self {
            current: Mutex::new(("26.3".into(), Loader::Fabric)),
        }
    }
}

const BETAS: [(&str, &str); 2] = [("b1.7.3", "2011-07-07"), ("b1.6.6", "2011-05-30")];
const ALPHAS: [(&str, &str); 1] = [("a1.2.6", "2010-12-02")];

const RELEASES: [(&str, &str); 14] = [
    ("26.3", "2026-10-21"),
    ("26.2", "2026-07-14"),
    ("26.1", "2026-03-24"),
    ("1.21.11", "2025-12-09"),
    ("1.21.10", "2025-10-07"),
    ("1.21.8", "2025-07-17"),
    ("1.21.4", "2024-12-03"),
    ("1.20.6", "2024-04-29"),
    ("1.20.1", "2023-06-12"),
    ("1.19.4", "2023-03-14"),
    ("1.18.2", "2022-02-28"),
    ("1.16.5", "2021-01-15"),
    ("1.12.2", "2017-09-18"),
    ("1.8.9", "2015-12-09"),
];

const SNAPSHOTS: [(&str, &str); 4] = [
    ("26.4-snapshot-3", "2026-11-18"),
    ("26.4-snapshot-2", "2026-11-11"),
    ("26.4-snapshot-1", "2026-11-04"),
    ("26.3-rc-1", "2026-10-14"),
];

impl VersionCatalog for FakeVersions {
    fn versions(&self) -> Result<Vec<GameVersion>, String> {
        let v = |kind| {
            move |(id, released): &(&str, &str)| GameVersion {
                id: (*id).into(),
                kind,
                released: (*released).into(),
            }
        };
        Ok(RELEASES
            .iter()
            .map(v(VersionKind::Release))
            .chain(SNAPSHOTS.iter().map(v(VersionKind::Snapshot)))
            .chain(BETAS.iter().map(v(VersionKind::Beta)))
            .chain(ALPHAS.iter().map(v(VersionKind::Alpha)))
            .collect())
    }

    fn current(&self, _instance: &str) -> Result<(String, Loader), String> {
        Ok(lock(&self.current).clone())
    }

    /// A Fabric game on its pack's 0.19.5 whose Sodium needs 0.20: the newest stable that fits is 0.20.4, a beta
    /// above it, the older ones refused by Sodium.
    fn loader_list(&self, instance: &str) -> Result<super::loaderpick::LoaderList, String> {
        Ok(sample_loader_list(instance))
    }

    /// As the real catalog: Fabric's list from 1.14, Ornithe's before where the version's module is released (every
    /// listed old version has an Ornithe jar).
    fn fabric_supports(&self, version: &str) -> bool {
        (pgl_core::ornithe::has_loader(version) && pgl_core::pad::has_module(version))
            || (!matches!(version, "1.12.2" | "1.8.9") && !version.starts_with(['a', 'b']))
    }

    /// As Quilt's meta: the releases from 1.14 but 26.4 (Quilt had only 26.4-pre-1).
    fn quilt_supports(&self, version: &str) -> bool {
        self.fabric_supports(version)
            && !pgl_core::ornithe::has_loader(version)
            && version != "26.4"
    }

    /// As Legacy Fabric's meta (the releases 1.3–1.13.2) and Babric's (b1.7.3).
    fn old_fabric_supports(&self, version: &str, babric: bool) -> bool {
        if babric {
            return version == "b1.7.3";
        }
        pgl_core::ornithe::has_loader(version)
            && version.starts_with("1.")
            && !["1.0", "1.1", "1.2"]
                .iter()
                .any(|p| version == *p || version.starts_with(&format!("{p}.")))
    }

    /// As Forge's maven, for the versions the tests use: 1.20.1, 1.12.2, 1.7.10.
    fn forge_supports(&self, version: &str) -> bool {
        matches!(version, "1.20.1" | "1.12.2" | "1.7.10")
    }

    fn forge_version(&self, version: &str, want: &str) -> Result<String, String> {
        match (self.forge_supports(version), want) {
            (false, _) => Err("Forge is not offered for this game version.".into()),
            (true, "recommended" | "latest") => Ok(format!("{version}-1.0.0")),
            (true, build) => Ok(format!(
                "{version}-{}",
                build.trim_start_matches(&format!("{version}-"))
            )),
        }
    }

    /// As the loaders' lists: Forge's as above; a Fabric or Quilt loader `0.x` is listed, any other is not.
    fn pack_loader(&self, version: &str, loader: Loader, want: &str) -> Result<String, String> {
        match loader {
            Loader::Forge => self.forge_version(version, want),
            Loader::NeoForge => Ok(want.to_string()),
            _ if want.starts_with("0.") => Ok(want.to_string()),
            _ => Err(format!(
                "{loader:?} loader {want} is not offered for Minecraft {version}."
            )),
        }
    }

    /// As NeoForge's maven: every release from 1.20.2 (the fake has a build for each), 26.4's a beta.
    fn neoforge_supports(&self, version: &str) -> Option<bool> {
        super::neoforge_offered(version).then(|| {
            pgl_core::neoforge::pinned(version).is_some_and(pgl_core::neoforge::is_beta)
                || version == "1.21.9"
        })
    }

    fn resolve(&self, version: &str, loader: Loader) -> Result<Option<String>, String> {
        *lock(&self.current) = (version.into(), loader);
        // On the pad's version a loader newer than the one the pad was built with: Fabric's newest
        // stable loader, which keeps the pad (its `fabricloader >=…`, `pgl_core::pad::applies`).
        let newest = if version == pgl_core::pad::MINECRAFT {
            "0.99.0"
        } else {
            "0.17.3"
        };
        // Before 1.14 Ornithe's loader, whatever `loader` says, where the module is released (the real
        // `GameVersions::resolve`).
        if pgl_core::ornithe::has_loader(version) && pgl_core::pad::has_module(version) {
            return Ok(Some("0.20.1".into()));
        }
        // Legacy Fabric's and Babric's newest stable where offered (the real catalog asks their meta).
        if matches!(loader, Loader::LegacyFabric | Loader::Babric) {
            return self
                .old_fabric_supports(version, loader == Loader::Babric)
                .then(|| Some("0.20.1".to_string()))
                .ok_or_else(|| "Legacy Fabric is not offered for this game version.".to_string());
        }
        // Quilt's newest stable where it is offered (the real catalog asks Quilt's meta).
        if loader == Loader::Quilt {
            return self
                .quilt_supports(version)
                .then(|| Some("0.30.2".to_string()))
                .ok_or_else(|| "Quilt is not offered for this game version.".to_string());
        }
        // Forge: its recommended build where offered (the real catalog asks Forge's promotions).
        if loader == Loader::Forge {
            return self.forge_version(version, "recommended").map(Some);
        }
        // NeoForge: the pinned one where offered (the real catalog asks NeoForge's maven for it).
        if loader == Loader::NeoForge {
            return self
                .neoforge_supports(version)
                .is_some()
                .then(|| {
                    Some(
                        pgl_core::neoforge::pinned(version)
                            .unwrap_or("21.1.268")
                            .to_string(),
                    )
                })
                .ok_or_else(|| "NeoForge is not offered for this game version.".to_string());
        }
        Ok((loader == Loader::Fabric).then(|| newest.to_string()))
    }
}

// ---- split screen ----

pub struct FakeSplit;

/// The sample accounts (no real account is read).
pub const ACCOUNTS: [&str; 2] = ["KrolBlokow", "Kuba_TV"];

impl SplitScreen for FakeSplit {
    fn pads(&self) -> Vec<String> {
        vec![
            "Steam Virtual Gamepad".into(),
            "Xbox Wireless Controller".into(),
        ]
    }
    fn accounts(&self) -> Vec<String> {
        ACCOUNTS.iter().map(|a| (*a).into()).collect()
    }
    fn status(&self) -> SplitStatus {
        SplitStatus::NeedsMod
    }
}

// ---- skins ----

/// No skins of our own: the samples have only a placeholder service that
/// says the game is not installed, so a demo offers only „Wczytaj z pliku”. Tests and shots that
/// need skins use `skins::GameSkins` over a fixture jar.
pub struct FakeSkins;

impl SkinService for FakeSkins {
    fn skins(&self) -> Result<SkinsInfo, String> {
        Ok(SkinsInfo {
            skins: Vec::new(),
            current: None,
            game_installed: false,
            chosen_model: None,
        })
    }
    fn files(&self) -> Result<Vec<SkinFile>, String> {
        Ok(Vec::new())
    }
    fn load_file(&self, _path: &std::path::Path) -> Result<Skin, String> {
        Err("–".into())
    }
    fn apply(&self, _skin: &Skin, _model: SkinModel) -> Outcome {
        Outcome::Done
    }
}

/// „Wersja loadera”'s sample: Fabric for 26.3 on its pack's 0.19.5, Sodium needing 0.20.0 or newer.
pub fn sample_loader_list(instance: &str) -> super::loaderpick::LoaderList {
    use pgl_core::fabric::LoaderRef;
    use pgl_core::loaderfit::{self, Fit, Loader as L, Need, Range};
    let list: Vec<LoaderRef> = [
        ("0.21.0-beta.2", false),
        ("0.20.4", true),
        ("0.20.2", true),
        ("0.19.5", true),
        ("0.18.4", true),
        ("0.17.3", true),
    ]
    .iter()
    .map(|(v, stable)| LoaderRef {
        version: v.to_string(),
        stable: *stable,
    })
    .collect();
    let needs = vec![Need {
        name: "Sodium".into(),
        version: "0.9.3".into(),
        file: "sodium-fabric-0.9.3.jar".into(),
        text: ">=0.20.0".into(),
        range: Range::Fabric(
            pgl_core::modcheck::version::parse_any(&[">=0.20.0".to_string()]).unwrap_or_default(),
        ),
    }];
    let fit = Fit {
        loader: L::Fabric,
        current: "0.19.5".into(),
        rows: loaderfit::rows(&list, &needs, "26.3", &|_| None),
        needs,
    };
    super::loaderpick::list(instance, "26.3", &fit, Some("0.19.5".into()))
}
