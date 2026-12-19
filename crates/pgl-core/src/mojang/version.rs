//! The per-version JSON: libraries, arguments, asset index, Java requirement.

use crate::{
    error::{Error, Result},
    mojang::{args::ArgEntry, manifest::VersionRef, rules::Rule},
    net::{JSON_MAX, get_bytes},
};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<ArgEntry>,
    #[serde(default)]
    pub jvm: Vec<ArgEntry>,
    /// Mojang's suggested JVM flags for users (heap sizes included).
    #[serde(default, rename = "default-user-jvm")]
    pub default_user_jvm: Vec<ArgEntry>,
}

/// A library file with its path under `libraries/`.
#[derive(Debug, Clone, Deserialize)]
pub struct Artifact {
    pub path: String,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

/// A downloadable file without a path (client jar, asset index).
#[derive(Debug, Clone, Deserialize)]
pub struct FileRef {
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LibraryDownloads {
    pub artifact: Option<Artifact>,
    /// Natives jars by classifier (`natives-linux`), named by the library's `natives`.
    #[serde(default)]
    pub classifiers: HashMap<String, Artifact>,
}

/// What to leave out when a natives jar is unpacked (`META-INF/`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Extract {
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Library {
    pub name: String,
    pub downloads: Option<LibraryDownloads>,
    /// Maven base URL, used by libraries without `downloads` (Fabric).
    pub url: Option<String>,
    pub sha1: Option<String>,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
    pub size: Option<u64>,
    pub rules: Option<Vec<Rule>>,
    /// OS name to the classifier of its natives jar (`linux` → `natives-linux`; `${arch}` stands for 32 or 64).
    pub natives: Option<HashMap<String, String>>,
    pub extract: Option<Extract>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetIndexRef {
    pub id: String,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionDownloads {
    pub client: FileRef,
    /// Mojang's server jar (pre-1.6 split hosts it: `crate::legacyserver`); absent for the oldest versions.
    #[serde(default)]
    pub server: Option<FileRef>,
    /// Mojang's client mappings (1.14.4 and later until 26.1): what NeoForge 1.20.2–1.21.11 remaps the client jar
    /// with (`crate::neoforge::Installer::mojmaps`).
    #[serde(default)]
    pub client_mappings: Option<FileRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaReq {
    pub component: String,
    #[serde(rename = "majorVersion")]
    pub major_version: u32,
}

/// The game's log4j configuration (`logging.client`): the JVM argument with `${path}` and the file.
#[derive(Debug, Clone, Deserialize)]
pub struct LoggingClient {
    pub argument: String,
    pub file: LoggingFile,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LoggingFile {
    pub id: String,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Logging {
    pub client: Option<LoggingClient>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionJson {
    pub id: String,
    #[serde(rename = "inheritsFrom")]
    pub inherits_from: Option<String>,
    #[serde(rename = "mainClass")]
    pub main_class: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub arguments: Option<Arguments>,
    /// The old format's game arguments, one string split at spaces (before 1.13).
    #[serde(rename = "minecraftArguments")]
    pub minecraft_arguments: Option<String>,
    pub logging: Option<Logging>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(rename = "assetIndex")]
    pub asset_index: Option<AssetIndexRef>,
    pub downloads: Option<VersionDownloads>,
    #[serde(rename = "javaVersion")]
    pub java_version: Option<JavaReq>,
}

/// Download a version JSON, check its sha1 against the manifest entry, and
/// return it parsed together with the exact bytes (to store on disk).
pub async fn fetch_version(
    client: &reqwest::Client,
    r: &VersionRef,
) -> Result<(VersionJson, Vec<u8>)> {
    let body = get_bytes(client, &r.url, JSON_MAX).await?;
    let actual = hex::encode(Sha1::digest(&body));
    if !actual.eq_ignore_ascii_case(&r.sha1) {
        return Err(Error::HashMismatch {
            url: r.url.clone(),
            expected: r.sha1.to_ascii_lowercase(),
            actual,
        });
    }
    let v = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: format!("version {}", r.id),
        source,
    })?;
    Ok((v, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        error::Error,
        net::{ClientOpts, http_client},
    };
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/26.3.json");

    #[test]
    fn parses_real_version_fixture() {
        let v: VersionJson = serde_json::from_slice(FIXTURE).unwrap();
        assert_eq!(v.id, "26.3");
        assert_eq!(v.kind, "release");
        assert_eq!(
            v.main_class.as_deref(),
            Some("net.minecraft.client.main.Main")
        );
        let j = v.java_version.unwrap();
        assert_eq!(j.major_version, 25);
        assert_eq!(j.component, "java-runtime-epsilon");
        assert!(v.libraries.len() > 30);
        assert_eq!(v.libraries.len(), 114);
        let a = v.libraries[0].downloads.as_ref().unwrap().artifact.as_ref();
        assert_eq!(
            a.unwrap().path,
            "at/yawk/lz4/lz4-java/1.10.1/lz4-java-1.10.1.jar"
        );
        assert_eq!(v.asset_index.unwrap().id, "34");
        assert_eq!(
            v.downloads.unwrap().client.sha1,
            "e877b6a07acd633fb3bb475002175cec036e7b87"
        );
        let args = v.arguments.unwrap();
        assert!(!args.game.is_empty());
        assert!(!args.jvm.is_empty());
    }

    fn vref(server: &MockServer, sha1: &str) -> VersionRef {
        VersionRef {
            id: "26.3".into(),
            kind: "release".into(),
            url: format!("{}/v1/26.3.json", server.uri()),
            sha1: sha1.into(),
            release_time: String::new(),
        }
    }

    #[tokio::test]
    async fn fetch_version_accepts_good_sha1() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/26.3.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FIXTURE.to_vec()))
            .mount(&server)
            .await;
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let r = vref(&server, "ead839cbccf0ddf013c3f935f2840080b5cb0d26");
        let (v, raw) = fetch_version(&client, &r).await.unwrap();
        assert_eq!(v.id, "26.3");
        assert_eq!(raw, FIXTURE);
    }

    #[tokio::test]
    async fn fetch_version_rejects_bad_sha1() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/26.3.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FIXTURE.to_vec()))
            .mount(&server)
            .await;
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let r = vref(&server, "0000000000000000000000000000000000000000");
        let err = fetch_version(&client, &r).await.unwrap_err();
        assert!(matches!(err, Error::HashMismatch { .. }), "{err:?}");
    }
}
