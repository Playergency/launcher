//! Microsoft device-code login, through Xbox Live, to a Minecraft session.
//!
//! The chain is the community-documented one: Microsoft OAuth (tenant `consumers`, device-code flow,
//! scope `XboxLive.signin offline_access`) → Xbox Live user token → XSTS token for Minecraft services →
//! `login_with_xbox` → ownership check → profile.
//!
//! Every token is a [`Secret`]. Bodies that carry tokens are never placed in errors: parse failures are
//! scrubbed of body content, and on an unexpected status only the status code is reported.

use crate::accounts::CachedProfile;
use crate::error::{Error, Result};
use crate::net::{AUTH_MAX, Endpoints, read_capped};
use crate::secret::Secret;
use std::time::{Duration, SystemTime};

/// Why login failed, in terms a user can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    NoClientId,
    /// No account is saved: sign in first.
    NotSignedIn,
    /// The Minecraft session has expired: sign in again (silently, with the saved account).
    SessionExpired,
    Declined,
    CodeExpired,
    RefreshRejected,
    NoXboxAccount,
    ChildAccount,
    XboxRefused(u64),
    AppNotApproved,
    NotOwned,
    NoProfile,
    /// A child account in a Microsoft family whose parent has not allowed joining
    /// multiplayer games (LAN included): only the parent can change it, in the Xbox privacy
    /// settings. Not detected by the sign-in; the split session reports it from the game
    /// .
    MultiplayerBlocked,
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.user_message())?;
        if let AuthError::XboxRefused(code) = self {
            write!(f, " (code {code})")?;
        }
        Ok(())
    }
}

impl std::error::Error for AuthError {}

impl AuthError {
    /// A short English explanation for the user.
    pub fn user_message(&self) -> &'static str {
        match self {
            AuthError::NoClientId => {
                "No Microsoft client ID is configured – set PGL_CLIENT_ID or client_id in config.toml."
            }
            AuthError::NotSignedIn => "You are not signed in – sign in first.",
            AuthError::SessionExpired => "The Minecraft session has expired – sign in again.",
            AuthError::Declined => "The sign-in was declined.",
            AuthError::CodeExpired => "The sign-in code expired – start the login again.",
            AuthError::RefreshRejected => "The saved login is no longer valid – sign in again.",
            AuthError::NoXboxAccount => {
                "This Microsoft account has no Xbox profile – create one at xbox.com and try again."
            }
            AuthError::ChildAccount => {
                "This is a child account – an adult must add it to a Microsoft family before it can play."
            }
            AuthError::XboxRefused(_) => "Xbox Live refused the sign-in.",
            AuthError::AppNotApproved => {
                "Mojang has not approved this launcher yet – login will work once the AppID review is approved."
            }
            AuthError::NotOwned => "This account does not own Minecraft: Java Edition.",
            AuthError::MultiplayerBlocked => {
                "This child account may not join multiplayer games – a parent can allow it in the account's Xbox privacy settings."
            }
            AuthError::NoProfile => {
                "This account has no Minecraft profile yet – start the official launcher once to create one."
            }
        }
    }
}

/// A device code to show the user. `user_code` and `verification_uri` are meant to be shown;
/// the `device_code` itself is a credential.
#[derive(Debug, Clone)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    device_code: Secret,
}

/// Microsoft OAuth tokens.
#[derive(Debug, Clone)]
pub struct MsTokens {
    pub access: Secret,
    pub refresh: Secret,
}

/// A verified Minecraft session: the only thing a launch accepts. Its fields are private and
/// only [`Auth::minecraft_session`] builds one, so no code outside the login chain can make
/// up a session (there is no cracked path). The one exception is narrow offline play
/// ([`Session::offline`]), and it needs an account that signed in on this
/// device ([`CachedProfile`]).
#[derive(Debug, Clone)]
pub struct Session {
    name: String,
    uuid: String,
    xuid: String,
    access_token: Secret,
    expires_at: SystemTime,
    /// The profile's active skin and cape, as the sign-in read them.
    skins: crate::skin::ProfileSkins,
    /// The Xbox gamertag, when Xbox said it (a display name, never used to identify anyone).
    gamertag: Option<String>,
    /// The entitlements named Minecraft for Windows (Bedrock) as well (see [`BEDROCK_ENTITLEMENTS`]).
    bedrock: bool,
    /// Made by [`Session::offline`]: no sign-in reached Microsoft (online-mode servers refuse it).
    offline: bool,
}

/// How long a sign-in waits for the gamertag's XSTS answer before it goes on without one (review 1.0 N5).
const GAMERTAG_WAIT: Duration = Duration::from_secs(5);
/// The longest lifetime taken from a server's answer: far over any real one (a Minecraft token lives a day, a device
/// code 15 minutes), so nothing real is shortened, and far under what overflows a clock, which would panic.
const LIFETIME_MAX: Duration = Duration::from_secs(366 * 86400);

/// A number of seconds a server named, capped at [`LIFETIME_MAX`].
fn lifetime(secs: u64) -> Duration {
    Duration::from_secs(secs).min(LIFETIME_MAX)
}

/// How long an offline session lasts (one evening's play; the launch checks it like any other).
pub const OFFLINE_SESSION: Duration = Duration::from_secs(12 * 3600);

impl Session {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn uuid(&self) -> &str {
        &self.uuid
    }
    pub fn xuid(&self) -> &str {
        &self.xuid
    }
    pub fn access_token(&self) -> &Secret {
        &self.access_token
    }
    /// When the Minecraft access token expires (from its `expires_in`).
    pub fn expires_at(&self) -> SystemTime {
        self.expires_at
    }
    /// The profile's active skin and cape when the session was made.
    pub fn skins(&self) -> &crate::skin::ProfileSkins {
        &self.skins
    }
    /// Java Edition is owned: every verified session says so (a sign-in without it is refused).
    pub fn owns_java(&self) -> bool {
        !self.offline
    }
    /// The entitlements positively listed Bedrock. `false` is „not seen”, never „not owned”.
    pub fn owns_bedrock(&self) -> bool {
        self.bedrock
    }
    /// The account's Xbox gamertag as of the sign-in, when it could be read.
    pub fn gamertag(&self) -> Option<&str> {
        self.gamertag.as_deref()
    }
    /// True when the token has expired or expires within `margin`.
    pub fn expires_within(&self, margin: Duration) -> bool {
        self.expires_at <= SystemTime::now() + margin
    }
    /// True for a session of narrow offline play ([`Session::offline`]).
    pub fn is_offline(&self) -> bool {
        self.offline
    }

    /// Narrow offline play: the account that signed in on this device last
    /// (its name and uuid from `profile`, which only `Accounts::cached_profile` makes), when the
    /// sign-in servers cannot be reached. Single player and LAN only: the token is a random value
    /// of this start, which no server accepts. Never a name typed in, never an account that did
    /// not sign in here; the offline guard holds this to the one constructor and its one caller.
    pub fn offline(profile: &CachedProfile) -> Result<Session> {
        Ok(Session {
            name: profile.name().to_string(),
            uuid: profile.uuid().to_string(),
            xuid: String::new(),
            access_token: Secret::new(offline_token()?),
            expires_at: SystemTime::now() + OFFLINE_SESSION,
            skins: Default::default(),
            gamertag: None,
            bedrock: false,
            offline: true,
        })
    }

    /// A session for unit tests of this crate only; not compiled into any build.
    #[cfg(test)]
    pub(crate) fn for_tests(name: &str, uuid: &str, token: &str, expires_at: SystemTime) -> Self {
        Session {
            name: name.into(),
            uuid: uuid.into(),
            xuid: String::new(),
            access_token: Secret::new(token),
            expires_at,
            skins: Default::default(),
            gamertag: None,
            bedrock: false,
            offline: false,
        }
    }
}

/// 32 hex digits from the kernel's random source: the offline session's token (never a fixed
/// value, which the logs' redaction would hunt for everywhere).
#[cfg(windows)]
fn offline_token() -> Result<String> {
    // Windows has no /dev/urandom (found by the Windows tests): the system's CSPRNG through the os seam.
    let mut b = [0u8; 16];
    let n = crate::os::rustix::rand::getrandom(
        &mut b,
        crate::os::rustix::rand::GetRandomFlags::empty(),
    )
    .map_err(|e| Error::Io {
        path: "getrandom".into(),
        source: e.into(),
    })?;
    if n != b.len() {
        return Err(Error::Config("getrandom gave too few bytes".into()));
    }
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// 32 hex digits from the kernel's random source (see the Windows twin).
#[cfg(not(windows))]
fn offline_token() -> Result<String> {
    use std::io::Read as _;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|source| Error::Io {
            path: "/dev/urandom".into(),
            source,
        })?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Whether `e` says the sign-in servers cannot be reached (no connection, a timeout, a server
/// down): the one case narrow offline play is offered in. A refused, expired or not-owned sign-in
/// is never one.
pub fn unreachable(e: &Error) -> bool {
    match e {
        Error::Http(h) => !h.is_redirect() && (h.is_connect() || h.is_timeout() || h.is_request()),
        Error::Status { status, .. } => matches!(status, 408 | 502 | 503 | 504),
        _ => false,
    }
}

/// The login client.
#[derive(Debug, Clone)]
pub struct Auth {
    client: reqwest::Client,
    ep: Endpoints,
    client_id: String,
    slow_down_step: Duration,
    min_interval: Duration,
}

const SCOPE: &str = "XboxLive.signin offline_access";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const XERR_NO_XBOX: u64 = 2148916233;
const XERR_CHILD: u64 = 2148916238;

#[derive(serde::Deserialize)]
struct DeviceCodeResp {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(serde::Deserialize)]
struct TokenResp {
    access_token: String,
    refresh_token: String,
    #[allow(dead_code)]
    expires_in: u64,
}

#[derive(serde::Deserialize)]
struct OAuthErr {
    error: String,
}

#[derive(serde::Deserialize)]
struct XboxResp {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    claims: XboxClaims,
}

#[derive(serde::Deserialize)]
struct XboxClaims {
    xui: Vec<XboxUser>,
}

#[derive(serde::Deserialize)]
struct XboxUser {
    uhs: String,
    xid: Option<String>,
    /// The gamertag, only in an XSTS answer for `http://xboxlive.com`.
    gtg: Option<String>,
}

#[derive(serde::Deserialize)]
struct XErr {
    #[serde(rename = "XErr")]
    code: u64,
}

#[derive(serde::Deserialize)]
struct McLoginResp {
    access_token: String,
    expires_in: u64,
}

#[derive(serde::Deserialize)]
struct Entitlements {
    items: Vec<Entitlement>,
}

#[derive(serde::Deserialize)]
struct Entitlement {
    #[serde(default)]
    name: String,
}

/// Entitlement names that mean Minecraft for Windows (Bedrock, the PC bundle) is owned. Bedrock bought on a console,
/// a phone or another store does not appear here: only a positive match says anything.
const BEDROCK_ENTITLEMENTS: [&str; 2] = ["product_minecraft_bedrock", "game_minecraft_bedrock"];

/// Entitlement names that mean Minecraft: Java Edition is owned.
const JAVA_ENTITLEMENTS: [&str; 2] = ["product_minecraft", "game_minecraft"];

impl Auth {
    /// A login client. `client_id` is the Entra application ID; `None` or blank gives
    /// [`AuthError::NoClientId`].
    pub fn new(client: reqwest::Client, ep: Endpoints, client_id: Option<String>) -> Result<Auth> {
        let client_id = client_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or(AuthError::NoClientId)?;
        Ok(Auth {
            client,
            ep,
            client_id,
            slow_down_step: Duration::from_secs(5),
            min_interval: Duration::from_secs(1),
        })
    }

    /// How much a `slow_down` answer raises the polling interval (default 5 s).
    pub fn with_slow_down_step(self, step: Duration) -> Self {
        Self {
            slow_down_step: step,
            ..self
        }
    }

    /// The shortest polling interval, whatever the server says (1 s; tests only).
    #[cfg(test)]
    pub fn with_min_interval(self, min: Duration) -> Self {
        Self {
            min_interval: min,
            ..self
        }
    }

    fn token_url(&self) -> String {
        format!("{}/consumers/oauth2/v2.0/token", self.ep.ms_login)
    }

    async fn post_form(&self, url: &str, pairs: &[(&str, &str)]) -> Result<reqwest::Response> {
        Ok(self
            .client
            .post(url)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(form_encode(pairs))
            .send()
            .await?)
    }

    /// Ask Microsoft for a device code. Show `user_code` and `verification_uri` to the user,
    /// then call [`Auth::poll_device`].
    pub async fn start_device(&self) -> Result<DeviceCode> {
        let url = format!("{}/consumers/oauth2/v2.0/devicecode", self.ep.ms_login);
        let resp = self
            .post_form(&url, &[("client_id", &self.client_id), ("scope", SCOPE)])
            .await?;
        if !resp.status().is_success() {
            return Err(status(&url, &resp));
        }
        let r: DeviceCodeResp = parse_scrubbed(
            &read_capped(resp, &url, AUTH_MAX).await?,
            "device code response",
        )?;
        Ok(DeviceCode {
            user_code: r.user_code,
            verification_uri: r.verification_uri,
            expires_in: r.expires_in,
            interval: r.interval,
            device_code: Secret::new(r.device_code),
        })
    }

    /// Poll until the user finishes signing in, declines, or the code expires. Honours `interval`
    /// and `slow_down`; transport errors and 5xx answers are retried at the current interval until
    /// the deadline. Stops by itself with [`AuthError::CodeExpired`] once `expires_in` has
    /// elapsed, whatever the server keeps answering.
    pub async fn poll_device(&self, dc: &DeviceCode) -> Result<MsTokens> {
        let deadline = tokio::time::Instant::now() + lifetime(dc.expires_in);
        let mut interval = lifetime(dc.interval).max(self.min_interval);
        let url = self.token_url();
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            tokio::time::sleep(interval.min(remaining)).await;
            let sent = self
                .post_form(
                    &url,
                    &[
                        ("grant_type", DEVICE_GRANT),
                        ("client_id", &self.client_id),
                        ("device_code", dc.device_code.expose()),
                    ],
                )
                .await;
            // A dropped connection or a server error must not end a long sign-in: retry until the
            // deadline, and report it only if it is still failing then.
            let resp = match sent {
                // "Too many requests" is the server's slow_down without the OAuth body: wait longer, never end
                // the sign-in the player is in the middle of.
                Ok(resp) if resp.status().as_u16() == 429 => {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(status(&url, &resp));
                    }
                    interval += self.slow_down_step;
                    continue;
                }
                Ok(resp) if resp.status().is_server_error() => {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(status(&url, &resp));
                    }
                    continue;
                }
                Ok(resp) => resp,
                Err(e @ Error::Http(_)) => {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(e);
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            if resp.status().is_success() {
                return tokens(&read_capped(resp, &url, AUTH_MAX).await?);
            }
            let code = resp.status().as_u16();
            match oauth_error(resp).await.as_deref() {
                Some("authorization_pending") => {}
                Some("slow_down") => interval += self.slow_down_step,
                Some("authorization_declined") => return Err(AuthError::Declined.into()),
                Some("expired_token") | Some("bad_verification_code") => {
                    return Err(AuthError::CodeExpired.into());
                }
                _ => return Err(Error::Status { url, status: code }),
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(AuthError::CodeExpired.into());
            }
        }
    }

    /// Exchange a refresh token for new tokens.
    ///
    /// Microsoft rotates refresh tokens: the returned [`MsTokens::refresh`] is a NEW token and the
    /// caller must store it in place of the old one, which may stop working. A rejected token
    /// (`invalid_grant`) gives [`AuthError::RefreshRejected`]: the user has to sign in again.
    pub async fn refresh(&self, refresh: &Secret) -> Result<MsTokens> {
        let url = self.token_url();
        let resp = self
            .post_form(
                &url,
                &[
                    ("grant_type", "refresh_token"),
                    ("client_id", &self.client_id),
                    ("refresh_token", refresh.expose()),
                    ("scope", SCOPE),
                ],
            )
            .await?;
        if resp.status().is_success() {
            return tokens(&read_capped(resp, &url, AUTH_MAX).await?);
        }
        let code = resp.status().as_u16();
        match oauth_error(resp).await.as_deref() {
            Some("invalid_grant") => Err(AuthError::RefreshRejected.into()),
            _ => Err(Error::Status { url, status: code }),
        }
    }

    /// The Xbox gamertag: a second XSTS token of the same user token for `http://xboxlive.com`, the relying party whose
    /// claims carry `gtg`. Same host, same scope; any failure is silence (the card just omits it).
    async fn gamertag(&self, xbl_token: &str) -> Option<String> {
        let url = format!("{}/xsts/authorize", self.ep.xsts);
        let body = serde_json::json!({
            "Properties": {"SandboxId": "RETAIL", "UserTokens": [xbl_token]},
            "RelyingParty": "http://xboxlive.com",
            "TokenType": "JWT",
        });
        let resp = self.client.post(&url).json(&body).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let xsts: XboxResp = parse_scrubbed(
            &read_capped(resp, &url, AUTH_MAX).await.ok()?,
            "XSTS gamertag response",
        )
        .ok()?;
        clean_gamertag(xsts.claims.xui.first()?.gtg.as_deref()?)
    }

    /// Turn Microsoft tokens into a verified Minecraft session: Xbox Live, XSTS, `login_with_xbox`,
    /// ownership and profile.
    pub async fn minecraft_session(&self, ms: &MsTokens) -> Result<Session> {
        // Xbox Live user token.
        let url = format!("{}/user/authenticate", self.ep.xbl_user);
        let body = serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={}", ms.access.expose()),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        });
        let resp = self.client.post(&url).json(&body).send().await?;
        if !resp.status().is_success() {
            return Err(status(&url, &resp));
        }
        let xbl: XboxResp = parse_scrubbed(
            &read_capped(resp, &url, AUTH_MAX).await?,
            "Xbox Live response",
        )?;

        // XSTS token for Minecraft services.
        let url = format!("{}/xsts/authorize", self.ep.xsts);
        let body = serde_json::json!({
            "Properties": {"SandboxId": "RETAIL", "UserTokens": [xbl.token]},
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
        });
        let resp = self.client.post(&url).json(&body).send().await?;
        let code = resp.status().as_u16();
        if code == 401 {
            let xerr = read_capped(resp, &url, AUTH_MAX)
                .await
                .ok()
                .and_then(|b| serde_json::from_slice::<XErr>(&b).ok());
            return Err(match xerr.map(|x| x.code) {
                Some(XERR_NO_XBOX) => AuthError::NoXboxAccount.into(),
                Some(XERR_CHILD) => AuthError::ChildAccount.into(),
                Some(other) => AuthError::XboxRefused(other).into(),
                None => Error::Status { url, status: code },
            });
        }
        if !resp.status().is_success() {
            return Err(status(&url, &resp));
        }
        let xsts: XboxResp =
            parse_scrubbed(&read_capped(resp, &url, AUTH_MAX).await?, "XSTS response")?;
        let user = xsts.claims.xui.first().ok_or_else(|| Error::Parse {
            what: "XSTS response".into(),
            source: serde::de::Error::custom("no user claims"),
        })?;

        // Minecraft access token.
        let url = format!("{}/authentication/login_with_xbox", self.ep.mc_services);
        let body = serde_json::json!({
            "identityToken": format!("XBL3.0 x={};{}", user.uhs, xsts.token),
        });
        let resp = self.client.post(&url).json(&body).send().await?;
        if resp.status().as_u16() == 403 {
            return Err(AuthError::AppNotApproved.into());
        }
        if !resp.status().is_success() {
            return Err(status(&url, &resp));
        }
        let mc: McLoginResp = parse_scrubbed(
            &read_capped(resp, &url, AUTH_MAX).await?,
            "Minecraft login response",
        )?;
        let access_token = Secret::new(mc.access_token);
        let expires_at = SystemTime::now() + lifetime(mc.expires_in);

        // Ownership.
        let url = format!("{}/entitlements/mcstore", self.ep.mc_services);
        let resp = self
            .client
            .get(&url)
            .bearer_auth(access_token.expose())
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(status(&url, &resp));
        }
        let ent: Entitlements =
            parse_scrubbed(&read_capped(resp, &url, AUTH_MAX).await?, "entitlements")?;
        // Java Edition specifically: a Bedrock-only account (`product_minecraft_bedrock`) is not enough.
        if !ent
            .items
            .iter()
            .any(|i| JAVA_ENTITLEMENTS.contains(&i.name.as_str()))
        {
            return Err(AuthError::NotOwned.into());
        }

        let bedrock = ent
            .items
            .iter()
            .any(|i| BEDROCK_ENTITLEMENTS.contains(&i.name.as_str()));

        // Profile.
        let url = format!("{}/minecraft/profile", self.ep.mc_services);
        let resp = self
            .client
            .get(&url)
            .bearer_auth(access_token.expose())
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Err(AuthError::NoProfile.into());
        }
        if !resp.status().is_success() {
            return Err(status(&url, &resp));
        }
        let profile: crate::skin::Profile = parse_scrubbed(
            &read_capped(resp, &url, AUTH_MAX).await?,
            "Minecraft profile",
        )?;

        // At most GAMERTAG_WAIT: the gamertag is a nicety whose failures are silent, never a reason to hold Play.
        let gamertag = tokio::time::timeout(GAMERTAG_WAIT, self.gamertag(&xbl.token))
            .await
            .ok()
            .flatten();
        Ok(Session {
            skins: profile.skins(),
            gamertag,
            bedrock,
            name: profile.name,
            uuid: profile.id,
            xuid: user.xid.clone().unwrap_or_default(),
            access_token,
            expires_at,
            offline: false,
        })
    }
}

/// A gamertag as it is shown: one line, not empty, not long (Xbox's own are at most 15 letters; a modern one with a
/// suffix a few more).
fn clean_gamertag(raw: &str) -> Option<String> {
    let t = raw.trim();
    (!t.is_empty() && t.chars().count() <= 32 && !t.chars().any(char::is_control))
        .then(|| t.to_string())
}

/// An unexpected status. Only the URL (which never carries a token) and the code.
pub(crate) fn status(url: &str, resp: &reqwest::Response) -> Error {
    Error::Status {
        url: url.to_string(),
        status: resp.status().as_u16(),
    }
}

/// The OAuth `error` code of a failed token request, and nothing else of the body.
async fn oauth_error(resp: reqwest::Response) -> Option<String> {
    let bytes = read_capped(resp, "oauth error", AUTH_MAX).await.ok()?;
    serde_json::from_slice::<OAuthErr>(&bytes)
        .ok()
        .map(|e| e.error)
}

fn tokens(body: &[u8]) -> Result<MsTokens> {
    let t: TokenResp = parse_scrubbed(body, "Microsoft token response")?;
    Ok(MsTokens {
        access: Secret::new(t.access_token),
        refresh: Secret::new(t.refresh_token),
    })
}

/// Parse a body that may carry tokens. serde_json's messages can quote values from the body, so
/// the error keeps only its category and position.
pub(crate) fn parse_scrubbed<T: serde::de::DeserializeOwned>(body: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(body).map_err(|e| Error::Parse {
        what: what.to_string(),
        source: serde::de::Error::custom(format!(
            "{:?} error at line {} column {}",
            e.classify(),
            e.line(),
            e.column()
        )),
    })
}

/// `application/x-www-form-urlencoded`, encoding everything outside the RFC 3986 unreserved set.
fn form_encode(pairs: &[(&str, &str)]) -> String {
    fn enc(out: &mut String, s: &str) {
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    let mut out = String::new();
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        enc(&mut out, k);
        out.push('=');
        enc(&mut out, v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{ClientOpts, http_client};
    use serde_json::json;
    use wiremock::{
        Mock, MockBuilder, MockServer, ResponseTemplate,
        matchers::{body_json, body_string_contains, header, method, path},
    };

    const DEVICE_PATH: &str = "/consumers/oauth2/v2.0/devicecode";
    const TOKEN_PATH: &str = "/consumers/oauth2/v2.0/token";
    const DEVICE_GRANT: &str = "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code";
    const SCOPE: &str = "scope=XboxLive.signin%20offline_access";

    async fn auth(server: &MockServer) -> Auth {
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        Auth::new(client, Endpoints::all(&server.uri()), Some("cid".into()))
            .unwrap()
            .with_slow_down_step(Duration::ZERO)
            .with_min_interval(Duration::ZERO)
    }

    fn dc(expires_in: u64) -> DeviceCode {
        DeviceCode {
            user_code: "ABCD-EFGH".into(),
            verification_uri: "https://www.microsoft.com/link".into(),
            expires_in,
            interval: 0,
            device_code: Secret::new("dev+code/="),
        }
    }

    fn ms() -> MsTokens {
        MsTokens {
            access: Secret::new("ms-access"),
            refresh: Secret::new("ms-refresh"),
        }
    }

    fn oauth_error(code: &str) -> ResponseTemplate {
        ResponseTemplate::new(400).set_body_json(json!({"error": code, "error_description": "x"}))
    }

    fn tokens_body() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "token_type": "Bearer",
            "access_token": "new-access",
            "refresh_token": "new-refresh",
            "expires_in": 3600
        }))
    }

    async fn mount_token(server: &MockServer, resp: ResponseTemplate, times: u64) {
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string_contains(DEVICE_GRANT))
            .respond_with(resp)
            .up_to_n_times(times)
            .mount(server)
            .await;
    }

    async fn mount_xbl(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path("/user/authenticate"))
            .and(body_json(json!({
                "Properties": {
                    "AuthMethod": "RPS",
                    "SiteName": "user.auth.xboxlive.com",
                    "RpsTicket": "d=ms-access"
                },
                "RelyingParty": "http://auth.xboxlive.com",
                "TokenType": "JWT"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "Token": "xbl-token",
                "DisplayClaims": {"xui": [{"uhs": "uhs1"}]}
            })))
            .mount(server)
            .await;
    }

    fn xsts_matcher() -> MockBuilder {
        Mock::given(method("POST"))
            .and(path("/xsts/authorize"))
            .and(body_json(json!({
                "Properties": {"SandboxId": "RETAIL", "UserTokens": ["xbl-token"]},
                "RelyingParty": "rp://api.minecraftservices.com/",
                "TokenType": "JWT"
            })))
    }

    async fn mount_xsts_ok(server: &MockServer) {
        xsts_matcher()
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "Token": "xsts-token",
                "DisplayClaims": {"xui": [{"uhs": "uhs1", "xid": "2535400000000000"}]}
            })))
            .mount(server)
            .await;
    }

    fn login_matcher() -> MockBuilder {
        Mock::given(method("POST"))
            .and(path("/authentication/login_with_xbox"))
            .and(body_json(
                json!({"identityToken": "XBL3.0 x=uhs1;xsts-token"}),
            ))
    }

    async fn mount_login_ok(server: &MockServer) {
        login_matcher()
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "username": "some-id",
                "access_token": "mc-token",
                "token_type": "Bearer",
                "expires_in": 86400
            })))
            .mount(server)
            .await;
    }

    async fn mount_entitlements(server: &MockServer, items: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path("/entitlements/mcstore"))
            .and(header("authorization", "Bearer mc-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"items": items})))
            .mount(server)
            .await;
    }

    async fn mount_profile(server: &MockServer, resp: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path("/minecraft/profile"))
            .and(header("authorization", "Bearer mc-token"))
            .respond_with(resp)
            .mount(server)
            .await;
    }

    fn auth_err(r: Result<impl std::fmt::Debug>) -> AuthError {
        match r {
            Err(Error::Auth(a)) => a,
            other => panic!("expected an auth error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn start_device_reads_code() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(DEVICE_PATH))
            .and(header("content-type", "application/x-www-form-urlencoded"))
            .and(body_string_contains("client_id=cid"))
            .and(body_string_contains(SCOPE))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "device_code": "secret-device",
                "user_code": "ABCD-EFGH",
                "verification_uri": "https://www.microsoft.com/link",
                "expires_in": 900,
                "interval": 5,
                "message": "x"
            })))
            .expect(1)
            .mount(&server)
            .await;
        let d = auth(&server).await.start_device().await.unwrap();
        assert_eq!(d.user_code, "ABCD-EFGH");
        assert_eq!(d.verification_uri, "https://www.microsoft.com/link");
        assert_eq!((d.expires_in, d.interval), (900, 5));
        assert_eq!(d.device_code.expose(), "secret-device");
        assert!(!format!("{d:?}").contains("secret-device"));
    }

    #[tokio::test]
    async fn device_flow_happy_path() {
        let server = MockServer::start().await;
        mount_token(&server, oauth_error("authorization_pending"), 1).await;
        mount_token(&server, oauth_error("slow_down"), 1).await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string_contains(DEVICE_GRANT))
            .and(body_string_contains("client_id=cid"))
            .and(body_string_contains("device_code=dev%2Bcode%2F%3D"))
            .respond_with(tokens_body())
            .mount(&server)
            .await;
        let t = auth(&server).await.poll_device(&dc(900)).await.unwrap();
        assert_eq!(t.access.expose(), "new-access");
        assert_eq!(t.refresh.expose(), "new-refresh");
        assert_eq!(server.received_requests().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn declined_maps_to_declined() {
        let server = MockServer::start().await;
        mount_token(&server, oauth_error("authorization_declined"), 1).await;
        let r = auth(&server).await.poll_device(&dc(900)).await;
        assert_eq!(auth_err(r), AuthError::Declined);
    }

    #[tokio::test]
    async fn expired_maps_to_code_expired() {
        let server = MockServer::start().await;
        mount_token(&server, oauth_error("expired_token"), 1).await;
        let r = auth(&server).await.poll_device(&dc(900)).await;
        assert_eq!(auth_err(r), AuthError::CodeExpired);
    }

    #[tokio::test]
    async fn polling_stops_at_the_deadline() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(oauth_error("authorization_pending"))
            .expect(1)
            .mount(&server)
            .await;
        let r = auth(&server).await.poll_device(&dc(0)).await;
        assert_eq!(auth_err(r), AuthError::CodeExpired);
    }

    #[tokio::test]
    async fn server_error_during_poll_is_retried() {
        let server = MockServer::start().await;
        mount_token(&server, ResponseTemplate::new(503), 1).await;
        mount_token(&server, tokens_body(), 1).await;
        let t = auth(&server).await.poll_device(&dc(900)).await.unwrap();
        assert_eq!(t.refresh.expose(), "new-refresh");
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn too_many_requests_during_poll_waits_and_goes_on() {
        let server = MockServer::start().await;
        mount_token(&server, ResponseTemplate::new(429), 1).await;
        mount_token(&server, tokens_body(), 1).await;
        let t = auth(&server).await.poll_device(&dc(900)).await.unwrap();
        assert_eq!(t.refresh.expose(), "new-refresh");
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn transport_error_at_deadline_is_reported() {
        // Nothing listens on the port: the poll is a transport error, reported once the deadline has passed.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let auth = Auth::new(
            client,
            Endpoints::all(&format!("http://127.0.0.1:{port}")),
            Some("cid".into()),
        )
        .unwrap();
        let r = auth.poll_device(&dc(0)).await;
        assert!(matches!(r, Err(Error::Http(_))), "{r:?}");
    }

    /// Default 5 s step, server interval 1 s: pending, slow_down, pending, tokens means sleeps of
    /// 1, 1, 6 and 6 s. Paused time makes it instant; a client without timers keeps auto-advance
    /// from jumping to an unrelated timeout while a response is on its way.
    #[tokio::test(start_paused = true)]
    async fn slow_down_raises_interval_by_default_step() {
        let server = MockServer::start().await;
        mount_token(&server, oauth_error("authorization_pending"), 1).await;
        mount_token(&server, oauth_error("slow_down"), 1).await;
        mount_token(&server, oauth_error("authorization_pending"), 1).await;
        mount_token(&server, tokens_body(), 1).await;
        let client = reqwest::Client::builder()
            .pool_idle_timeout(None)
            .build()
            .unwrap();
        let auth = Auth::new(client, Endpoints::all(&server.uri()), Some("cid".into())).unwrap();
        let mut code = dc(900);
        code.interval = 1;
        let start = tokio::time::Instant::now();
        auth.poll_device(&code).await.unwrap();
        let elapsed = start.elapsed();
        assert_eq!(server.received_requests().await.unwrap().len(), 4);
        assert!(elapsed >= Duration::from_secs(14), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(15), "{elapsed:?}");
    }

    /// A server interval of 0 is floored to 1 s: pending, pending, tokens means 3 sleeps of 1 s.
    #[tokio::test(start_paused = true)]
    async fn zero_interval_is_floored_to_one_second() {
        let server = MockServer::start().await;
        mount_token(&server, oauth_error("authorization_pending"), 2).await;
        mount_token(&server, tokens_body(), 1).await;
        let client = reqwest::Client::builder()
            .pool_idle_timeout(None)
            .build()
            .unwrap();
        let auth = Auth::new(client, Endpoints::all(&server.uri()), Some("cid".into())).unwrap();
        let start = tokio::time::Instant::now();
        auth.poll_device(&dc(900)).await.unwrap();
        let elapsed = start.elapsed();
        assert_eq!(server.received_requests().await.unwrap().len(), 3);
        assert!(elapsed >= Duration::from_secs(3), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(4), "{elapsed:?}");
    }

    #[tokio::test]
    async fn unknown_oauth_error_is_status() {
        let server = MockServer::start().await;
        mount_token(&server, oauth_error("invalid_client"), 1).await;
        let r = auth(&server).await.poll_device(&dc(900)).await;
        assert!(matches!(r, Err(Error::Status { status: 400, .. })), "{r:?}");
    }

    #[tokio::test]
    async fn refresh_returns_rotated_tokens() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string_contains("grant_type=refresh_token"))
            .and(body_string_contains("refresh_token=old%2Arefresh"))
            .and(body_string_contains(SCOPE))
            .respond_with(tokens_body())
            .mount(&server)
            .await;
        let t = auth(&server)
            .await
            .refresh(&Secret::new("old*refresh"))
            .await
            .unwrap();
        assert_eq!(t.refresh.expose(), "new-refresh");
        assert_eq!(t.access.expose(), "new-access");
    }

    #[tokio::test]
    async fn refresh_rejected_maps_to_refresh_rejected() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(oauth_error("invalid_grant"))
            .mount(&server)
            .await;
        let r = auth(&server).await.refresh(&Secret::new("old")).await;
        assert_eq!(auth_err(r), AuthError::RefreshRejected);
    }

    #[tokio::test]
    async fn malformed_token_body_does_not_leak() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "SEKRET-A",
                "refresh_token": "SEKRET-R",
                "expires_in": "SEKRET-E"
            })))
            .mount(&server)
            .await;
        let e = auth(&server)
            .await
            .refresh(&Secret::new("old"))
            .await
            .unwrap_err();
        let text = format!("{e} {e:?}");
        assert!(matches!(e, Error::Parse { .. }), "{text}");
        assert!(!text.contains("SEKRET"), "{text}");
    }

    async fn xsts_err(xerr: u64) -> AuthError {
        let server = MockServer::start().await;
        mount_xbl(&server).await;
        xsts_matcher()
            .respond_with(ResponseTemplate::new(401).set_body_json(json!({
                "Identity": "0", "XErr": xerr, "Message": "", "Redirect": "https://start.ui.xboxlive.com/x"
            })))
            .mount(&server)
            .await;
        auth_err(auth(&server).await.minecraft_session(&ms()).await)
    }

    #[tokio::test]
    async fn xsts_2148916233_is_no_xbox_account() {
        assert_eq!(xsts_err(2148916233).await, AuthError::NoXboxAccount);
    }

    #[tokio::test]
    async fn xsts_2148916238_is_child_account() {
        assert_eq!(xsts_err(2148916238).await, AuthError::ChildAccount);
    }

    #[tokio::test]
    async fn xsts_other_code_is_refused() {
        assert_eq!(
            xsts_err(2148916235).await,
            AuthError::XboxRefused(2148916235)
        );
    }

    #[tokio::test]
    async fn xsts_401_without_xerr_is_status() {
        let server = MockServer::start().await;
        mount_xbl(&server).await;
        xsts_matcher()
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let r = auth(&server).await.minecraft_session(&ms()).await;
        assert!(matches!(r, Err(Error::Status { status: 401, .. })), "{r:?}");
    }

    #[tokio::test]
    async fn xbl_failure_is_status() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/user/authenticate"))
            .respond_with(ResponseTemplate::new(400).set_body_string("ms-access"))
            .mount(&server)
            .await;
        let e = auth(&server)
            .await
            .minecraft_session(&ms())
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Status { status: 400, .. }), "{e:?}");
        assert!(!format!("{e} {e:?}").contains("ms-access"));
    }

    #[tokio::test]
    async fn login_with_xbox_403_is_app_not_approved() {
        let server = MockServer::start().await;
        mount_xbl(&server).await;
        mount_xsts_ok(&server).await;
        login_matcher()
            .respond_with(ResponseTemplate::new(403))
            .mount(&server)
            .await;
        let r = auth(&server).await.minecraft_session(&ms()).await;
        assert_eq!(auth_err(r), AuthError::AppNotApproved);
    }

    #[tokio::test]
    async fn bedrock_only_is_not_owned() {
        let server = MockServer::start().await;
        mount_xbl(&server).await;
        mount_xsts_ok(&server).await;
        mount_login_ok(&server).await;
        mount_entitlements(
            &server,
            json!([{"name": "product_minecraft_bedrock"}, {"name": "game_minecraft_bedrock"}]),
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/minecraft/profile"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let r = auth(&server).await.minecraft_session(&ms()).await;
        assert_eq!(auth_err(r), AuthError::NotOwned);
    }

    #[tokio::test]
    async fn empty_entitlements_is_not_owned() {
        let server = MockServer::start().await;
        mount_xbl(&server).await;
        mount_xsts_ok(&server).await;
        mount_login_ok(&server).await;
        mount_entitlements(&server, json!([])).await;
        let r = auth(&server).await.minecraft_session(&ms()).await;
        assert_eq!(auth_err(r), AuthError::NotOwned);
    }

    #[tokio::test]
    async fn profile_404_is_no_profile() {
        let server = MockServer::start().await;
        mount_xbl(&server).await;
        mount_xsts_ok(&server).await;
        mount_login_ok(&server).await;
        mount_entitlements(&server, json!([{"name": "game_minecraft"}])).await;
        mount_profile(&server, ResponseTemplate::new(404)).await;
        let r = auth(&server).await.minecraft_session(&ms()).await;
        assert_eq!(auth_err(r), AuthError::NoProfile);
    }

    #[tokio::test]
    async fn full_chain_builds_session() {
        let server = MockServer::start().await;
        mount_xbl(&server).await;
        mount_xsts_ok(&server).await;
        mount_login_ok(&server).await;
        mount_entitlements(&server, json!([{"name": "game_minecraft"}])).await;
        mount_profile(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({
                "id": "069a79f444e94726a5befca90e38aaf5",
                "name": "Notch",
                "skins": []
            })),
        )
        .await;
        let before = SystemTime::now();
        let s = auth(&server).await.minecraft_session(&ms()).await.unwrap();
        assert_eq!(s.name(), "Notch");
        assert_eq!(s.uuid(), "069a79f444e94726a5befca90e38aaf5");
        assert_eq!(s.xuid(), "2535400000000000");
        assert_eq!(s.access_token().expose(), "mc-token");
        assert!(s.expires_at() >= before + Duration::from_secs(86400));
        assert!(s.expires_at() <= SystemTime::now() + Duration::from_secs(86400));
        assert!(!s.expires_within(Duration::from_secs(60)));
        // The mock knows no second relying party: no gamertag, and nothing failed for it.
        assert_eq!(s.gamertag(), None);
    }

    /// A lifetime no server means (`u64::MAX` seconds) is capped, never a panic: the clock's own type overflows.
    #[tokio::test]
    async fn an_absurd_token_lifetime_is_capped() {
        let server = MockServer::start().await;
        mount_xbl(&server).await;
        mount_xsts_ok(&server).await;
        login_matcher()
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "mc-token", "expires_in": u64::MAX
            })))
            .mount(&server)
            .await;
        mount_entitlements(&server, json!([{"name": "game_minecraft"}])).await;
        mount_profile(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({
                "id": "069a79f444e94726a5befca90e38aaf5", "name": "Notch", "skins": []
            })),
        )
        .await;
        let s = auth(&server).await.minecraft_session(&ms()).await.unwrap();
        assert!(!s.expires_within(Duration::from_secs(60)));
        assert!(s.expires_within(Duration::from_secs(2 * 366 * 86400)));
    }

    /// The same for the device code: its lifetime and its interval (with `slow_down` on top) are capped.
    #[tokio::test]
    async fn an_absurd_device_code_lifetime_or_interval_never_panics() {
        let server = MockServer::start().await;
        mount_token(&server, tokens_body(), 1).await;
        let t = auth(&server).await.poll_device(&dc(u64::MAX)).await;
        assert!(t.is_ok(), "{t:?}");
        // The interval waits at most until the code expires; slow_down adds to it.
        mount_token(&server, oauth_error("slow_down"), 1).await;
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        let a = Auth::new(client, Endpoints::all(&server.uri()), Some("cid".into())).unwrap();
        let code = DeviceCode {
            interval: u64::MAX,
            ..dc(1)
        };
        assert_eq!(auth_err(a.poll_device(&code).await), AuthError::CodeExpired);
    }

    async fn mount_gamertag(server: &MockServer, resp: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path("/xsts/authorize"))
            .and(body_json(json!({
                "Properties": {"SandboxId": "RETAIL", "UserTokens": ["xbl-token"]},
                "RelyingParty": "http://xboxlive.com",
                "TokenType": "JWT"
            })))
            .respond_with(resp)
            .mount(server)
            .await;
    }

    async fn chain(server: &MockServer) {
        mount_xbl(server).await;
        mount_xsts_ok(server).await;
        mount_login_ok(server).await;
        mount_entitlements(server, json!([{"name": "game_minecraft"}])).await;
        mount_profile(
            server,
            ResponseTemplate::new(200).set_body_json(json!({
                "id": "069a79f444e94726a5befca90e38aaf5",
                "name": "Notch",
                "skins": []
            })),
        )
        .await;
    }

    #[tokio::test]
    async fn the_gamertag_comes_from_a_second_xsts_token_of_the_same_user_token() {
        let server = MockServer::start().await;
        chain(&server).await;
        mount_gamertag(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({
                "Token": "other-xsts",
                "DisplayClaims": {"xui": [{"uhs": "uhs1", "gtg": "Notch Xbox", "xid": "1"}]}
            })),
        )
        .await;
        let s = auth(&server).await.minecraft_session(&ms()).await.unwrap();
        assert_eq!(s.gamertag(), Some("Notch Xbox"));
        // The Minecraft login still used the Minecraft token, never the gamertag one.
        assert_eq!(s.access_token().expose(), "mc-token");
    }

    #[tokio::test]
    async fn bedrock_is_known_only_when_the_entitlements_list_it() {
        for (items, bedrock) in [
            (json!([{"name": "game_minecraft"}]), false),
            (
                json!([{"name": "game_minecraft"}, {"name": "product_minecraft_bedrock"}]),
                true,
            ),
            (
                json!([{"name": "product_minecraft"}, {"name": "game_minecraft_bedrock"}]),
                true,
            ),
        ] {
            let server = MockServer::start().await;
            mount_xbl(&server).await;
            mount_xsts_ok(&server).await;
            mount_login_ok(&server).await;
            mount_entitlements(&server, items).await;
            mount_profile(
                &server,
                ResponseTemplate::new(200).set_body_json(
                    json!({"id": "069a79f444e94726a5befca90e38aaf5", "name": "Notch", "skins": []}),
                ),
            )
            .await;
            let s = auth(&server).await.minecraft_session(&ms()).await.unwrap();
            assert!(s.owns_java());
            assert_eq!(s.owns_bedrock(), bedrock);
        }
    }

    #[tokio::test]
    async fn a_refused_or_odd_gamertag_answer_is_silence_not_a_failed_sign_in() {
        for resp in [
            ResponseTemplate::new(401).set_body_json(json!({"XErr": 2148916233u64})),
            ResponseTemplate::new(500),
            ResponseTemplate::new(200).set_body_string("not json"),
            ResponseTemplate::new(200).set_body_json(json!({
                "Token": "t", "DisplayClaims": {"xui": [{"uhs": "uhs1", "gtg": "  "}]}
            })),
            ResponseTemplate::new(200).set_body_json(json!({
                "Token": "t", "DisplayClaims": {"xui": [{"uhs": "uhs1", "gtg": "a\nb"}]}
            })),
        ] {
            let server = MockServer::start().await;
            chain(&server).await;
            mount_gamertag(&server, resp).await;
            let s = auth(&server).await.minecraft_session(&ms()).await.unwrap();
            assert_eq!(s.gamertag(), None);
            assert_eq!(s.name(), "Notch");
        }
    }

    #[test]
    fn no_client_id_is_error() {
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        for id in [None, Some(String::new()), Some("  ".into())] {
            let r = Auth::new(client.clone(), Endpoints::default(), id);
            assert_eq!(auth_err(r), AuthError::NoClientId);
        }
    }

    #[test]
    fn debug_of_session_has_no_token() {
        let s = Session {
            name: "Notch".into(),
            uuid: "u".into(),
            xuid: "x".into(),
            access_token: Secret::new("mc-token-value"),
            expires_at: SystemTime::now(),
            skins: Default::default(),
            gamertag: None,
            bedrock: false,
            offline: false,
        };
        let t = MsTokens {
            access: Secret::new("ms-access-value"),
            refresh: Secret::new("ms-refresh-value"),
        };
        let all = format!("{s:?} {t:?} {:?}", dc(1));
        assert!(!all.contains("token-value"));
        assert!(!all.contains("access-value"));
        assert!(!all.contains("refresh-value"));
        assert!(!all.contains("dev+code"));
    }

    /// Narrow offline play: the cached profile's name and uuid, a random token of this start (two
    /// starts never share one), valid for the evening, marked offline.
    #[test]
    fn an_offline_session_comes_from_the_cached_profile() {
        use crate::TokenStore as _;
        let d = tempfile::tempdir().unwrap();
        let a = crate::Accounts::at(d.path());
        a.new_account()
            .save(&crate::StoredAccount {
                name: "Steve".into(),
                uuid: "u1".into(),
                refresh: Secret::new("t"),
            })
            .unwrap();
        let p = a.cached_profile(None).unwrap();
        let (s1, s2) = (Session::offline(&p).unwrap(), Session::offline(&p).unwrap());
        assert!(s1.is_offline());
        assert_eq!((s1.name(), s1.uuid(), s1.xuid()), ("Steve", "u1", ""));
        assert_eq!(s1.access_token().expose().len(), 32);
        assert_ne!(s1.access_token().expose(), s2.access_token().expose());
        assert!(!s1.expires_within(Duration::from_secs(3600)));
        assert!(s1.expires_within(OFFLINE_SESSION));
        assert!(!format!("{s1:?}").contains(s1.access_token().expose()));
    }

    #[tokio::test]
    async fn a_refused_connection_is_unreachable() {
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        // Port 9 (discard) on loopback: nothing listens there on the hosts that run this.
        let e = client.get("http://127.0.0.1:9/").send().await.unwrap_err();
        assert!(unreachable(&Error::from(e)));
    }

    #[test]
    fn only_a_connection_failure_is_unreachable() {
        let status = |s| Error::Status {
            url: "u".into(),
            status: s,
        };
        for s in [408, 502, 503, 504] {
            assert!(unreachable(&status(s)), "{s}");
        }
        for s in [400, 401, 403, 404, 429, 500] {
            assert!(!unreachable(&status(s)), "{s}");
        }
        for a in [
            AuthError::RefreshRejected,
            AuthError::NotOwned,
            AuthError::AppNotApproved,
            AuthError::SessionExpired,
            AuthError::NotSignedIn,
        ] {
            assert!(!unreachable(&Error::from(a)), "{a:?}");
        }
    }

    #[test]
    fn user_messages() {
        assert_eq!(
            AuthError::AppNotApproved.user_message(),
            "Mojang has not approved this launcher yet – login will work once the AppID review is approved."
        );
        assert_eq!(
            Error::from(AuthError::XboxRefused(7)).to_string(),
            format!(
                "login: {} (code 7)",
                AuthError::XboxRefused(7).user_message()
            )
        );
    }

    #[test]
    fn form_encoding() {
        assert_eq!(
            form_encode(&[("a", "x y+/=*!$~-._"), ("b", "ąz")]),
            "a=x%20y%2B%2F%3D%2A%21%24~-._&b=%C4%85z"
        );
    }
}
