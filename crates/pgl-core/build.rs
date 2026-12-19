//! Embeds Playergency Pad, the launcher's own gamepad mod (plan: launcher gamepad mod, "How the launcher installs
//! and updates it"): every released jar listed in `mod/jars.toml` (the one list), each checked against
//! the sha256 in its lock (`mod/dist*.lock`) and built by the builder named there. A missing jar or a different hash
//! fails the build, so a launcher binary only ever carries the locked jars. Updates of the mod therefore ride the
//! launcher's own updates; nothing is downloaded at run time.
//!
//! Besides the jars it writes `pad_jars.rs` (included by `pad.rs`): one embedded module per jar, the `Jar` enum
//! with its variants, `Jar::ALL` in the file's order, the per-jar id lists (`ids_fn`) and the join jar's module. A
//! new jar is one `[[jar]]` entry in `mod/jars.toml` and its lock; `pad.rs` needs no per-jar line.
//!
//! Released: the shipped launcher embeds only the jars of released modules, a jar whose lock's
//! `minecraft` lists an id of a `released = true` module of `data/modules.toml` (its `ids`, else its `version`; the
//! same rule as `mod/jars.sh` `jars_released_rows`). The feature `all-jars` (the rig and the dev build only;
//! scripts/shipped-clean.sh holds that) embeds every jar of the list. A jar left out has no `Jar` variant, no ids
//! function and no join entry: code that names one by key goes through [`Jar::by_key`] / `ids_of`, which find nothing.

use std::fmt::Write as _;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

struct Entry {
    key: String,
    variant: Option<String>,
    ids_fn: Option<String>,
    lock: String,
    dir: String,
    family: String,
}

fn load(mod_dir: &std::path::Path) -> Vec<Entry> {
    let path = mod_dir.join("jars.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let doc: toml::Table = text
        .parse()
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let jars = doc
        .get("jar")
        .and_then(|j| j.as_array())
        .unwrap_or_else(|| panic!("{}: no [[jar]] entries", path.display()));
    jars.iter()
        .map(|j| {
            let get = |k: &str| j.get(k).and_then(|v| v.as_str()).map(str::to_string);
            let need =
                |k: &str| get(k).unwrap_or_else(|| panic!("mod/jars.toml: a jar has no {k}: {j}"));
            let e = Entry {
                key: need("key"),
                variant: get("variant"),
                ids_fn: get("ids_fn"),
                lock: need("lock"),
                dir: need("dir"),
                family: need("family"),
            };
            assert!(
                ["modern", "fabric", "ornithe", "join", "neoforge"].contains(&e.family.as_str()),
                "mod/jars.toml: {}: family {:?} is not modern, fabric, ornithe, join or neoforge",
                e.key,
                e.family
            );
            e
        })
        .collect()
}

/// The Rust module name of a jar: `embedded_` + the key without dots, dashes as underscores.
fn module(key: &str) -> String {
    format!("embedded_{}", key.replace('.', "").replace('-', "_"))
}

/// The Mojang ids of the released modules of `data/modules.toml` (each module's `ids`, else its `version`).
fn released_ids(manifest: &std::path::Path) -> Vec<String> {
    let path = manifest.join("data/modules.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let doc: toml::Table = text
        .parse()
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut ids = Vec::new();
    for m in doc
        .get("module")
        .and_then(|m| m.as_array())
        .into_iter()
        .flatten()
    {
        if m.get("released").and_then(|r| r.as_bool()) != Some(true) {
            continue;
        }
        match m.get("ids").and_then(|i| i.as_array()) {
            Some(list) => ids.extend(list.iter().filter_map(|i| i.as_str()).map(str::to_string)),
            None => ids.extend(
                m.get("version")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            ),
        }
    }
    ids
}

/// The `minecraft` ids a lock lists.
fn lock_ids(mod_dir: &std::path::Path, lock: &str) -> Vec<String> {
    let path = mod_dir.join(lock);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    (text.lines())
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == "minecraft")
        .map(|(_, v)| {
            v.trim()
                .trim_matches('"')
                .split_whitespace()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn main() {
    classic_zlib();
    no_jitter_entropy();
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let mod_dir = manifest.join("../../mod");
    let listed = load(&mod_dir);
    let all = std::env::var_os("CARGO_FEATURE_ALL_JARS").is_some();
    let released = released_ids(&manifest);
    let jars: Vec<Entry> = listed
        .into_iter()
        .filter(|j| {
            all || lock_ids(&mod_dir, &j.lock)
                .iter()
                .any(|id| released.contains(id))
        })
        .collect();
    let mut keys: Vec<&str> = jars.iter().map(|j| j.key.as_str()).collect();
    keys.sort_unstable();
    assert!(
        keys.windows(2).all(|w| w[0] != w[1]),
        "mod/jars.toml: a key is listed twice"
    );
    let mut all_ids: Vec<(String, String)> = Vec::new();
    for j in &jars {
        let builder = if ["ornithe", "join", "neoforge"].contains(&j.family.as_str()) {
            format!("mod/{}/build.sh", j.dir)
        } else {
            "mod/build.sh".to_string()
        };
        let out_name = format!("pad_{}_jar.rs", module(&j.key));
        let minecraft = embed(
            &mod_dir,
            &j.lock,
            &format!("{}/build/libs", j.dir),
            &builder,
            &out_name,
        );
        if j.family != "modern" {
            for id in minecraft.split_whitespace() {
                // A NeoForge jar shares its ids with a Fabric one: another loader's game.
                let id = match j.family.as_str() {
                    "neoforge" => format!("neoforge:{id}"),
                    _ => id.to_string(),
                };
                all_ids.push((id, j.key.clone()));
            }
        }
    }
    // A game id belongs to one jar (the order of `Jar::ALL` then never matters) and to at most one join jar, which
    // shares the pad jar's ids by design.
    all_ids.sort();
    for w in all_ids.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let join = |k: &str| jars.iter().any(|j| j.key == k && j.family == "join");
        assert!(
            a.0 != b.0 || a.1 == b.1 || join(&a.1) != join(&b.1),
            "mod/jars.toml: Minecraft id {} is listed by two jars: {} and {}",
            a.0,
            a.1,
            b.1
        );
    }
    let pad: Vec<&Entry> = jars.iter().filter(|j| j.family != "join").collect();
    let mut g = String::new();
    for j in &jars {
        let m = module(&j.key);
        let _ = writeln!(
            g,
            "#[allow(dead_code)]\nmod {m} {{\n    include!(concat!(env!(\"OUT_DIR\"), \"/pad_{m}_jar.rs\"));\n}}"
        );
    }
    let modern = jars
        .iter()
        .find(|j| j.family == "modern")
        .expect("mod/jars.toml: no modern jar");
    let mm = module(&modern.key);
    let _ = writeln!(
        g,
        "pub use {mm}::{{FILE, LOADER, MINECRAFT, SHA256, VERSION}};\n/// The embedded 26.3 jar.\npub fn jar() -> &'static [u8] {{\n    {mm}::BYTES\n}}"
    );
    let _ = writeln!(
        g,
        "/// Which embedded jar a game gets (one per `[[jar]]` in `mod/jars.toml` but the join jar).\n#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum Jar {{"
    );
    for j in &pad {
        let v = j
            .variant
            .as_deref()
            .unwrap_or_else(|| panic!("mod/jars.toml: {} has no variant", j.key));
        let _ = writeln!(g, "    /// `mod/{}` (`mod/{}`).\n    {v},", j.lock, j.dir);
    }
    let _ = writeln!(
        g,
        "}}\n\nimpl Jar {{\n    /// Every jar, in the order of `mod/jars.toml`.\n    pub const ALL: &[Jar] = &["
    );
    for j in &pad {
        let _ = writeln!(g, "        Jar::{},", j.variant.as_deref().unwrap_or(""));
    }
    let _ = writeln!(g, "    ];");
    for (name, ret, field) in [
        ("file", "&'static str", "FILE"),
        ("bytes", "&'static [u8]", "BYTES"),
        ("sha256", "&'static str", "SHA256"),
        ("minecraft", "&'static str", "MINECRAFT"),
        ("loader", "&'static str", "LOADER"),
        ("version", "&'static str", "VERSION"),
    ] {
        let _ = writeln!(
            g,
            "\n    /// The jar's `{field}` (its lock).\n    pub fn {name}(self) -> {ret} {{\n        match self {{"
        );
        for j in &pad {
            let _ = writeln!(
                g,
                "            Jar::{} => {}::{field},",
                j.variant.as_deref().unwrap_or(""),
                module(&j.key)
            );
        }
        let _ = writeln!(g, "        }}\n    }}");
    }
    let _ = writeln!(
        g,
        "\n    /// Which games choose it.\n    pub(crate) fn family(self) -> Family {{\n        match self {{"
    );
    for j in &pad {
        let f = match j.family.as_str() {
            "modern" => "Modern",
            "fabric" => "Fabric",
            "neoforge" => "NeoForge",
            _ => "Ornithe",
        };
        let _ = writeln!(
            g,
            "            Jar::{} => Family::{f},",
            j.variant.as_deref().unwrap_or("")
        );
    }
    let _ = writeln!(g, "        }}\n    }}\n}}");
    for j in &jars {
        let Some(f) = &j.ids_fn else { continue };
        let _ = writeln!(
            g,
            "\n/// The Mojang ids `mod/{}` lists (`minecraft`: the ids the range check passed).\npub fn {f}() -> impl Iterator<Item = &'static str> {{\n    {}::MINECRAFT.split_whitespace()\n}}",
            j.lock,
            module(&j.key)
        );
    }
    // Lookups by `mod/jars.toml` key, for code that serves one module's jar (the 1.2.5 server's, the oldnet ids): in a
    // build without that jar they find nothing, so the code compiles in every build and does nothing there.
    let _ = writeln!(
        g,
        "\n/// The Mojang ids of the embedded jar with `mod/jars.toml` key `key` (none when this build does not embed it).\npub fn ids_of(key: &str) -> impl Iterator<Item = &'static str> {{\n    match key {{"
    );
    for j in &jars {
        let _ = writeln!(g, "        {:?} => {}::MINECRAFT,", j.key, module(&j.key));
    }
    let _ = writeln!(g, "        _ => \"\",\n    }}\n    .split_whitespace()\n}}");
    let _ = writeln!(
        g,
        "\nimpl Jar {{\n    /// The embedded pad jar with `mod/jars.toml` key `key` (none when this build does not embed it).\n    pub fn by_key(key: &str) -> Option<Jar> {{\n        match key {{"
    );
    for j in &pad {
        let _ = writeln!(
            g,
            "            {:?} => Some(Jar::{}),",
            j.key,
            j.variant.as_deref().unwrap_or("")
        );
    }
    let _ = writeln!(g, "            _ => None,\n        }}\n    }}\n}}");
    let _ = writeln!(
        g,
        "\n/// Whether this build embeds every jar of `mod/jars.toml` (feature `all-jars`: the rig, the dev build) rather than the\n/// released ones only.\npub const ALL_JARS: bool = {all};"
    );
    let joins: Vec<&Entry> = jars.iter().filter(|j| j.family == "join").collect();
    if let Some(j) = joins.first() {
        let m = module(&j.key);
        let _ = writeln!(
            g,
            "\n/// The Alpha multiplayer jar: its file name, bytes and sha256 (`mod/{}`).\npub fn alpha_mp_jar() -> (&'static str, &'static [u8], &'static str) {{\n    ({m}::FILE, {m}::BYTES, {m}::SHA256)\n}}",
            j.lock
        );
    }
    // Every join jar (our server on the client jar plus the join redirect: Alpha, Beta), with the ids it lists.
    let _ = writeln!(
        g,
        "\n/// The join jars of `mod/jars.toml` (family \"join\"): the ids each lists, its file name, bytes and sha256.\npub fn join_jars() -> &'static [(&'static str, &'static str, &'static [u8], &'static str)] {{\n    &["
    );
    for j in &joins {
        let m = module(&j.key);
        let _ = writeln!(
            g,
            "        ({m}::MINECRAFT, {m}::FILE, {m}::BYTES, {m}::SHA256),"
        );
    }
    let _ = writeln!(g, "    ]\n}}");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("pad_jars.rs");
    std::fs::write(&out, g).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}

fn embed(
    mod_dir: &std::path::Path,
    lock_name: &str,
    libs: &str,
    builder: &str,
    out_name: &str,
) -> String {
    let lock_path = mod_dir.join(lock_name);
    println!("cargo:rerun-if-changed={}", lock_path.display());
    let lock = std::fs::read_to_string(&lock_path)
        .unwrap_or_else(|e| panic!("{}: {e}", lock_path.display()));
    let field = |key: &str| -> String {
        lock.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.trim().trim_matches('"').to_string())
            .unwrap_or_else(|| panic!("mod/{lock_name} has no {key}"))
    };
    let (file, sha, version, minecraft, loader) = (
        field("file"),
        field("sha256"),
        field("version"),
        field("minecraft"),
        field("loader"),
    );
    let ok_name = file.starts_with("playergency-pad-")
        && file.ends_with(".jar")
        && !file.contains('/')
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._+".contains(&b));
    assert!(ok_name, "mod/{lock_name}: bad file name {file:?}");
    let jar = mod_dir.join(libs).join(&file);
    println!("cargo:rerun-if-changed={}", jar.display());
    let bytes = std::fs::read(&jar).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Build the gamepad mod first: {builder} (scripts/check.sh does)",
            jar.display()
        )
    });
    let got: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        got,
        sha,
        "{} is not the jar mod/{lock_name} pins: rebuild with {builder}, or lock the new one with {builder} --lock",
        jar.display()
    );
    let jar_abs = jar.canonicalize().expect("jar path");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join(out_name);
    let text = format!(
        "/// The embedded jar's bytes.\npub const BYTES: &[u8] = include_bytes!({jar:?});\n\
         /// Its file name in an instance's `mods/`.\npub const FILE: &str = {file:?};\n\
         /// Its sha256 (hex), as `mod/{lock_name}` pins it.\npub const SHA256: &str = {sha:?};\n\
         /// The mod's version.\npub const VERSION: &str = {version:?};\n\
         /// The Minecraft version(s) and Fabric loader it is built for.\npub const MINECRAFT: &str = {minecraft:?};\n\
         pub const LOADER: &str = {loader:?};\n",
        jar = jar_abs.display().to_string(),
    );
    std::fs::write(&out, text).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    minecraft
}

/// `rezip` needs classic zlib's exact deflate output: libz-sys built from its bundled source (feature `static`), never
/// a system libz (zlib-ng on Fedora-family systems) or a vcpkg one. libz-sys tells only a source build's root
/// (`DEP_Z_ROOT`) to the crates that depend on it; its header must be classic zlib's, not zlib-ng's compat one.
fn classic_zlib() {
    let root = std::env::var_os("DEP_Z_ROOT").unwrap_or_else(|| {
        panic!(
            "libz-sys did not build its bundled classic zlib (no DEP_Z_ROOT): a system or vcpkg libz would deflate \
             otherwise. Unset LIBZ_SYS_STATIC, keep VCPKGRS_NO_ZLIB=1 (.cargo/config.toml)"
        )
    });
    let header = PathBuf::from(root).join("include/zlib.h");
    let text =
        std::fs::read_to_string(&header).unwrap_or_else(|e| panic!("{}: {e}", header.display()));
    let version = text
        .lines()
        .find(|l| l.starts_with("#define ZLIB_VERSION "))
        .unwrap_or_else(|| panic!("{}: no ZLIB_VERSION", header.display()));
    assert!(
        !version.contains("ng"),
        "{}: {version}: zlib-ng, not classic zlib",
        header.display()
    );
}

/// aws-lc (rustls' crypto) without its CPU-jitter entropy source: seeded from the OS (getrandom, as ring and
/// BoringSSL are). The jitter source's health test fails now and then on emulated or coarse timers, and aws-lc then
/// aborts the whole program. aws-lc-sys reads `AWS_LC_SYS_NO_JITTER_ENTROPY` (its target-specific form first) in the
/// same build; `.cargo/config.toml` sets it for builds in the tree and each image or manifest that leaves `.cargo`
/// out sets it itself. A build without it fails here rather than ship the jitter source.
fn no_jitter_entropy() {
    let target = std::env::var("TARGET")
        .expect("TARGET")
        .to_lowercase()
        .replace('-', "_");
    let plain = "AWS_LC_SYS_NO_JITTER_ENTROPY";
    let for_target = format!("{plain}_{target}");
    println!("cargo:rerun-if-env-changed={plain}");
    println!("cargo:rerun-if-env-changed={for_target}");
    let (name, value) = match std::env::var(&for_target) {
        Ok(v) => (for_target, v),
        Err(_) => (plain.to_string(), std::env::var(plain).unwrap_or_default()),
    };
    assert!(
        value == "1",
        "{name} is {value:?}, not \"1\": aws-lc would be built with its CPU-jitter entropy source. Set \
         AWS_LC_SYS_NO_JITTER_ENTROPY=1 (.cargo/config.toml does for builds in the tree; an image or manifest that \
         leaves .cargo out sets it itself)"
    );
}
