//! `version_manifest_v2.json`: the list of every game version.

use crate::{
    error::{Error, Result},
    net::{Endpoints, JSON_MAX, get_bytes},
};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Latest {
    pub release: String,
    pub snapshot: String,
}

/// One entry of the manifest; `sha1` is the digest of the version JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct VersionRef {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub sha1: String,
    /// When it came out (RFC 3339), as the manifest says.
    #[serde(default, rename = "releaseTime")]
    pub release_time: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionManifest {
    pub latest: Latest,
    pub versions: Vec<VersionRef>,
}

pub async fn fetch_manifest(client: &reqwest::Client, ep: &Endpoints) -> Result<VersionManifest> {
    let url = format!("{}/mc/game/version_manifest_v2.json", ep.piston_meta);
    let body = get_bytes(client, &url, JSON_MAX).await?;
    serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: "version manifest".into(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{ClientOpts, Endpoints, http_client};
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    #[tokio::test]
    async fn fetches_manifest() {
        let server = MockServer::start().await;
        let body = include_bytes!("../../tests/fixtures/version_manifest_v2.json");
        Mock::given(method("GET"))
            .and(path("/mc/game/version_manifest_v2.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.to_vec()))
            .mount(&server)
            .await;
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let m = fetch_manifest(&client, &Endpoints::all(&server.uri()))
            .await
            .unwrap();
        assert_eq!(m.latest.release, "26.3");
        assert_eq!(m.latest.snapshot, "26.4-snapshot-10");
        assert_eq!(m.versions.len(), 5);
        assert_eq!(m.versions[1].kind, "release");
    }
}
