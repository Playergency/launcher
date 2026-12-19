//! The shipped build's stand-in for our pre-1.3 servers and the join channel (`oldlan.rs`, feature `old-versions`:
//! the rig and the dev build only). The shipped launcher embeds no join jar, so no game carries our join mod: no
//! ticket is ever given, no old server is ever started, and its types have no values.

use std::path::PathBuf;

use pgl_core::{Error, InstanceConfig, Result, Session, instance};

use super::Worker;

/// No join channel: no game of this build carries our join mod.
pub(super) struct Join;

impl Join {
    pub(super) fn new<C, S>(_client: C, _session_server: S) -> Join {
        Join
    }

    pub(super) async fn ticket_for(
        &self,
        _layout: &pgl_core::Layout,
        _cfg: &InstanceConfig,
        _session: &Session,
    ) -> Result<Option<Ticket>> {
        Ok(None)
    }
}

/// A join ticket: none exists in this build.
pub(super) enum Ticket {}

impl Ticket {
    pub(super) fn attach(&self, _plan: &mut pgl_core::launch::LaunchPlan) {
        match *self {}
    }
}

// Dropping a ticket revokes it in the build that has them: the stand-in keeps the same `drop` call sites.
impl Drop for Ticket {
    fn drop(&mut self) {
        match *self {}
    }
}

/// An old server: none exists in this build.
pub(super) enum Host {}

/// Whose old server: none exists in this build.
#[derive(Clone)]
pub(super) enum Who {}

pub(super) fn lan_hostable(_minecraft: &str) -> bool {
    false
}

pub(super) fn port(host: &Host) -> u16 {
    match *host {}
}

fn none() -> Error {
    Error::Config("Ta wersja launchera nie ma serwerów dla starych wersji Minecrafta.".into())
}

pub(super) fn lan_who(_minecraft: &str, _host: &str) -> Result<Who> {
    Err(none())
}

pub(super) fn split_who(
    _versions: &[&str],
    _all_join: bool,
    _all_online: bool,
    _host: String,
    _lan: bool,
) -> Result<Who> {
    Err(none())
}

impl Worker {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn start_old_server(
        &self,
        _name: &str,
        _inst: &instance::Installed,
        _cfg: &InstanceConfig,
        _host_dir: &std::path::Path,
        _world: Option<&str>,
        who: Who,
        _what: &str,
    ) -> Result<(Host, PathBuf)> {
        match who {}
    }

    pub(super) async fn finish_old_server(&self, host: Host, _back: PathBuf, _what: &str) {
        match host {}
    }
}
