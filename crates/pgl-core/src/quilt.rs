//! Quilt: Quilt Loader as a loader choice beside Fabric, from
//! Quilt's own meta (`meta.quiltmc.org`) and maven (`maven.quiltmc.org`). Quilt runs Fabric mods, so a Quilt game takes
//! our Fabric pad jar and Modrinth's Fabric builds as well as Quilt's.
//!
//! - Where: every game version Quilt's meta lists ([`quilt_games`]). Our pad jar goes into a
//!   Quilt game only where the version's module is released and lists Quilt (`data/modules.toml` `loaders`,
//!   [`with_our_mod`]): that list changes with a launcher update, never by what Quilt's meta answers (our mod on Quilt
//!   only with green sessions). For 1.0 that is 26.3: Quilt's meta had 26.4 only as `26.4-pre-1`.
//! - Which loader: the newest stable one Quilt lists for the game. Quilt's list has no `stable` flag: a version
//!   without a pre-release part (`0.30.2`, not `0.31.0-beta.6`) is stable ([`stable`]).
//! - Hashes: the loader jar gets the sha512 Quilt's meta publishes for it ([`fetch_quilt_profile`]); every other
//!   library of the profile (Quilt's and Fabric's maven) the checksum file published next to it, as Fabric's.
//! - Our jar's `fabricloader` dependency is judged against the Fabric Loader version Quilt provides (its
//!   `quilt.mod.json` `provides`, [`provided_fabric`]), never against Quilt's own version number.

use crate::{
    error::{Error, Result},
    fabric::{LoaderRef, newest_first},
    layout::safe_segment,
    mojang::version::VersionJson,
    net::{Endpoints, JSON_MAX, get_bytes},
};
use serde::Deserialize;
use std::path::Path;

/// The Maven coordinates of Quilt Loader in a profile.
const LOADER_LIBRARY: &str = "org.quiltmc:quilt-loader:";
/// Quilt's client entry point (a profile naming another is not Quilt's).
pub const MAIN_CLASS: &str = "org.quiltmc.loader.impl.launch.knot.KnotClient";
/// The Fabric Loader version Quilt Loader 0.29–0.31 provides (their `quilt.mod.json`): what [`provided_fabric`]
/// answers before the loader jar is installed. Once installed, the jar's own `provides` is read.
pub const FABRIC_LEVEL: &str = "0.19.5";

/// Whether a Quilt game of Minecraft `minecraft` gets our (Fabric) pad jar: a released module that lists Quilt (in
/// every scope the module list decides: our mod on Quilt only where its sessions are green). Quilt itself is offered
/// on every version Quilt's meta lists ([`quilt_games`]), without our mod elsewhere.
pub fn with_our_mod(minecraft: &str) -> bool {
    crate::modules::released(minecraft) && crate::modules::has_loader(minecraft, "quilt")
}

#[derive(Deserialize)]
struct GameEntry {
    version: String,
}

/// Every game version Quilt has a loader for (`/v3/versions/game`, one call), as Fabric's [`crate::fabric::fabric_games`].
pub async fn quilt_games(client: &reqwest::Client, ep: &Endpoints) -> Result<Vec<String>> {
    let url = format!("{}/v3/versions/game", ep.quilt_meta);
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let entries: Vec<GameEntry> = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: "Quilt game versions".into(),
        source,
    })?;
    Ok(entries.into_iter().map(|e| e.version).collect())
}

/// A Quilt Loader version is stable when it has no pre-release part (`0.30.2`; not `0.31.0-beta.6`).
pub fn stable(version: &str) -> bool {
    !version.is_empty()
        && version
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn segment(what: &str, s: &str) -> Result<()> {
    let ok = safe_segment(s).is_ok()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    ok.then_some(())
        .ok_or_else(|| Error::Config(format!("invalid {what}: {s:?}")))
}

#[derive(Deserialize)]
struct LoaderEntry {
    loader: LoaderInfo,
}

#[derive(Deserialize)]
struct LoaderInfo {
    version: String,
    #[serde(default)]
    hashes: Option<Hashes>,
}

#[derive(Deserialize)]
struct Hashes {
    sha512: Option<String>,
}

/// Loader versions Quilt offers for a game version, newest first, `stable` as [`stable`] says.
pub async fn quilt_loaders(
    client: &reqwest::Client,
    ep: &Endpoints,
    game: &str,
) -> Result<Vec<LoaderRef>> {
    segment("game version", game)?;
    let url = format!("{}/v3/versions/loader/{game}", ep.quilt_meta);
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let entries: Vec<LoaderEntry> =
        serde_json::from_slice(&body).map_err(|source| Error::Parse {
            what: format!("Quilt loaders for {game}"),
            source,
        })?;
    let mut l: Vec<LoaderRef> = entries
        .into_iter()
        .map(|e| LoaderRef {
            stable: stable(&e.loader.version),
            version: e.loader.version,
        })
        .collect();
    newest_first(&mut l);
    Ok(l)
}

/// Quilt's launcher profile for `game` + `loader`: it must build on that game and start Quilt's own entry point;
/// the loader jar gets the sha512 Quilt's meta publishes for it.
pub async fn fetch_quilt_profile(
    client: &reqwest::Client,
    ep: &Endpoints,
    game: &str,
    loader: &str,
) -> Result<VersionJson> {
    segment("game version", game)?;
    segment("loader version", loader)?;
    let url = format!(
        "{}/v3/versions/loader/{game}/{loader}/profile/json",
        ep.quilt_meta
    );
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let mut p: VersionJson = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: format!("Quilt profile {game}/{loader}"),
        source,
    })?;
    if p.inherits_from.as_deref() != Some(game) || p.main_class.as_deref() != Some(MAIN_CLASS) {
        return Err(Error::BadData(format!(
            "Quilt profile {} is not Quilt Loader on Minecraft {game}",
            p.id
        )));
    }
    let entry_url = format!("{}/v3/versions/loader/{game}/{loader}", ep.quilt_meta);
    let body = get_bytes(client, &entry_url, JSON_MAX).await?;
    let entry: LoaderEntry = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: format!("Quilt loader {game}/{loader}"),
        source,
    })?;
    let want = format!("{LOADER_LIBRARY}{loader}");
    let lib = (p.libraries.iter_mut())
        .find(|l| l.name == want)
        .ok_or_else(|| Error::BadData(format!("Quilt profile {} has no {want}", p.id)))?;
    if let Some(h) = entry.loader.hashes.and_then(|h| h.sha512) {
        lib.sha512 = Some(h);
    }
    Ok(p)
}

/// The Fabric Loader version the installed Quilt Loader `version` provides (its `quilt.mod.json` `provides`, read
/// from the jar in `libraries`); [`FABRIC_LEVEL`] when the jar is not there yet or names none.
pub fn provided_fabric(libraries: &Path, version: &str) -> String {
    let read = || -> Option<String> {
        segment("loader version", version).ok()?;
        let jar = libraries.join(format!(
            "org/quiltmc/quilt-loader/{version}/quilt-loader-{version}.jar"
        ));
        let mut f = std::fs::File::open(jar).ok()?;
        let json = crate::pad::zip_entry(&mut f, "quilt.mod.json", 1 << 20).ok()??;
        let v: serde_json::Value = serde_json::from_slice(&json).ok()?;
        (v["quilt_loader"]["provides"].as_array()?.iter())
            .find(|p| p["id"] == "fabricloader")?["version"]
            .as_str()
            .map(str::to_string)
    };
    read().unwrap_or_else(|| FABRIC_LEVEL.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{AllowedHosts, ClientOpts, http_client};
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    /// Quilt's 26.3 profile as served (meta.quiltmc.org), the library URLs as served.
    pub(crate) const PROFILE: &str = include_str!("../tests/fixtures/quilt-26.3-0.30.2.json");
    pub(crate) const LOADER_SHA512: &str = "d84fa34920adbbadd8e55522c96d006d512ba551c1a1392e0ddc47e31470f3fcb2caf6e1ad8e3a1661bd4419795f1366b9667fd718e24707db056435d59e953b";

    fn client() -> reqwest::Client {
        http_client(ClientOpts { allow_http: true }, AllowedHosts::default()).unwrap()
    }

    #[test]
    fn only_plain_numbers_are_stable() {
        for v in ["0.30.2", "0.24.0", "1.0"] {
            assert!(stable(v), "{v}");
        }
        for v in [
            "0.31.0-beta.6",
            "0.30.2-beta.1",
            "0.20.0-pre.1",
            "",
            "0..1",
            "x",
        ] {
            assert!(!stable(v), "{v}");
        }
    }

    /// Served in Quilt's own order (not sorted, no `stable` key): listed newest first, the newest stable is 0.30.2.
    #[tokio::test]
    async fn lists_loaders_newest_first_with_stable_read_from_the_version() {
        let server = MockServer::start().await;
        let body = r#"[{"loader":{"version":"0.20.0-beta.9"}},{"loader":{"version":"0.24.0"}},
                       {"loader":{"version":"0.31.0-beta.6","hashes":{"sha512":"ab"}}},
                       {"loader":{"version":"0.30.2"}},{"loader":{"version":"0.29.1"}}]"#;
        Mock::given(method("GET"))
            .and(path("/v3/versions/loader/26.3"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let l = quilt_loaders(&client(), &Endpoints::all(&server.uri()), "26.3")
            .await
            .unwrap();
        let order: Vec<(&str, bool)> = l.iter().map(|x| (x.version.as_str(), x.stable)).collect();
        assert_eq!(
            order,
            [
                ("0.31.0-beta.6", false),
                ("0.30.2", true),
                ("0.29.1", true),
                ("0.24.0", true),
                ("0.20.0-beta.9", false)
            ]
        );
        assert!(matches!(
            quilt_loaders(&client(), &Endpoints::all(&server.uri()), "../x").await,
            Err(Error::Config(_))
        ));
    }

    async fn serve_profile(server: &MockServer, profile: &str) {
        Mock::given(method("GET"))
            .and(path("/v3/versions/loader/26.3/0.30.2/profile/json"))
            .respond_with(ResponseTemplate::new(200).set_body_string(profile.to_string()))
            .mount(server)
            .await;
        let entry = format!(
            r#"{{"loader":{{"version":"0.30.2","hashes":{{"sha1":"6d9a","sha512":"{LOADER_SHA512}"}}}}}}"#
        );
        Mock::given(method("GET"))
            .and(path("/v3/versions/loader/26.3/0.30.2"))
            .respond_with(ResponseTemplate::new(200).set_body_string(entry))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn the_profile_builds_on_the_game_and_its_loader_jar_carries_the_meta_sha512() {
        let server = MockServer::start().await;
        serve_profile(&server, PROFILE).await;
        let ep = Endpoints::all(&server.uri());
        let p = fetch_quilt_profile(&client(), &ep, "26.3", "0.30.2")
            .await
            .unwrap();
        assert_eq!(p.inherits_from.as_deref(), Some("26.3"));
        let lib = p
            .libraries
            .iter()
            .find(|l| l.name == "org.quiltmc:quilt-loader:0.30.2")
            .unwrap();
        assert_eq!(lib.sha512.as_deref(), Some(LOADER_SHA512));
        // The other libraries keep no hash: the install takes the checksum file published next to each.
        assert!(
            p.libraries
                .iter()
                .filter(|l| l.name != "org.quiltmc:quilt-loader:0.30.2")
                .all(|l| l.sha1.is_none() && l.sha512.is_none())
        );
        assert!(matches!(
            fetch_quilt_profile(&client(), &ep, "26.3", "0.30/../2").await,
            Err(Error::Config(_))
        ));
    }

    /// A profile for another game, or one that does not start Quilt, is refused.
    #[tokio::test]
    async fn a_profile_of_another_game_or_entry_point_is_refused() {
        for bad in [
            PROFILE.replace(r#""inheritsFrom": "26.3""#, r#""inheritsFrom": "26.2""#),
            PROFILE.replace(
                MAIN_CLASS,
                "net.fabricmc.loader.impl.launch.knot.KnotClient",
            ),
        ] {
            assert_ne!(bad, PROFILE);
            let server = MockServer::start().await;
            serve_profile(&server, &bad).await;
            let got =
                fetch_quilt_profile(&client(), &Endpoints::all(&server.uri()), "26.3", "0.30.2")
                    .await;
            assert!(matches!(got, Err(Error::BadData(_))), "{got:?}");
        }
    }

    #[test]
    fn the_provided_fabric_version_is_read_from_the_installed_loader_jar() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(provided_fabric(dir.path(), "0.30.2"), FABRIC_LEVEL);
        let jar = dir
            .path()
            .join("org/quiltmc/quilt-loader/0.30.2/quilt-loader-0.30.2.jar");
        std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        z.start_file("quilt.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(
            &mut z,
            br#"{"quilt_loader":{"id":"quilt_loader","provides":[{"id":"fabricloader","version":"0.21.0"}]}}"#,
        )
        .unwrap();
        z.finish().unwrap();
        assert_eq!(provided_fabric(dir.path(), "0.30.2"), "0.21.0");
        assert_eq!(provided_fabric(dir.path(), "../0.30.2"), FABRIC_LEVEL);
    }
}
