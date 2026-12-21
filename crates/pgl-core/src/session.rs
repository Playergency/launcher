//! The security-critical order of steps around a login, kept in one place so every front end
//! (CLI, GPUI shell) runs the same sequence.

use crate::{
    Ctx,
    accounts::Accounts,
    auth::{Auth, AuthError, MsTokens, Session},
    error::{Error, Result},
    layout::Layout,
    skin,
    tokens::{MemoryStore, StoredAccount, TokenStore},
};

/// The Entra application „Playergency Launcher” (public client, personal accounts), on Mojang's
/// allow list. A public client ID, not a secret.
pub const DEFAULT_CLIENT_ID: &str = "14f01c8e-e81d-4935-8c79-aa977a49734c";

/// The Microsoft client ID: `PGL_CLIENT_ID`, else `client_id` in `config.toml`, else
/// [`DEFAULT_CLIENT_ID`]. A blank or unreadable override falls through to the next.
pub fn client_id(layout: &Layout) -> Option<String> {
    client_id_from(std::env::var("PGL_CLIENT_ID").ok(), layout)
}

/// [`client_id`] with the environment value passed in (for tests).
pub fn client_id_from(env: Option<String>, layout: &Layout) -> Option<String> {
    if let Some(id) = env.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return Some(id);
    }
    Some(config_client_id(layout).unwrap_or_else(|| DEFAULT_CLIENT_ID.to_string()))
}

/// `client_id` in `config.toml`, when set and not blank.
fn config_client_id(layout: &Layout) -> Option<String> {
    let text = std::fs::read_to_string(layout.config_file()).ok()?;
    let table: toml::Table = text.parse().ok()?;
    let id = table.get("client_id")?.as_str()?.trim().to_string();
    (!id.is_empty()).then_some(id)
}

/// A login client for `ctx`, with the configured client ID.
pub fn auth_for(ctx: &Ctx) -> Result<Auth> {
    Auth::new(
        ctx.auth_client.clone(),
        ctx.ep.clone(),
        client_id(&ctx.layout),
    )
}

/// [`auth_for`] with the environment's client ID passed in (for tests, which cannot change
/// the environment).
pub fn auth_with(ctx: &Ctx, env: Option<String>) -> Result<Auth> {
    Auth::new(
        ctx.auth_client.clone(),
        ctx.ep.clone(),
        client_id_from(env, &ctx.layout),
    )
}

/// Finishes a device-code login: verifies the account (Xbox, ownership, profile) and only then
/// saves it.
pub async fn finish_login(store: &dyn TokenStore, auth: &Auth, ms: &MsTokens) -> Result<Session> {
    let session = auth.minecraft_session(ms).await?;
    store.save(&StoredAccount {
        name: session.name().to_string(),
        uuid: session.uuid().to_string(),
        refresh: ms.refresh.clone(),
    })?;
    Ok(session)
}

/// Signs in again with the saved account, without asking the user.
///
/// The order matters: Microsoft rotates refresh tokens, so the new one is saved right after
/// the refresh, before anything else can fail. A rejected refresh token clears the store (an
/// account store keeps the card, marked to sign in again: `AccountStore::clear`)
/// ([`AuthError::RefreshRejected`]: sign in again). No saved account gives
/// [`AuthError::NotSignedIn`]. A changed player name is saved too.
pub async fn sign_in_silently(store: &dyn TokenStore, auth: &Auth) -> Result<Session> {
    let stored = store.load()?.ok_or(AuthError::NotSignedIn)?;
    refresh_and_verify(store, auth, stored).await
}

/// [`sign_in_silently`] for a front end: checks for a saved account before it needs a client
/// ID, so "not signed in" wins over "no client ID".
pub async fn sign_in_saved(ctx: &Ctx, store: &dyn TokenStore) -> Result<Session> {
    let stored = store.load()?.ok_or(AuthError::NotSignedIn)?;
    let auth = auth_for(ctx)?;
    refresh_and_verify(store, &auth, stored).await
}

/// Signs in with the stored account `uuid` (`None`: the device's primary) under the accounts
/// lock, so refreshes run one at a time here and against a second launcher process, and the
/// lock covers load → refresh → save. A rejected refresh token deletes that account's token only;
/// the account stays listed to sign in again, the primary unchanged.
pub async fn sign_in_account(
    ctx: &Ctx,
    accounts: &Accounts,
    uuid: Option<&str>,
) -> Result<Session> {
    let _held = accounts.lock().await?;
    let uuid = match uuid {
        Some(u) => u.to_string(),
        None => accounts.primary_uuid().ok_or(AuthError::NotSignedIn)?,
    };
    sign_in_saved(ctx, &accounts.store(&uuid)?).await
}

/// Finishes a device-code sign-in of an account to keep on this device ([`finish_login`] under
/// the accounts lock): a new account is added (the primary when it is the first), a stored one
/// gets its new token.
pub async fn add_account(accounts: &Accounts, auth: &Auth, ms: &MsTokens) -> Result<Session> {
    let _held = accounts.lock().await?;
    finish_login(&accounts.new_account(), auth, ms).await
}

/// Finishes a device-code sign-in of a guest („Zaloguj się jednorazowo”): verified like any
/// sign-in, but the token lives only in the returned [`MemoryStore`], never on disk, in the
/// index or a pad hint; it is gone when the store is dropped. A later refresh passes that store
/// to [`sign_in_silently`].
pub async fn sign_in_guest(auth: &Auth, ms: &MsTokens) -> Result<(Session, MemoryStore)> {
    let store = MemoryStore::new();
    let session = finish_login(&store, auth, ms).await?;
    Ok((session, store))
}

/// What a skin call does with the profile ([`skin_call`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkinOp {
    /// Read the active skin (the sign-in's own profile read).
    Read,
    /// Upload a skin PNG for slim or classic arms.
    Upload { png: Vec<u8>, slim: bool },
    /// Back to the default skin.
    Reset,
    /// Wear the owned cape with this id (checked against the profile the sign-in just read).
    SetCape { id: String },
    /// Wear no cape.
    HideCape,
}

/// Signs in with the saved account ([`sign_in_saved`]) and runs `op` on the profile; a 401
/// signs in once more and tries again. An upload is checked ([`skin::check_png`]) before
/// anything is sent. Each sign-in that succeeds is handed to `signed_in` (for the log). Returns
/// the profile's skin afterwards (read again after an upload or a reset).
pub async fn skin_call(
    ctx: &Ctx,
    store: &dyn TokenStore,
    op: &SkinOp,
    signed_in: &(dyn Fn(&Session) + Send + Sync),
) -> Result<skin::ProfileSkins> {
    if let SkinOp::Upload { png, .. } = op {
        skin::check_png(png)?;
    }
    for attempt in 0..2 {
        let session = sign_in_saved(ctx, store).await?;
        signed_in(&session);
        let done = match op {
            SkinOp::Read => return Ok(session.skins().clone()),
            SkinOp::Upload { png, slim } => skin::upload(ctx, &session, png, *slim).await,
            SkinOp::Reset => skin::reset(ctx, &session).await,
            SkinOp::SetCape { id } => {
                skin::set_cape(ctx, &session, &session.skins().capes, id).await
            }
            SkinOp::HideCape => skin::hide_cape(ctx, &session).await,
        };
        match done {
            Ok(()) => return skin::read(ctx, &session).await,
            Err(Error::Auth(AuthError::SessionExpired)) if attempt == 0 => continue,
            Err(e) => return Err(e),
        }
    }
    Err(AuthError::SessionExpired.into())
}

async fn refresh_and_verify(
    store: &dyn TokenStore,
    auth: &Auth,
    stored: StoredAccount,
) -> Result<Session> {
    let ms = match auth.refresh(&stored.refresh).await {
        Ok(ms) => ms,
        Err(e @ Error::Auth(AuthError::RefreshRejected)) => {
            // "Sign in again" is the answer whatever the clear did; a token left behind is refused again next time.
            if let Err(c) = store.clear() {
                eprintln!("sign-in: the refused account could not be cleared: {c}");
            }
            return Err(e);
        }
        Err(e) => return Err(e),
    };
    // The rotated token is kept before anything else can fail (a later step's failure must not lose it).
    soft_save(
        store,
        &StoredAccount {
            name: stored.name.clone(),
            uuid: stored.uuid.clone(),
            refresh: ms.refresh.clone(),
        },
    )?;
    let session = auth.minecraft_session(&ms).await?;
    if session.name() != stored.name || session.uuid() != stored.uuid {
        soft_save(
            store,
            &StoredAccount {
                name: session.name().to_string(),
                uuid: session.uuid().to_string(),
                refresh: ms.refresh.clone(),
            },
        )?;
    }
    Ok(session)
}

/// Saves the refreshed account; a disk that cannot take it (full, read-only) does not end a sign-in Microsoft
/// accepted: the play goes on and the save is tried again at the next refresh (the old refresh token stays usable
/// until then). A refusal of the store's own (another account's id, a symlinked folder) still ends it.
fn soft_save(store: &dyn TokenStore, a: &StoredAccount) -> Result<()> {
    match store.save(a) {
        Err(e @ Error::Io { .. }) => {
            eprintln!(
                "sign-in: the refreshed account could not be saved (tried again next time): {e}"
            );
            Ok(())
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ClientOpts, Endpoints, ErrorKind, FileStore, Secret, net::http_client,
        testing::mount_chain, tokens::TokenStore,
    };
    use serde_json::json;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_string_contains, method, path},
    };

    fn auth(server: &MockServer) -> Auth {
        let client = http_client(
            ClientOpts { allow_http: true },
            crate::net::AllowedHosts::default(),
        )
        .unwrap();
        Auth::new(client, Endpoints::all(&server.uri()), Some("cid".into())).unwrap()
    }

    fn store(dir: &tempfile::TempDir) -> FileStore {
        let s = FileStore::new(dir.path().join("account.json"));
        s.save(&StoredAccount {
            name: "OldName".into(),
            uuid: "uuid-1".into(),
            refresh: Secret::new("old-refresh"),
        })
        .unwrap();
        s
    }

    async fn mount_refresh(server: &MockServer, resp: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path("/consumers/oauth2/v2.0/token"))
            .and(body_string_contains("refresh_token=old-refresh"))
            .respond_with(resp)
            .mount(server)
            .await;
    }

    fn rotated() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "ms-access", "refresh_token": "new-refresh", "expires_in": 3600
        }))
    }

    #[tokio::test]
    async fn silent_sign_in_saves_rotated_token_and_new_name() {
        let server = MockServer::start().await;
        mount_refresh(&server, rotated()).await;
        mount_chain(&server, "NewName").await;
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        let session = sign_in_silently(&s, &auth(&server)).await.unwrap();
        assert_eq!(session.name(), "NewName");
        let saved = s.load().unwrap().unwrap();
        assert_eq!(saved.refresh.expose(), "new-refresh");
        assert_eq!(saved.name, "NewName");
    }

    #[tokio::test]
    async fn rotated_token_is_kept_when_a_later_step_fails() {
        let server = MockServer::start().await;
        mount_refresh(&server, rotated()).await;
        Mock::given(method("POST"))
            .and(path("/user/authenticate"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        let e = sign_in_silently(&s, &auth(&server)).await.unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Network);
        let saved = s.load().unwrap().unwrap();
        assert_eq!(saved.refresh.expose(), "new-refresh");
        assert_eq!(saved.name, "OldName");
    }

    #[tokio::test]
    async fn rejected_refresh_clears_the_store() {
        let server = MockServer::start().await;
        mount_refresh(
            &server,
            ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"})),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        let e = sign_in_silently(&s, &auth(&server)).await.unwrap_err();
        assert!(
            matches!(e, Error::Auth(AuthError::RefreshRejected)),
            "{e:?}"
        );
        assert_eq!(e.kind(), ErrorKind::SignInAgain);
        assert!(s.load().unwrap().is_none());
    }

    /// A store whose disk refuses every write (full, read-only): it loads the saved account and fails save and
    /// clear with an IO error.
    struct FullDisk(StoredAccount);

    impl TokenStore for FullDisk {
        fn load(&self) -> Result<Option<StoredAccount>> {
            Ok(Some(self.0.clone()))
        }
        fn save(&self, _: &StoredAccount) -> Result<()> {
            Err(Error::Io {
                path: "account.json".into(),
                source: std::io::Error::other("No space left on device"),
            })
        }
        fn clear(&self) -> Result<()> {
            self.save(&self.0)
        }
    }

    fn full_disk() -> FullDisk {
        FullDisk(StoredAccount {
            name: "OldName".into(),
            uuid: "uuid-1".into(),
            refresh: Secret::new("old-refresh"),
        })
    }

    #[tokio::test]
    async fn a_full_disk_does_not_end_a_sign_in_microsoft_accepted() {
        let server = MockServer::start().await;
        mount_refresh(&server, rotated()).await;
        mount_chain(&server, "NewName").await;
        let session = sign_in_silently(&full_disk(), &auth(&server))
            .await
            .unwrap();
        assert_eq!(session.name(), "NewName");
    }

    #[tokio::test]
    async fn a_refused_refresh_says_sign_in_again_even_when_the_clear_fails() {
        let server = MockServer::start().await;
        mount_refresh(
            &server,
            ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"})),
        )
        .await;
        let e = sign_in_silently(&full_disk(), &auth(&server))
            .await
            .unwrap_err();
        assert!(
            matches!(e, Error::Auth(AuthError::RefreshRejected)),
            "{e:?}"
        );
        assert_eq!(e.kind(), ErrorKind::SignInAgain);
        // Never the narrow offline path: the servers answered.
        assert!(!crate::auth::unreachable(&e));
    }

    #[tokio::test]
    async fn no_saved_account_is_not_signed_in_without_asking_microsoft() {
        let dir = tempfile::tempdir().unwrap();
        let s = FileStore::new(dir.path().join("account.json"));
        let ctx = Ctx::new(
            Layout::new(dir.path()),
            Endpoints::all("http://127.0.0.1:1"),
            ClientOpts { allow_http: true },
        )
        .unwrap();
        let e = sign_in_saved(&ctx, &s).await.unwrap_err();
        assert!(matches!(e, Error::Auth(AuthError::NotSignedIn)), "{e:?}");
        assert_eq!(e.kind(), ErrorKind::SignInAgain);
    }

    #[tokio::test]
    async fn finish_login_saves_only_a_verified_account() {
        let server = MockServer::start().await;
        mount_chain(&server, "Notch").await;
        let dir = tempfile::tempdir().unwrap();
        let s = FileStore::new(dir.path().join("account.json"));
        let ms = MsTokens {
            access: Secret::new("ms-access"),
            refresh: Secret::new("r1"),
        };
        let session = finish_login(&s, &auth(&server), &ms).await.unwrap();
        assert_eq!(session.name(), "Notch");
        assert_eq!(s.load().unwrap().unwrap().refresh.expose(), "r1");

        // A check that fails: nothing saved.
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let s = FileStore::new(dir.path().join("account.json"));
        Mock::given(method("POST"))
            .and(path("/user/authenticate"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        assert!(finish_login(&s, &auth(&server), &ms).await.is_err());
        assert!(s.load().unwrap().is_none());
    }

    fn two_accounts(dir: &tempfile::TempDir) -> Accounts {
        let a = Accounts::at(dir.path());
        for (n, u, r) in [
            ("Primary", "uuid-1", "old-refresh"),
            ("Second", "uuid-2", "second-refresh"),
        ] {
            a.new_account()
                .save(&StoredAccount {
                    name: n.into(),
                    uuid: u.into(),
                    refresh: Secret::new(r),
                })
                .unwrap();
        }
        a
    }

    #[tokio::test]
    async fn sign_in_account_uses_the_primary_and_a_rejected_one_stays_listed_to_sign_in_again() {
        let server = MockServer::start().await;
        mount_refresh(&server, rotated()).await;
        Mock::given(method("POST"))
            .and(path("/consumers/oauth2/v2.0/token"))
            .and(body_string_contains("refresh_token=second-refresh"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"})),
            )
            .mount(&server)
            .await;
        mount_chain(&server, "Primary").await;
        let dir = tempfile::tempdir().unwrap();
        let a = two_accounts(&dir);
        let ctx = Ctx::new(
            Layout::new(dir.path()),
            Endpoints::all(&server.uri()),
            ClientOpts { allow_http: true },
        )
        .unwrap();
        let session = sign_in_account(&ctx, &a, None).await;
        // The test client ID comes from the environment or the default; either reaches the mock.
        let session = session.unwrap();
        assert_eq!(session.uuid(), "uuid-1");
        let saved = a.store("uuid-1").unwrap().load().unwrap().unwrap();
        assert_eq!(saved.refresh.expose(), "new-refresh");
        let e = sign_in_account(&ctx, &a, Some("uuid-2")).await.unwrap_err();
        assert!(
            matches!(e, Error::Auth(AuthError::RefreshRejected)),
            "{e:?}"
        );
        // The refused account stays listed, to sign in again; the primary is unchanged.
        let left: Vec<_> = a
            .list()
            .unwrap()
            .accounts
            .into_iter()
            .map(|e| (e.uuid, e.primary, e.needs_sign_in))
            .collect();
        assert_eq!(
            left,
            [
                ("uuid-1".to_string(), true, false),
                ("uuid-2".to_string(), false, true)
            ]
        );
        // Made primary, it asks for a sign-in and never calls Microsoft with nothing.
        a.set_primary(&a.try_lock().unwrap().unwrap(), "uuid-2")
            .unwrap();
        let e = sign_in_account(&ctx, &a, None).await.unwrap_err();
        assert!(matches!(e, Error::Auth(AuthError::NotSignedIn)), "{e:?}");
        assert_eq!(e.kind(), ErrorKind::SignInAgain);
        assert_eq!(a.primary_uuid().as_deref(), Some("uuid-2"));
        // No stored account of that id: not signed in, nothing asked.
        let e = sign_in_account(&ctx, &a, Some("uuid-9")).await.unwrap_err();
        assert!(matches!(e, Error::Auth(AuthError::NotSignedIn)), "{e:?}");
    }

    #[tokio::test]
    async fn add_account_adds_beside_the_primary_and_a_guest_touches_no_disk() {
        let server = MockServer::start().await;
        mount_chain(&server, "Notch").await;
        let dir = tempfile::tempdir().unwrap();
        let a = Accounts::at(dir.path());
        a.new_account()
            .save(&StoredAccount {
                name: "Primary".into(),
                uuid: "uuid-0".into(),
                refresh: Secret::new("r0"),
            })
            .unwrap();
        let ms = MsTokens {
            access: Secret::new("ms-access"),
            refresh: Secret::new("r1"),
        };
        add_account(&a, &auth(&server), &ms).await.unwrap();
        let listed: Vec<_> = a
            .list()
            .unwrap()
            .accounts
            .into_iter()
            .map(|e| (e.name, e.primary))
            .collect();
        assert_eq!(listed, [("Primary".into(), true), ("Notch".into(), false)]);

        let (session, store) = sign_in_guest(&auth(&server), &ms).await.unwrap();
        assert_eq!(session.name(), "Notch");
        assert_eq!(store.load().unwrap().unwrap().refresh.expose(), "r1");
        assert!(!format!("{store:?}").contains("r1"));
        // The guest is not among the stored accounts.
        assert_eq!(a.list().unwrap().accounts.len(), 2);
    }

    #[test]
    fn client_id_from_env_then_config_then_default() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let default = Some(DEFAULT_CLIENT_ID);
        assert_eq!(client_id_from(None, &layout).as_deref(), default);
        assert_eq!(
            client_id_from(Some("  ".into()), &layout).as_deref(),
            default
        );
        assert_eq!(
            client_id_from(Some(" env-id ".into()), &layout).as_deref(),
            Some("env-id")
        );
        std::fs::write(layout.config_file(), "client_id = \" file-id \"\n").unwrap();
        assert_eq!(client_id_from(None, &layout).as_deref(), Some("file-id"));
        assert_eq!(
            client_id_from(Some("  ".into()), &layout).as_deref(),
            Some("file-id")
        );
        assert_eq!(
            client_id_from(Some("env-id".into()), &layout).as_deref(),
            Some("env-id")
        );
        std::fs::write(layout.config_file(), "client_id = \"\"\n").unwrap();
        assert_eq!(client_id_from(None, &layout).as_deref(), default);
        std::fs::write(layout.config_file(), "not toml [").unwrap();
        assert_eq!(client_id_from(None, &layout).as_deref(), default);
    }

    fn skin_ctx(server: &MockServer, dir: &tempfile::TempDir) -> Ctx {
        Ctx::new(
            Layout::new(dir.path()),
            Endpoints::all(&server.uri()),
            ClientOpts { allow_http: true },
        )
        .unwrap()
    }

    fn skin_png() -> Vec<u8> {
        let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        p.extend_from_slice(&64u32.to_be_bytes());
        p.extend_from_slice(&64u32.to_be_bytes());
        p.extend_from_slice(b"\x08\x06\0\0\0");
        p
    }

    /// Any refresh is answered (the token rotates on every one).
    async fn mount_any_refresh(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path("/consumers/oauth2/v2.0/token"))
            .respond_with(rotated())
            .mount(server)
            .await;
    }

    async fn refreshes(server: &MockServer) -> usize {
        let all = server.received_requests().await.unwrap();
        all.iter()
            .filter(|r| r.url.path() == "/consumers/oauth2/v2.0/token")
            .count()
    }

    #[tokio::test]
    async fn a_skin_upload_answered_401_signs_in_once_more_and_reads_the_profile() {
        let server = MockServer::start().await;
        mount_any_refresh(&server).await;
        mount_chain(&server, "Steve").await;
        Mock::given(method("POST"))
            .and(path("/minecraft/profile/skins"))
            .respond_with(ResponseTemplate::new(401))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/minecraft/profile/skins"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        let names = std::sync::Mutex::new(Vec::new());
        let op = SkinOp::Upload {
            png: skin_png(),
            slim: false,
        };
        let done = skin_call(&skin_ctx(&server, &dir), &s, &op, &|ses: &Session| {
            names.lock().unwrap().push(ses.name().to_string())
        })
        .await;
        assert!(done.is_ok(), "{done:?}");
        assert_eq!(refreshes(&server).await, 2);
        assert_eq!(*names.lock().unwrap(), ["Steve", "Steve"]);
    }

    #[tokio::test]
    async fn a_second_401_or_a_429_is_not_tried_again() {
        let server = MockServer::start().await;
        mount_any_refresh(&server).await;
        mount_chain(&server, "Steve").await;
        Mock::given(method("DELETE"))
            .and(path("/minecraft/profile/skins/active"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/minecraft/profile/skins"))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, s) = (skin_ctx(&server, &dir), store(&dir));
        let e = skin_call(&ctx, &s, &SkinOp::Reset, &|_: &Session| {})
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Auth(AuthError::SessionExpired)), "{e:?}");
        assert_eq!(refreshes(&server).await, 2);
        let op = SkinOp::Upload {
            png: skin_png(),
            slim: true,
        };
        let e = skin_call(&ctx, &s, &op, &|_: &Session| {})
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Status { status: 429, .. }), "{e:?}");
        assert_eq!(refreshes(&server).await, 3);
        // Not a skin: refused before any sign-in.
        let op = SkinOp::Upload {
            png: b"not a png".to_vec(),
            slim: true,
        };
        assert!(skin_call(&ctx, &s, &op, &|_: &Session| {}).await.is_err());
        assert_eq!(refreshes(&server).await, 3);
    }

    /// A cape change answered 401 signs in once more and tries again; one the fresh profile does not list is never
    /// sent; a 429 is not tried again; hiding sends one DELETE.
    #[tokio::test]
    async fn cape_calls_sign_in_again_once_and_send_only_owned_ids() {
        let server = MockServer::start().await;
        mount_any_refresh(&server).await;
        Mock::given(method("GET"))
            .and(path("/minecraft/profile"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": crate::testing::PROFILE_UUID, "name": "Steve",
                "capes": [{"id": "c-1", "state": "INACTIVE", "alias": "Pan",
                           "url": "http://textures.minecraft.net/texture/pan"}]
            })))
            .with_priority(1)
            .mount(&server)
            .await;
        mount_chain(&server, "Steve").await;
        Mock::given(method("PUT"))
            .and(path("/minecraft/profile/capes/active"))
            .respond_with(ResponseTemplate::new(401))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/minecraft/profile/capes/active"))
            .respond_with(ResponseTemplate::new(200))
            .up_to_n_times(1)
            .with_priority(2)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/minecraft/profile/capes/active"))
            .respond_with(ResponseTemplate::new(429))
            .with_priority(3)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/minecraft/profile/capes/active"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, s) = (skin_ctx(&server, &dir), store(&dir));
        let puts = || async {
            let all = server.received_requests().await.unwrap();
            all.iter().filter(|r| r.method.as_str() == "PUT").count()
        };
        let set = |id: &str| SkinOp::SetCape { id: id.into() };
        let done = skin_call(&ctx, &s, &set("c-1"), &|_: &Session| {}).await;
        assert_eq!(done.unwrap().capes[0].id, "c-1");
        assert_eq!((refreshes(&server).await, puts().await), (2, 2));
        let e = skin_call(&ctx, &s, &set("c-1"), &|_: &Session| {})
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Status { status: 429, .. }), "{e:?}");
        assert_eq!((refreshes(&server).await, puts().await), (3, 3));
        let e = skin_call(&ctx, &s, &set("not-mine"), &|_: &Session| {})
            .await
            .unwrap_err();
        assert!(
            matches!(&e, Error::BadData(m) if m == skin::CAPE_NOT_OWNED),
            "{e:?}"
        );
        assert_eq!(
            puts().await,
            3,
            "an id the profile does not list is never sent"
        );
        skin_call(&ctx, &s, &SkinOp::HideCape, &|_: &Session| {})
            .await
            .unwrap();
    }
}
