use super::{accounts, ctx};
use crate::fail::Fail;
use pgl_core::{Error, HostInfo, launch, session};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

const NEED_NETWORK: &str = "Cannot reach Microsoft to sign you in. Launching needs a network \
connection: there is no offline mode.";

fn sign_in_failure(e: Error) -> Fail {
    match e {
        Error::Http(_) => Fail::new(NEED_NETWORK),
        other => other.into(),
    }
}

pub async fn run(name: &str) -> Result<i32, Fail> {
    let ctx = ctx()?;
    // Held until the game exits, so no install changes its files while it runs.
    let _lock = ctx.layout.lock()?;
    let session = session::sign_in_account(&ctx, &accounts(&ctx.layout), None)
        .await
        .map_err(sign_in_failure)?;
    let printed = AtomicBool::new(false);
    let plan = launch::prepare(&ctx, name, &session, &HostInfo::detect(), |p| {
        printed.store(true, Ordering::Relaxed);
        super::instance::progress_line(p);
    })
    .await;
    if printed.load(Ordering::Relaxed) {
        println!();
    }
    let plan = plan?;
    for w in &plan.warnings {
        eprintln!("warning: {w}");
    }
    let log = launch::log_path(&ctx.layout, name, SystemTime::now())?;
    println!("Starting {name}. Log: {}", log.display());
    let status = launch::spawn(plan, &log, &[session.access_token()]).await?;
    Ok(status.code().unwrap_or(1))
}
