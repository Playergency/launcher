//! `pgl`: the command line of the Playergency Launcher. A thin layer over `pgl-core`.

mod commands;
mod fail;

use clap::{Parser, Subcommand};
use fail::Fail;

#[derive(Parser)]
#[command(name = "pgl", version, about = "Playergency Launcher")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sign in with a Microsoft account (device code).
    Login,
    /// Show the signed-in account.
    Whoami,
    /// Forget the saved account.
    Logout,
    /// List Minecraft versions, newest first.
    Versions {
        /// Include snapshots.
        #[arg(long)]
        snapshots: bool,
    },
    /// Every version of a loader for Minecraft `mc` (its meta's list, newest first), each judged against the mods in
    /// `--mods` (what they need of the loader's version), and the newest that fits them all.
    LoaderVersions {
        #[arg(long)]
        mc: String,
        /// fabric, quilt, legacy-fabric, babric, forge or neoforge.
        #[arg(long, value_parser = ["fabric", "quilt", "legacy-fabric", "babric", "forge", "neoforge"])]
        loader: String,
        /// The game's version now (default: the list's newest).
        #[arg(long)]
        current: Option<String>,
        /// A `mods/` folder whose jars are judged.
        #[arg(long)]
        mods: Option<std::path::PathBuf>,
    },
    /// Manage instances.
    #[command(subcommand)]
    Instance(InstanceCmd),
    /// Download everything an instance needs.
    Install { name: String },
    /// Sign in again silently, install if needed, and start the game.
    Launch { name: String },
    /// Mods, shader packs and resource packs from Modrinth.
    #[command(subcommand)]
    Mods(ModsCmd),
    /// Modrinth modpacks (`.mrpack`): a pack as a new instance, an instance as a pack.
    #[command(subcommand)]
    Modpack(ModpackCmd),
    /// Print the support table (versions × gamepad / split screen / LAN, and the planned features) from the launcher's
    /// released-modules list: Markdown for the README, an HTML fragment for the landing page.
    SupportTable {
        /// `md`, `html`, or `readme` (the Markdown table without the planned list, for the public README).
        #[arg(long, default_value = "md", value_parser = ["md", "html", "readme"])]
        format: String,
        /// `en` or `pl`.
        #[arg(long, default_value = "en", value_parser = ["en", "pl"])]
        lang: String,
    },
}

#[derive(Subcommand)]
enum ModpackCmd {
    /// Search Modrinth's modpacks (Fabric, NeoForge and Forge only unless --all-loaders).
    Search {
        #[arg(default_value = "")]
        query: String,
        /// Only packs with a version for this Minecraft.
        #[arg(long)]
        mc: Option<String>,
        #[arg(long)]
        all_loaders: bool,
    },
    /// A new instance from a `.mrpack` file or a Modrinth modpack (id or slug).
    Install {
        source: String,
        /// The new instance's name.
        #[arg(long)]
        instance: String,
        /// A version (id or number) instead of the newest Fabric, NeoForge or Forge release.
        #[arg(long)]
        version: Option<String>,
    },
    /// Search ATLauncher's public packs by name.
    AtlSearch {
        #[arg(default_value = "")]
        query: String,
    },
    /// A new instance from an ATLauncher pack (its safe name): its newest version, or `--version`.
    AtlInstall {
        pack: String,
        #[arg(long)]
        instance: String,
        #[arg(long)]
        version: Option<String>,
        /// Where the files to download by hand are looked for (default: the Downloads folder).
        #[arg(long)]
        downloads: Option<std::path::PathBuf>,
    },
    /// Write an instance as a `.mrpack`.
    Export {
        out: std::path::PathBuf,
        #[arg(long, default_value = pgl_core::instance::DEFAULT_INSTANCE)]
        instance: String,
        /// Put the worlds in too.
        #[arg(long)]
        worlds: bool,
    },
}

#[derive(Subcommand)]
enum ModsCmd {
    /// Search Modrinth for content that fits the instance.
    Search {
        query: String,
        /// mod, shader or resourcepack.
        #[arg(long, default_value = "mod", value_parser = commands::mods::parse_kind)]
        kind: pgl_core::modrinth::Kind,
        /// Result page (20 per page), from 0.
        #[arg(long, default_value_t = 0)]
        page: u32,
        #[arg(long, default_value = pgl_core::instance::DEFAULT_INSTANCE)]
        instance: String,
    },
    /// Install a project (id or slug) and its required dependencies.
    Install {
        project: String,
        /// Also install what is offered (Iris for a shader pack, its NeoForge build on a NeoForge game).
        #[arg(long)]
        with_offers: bool,
        #[arg(long, default_value = pgl_core::instance::DEFAULT_INSTANCE)]
        instance: String,
    },
    /// List what is installed, Modrinth items and local files.
    List {
        #[arg(long, default_value = pgl_core::instance::DEFAULT_INSTANCE)]
        instance: String,
    },
    /// Update every Modrinth item that has a newer version.
    Update {
        /// Only show the updates.
        #[arg(long)]
        check: bool,
        #[arg(long, default_value = pgl_core::instance::DEFAULT_INSTANCE)]
        instance: String,
    },
    /// Remove an item (project id, slug or file name).
    Remove {
        key: String,
        /// Also remove dependencies nothing else needs.
        #[arg(long)]
        with_orphans: bool,
        #[arg(long, default_value = pgl_core::instance::DEFAULT_INSTANCE)]
        instance: String,
    },
    /// Enable an item (renames it from `.disabled`).
    Enable {
        key: String,
        #[arg(long, default_value = pgl_core::instance::DEFAULT_INSTANCE)]
        instance: String,
    },
    /// Disable an item (renames it to `<name>.disabled`).
    Disable {
        key: String,
        #[arg(long, default_value = pgl_core::instance::DEFAULT_INSTANCE)]
        instance: String,
    },
    /// The ready packs' tested sets: each pack installed into a scratch folder with the solver (newest compatible
    /// versions, files verified), its pins printed and its mods' fabric.mod.json written as fixtures.
    PackPins {
        /// The packs' list (`crates/pgl-app/assets/packs/packs.toml`).
        packs: std::path::PathBuf,
        /// Where the fixtures go (`<version id>.json`).
        #[arg(long)]
        fixtures: std::path::PathBuf,
        /// A scratch folder (made, then emptied).
        #[arg(long)]
        work: std::path::PathBuf,
        /// The Fabric Loader version the packs are checked with: Fabric's newest stable one for the packs' game
        /// (what a new game gets; 0.20.1 for 26.3).
        #[arg(long, default_value = "0.20.1")]
        loader: String,
        /// Java's feature version the packs are checked with.
        #[arg(long, default_value_t = 25)]
        java: u32,
        /// Rewrite each pack's `pins = { … }` line in the list.
        #[arg(long)]
        write: bool,
    },
    /// The rig's pack-move check: a ready pack's game made at a frozen rig set's pins on the old
    /// version, moved by the launcher's own move to the pack's version, then compared with the rig's `pack-<id>` set.
    PackMoveCheck {
        /// The packs' list (`crates/pgl-app/assets/packs/packs.toml`).
        packs: std::path::PathBuf,
        /// The pack's id.
        #[arg(long)]
        pack: String,
        /// The rig's sets (`rig/measure/mods.toml`).
        #[arg(long)]
        mods: std::path::PathBuf,
        /// The frozen set of the old version (e.g. `split-26.3`).
        #[arg(long)]
        from_set: String,
        /// The old version.
        #[arg(long, default_value = "26.3")]
        from: String,
        /// The Fabric Loader of both versions.
        #[arg(long, default_value = "0.20.1")]
        loader: String,
        /// A scratch folder (made, then emptied).
        #[arg(long)]
        work: std::path::PathBuf,
    },
}

#[derive(Subcommand)]
enum InstanceCmd {
    /// Create an instance.
    New {
        name: String,
        /// Minecraft version id, or `latest`.
        #[arg(long)]
        mc: String,
        /// Fabric loader version, `latest` (default; before 1.14 vanilla unless the version's module is released,
        /// then Ornithe's) or `none`. An explicit version before 1.14 is Ornithe's.
        #[arg(long, default_value = "latest")]
        fabric: String,
        /// A NeoForge game instead of Fabric: NeoForge's version, or `latest` (the one this launcher pins where our
        /// NeoForge mod is embedded, else NeoForge's newest stable, else its newest beta). Minecraft 1.20.2 and later.
        #[arg(long, conflicts_with = "quilt")]
        neoforge: Option<String>,
        /// A Forge game instead of Fabric: a Forge build (`47.4.28`), Forge's maven version, `recommended` or `latest`
        /// (both: Forge's recommended build, else its latest). Minecraft 1.6.1 and later; our pad mod is not on Forge.
        #[arg(long, conflicts_with_all = ["quilt", "neoforge"])]
        forge: Option<String>,
        /// Quilt Loader instead of Fabric's: a version or `latest` (every version Quilt lists; our mod on Quilt only on
        /// 26.3).
        #[arg(long, conflicts_with = "fabric")]
        quilt: Option<String>,
        /// Legacy Fabric instead of Fabric's (Minecraft 1.3–1.13.2): a version or `latest`. Never our mod.
        #[arg(long, conflicts_with_all = ["quilt", "neoforge", "forge", "babric"])]
        legacy_fabric: Option<String>,
        /// Babric instead of Fabric's (Minecraft b1.7.3): a version or `latest`. Never our mod.
        #[arg(long, conflicts_with_all = ["quilt", "neoforge", "forge"])]
        babric: Option<String>,
        /// Java heap in MB.
        #[arg(long)]
        heap: Option<u32>,
        /// Run inside gamescope, as WIDTHxHEIGHT@REFRESH (for example 1920x1080@60).
        #[arg(long, value_parser = commands::instance::parse_gamescope)]
        gamescope: Option<pgl_core::GamescopeOpts>,
    },
    /// List instances.
    List,
    /// Import a MultiMC/Prism instance with patches or jar mods of its own (a folder or its zip, e.g. Better than
    /// Adventure's MultiMC zip) as instance NAME; `pgl install NAME` then builds it.
    Import {
        path: std::path::PathBuf,
        name: String,
    },
}

async fn mods(cmd: ModsCmd) -> Result<(), Fail> {
    use commands::mods as m;
    match cmd {
        ModsCmd::Search {
            query,
            kind,
            page,
            instance,
        } => m::search(&instance, &query, kind, page).await,
        ModsCmd::Install {
            project,
            with_offers,
            instance,
        } => m::install(&instance, &project, with_offers).await,
        ModsCmd::List { instance } => m::list(&instance),
        ModsCmd::PackPins {
            packs,
            fixtures,
            work,
            loader,
            java,
            write,
        } => m::pack_pins(&packs, &fixtures, &work, &loader, java, write).await,
        ModsCmd::PackMoveCheck {
            packs,
            pack,
            mods,
            from_set,
            from,
            loader,
            work,
        } => m::pack_move_check(&packs, &pack, &mods, &from_set, &from, &loader, &work).await,
        ModsCmd::Update { check, instance } => m::update(&instance, check).await,
        ModsCmd::Remove {
            key,
            with_orphans,
            instance,
        } => m::remove(&instance, &key, with_orphans),
        ModsCmd::Enable { key, instance } => m::set_enabled(&instance, &key, true),
        ModsCmd::Disable { key, instance } => m::set_enabled(&instance, &key, false),
    }
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let result: Result<i32, Fail> = match cli.command {
        Command::Login => commands::auth::login().await.map(|()| 0),
        Command::Whoami => commands::auth::whoami().map(|()| 0),
        Command::Logout => commands::auth::logout().map(|()| 0),
        Command::Versions { snapshots } => commands::versions::run(snapshots).await.map(|()| 0),
        Command::LoaderVersions {
            mc,
            loader,
            current,
            mods,
        } => commands::versions::loaders(&mc, &loader, current.as_deref(), mods.as_deref())
            .await
            .map(|()| 0),
        Command::Instance(InstanceCmd::New {
            name,
            mc,
            fabric,
            neoforge,
            forge,
            quilt,
            legacy_fabric,
            babric,
            heap,
            gamescope,
        }) => commands::instance::new(
            &name,
            &mc,
            commands::instance::Loaders {
                fabric: &fabric,
                neoforge: neoforge.as_deref(),
                forge: forge.as_deref(),
                quilt: quilt.as_deref(),
                legacy_fabric: legacy_fabric.as_deref(),
                babric: babric.as_deref(),
            },
            heap,
            gamescope,
        )
        .await
        .map(|()| 0),
        Command::Instance(InstanceCmd::List) => commands::instance::list().map(|()| 0),
        Command::Instance(InstanceCmd::Import { path, name }) => {
            commands::instance::import(&path, &name).map(|()| 0)
        }
        Command::Install { name } => commands::instance::install(&name).await.map(|()| 0),
        Command::Launch { name } => commands::launch::run(&name).await,
        Command::Mods(cmd) => mods(cmd).await.map(|()| 0),
        Command::SupportTable { format, lang } => {
            use pgl_core::support::{TableLang, table_html, table_markdown, table_readme};
            let lang = if lang == "pl" {
                TableLang::Pl
            } else {
                TableLang::En
            };
            print!(
                "{}",
                match format.as_str() {
                    "html" => table_html(lang),
                    "readme" => table_readme(lang) + "\n",
                    _ => table_markdown(lang),
                }
            );
            Ok(0)
        }
        Command::Modpack(cmd) => {
            use commands::modpack as m;
            match cmd {
                ModpackCmd::Search {
                    query,
                    mc,
                    all_loaders,
                } => m::search(&query, mc.as_deref(), all_loaders).await,
                ModpackCmd::Install {
                    source,
                    instance,
                    version,
                } => m::install(&source, &instance, version.as_deref()).await,
                ModpackCmd::AtlSearch { query } => m::atl_search(&query).await,
                ModpackCmd::AtlInstall {
                    pack,
                    instance,
                    version,
                    downloads,
                } => {
                    m::atl_install(&pack, &instance, version.as_deref(), downloads.as_deref()).await
                }
                ModpackCmd::Export {
                    out,
                    instance,
                    worlds,
                } => m::export(&instance, &out, worlds).await,
            }
            .map(|()| 0)
        }
    };
    match result {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
