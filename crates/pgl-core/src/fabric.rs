//! Fabric's meta API: loader versions and the launcher profile of a game + loader pair.

use crate::{
    error::{Error, Result},
    layout::safe_segment,
    mojang::version::VersionJson,
    net::{Endpoints, JSON_MAX, get_bytes},
};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderRef {
    pub version: String,
    pub stable: bool,
}

#[derive(Deserialize)]
struct LoaderEntry {
    loader: LoaderInfo,
}

#[derive(Deserialize)]
struct LoaderInfo {
    version: String,
    stable: bool,
}

/// A version string that is safe to put into a URL path segment.
fn check_segment(what: &str, s: &str) -> Result<()> {
    let ok = safe_segment(s).is_ok()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    if ok {
        Ok(())
    } else {
        Err(Error::Config(format!("invalid {what}: {s:?}")))
    }
}

#[derive(Deserialize)]
struct GameEntry {
    version: String,
}

/// Every game version Fabric has a loader for (`/v2/versions/game`, one call).
pub async fn fabric_games(client: &reqwest::Client, ep: &Endpoints) -> Result<Vec<String>> {
    let url = format!("{}/v2/versions/game", ep.fabric_meta);
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let entries: Vec<GameEntry> = serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: "fabric game versions".into(),
        source,
    })?;
    Ok(entries.into_iter().map(|e| e.version).collect())
}

/// Loader versions Fabric offers for a game version, newest first (as served).
pub async fn fabric_loaders(
    client: &reqwest::Client,
    ep: &Endpoints,
    game: &str,
) -> Result<Vec<LoaderRef>> {
    check_segment("game version", game)?;
    let url = format!("{}/v2/versions/loader/{game}", ep.fabric_meta);
    let body = get_bytes(client, &url, JSON_MAX).await?;
    let entries: Vec<LoaderEntry> =
        serde_json::from_slice(&body).map_err(|source| Error::Parse {
            what: format!("fabric loaders for {game}"),
            source,
        })?;
    let mut loaders: Vec<LoaderRef> = entries
        .into_iter()
        .map(|e| LoaderRef {
            version: e.loader.version,
            stable: e.loader.stable,
        })
        .collect();
    newest_first(&mut loaders);
    Ok(loaders)
}

/// Sorts loaders newest first by their versions (B2 review: "the first stable" relied on the order Fabric
/// serves). A version that does not read goes after those that do, in the order served.
pub fn newest_first(loaders: &mut [LoaderRef]) {
    use crate::modcheck::version::compare;
    use std::cmp::Ordering;
    let semantic = |v: &str| compare(v, v).is_some();
    loaders.sort_by(|a, b| match (semantic(&a.version), semantic(&b.version)) {
        (true, true) => compare(&b.version, &a.version).unwrap_or(Ordering::Equal),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => Ordering::Equal,
    });
}

/// The launcher profile (a version JSON that inherits from the game version).
pub async fn fetch_fabric_profile(
    client: &reqwest::Client,
    ep: &Endpoints,
    game: &str,
    loader: &str,
) -> Result<VersionJson> {
    check_segment("game version", game)?;
    check_segment("loader version", loader)?;
    let url = format!(
        "{}/v2/versions/loader/{game}/{loader}/profile/json",
        ep.fabric_meta
    );
    let body = get_bytes(client, &url, JSON_MAX).await?;
    serde_json::from_slice(&body).map_err(|source| Error::Parse {
        what: format!("fabric profile {game}/{loader}"),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{ClientOpts, http_client};
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    pub(crate) const PROFILE: &[u8] = include_bytes!("../tests/fixtures/fabric-26.3-0.20.1.json");

    #[tokio::test]
    async fn lists_loaders() {
        let server = MockServer::start().await;
        // Served oldest first: listed newest first all the same (B2 review).
        let body = r#"[{"loader":{"version":"0.21.0-beta.1","stable":false}},
                       {"loader":{"version":"0.20.1","stable":true,"build":1}}]"#;
        Mock::given(method("GET"))
            .and(path("/v2/versions/loader/26.3"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let l = fabric_loaders(&client, &Endpoints::all(&server.uri()), "26.3")
            .await
            .unwrap();
        assert_eq!(
            l,
            vec![
                LoaderRef {
                    version: "0.21.0-beta.1".into(),
                    stable: false
                },
                LoaderRef {
                    version: "0.20.1".into(),
                    stable: true
                }
            ]
        );
    }

    #[tokio::test]
    async fn fetches_profile_and_rejects_bad_segments() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v2/versions/loader/26.3/0.20.1/profile/json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(PROFILE.to_vec()))
            .mount(&server)
            .await;
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let ep = Endpoints::all(&server.uri());
        let p = fetch_fabric_profile(&client, &ep, "26.3", "0.20.1")
            .await
            .unwrap();
        assert_eq!(p.inherits_from.as_deref(), Some("26.3"));
        assert!(matches!(
            fetch_fabric_profile(&client, &ep, "26.3/../x", "0.20.1").await,
            Err(Error::Config(_))
        ));
        assert!(matches!(
            fabric_loaders(&client, &ep, "").await,
            Err(Error::Config(_))
        ));
    }

    /// Served out of order: the newest stable still wins (0.20.1 over 0.9.3 and 0.20.0; the unstable 0.21.0-beta
    /// first but not stable); a name that does not read goes last.
    #[test]
    fn loaders_are_sorted_newest_first() {
        let l = |v: &str, stable: bool| LoaderRef {
            version: v.into(),
            stable,
        };
        let mut list = vec![
            l("0.9.3", true),
            l("weird", true),
            l("0.20.0", false),
            l("0.21.0-beta.1", false),
            l("0.20.1", true),
            l("0.16.14", true),
        ];
        newest_first(&mut list);
        let order: Vec<&str> = list.iter().map(|x| x.version.as_str()).collect();
        assert_eq!(
            order,
            [
                "0.21.0-beta.1",
                "0.20.1",
                "0.20.0",
                "0.16.14",
                "0.9.3",
                "weird"
            ]
        );
        assert_eq!(
            list.iter().find(|x| x.stable).map(|x| x.version.as_str()),
            Some("0.20.1")
        );
    }
}
