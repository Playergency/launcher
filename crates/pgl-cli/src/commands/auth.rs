use super::{accounts, auth, ctx, layout};
use crate::fail::Fail;
use pgl_core::session;
use qrcode::{QrCode, render::unicode};

pub async fn login() -> Result<(), Fail> {
    let ctx = ctx()?;
    let auth = auth(&ctx)?;
    let dc = auth.start_device().await?;
    println!(
        "Open {} and enter the code {}",
        dc.verification_uri, dc.user_code
    );
    if let Ok(qr) = QrCode::new(dc.verification_uri.as_bytes()) {
        let art = qr.render::<unicode::Dense1x2>().quiet_zone(true).build();
        println!("{art}");
    }
    println!("Waiting for you to finish signing in...");
    let ms = auth.poll_device(&dc).await?;
    // Ownership is verified before anything is saved.
    let session = session::add_account(&accounts(&ctx.layout), &auth, &ms).await?;
    println!("Logged in as {}", session.name());
    Ok(())
}

pub fn whoami() -> Result<(), Fail> {
    let listing = accounts(&layout()?).list()?;
    for p in &listing.problems {
        eprintln!("warning: {p}");
    }
    if listing.accounts.is_empty() {
        println!("Not logged in – run `pgl login`.");
    }
    for a in listing.accounts {
        let mark = if a.primary { " [primary]" } else { "" };
        let again = if a.needs_sign_in {
            " [sign in again: pgl login]"
        } else {
            ""
        };
        println!("{} ({}){mark}{again}", a.name, a.uuid);
    }
    Ok(())
}

pub fn logout() -> Result<(), Fail> {
    // Removes the primary account from this device (the next one becomes primary).
    let accounts = accounts(&layout()?);
    let held = accounts
        .try_lock()?
        .ok_or_else(|| pgl_core::Error::Locked(accounts.dir().join(".lock")))?;
    // With no account left, an old account.json goes too.
    match accounts.primary_uuid() {
        Some(uuid) => accounts.remove(&held, &uuid)?,
        None => accounts.forget_legacy(&held)?,
    }
    println!("Logged out.");
    Ok(())
}
