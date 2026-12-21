//! The Minecraft profile's skin and cape: read the active ones and the owned capes, upload a
//! skin PNG, go back to the default skin, wear one of the owned capes or none.
//!
//! Minecraft services (`api.minecraftservices.com`, bearer = the session's token):
//! `GET /minecraft/profile` (`skins[]` with `state`, `url`, `variant`; `capes[]` with `id`,
//! `state` ACTIVE|INACTIVE, `url`, `alias`),
//! `POST /minecraft/profile/skins` (multipart: `variant` = `classic`|`slim`, `file` = the PNG),
//! `DELETE /minecraft/profile/skins/active`, `PUT /minecraft/profile/capes/active` (JSON
//! `{"capeId": …}`; 400 "profile does not own cape") and `DELETE /minecraft/profile/capes/active`
//! (minecraft.wiki "Mojang API"; both answer with the profile). The skin and
//! cape pictures are fetched only from [`Endpoints::textures`](crate::Endpoints)
//! (`textures.minecraft.net`), without a token.
//!
//! A 401 is [`AuthError::SessionExpired`] (the caller signs in again once:
//! `session::skin_call`); any other failure is [`Error::Status`] with only the URL and the code.

use crate::Ctx;
use crate::auth::{AuthError, Session, parse_scrubbed, status};
use crate::error::{Error, Result};
use crate::net::{AUTH_MAX, get_bytes, read_capped};
use std::time::SystemTime;

/// The largest skin PNG uploaded or downloaded (a 64×64 skin is a few KB).
pub const MAX_SKIN_PNG: u64 = 1 << 20;

/// The profile's active skin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveSkin {
    /// Where the picture is (as the profile says; fetched through [`texture`]).
    pub url: String,
    /// `SLIM` (Alex's arms) rather than `CLASSIC`.
    pub slim: bool,
}

/// One cape the profile owns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cape {
    /// Mojang's id of the cape (what [`set_cape`] sends); always [`valid_cape_id`].
    pub id: String,
    /// Its name, as Mojang gives it (`Migrator`, `Pan`, …); may be empty.
    pub alias: String,
    /// Where its picture is (fetched through [`cape_texture`]).
    pub url: String,
    /// Worn now (`state` ACTIVE).
    pub active: bool,
}

/// What the profile says about the player's look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileSkins {
    /// `None`: no active skin listed (the game shows a default one).
    pub skin: Option<ActiveSkin>,
    /// Every cape the profile owns, in the profile's order (at most [`MAX_CAPES`]).
    pub capes: Vec<Cape>,
}

impl ProfileSkins {
    /// The cape worn now, if any.
    pub fn active_cape(&self) -> Option<&Cape> {
        self.capes.iter().find(|c| c.active)
    }
}

/// The most capes taken from one profile (a player owns a handful; a longer list is cut).
pub const MAX_CAPES: usize = 64;

/// Whether `id` can be a cape's id: 1–64 ASCII letters, digits and `-` (Mojang's are UUIDs).
/// Only such ids are sent or used as a cache file's name.
pub fn valid_cape_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[derive(serde::Deserialize)]
pub(crate) struct Profile {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default)]
    skins: Vec<Texture>,
    #[serde(default)]
    capes: Vec<Texture>,
}

#[derive(serde::Deserialize)]
struct Texture {
    #[serde(default)]
    id: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    variant: String,
    #[serde(default)]
    alias: String,
}

impl Profile {
    pub(crate) fn skins(&self) -> ProfileSkins {
        let active = |t: &&Texture| t.state.eq_ignore_ascii_case("ACTIVE");
        ProfileSkins {
            skin: (self.skins.iter().find(active))
                .filter(|t| !t.url.is_empty())
                .map(|t| ActiveSkin {
                    url: t.url.clone(),
                    slim: t.variant.eq_ignore_ascii_case("SLIM"),
                }),
            capes: (self.capes.iter())
                .filter(|t| valid_cape_id(&t.id) && !t.url.is_empty())
                .take(MAX_CAPES)
                .map(|t| Cape {
                    id: t.id.clone(),
                    alias: t.alias.clone(),
                    url: t.url.clone(),
                    active: active(&t),
                })
                .collect(),
        }
    }
}

/// Refuses anything but a skin PNG: the PNG signature, an IHDR of 64×64 or 64×32, at most
/// [`MAX_SKIN_PNG`] bytes.
pub fn check_png(png: &[u8]) -> Result<()> {
    let bad = |why: &str| Err(Error::BadData(format!("not a skin PNG: {why}")));
    if png.len() as u64 > MAX_SKIN_PNG {
        return bad("too large");
    }
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return bad("not a PNG");
    }
    let n = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    match (n(16), n(20)) {
        (64, 64 | 32) => Ok(()),
        (w, h) => bad(&format!("{w}×{h}")),
    }
}

/// Refuses anything but a cape PNG: the PNG signature, an IHDR of 64×32 (every cape on
/// `textures.minecraft.net`), at most [`MAX_SKIN_PNG`] bytes.
pub fn check_cape_png(png: &[u8]) -> Result<()> {
    let bad = |why: &str| Err(Error::BadData(format!("not a cape PNG: {why}")));
    if png.len() as u64 > MAX_SKIN_PNG {
        return bad("too large");
    }
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return bad("not a PNG");
    }
    let n = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    match (n(16), n(20)) {
        (64, 32) => Ok(()),
        (w, h) => bad(&format!("{w}×{h}")),
    }
}

/// The message of the error [`set_cape`] gives for a cape the profile does not own (Mojang's 400,
/// or an id not in the profile's list, refused before sending).
pub const CAPE_NOT_OWNED: &str = "profile does not own cape";

/// Maps a skin call's answer: 2xx is fine, 401 means the token is no longer good.
fn checked(url: &str, resp: &reqwest::Response) -> Result<()> {
    match resp.status().as_u16() {
        200..=299 => Ok(()),
        401 => Err(AuthError::SessionExpired.into()),
        _ => Err(status(url, resp)),
    }
}

/// The profile's skin and cape now.
pub async fn read(ctx: &Ctx, session: &Session) -> Result<ProfileSkins> {
    let url = format!("{}/minecraft/profile", ctx.ep.mc_services);
    let resp = (ctx.auth_client.get(&url))
        .bearer_auth(session.access_token().expose())
        .send()
        .await?;
    checked(&url, &resp)?;
    let p: Profile = parse_scrubbed(
        &read_capped(resp, &url, AUTH_MAX).await?,
        "Minecraft profile",
    )?;
    Ok(p.skins())
}

/// Makes `png` (checked with [`check_png`]) the profile's skin, for slim or classic arms.
pub async fn upload(ctx: &Ctx, session: &Session, png: &[u8], slim: bool) -> Result<()> {
    check_png(png)?;
    let url = format!("{}/minecraft/profile/skins", ctx.ep.mc_services);
    let (boundary, body) = multipart(png, slim);
    let resp = (ctx.auth_client.post(&url))
        .bearer_auth(session.access_token().expose())
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await?;
    checked(&url, &resp)
}

/// Back to the default skin.
pub async fn reset(ctx: &Ctx, session: &Session) -> Result<()> {
    let url = format!("{}/minecraft/profile/skins/active", ctx.ep.mc_services);
    let resp = (ctx.auth_client.delete(&url))
        .bearer_auth(session.access_token().expose())
        .send()
        .await?;
    checked(&url, &resp)
}

/// Wears the owned cape `id`. `owned` is the profile's list as last read: an id not in it (or not
/// a [`valid_cape_id`]) is refused before anything is sent. Mojang's 400 (the profile does not own
/// it) comes back as `Error::BadData(`[`CAPE_NOT_OWNED`]`)`, 401 as an expired session.
pub async fn set_cape(ctx: &Ctx, session: &Session, owned: &[Cape], id: &str) -> Result<()> {
    if !valid_cape_id(id) || !owned.iter().any(|c| c.id == id) {
        return Err(Error::BadData(CAPE_NOT_OWNED.into()));
    }
    let url = format!("{}/minecraft/profile/capes/active", ctx.ep.mc_services);
    let resp = (ctx.auth_client.put(&url))
        .bearer_auth(session.access_token().expose())
        .json(&serde_json::json!({ "capeId": id }))
        .send()
        .await?;
    if resp.status().as_u16() == 400 {
        return Err(Error::BadData(CAPE_NOT_OWNED.into()));
    }
    checked(&url, &resp)
}

/// No cape worn (the owned ones stay owned).
pub async fn hide_cape(ctx: &Ctx, session: &Session) -> Result<()> {
    let url = format!("{}/minecraft/profile/capes/active", ctx.ep.mc_services);
    let resp = (ctx.auth_client.delete(&url))
        .bearer_auth(session.access_token().expose())
        .send()
        .await?;
    checked(&url, &resp)
}

/// The picture of a profile skin. Only a URL on [`Endpoints::textures`](crate::Endpoints)'s host
/// is taken, and it is fetched from that endpoint (its path only, no token), so the profile's
/// `http://` URL is fetched over https. The answer must be a skin PNG.
pub async fn texture(ctx: &Ctx, url: &str) -> Result<Vec<u8>> {
    let png = pinned_picture(ctx, url).await?;
    check_png(&png)?;
    Ok(png)
}

/// The picture of an owned cape: from the same pinned host as [`texture`], the same way; the
/// answer must be a cape PNG ([`check_cape_png`]).
pub async fn cape_texture(ctx: &Ctx, url: &str) -> Result<Vec<u8>> {
    let png = pinned_picture(ctx, url).await?;
    check_cape_png(&png)?;
    Ok(png)
}

/// The bytes at `url` when it is on the textures host (see [`texture`]), at most
/// [`MAX_SKIN_PNG`].
async fn pinned_picture(ctx: &Ctx, url: &str) -> Result<Vec<u8>> {
    let refused = || Error::BadData(format!("{url}: not a textures.minecraft.net picture"));
    let parsed = reqwest::Url::parse(url).map_err(|_| refused())?;
    if !on_textures_host(&parsed, &ctx.ep.textures) {
        return Err(refused());
    }
    let from = format!("{}{}", ctx.ep.textures.trim_end_matches('/'), parsed.path());
    // The login client follows a redirect only on the host (and port) it talks to: the picture never comes from
    // another host, also not from an official download host the game-file client would follow a hop to.
    get_bytes(&ctx.auth_client, &from, MAX_SKIN_PNG).await
}

/// Whether `url` (http or https, as the profile gives it) is on the host of `textures`; a port is
/// compared only when the URL names one.
fn on_textures_host(url: &reqwest::Url, textures: &str) -> bool {
    let Ok(t) = reqwest::Url::parse(textures) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|h| Some(h) == t.host_str())
        && url
            .port()
            .is_none_or(|p| Some(p) == t.port_or_known_default())
}

/// `multipart/form-data` with `variant` and `file` (`skin.png`, `image/png`); the boundary is one
/// the picture does not contain.
fn multipart(png: &[u8], slim: bool) -> (String, Vec<u8>) {
    let mut n = 0u32;
    let boundary = loop {
        let b = format!("----PlayergencySkin{n:08x}");
        if !png.windows(b.len()).any(|w| w == b.as_bytes()) {
            break b;
        }
        n += 1;
    };
    let mut body = Vec::with_capacity(png.len() + 300);
    let variant = if slim { "slim" } else { "classic" };
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\n{variant}\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\n\
             Content-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(png);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (boundary, body)
}

/// The `launcher.log` line of a successful sign-in: the account, the first 8 characters of its
/// uuid, when the session expires (UTC) and the `step` (`device code`, `refresh`). Never a token.
pub fn sign_in_line(session: &Session, step: &str) -> String {
    let uuid: String = session.uuid().chars().take(8).collect();
    let until = session.expires_at();
    let left = until
        .duration_since(SystemTime::now())
        .map_or(0, |d| d.as_secs() / 60);
    format!(
        "sign-in ok ({step}): {}, uuid {uuid}…, session until {} UTC ({left} min)",
        session.name(),
        crate::launch::timestamp(until),
    )
}

/// What a skin call's result says in `launcher.log`: `HTTP 200`, the failed status, or the
/// error's kind (never its body).
pub fn log_status<T>(r: &Result<T>) -> String {
    match r {
        Ok(_) => "HTTP 2xx".into(),
        Err(Error::Status { status, .. }) => format!("HTTP {status}"),
        Err(Error::Auth(AuthError::SessionExpired)) => "HTTP 401".into(),
        Err(e) => format!("{:?}: {e}", e.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::MC_TOKEN;
    use crate::{ClientOpts, Endpoints, Layout};
    use serde_json::json;
    use std::time::Duration;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{header, method, path},
    };

    pub(crate) fn png(w: u32, h: u32) -> Vec<u8> {
        // Just the header a check reads; the services in these tests never decode it.
        let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        p.extend_from_slice(&w.to_be_bytes());
        p.extend_from_slice(&h.to_be_bytes());
        p.extend_from_slice(b"\x08\x06\0\0\0rest-of-the-picture");
        p
    }

    fn ctx(server: &MockServer) -> Ctx {
        Ctx::new(
            Layout::new("/nonexistent"),
            Endpoints::all(&server.uri()),
            ClientOpts { allow_http: true },
        )
        .unwrap()
    }

    fn session() -> Session {
        Session::for_tests(
            "Steve",
            "0123456789abcdef",
            MC_TOKEN,
            SystemTime::now() + Duration::from_secs(3600),
        )
    }

    fn profile_body() -> serde_json::Value {
        json!({
            "id": "0123456789abcdef", "name": "Steve",
            "skins": [
                {"id": "a", "state": "INACTIVE", "url": "http://textures.minecraft.net/texture/old", "variant": "CLASSIC"},
                {"id": "b", "state": "ACTIVE", "url": "http://textures.minecraft.net/texture/abc", "variant": "SLIM", "alias": "ALEX"}
            ],
            "capes": [
                {"id": "c-1", "state": "ACTIVE", "url": "http://textures.minecraft.net/texture/cape", "alias": "Migrator"},
                {"id": "c-2", "state": "INACTIVE", "url": "http://textures.minecraft.net/texture/pan", "alias": "Pan"},
                {"id": "../../etc", "state": "INACTIVE", "url": "http://textures.minecraft.net/texture/x", "alias": "Bad"},
                {"id": "c-4", "state": "INACTIVE", "alias": "No picture"}
            ]
        })
    }

    #[test]
    fn the_active_skin_and_cape_are_read_and_missing_fields_are_fine() {
        let p: Profile = serde_json::from_value(profile_body()).unwrap();
        let s = p.skins();
        let skin = s.skin.clone().unwrap();
        assert_eq!(skin.url, "http://textures.minecraft.net/texture/abc");
        assert!(skin.slim);
        assert_eq!(s.active_cape().map(|c| c.alias.as_str()), Some("Migrator"));
        // Every owned cape with an id fit to send and a picture, in the profile's order.
        let ids: Vec<_> = s.capes.iter().map(|c| (c.id.as_str(), c.active)).collect();
        assert_eq!(ids, [("c-1", true), ("c-2", false)]);
        assert_eq!(s.capes[1].url, "http://textures.minecraft.net/texture/pan");
        // Only id and name (older answers, the other tests' mocks): no skin, no cape.
        let p: Profile = serde_json::from_value(json!({"id": "x", "name": "y"})).unwrap();
        assert_eq!(p.skins(), ProfileSkins::default());
    }

    #[test]
    fn only_skin_sized_pngs_pass() {
        assert!(check_png(&png(64, 64)).is_ok());
        assert!(check_png(&png(64, 32)).is_ok());
        assert!(check_png(&png(128, 128)).is_err());
        assert!(check_png(b"GIF89a not a png at all.....").is_err());
        let mut big = png(64, 64);
        big.resize(MAX_SKIN_PNG as usize + 1, 0);
        assert!(check_png(&big).is_err());
    }

    #[tokio::test]
    async fn read_asks_the_profile_with_the_bearer() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/minecraft/profile"))
            .and(header(
                "authorization",
                format!("Bearer {MC_TOKEN}").as_str(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(profile_body()))
            .expect(1)
            .mount(&server)
            .await;
        let s = read(&ctx(&server), &session()).await.unwrap();
        assert!(s.skin.unwrap().slim);
    }

    #[tokio::test]
    async fn upload_sends_variant_and_file_with_the_bearer() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/minecraft/profile/skins"))
            .and(header(
                "authorization",
                format!("Bearer {MC_TOKEN}").as_str(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(profile_body()))
            .expect(1)
            .mount(&server)
            .await;
        upload(&ctx(&server), &session(), &png(64, 64), true)
            .await
            .unwrap();
        let req = &server.received_requests().await.unwrap()[0];
        let ct = req.headers.get("content-type").unwrap().to_str().unwrap();
        let boundary = ct.strip_prefix("multipart/form-data; boundary=").unwrap();
        let has = |needle: &[u8]| req.body.windows(needle.len()).any(|w| w == needle);
        assert!(req.body.starts_with(format!("--{boundary}\r\n").as_bytes()));
        assert!(
            req.body
                .ends_with(format!("\r\n--{boundary}--\r\n").as_bytes())
        );
        assert!(has(
            b"Content-Disposition: form-data; name=\"variant\"\r\n\r\nslim\r\n"
        ));
        let file = b"Content-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\n\
            Content-Type: image/png\r\n\r\n";
        let mut part = file.to_vec();
        part.extend_from_slice(&png(64, 64));
        part.extend_from_slice(b"\r\n--");
        assert!(has(&part), "the file part holds the whole PNG");
        // A picture that is not a skin is never sent.
        assert!(
            upload(&ctx(&server), &session(), &png(32, 32), false)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn reset_deletes_the_active_skin() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/minecraft/profile/skins/active"))
            .and(header(
                "authorization",
                format!("Bearer {MC_TOKEN}").as_str(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(profile_body()))
            .expect(1)
            .mount(&server)
            .await;
        reset(&ctx(&server), &session()).await.unwrap();
    }

    #[tokio::test]
    async fn a_401_is_an_expired_session_and_a_429_its_status() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(401).set_body_string("token=leak"))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(429).set_body_string("slow down"))
            .mount(&server)
            .await;
        let c = ctx(&server);
        let r = reset(&c, &session()).await;
        assert!(matches!(r, Err(Error::Auth(AuthError::SessionExpired))));
        assert_eq!(log_status(&r), "HTTP 401");
        let r = upload(&c, &session(), &png(64, 64), false).await;
        assert!(matches!(r, Err(Error::Status { status: 429, .. })));
        assert_eq!(log_status(&r), "HTTP 429");
        assert_eq!(r.unwrap_err().kind(), crate::ErrorKind::Network);
    }

    #[tokio::test]
    async fn textures_come_only_from_the_textures_host() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/texture/abc"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(64, 64)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/texture/big"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(640, 480)))
            .mount(&server)
            .await;
        let c = ctx(&server);
        let ok = texture(&c, &format!("{}/texture/abc", server.uri())).await;
        assert_eq!(ok.unwrap(), png(64, 64));
        // Another host, even with the same path: refused before any request.
        let before = server.received_requests().await.unwrap().len();
        for url in [
            "https://evil.example/texture/abc",
            "http://textures.minecraft.net.evil.example/texture/abc",
            "file:///etc/passwd",
            "not a url",
        ] {
            assert!(texture(&c, url).await.is_err(), "{url}");
        }
        assert_eq!(server.received_requests().await.unwrap().len(), before);
        // The answer must be a skin too.
        let big = texture(&c, &format!("{}/texture/big", server.uri())).await;
        assert!(big.is_err());
    }

    /// The pin holds past the first URL: a redirect from the textures host to another host – here one the
    /// game-file client would follow (the version lists' host) – is refused before anything reaches it; a hop on
    /// the textures host itself is followed.
    #[tokio::test]
    async fn a_picture_follows_no_redirect_off_the_textures_host() {
        let textures = MockServer::start().await;
        let other = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(64, 64)))
            .mount(&other)
            .await;
        Mock::given(method("GET"))
            .and(path("/texture/away"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("{}/texture/abc", other.uri())),
            )
            .mount(&textures)
            .await;
        Mock::given(method("GET"))
            .and(path("/texture/moved"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("{}/texture/abc", textures.uri())),
            )
            .mount(&textures)
            .await;
        Mock::given(method("GET"))
            .and(path("/texture/abc"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(64, 32)))
            .mount(&textures)
            .await;
        let mut ep = Endpoints::all(&textures.uri());
        ep.piston_meta = other.uri();
        let c = Ctx::new(
            Layout::new("/nonexistent"),
            ep,
            ClientOpts { allow_http: true },
        )
        .unwrap();
        assert!(
            c.ep.allowed_hosts()
                .allows(&reqwest::Url::parse(&other.uri()).unwrap())
        );
        let away = format!("{}/texture/away", textures.uri());
        assert!(texture(&c, &away).await.is_err());
        assert!(cape_texture(&c, &away).await.is_err());
        assert_eq!(other.received_requests().await.unwrap().len(), 0);
        let moved = format!("{}/texture/moved", textures.uri());
        assert_eq!(cape_texture(&c, &moved).await.unwrap(), png(64, 32));
    }

    #[test]
    fn the_real_textures_host_takes_the_profiles_http_url() {
        let real = Endpoints::default().textures;
        let ok = |u: &str| on_textures_host(&reqwest::Url::parse(u).unwrap(), &real);
        assert!(ok("http://textures.minecraft.net/texture/abc"));
        assert!(ok("https://textures.minecraft.net/texture/abc"));
        assert!(!ok("https://textures.minecraft.net:8443/texture/abc"));
        assert!(!ok("https://user@textures.minecraft.net/texture/abc"));
        assert!(!ok("https://minecraft.net/texture/abc"));
        assert!(!ok("ftp://textures.minecraft.net/texture/abc"));
    }

    fn capes() -> Vec<Cape> {
        let p: Profile = serde_json::from_value(profile_body()).unwrap();
        p.skins().capes
    }

    #[tokio::test]
    async fn set_cape_puts_the_id_as_json_with_the_bearer() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/minecraft/profile/capes/active"))
            .and(header(
                "authorization",
                format!("Bearer {MC_TOKEN}").as_str(),
            ))
            .and(wiremock::matchers::body_json(json!({"capeId": "c-2"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(profile_body()))
            .expect(1)
            .mount(&server)
            .await;
        set_cape(&ctx(&server), &session(), &capes(), "c-2")
            .await
            .unwrap();
        // An id the profile did not list, or one unfit to send: refused before any request.
        for id in ["c-9", "../../etc", "", "c 2"] {
            let r = set_cape(&ctx(&server), &session(), &capes(), id).await;
            assert!(
                matches!(&r, Err(Error::BadData(m)) if m == CAPE_NOT_OWNED),
                "{id}: {r:?}"
            );
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn hide_cape_deletes_the_active_cape() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/minecraft/profile/capes/active"))
            .and(header(
                "authorization",
                format!("Bearer {MC_TOKEN}").as_str(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(profile_body()))
            .expect(1)
            .mount(&server)
            .await;
        hide_cape(&ctx(&server), &session()).await.unwrap();
    }

    #[tokio::test]
    async fn cape_calls_map_400_401_429_and_a_dead_network() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(
                    json!({"path": "/minecraft/profile/capes/active", "errorMessage": "profile does not own cape"}),
                ),
            )
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(401).set_body_string("token=leak"))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(429).set_body_string("slow down"))
            .mount(&server)
            .await;
        let c = ctx(&server);
        let r = set_cape(&c, &session(), &capes(), "c-1").await;
        assert!(
            matches!(&r, Err(Error::BadData(m)) if m == CAPE_NOT_OWNED),
            "{r:?}"
        );
        let r = hide_cape(&c, &session()).await;
        assert!(matches!(r, Err(Error::Auth(AuthError::SessionExpired))));
        assert_eq!(log_status(&r), "HTTP 401");
        let r = hide_cape(&c, &session()).await;
        assert!(matches!(r, Err(Error::Status { status: 429, .. })));
        assert_eq!(log_status(&r), "HTTP 429");
        // Nobody listening: a network error, never a panic or a 2xx.
        let dead = Endpoints::all("http://127.0.0.1:9");
        let dead = Ctx::new(
            Layout::new("/nonexistent"),
            dead,
            ClientOpts { allow_http: true },
        )
        .unwrap();
        let r = set_cape(&dead, &session(), &capes(), "c-1").await;
        assert_eq!(r.unwrap_err().kind(), crate::ErrorKind::Network);
    }

    #[tokio::test]
    async fn cape_pictures_come_only_from_the_textures_host_and_are_64_by_32() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/texture/cape"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(64, 32)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/texture/skin"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(64, 64)))
            .mount(&server)
            .await;
        let c = ctx(&server);
        let ok = cape_texture(&c, &format!("{}/texture/cape", server.uri())).await;
        assert_eq!(ok.unwrap(), png(64, 32));
        let skin = cape_texture(&c, &format!("{}/texture/skin", server.uri())).await;
        assert!(skin.is_err(), "a 64×64 picture is no cape");
        let before = server.received_requests().await.unwrap().len();
        for url in [
            "https://evil.example/texture/cape",
            "http://textures.minecraft.net.evil.example/texture/cape",
        ] {
            assert!(cape_texture(&c, url).await.is_err(), "{url}");
        }
        assert_eq!(server.received_requests().await.unwrap().len(), before);
        assert!(check_cape_png(&png(64, 32)).is_ok());
        assert!(check_cape_png(&png(22, 17)).is_err());
    }

    #[test]
    fn the_sign_in_line_names_the_account_never_the_token() {
        let line = sign_in_line(&session(), "refresh");
        assert!(line.starts_with("sign-in ok (refresh): Steve, uuid 01234567…, session until "));
        assert!(!line.contains(MC_TOKEN));
        assert!(!line.contains("0123456789abcdef"));
    }
}
