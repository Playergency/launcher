//! One module per command group, plus the setup they share.

pub mod auth;
pub mod instance;
pub mod launch;
pub mod modpack;
pub mod mods;
pub mod versions;

use crate::fail::Fail;
use pgl_core::{ClientOpts, Ctx, Endpoints, Layout};

/// Real endpoints; in debug builds `PGL_ENDPOINTS_BASE` points all of them at one (plain HTTP)
/// server, for tests. Release builds ignore the variable.
pub(crate) fn endpoints() -> (Endpoints, ClientOpts) {
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("PGL_ENDPOINTS_BASE") {
        return (Endpoints::all(&base), ClientOpts { allow_http: true });
    }
    (Endpoints::default(), ClientOpts::default())
}

pub fn layout() -> Result<Layout, Fail> {
    Ok(Layout::from_env()?)
}

/// The accounts of `layout`, the old single `account.json` moved first when the lock is free
/// (a launcher holding it migrates itself).
pub fn accounts(layout: &Layout) -> pgl_core::Accounts {
    let accounts = pgl_core::Accounts::new(layout);
    if let Ok(Some(held)) = accounts.try_lock() {
        // A removal a launcher could not finish, then the old account.json.
        let done = accounts
            .finish_removals(&held)
            .map(|_| ())
            .and_then(|()| accounts.migrate(&held).map(|_| ()));
        if let Err(e) = done {
            eprintln!("warning: {e}");
        }
    }
    accounts
}

pub fn ctx() -> Result<Ctx, Fail> {
    let (ep, opts) = endpoints();
    Ok(Ctx::new(layout()?, ep, opts)?)
}

pub fn auth(ctx: &Ctx) -> Result<pgl_core::Auth, Fail> {
    Ok(pgl_core::session::auth_for(ctx)?)
}

/// The Modrinth client (the same endpoint rules as [`ctx`]).
pub fn atlauncher() -> Result<pgl_core::atlauncher::AtLauncher, Fail> {
    let (ep, opts) = endpoints();
    Ok(pgl_core::atlauncher::AtLauncher::new(&ep, opts)?)
}

pub fn modrinth() -> Result<pgl_core::modrinth::Modrinth, Fail> {
    let (ep, opts) = endpoints();
    Ok(pgl_core::modrinth::Modrinth::new(&ep, opts)?)
}
