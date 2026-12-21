//! `UpdateBackend`: the one interface the UI talks to, with an implementation per install kind
//! : [`SelfUpdater`] (our own install), [`PackageNotice`] (a
//! distribution package: tells, never installs), [`FlatpakPortal`] (stage 4b; "not available yet") and
//! [`Fake`] (canned answers for the UI's tests and demo).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use crate::complete::{Completion, MediaReq};
use crate::install::{InstallError, Staged};
use crate::manifest::{Found, ManifestError, Offer};
use crate::{Channel, InstallKind};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Progress of a download: (bytes done, bytes in all).
pub type ProgressFn<'a> = dyn Fn(u64, u64) + Send + Sync + 'a;

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// This install kind has no working backend yet (the Flatpak portal before stage 4b).
    #[error("updates are not available in this install yet")]
    NotAvailable,
    /// This install kind is updated by something else (the package manager).
    #[error("this install is updated by its package manager")]
    NotInstallable,
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[cfg(feature = "http")]
    #[error(transparent)]
    Fetch(#[from] crate::http::FetchError),
    #[error(transparent)]
    Install(#[from] InstallError),
    /// The Flatpak portal refused or failed (its own words).
    #[error("flatpak portal: {0}")]
    Portal(String),
}

impl UpdateError {
    /// A pause (a game started) is not a failure: the download resumes later.
    pub fn is_pause(&self) -> bool {
        #[cfg(feature = "http")]
        if let UpdateError::Fetch(crate::http::FetchError::Paused) = self {
            return true;
        }
        false
    }
}

pub trait UpdateBackend: Send + Sync {
    fn kind(&self) -> InstallKind;
    /// Whether [`Self::download`] and [`Self::install`] work (a package only tells).
    fn can_install(&self) -> bool;
    /// Reads the channel's manifest.
    fn check(&self, channel: Channel) -> BoxFuture<'_, Result<Found, UpdateError>>;
    /// Downloads and checks the offer into staging; `pause` stops it (resumable).
    fn download<'a>(
        &'a self,
        offer: &'a Offer,
        pause: &'a AtomicBool,
        progress: &'a ProgressFn<'a>,
    ) -> BoxFuture<'a, Result<Staged, UpdateError>>;
    /// Readies the staged binary: the next start swaps it in and runs it.
    fn install(&self, staged: &Staged) -> Result<(), UpdateError>;
    /// What the restart starts in place of this process.
    fn restart_exe(&self) -> Option<PathBuf>;
    /// Self-completion ([`crate::complete`]): fetches the required data files that are not in place from `channel`'s
    /// signed manifest; `pause` stops it (resumable). Only our own install has files of its own to complete.
    fn complete<'a>(
        &'a self,
        _channel: Channel,
        _media: &'a [MediaReq],
        _pause: &'a AtomicBool,
    ) -> BoxFuture<'a, Result<Completion, UpdateError>> {
        Box::pin(async { Err(UpdateError::NotAvailable) })
    }
}

/// The Flatpak portal (`org.freedesktop.portal.Flatpak`): stage 4b fills it in.
pub struct FlatpakPortal;

impl UpdateBackend for FlatpakPortal {
    fn kind(&self) -> InstallKind {
        InstallKind::Flatpak
    }
    fn can_install(&self) -> bool {
        false
    }
    fn check(&self, _: Channel) -> BoxFuture<'_, Result<Found, UpdateError>> {
        Box::pin(async { Err(UpdateError::NotAvailable) })
    }
    fn download<'a>(
        &'a self,
        _: &'a Offer,
        _: &'a AtomicBool,
        _: &'a ProgressFn<'a>,
    ) -> BoxFuture<'a, Result<Staged, UpdateError>> {
        Box::pin(async { Err(UpdateError::NotAvailable) })
    }
    fn install(&self, _: &Staged) -> Result<(), UpdateError> {
        Err(UpdateError::NotAvailable)
    }
    fn restart_exe(&self) -> Option<PathBuf> {
        None
    }
}

/// Canned answers: the UI's tests and the demo's update scenarios.
pub struct Fake {
    pub kind: InstallKind,
    pub found: Mutex<Option<Found>>,
    pub staged: Option<Staged>,
}

impl UpdateBackend for Fake {
    fn kind(&self) -> InstallKind {
        self.kind
    }
    fn can_install(&self) -> bool {
        self.kind == InstallKind::Own
    }
    fn check(&self, _: Channel) -> BoxFuture<'_, Result<Found, UpdateError>> {
        let found = self
            .found
            .lock()
            .ok()
            .and_then(|f| f.clone())
            .unwrap_or(Found::UpToDate);
        Box::pin(async move { Ok(found) })
    }
    fn download<'a>(
        &'a self,
        offer: &'a Offer,
        _: &'a AtomicBool,
        progress: &'a ProgressFn<'a>,
    ) -> BoxFuture<'a, Result<Staged, UpdateError>> {
        Box::pin(async move {
            progress(offer.size, offer.size);
            self.staged.clone().ok_or(UpdateError::NotAvailable)
        })
    }
    fn install(&self, _: &Staged) -> Result<(), UpdateError> {
        Ok(())
    }
    fn restart_exe(&self) -> Option<PathBuf> {
        None
    }
}

#[cfg(feature = "http")]
pub use self::own::{PackageNotice, SelfUpdater, Sources};

#[cfg(feature = "http")]
mod own {
    use super::*;
    use crate::complete;
    use crate::http::Source;
    use crate::install::{self, Paths, State};
    use crate::manifest::{self, Expect, PublicKey};
    use crate::{TARGET, Version};

    /// Each channel's update source (the host is set per channel; the player may switch the
    /// channel while the launcher runs).
    #[derive(Debug, Clone)]
    pub struct Sources(Vec<(Channel, Source)>);

    impl Sources {
        /// One source for every channel (a config's `update_url`, the tests).
        pub fn all(source: Source) -> Sources {
            Sources(
                [Channel::Stable, Channel::Test]
                    .into_iter()
                    .map(|c| (c, source.clone()))
                    .collect(),
            )
        }

        /// Each channel's own source; a channel without one cannot check.
        pub fn per_channel(sources: Vec<(Channel, Source)>) -> Sources {
            Sources(sources)
        }

        pub fn get(&self, channel: Channel) -> Option<&Source> {
            self.0.iter().find(|(c, _)| *c == channel).map(|(_, s)| s)
        }
    }

    /// Our own install's updater.
    pub struct SelfUpdater {
        pub sources: Sources,
        pub paths: Paths,
        pub key: PublicKey,
        pub current: Version,
    }

    impl SelfUpdater {
        fn source(&self, channel: Channel) -> Result<&Source, UpdateError> {
            self.sources.get(channel).ok_or(UpdateError::NotAvailable)
        }

        async fn found(&self, channel: Channel) -> Result<Found, UpdateError> {
            let source = self.source(channel)?;
            let env = source
                .envelope(channel.code(), &self.paths.cache_file(channel.code()))
                .await?;
            let bad = State::load(&self.paths).bad;
            Ok(manifest::check(
                &env,
                &Expect {
                    key: &self.key,
                    channel: channel.code(),
                    target: TARGET,
                    current: &self.current,
                    bad: &bad,
                    origin: source.origin(),
                },
            )?)
        }
    }

    impl UpdateBackend for SelfUpdater {
        fn kind(&self) -> InstallKind {
            InstallKind::Own
        }
        fn can_install(&self) -> bool {
            true
        }
        fn check(&self, channel: Channel) -> BoxFuture<'_, Result<Found, UpdateError>> {
            Box::pin(self.found(channel))
        }
        fn download<'a>(
            &'a self,
            offer: &'a Offer,
            pause: &'a AtomicBool,
            progress: &'a ProgressFn<'a>,
        ) -> BoxFuture<'a, Result<Staged, UpdateError>> {
            Box::pin(async move {
                // The offer's own channel's host: its URLs were checked against that origin.
                let source = Channel::from_code(&offer.channel)
                    .ok_or(UpdateError::NotAvailable)
                    .and_then(|c| self.source(c))?;
                let staged = self.paths.staged(&offer.version);
                // This version readied already (a later scheduled check in „Automatycznie” offers it again until the
                // restart): the staged file is used again when it is exactly the manifest's program (size and
                // sha256 hashed now, never taken on its name), so it is neither deleted nor downloaded again.
                let ready = install::staged_matches(&staged, offer.size, &offer.sha256);
                // Other versions' downloads go; this one's part is resumed, its finished file kept when it matches.
                if let Ok(dir) = std::fs::read_dir(self.paths.staging_dir()) {
                    let keep = install::part_path(&staged);
                    for e in dir.flatten() {
                        let kept = if ready {
                            e.path() == staged
                        } else {
                            e.path() == keep
                        };
                        if !kept {
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                }
                // The data files the new version comes with that are not here yet (content-named: placed now,
                // before the swap; the running version ignores names it does not know), then the binary. Progress
                // counts them all together.
                let missing = install::media_missing(&self.paths, &offer.media);
                let total = offer.size + missing.iter().map(|m| m.size).sum::<u64>();
                let mut base = 0u64;
                let mut media_failed = Vec::new();
                for m in missing {
                    let at = |done: u64, _: u64| progress(base + done, total);
                    let got = source
                        .download(&m.url, &self.paths.media_part(&m.file), m.size, pause, &at)
                        .await;
                    match got {
                        // A game started: the whole download waits (parts kept, resumed later).
                        Err(crate::http::FetchError::Paused) => {
                            return Err(crate::http::FetchError::Paused.into());
                        }
                        // A clip is never worth blocking the launcher's update: without it the card shows its
                        // still (or text); the new version's self-completion fetches it again (a part cut off on the
                        // way is resumed then).
                        Err(e) => {
                            if !e.keeps_part() {
                                let _ = std::fs::remove_file(self.paths.media_part(&m.file));
                            }
                            media_failed.push(format!("{}: {e}", m.file));
                        }
                        Ok(()) => {
                            if let Err(e) = install::finish_media(&self.paths, m) {
                                media_failed.push(format!("{}: {e}", m.file));
                            }
                        }
                    }
                    base += m.size;
                }
                let mut staged = if ready {
                    progress(total, total);
                    install::Staged {
                        version: offer.version.clone(),
                        path: staged,
                        media_failed: Vec::new(),
                    }
                } else {
                    let at = |done: u64, _: u64| progress(base + done, total);
                    let part = install::part_path(&staged);
                    source
                        .download(&offer.url, &part, offer.size, pause, &at)
                        .await?;
                    install::finish_staging(&self.paths, &offer.version, offer.size, &offer.sha256)?
                };
                staged.media_failed = media_failed;
                Ok(staged)
            })
        }
        fn install(&self, staged: &Staged) -> Result<(), UpdateError> {
            install::preflight(staged)?;
            install::stage_for_next_start(&self.paths, staged)?;
            Ok(())
        }
        fn restart_exe(&self) -> Option<PathBuf> {
            Some(self.paths.target())
        }
        fn complete<'a>(
            &'a self,
            channel: Channel,
            media: &'a [MediaReq],
            pause: &'a AtomicBool,
        ) -> BoxFuture<'a, Result<Completion, UpdateError>> {
            Box::pin(self.complete_media(channel, media, pause))
        }
    }

    impl SelfUpdater {
        /// The files on disk first: a complete install makes no request. Then the channel's envelope (the same
        /// signature, channel, target and origin checks as an update; any version: the files are matched by their
        /// bytes), and each missing file downloaded (Range resume of a `.part` left before), checked and renamed into
        /// place. A file that fails stays missing and is tried again later; only a pause stops the round.
        async fn complete_media(
            &self,
            channel: Channel,
            media: &[MediaReq],
            pause: &AtomicBool,
        ) -> Result<Completion, UpdateError> {
            let missing = complete::missing_media(&self.paths, media);
            if missing.is_empty() {
                return Ok(Completion::default());
            }
            let source = self.source(channel)?;
            let env = source
                .envelope(channel.code(), &self.paths.cache_file(channel.code()))
                .await?;
            let signed = manifest::read(&env, &self.key, channel.code(), TARGET, source.origin())?;
            let (fetch, mut still) = complete::plan_fetch(&missing, &signed.media);
            let mut fetched = Vec::new();
            let mut errors = Vec::new();
            for m in &fetch {
                let part = self.paths.media_part(&m.file);
                match source
                    .download(&m.url, &part, m.size, pause, &|_, _| {})
                    .await
                {
                    Err(crate::http::FetchError::Paused) => {
                        return Err(crate::http::FetchError::Paused.into());
                    }
                    Err(e) => {
                        // A cut connection keeps its part for the Range resume of the next round; a broken one
                        // (a 4xx, a size beyond the manifest's) goes.
                        if !e.keeps_part() {
                            let _ = std::fs::remove_file(&part);
                        }
                        errors.push(format!("{}: {e}", m.file));
                        still.push(m.file.clone());
                    }
                    Ok(()) => match install::finish_media(&self.paths, m) {
                        Ok(()) => fetched.push(m.file.clone()),
                        Err(e) => {
                            errors.push(format!("{}: {e}", m.file));
                            still.push(m.file.clone());
                        }
                    },
                }
            }
            Ok(Completion {
                fetched,
                missing: still,
                errors,
            })
        }
    }

    /// A distribution package (the AUR's): reads the stable manifest to say "a new version is available";
    /// the package manager installs it.
    pub struct PackageNotice(pub SelfUpdater);

    impl UpdateBackend for PackageNotice {
        fn kind(&self) -> InstallKind {
            InstallKind::Package
        }
        fn can_install(&self) -> bool {
            false
        }
        fn check(&self, channel: Channel) -> BoxFuture<'_, Result<Found, UpdateError>> {
            Box::pin(self.0.found(channel))
        }
        fn download<'a>(
            &'a self,
            _: &'a Offer,
            _: &'a AtomicBool,
            _: &'a ProgressFn<'a>,
        ) -> BoxFuture<'a, Result<Staged, UpdateError>> {
            Box::pin(async { Err(UpdateError::NotInstallable) })
        }
        fn install(&self, _: &Staged) -> Result<(), UpdateError> {
            Err(UpdateError::NotInstallable)
        }
        fn restart_exe(&self) -> Option<PathBuf> {
            None
        }
    }
}
