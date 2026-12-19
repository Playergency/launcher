//! Simple Voice Chat set up before the game starts: wherever SVC is in an
//! instance's `mods/` (mod id `voicechat`, whoever put it there), its first-start questions are already answered,
//! with push-to-talk (SVC's default; keyboard Caps Lock held, the pad's D-pad left held, `mod/layout.md`).
//!
//! SVC 2.6.27+26.3 (javap): the client config is `config/voicechat/voicechat-client.properties` below the game
//! process's working folder (`Path.of(".")`, not Fabric's config folder): the release starts the game in its
//! `.minecraft`, the dev build and the rig in the sandbox home above it (rig session V caught that). A file without
//! `config_version` counts as version 0 and is migrated, so a new file carries `config_version=1`. Finishing or
//! skipping its onboarding both set `onboarding_finished=true` (and `muted`, `disabled` to their defaults), so
//! `false` only ever means "never asked": that one line is flipped in an existing file and nothing else is
//! touched (the player's own volume, devices and keys stay).

use std::path::Path;

use crate::Result;

/// SVC's Fabric mod id.
pub const MOD_ID: &str = "voicechat";
/// Below the game process's working folder.
pub const CLIENT_CONFIG: &str = "config/voicechat/voicechat-client.properties";
/// A new client config: onboarding done, push-to-talk. The rig writes the same text (`pgl_rig::mc::SVC_CONFIG`,
/// play-check session V).
pub const NEW_CONFIG: &str =
    "config_version=1\nonboarding_finished=true\nmicrophone_activation_type=PTT\n";

/// What [`preconfigure`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    /// No SVC in `mods/`.
    NoVoiceChat,
    /// A new client config was written.
    Written,
    /// An existing one had `onboarding_finished=false`: that line now says true.
    Finished,
    /// Already set up (by us or the player).
    Unchanged,
}

/// Whether `mods_dir` holds an enabled (`*.jar`) Simple Voice Chat.
pub fn present(mods_dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(mods_dir) else {
        return false;
    };
    rd.flatten().any(|e| {
        let p = e.path();
        p.extension().is_some_and(|x| x == "jar")
            && crate::pad::fabric_mod_id(&p).is_ok_and(|id| id.as_deref() == Some(MOD_ID))
    })
}

/// Sets SVC up below `cwd` (the folder the game process starts in) when `mods_dir` has SVC; see the module text.
pub fn preconfigure(mods_dir: &Path, cwd: &Path) -> Result<Done> {
    if !present(mods_dir) {
        return Ok(Done::NoVoiceChat);
    }
    let path = cwd.join(CLIENT_CONFIG);
    match std::fs::read_to_string(&path) {
        Ok(text) => match finished(&text) {
            Some(new) => {
                crate::fsutil::write_atomic(&path, new.as_bytes(), 0o644)?;
                Ok(Done::Finished)
            }
            None => Ok(Done::Unchanged),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let dir = path.parent().unwrap_or(cwd);
            std::fs::create_dir_all(dir).map_err(crate::fsutil::io_err(dir))?;
            crate::fsutil::write_atomic(&path, NEW_CONFIG.as_bytes(), 0o644)?;
            Ok(Done::Written)
        }
        Err(e) => Err(crate::fsutil::io_err(&path)(e)),
    }
}

/// `text` with `onboarding_finished=false` turned to true, or `None` when there is no such line.
fn finished(text: &str) -> Option<String> {
    let mut changed = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if let Some((k, v)) = body.split_once('=')
            && k.trim() == "onboarding_finished"
            && v.trim() == "false"
        {
            out.push_str("onboarding_finished=true");
            out.push_str(&line[body.len()..]);
            changed = true;
        } else {
            out.push_str(line);
        }
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_svc(dir: &Path) {
        let mods = dir.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(
            mods.join("voicechat-fabric-2.6.27+26.3.jar"),
            crate::pad::tests::jar_with_id(MOD_ID, true),
        )
        .unwrap();
    }

    #[test]
    fn no_svc_no_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("mods")).unwrap();
        assert_eq!(
            preconfigure(&d.path().join("mods"), d.path()).unwrap(),
            Done::NoVoiceChat
        );
        assert!(!d.path().join("config").exists());
    }

    #[test]
    fn a_disabled_svc_counts_as_none() {
        let d = tempfile::tempdir().unwrap();
        with_svc(d.path());
        let mods = d.path().join("mods");
        std::fs::rename(
            mods.join("voicechat-fabric-2.6.27+26.3.jar"),
            mods.join("voicechat-fabric-2.6.27+26.3.jar.disabled"),
        )
        .unwrap();
        assert_eq!(
            preconfigure(&d.path().join("mods"), d.path()).unwrap(),
            Done::NoVoiceChat
        );
    }

    #[test]
    fn a_new_instance_gets_onboarding_done_and_push_to_talk() {
        let d = tempfile::tempdir().unwrap();
        with_svc(d.path());
        assert_eq!(
            preconfigure(&d.path().join("mods"), d.path()).unwrap(),
            Done::Written
        );
        let text = std::fs::read_to_string(d.path().join(CLIENT_CONFIG)).unwrap();
        assert_eq!(text, NEW_CONFIG);
        assert_eq!(
            preconfigure(&d.path().join("mods"), d.path()).unwrap(),
            Done::Unchanged
        );
    }

    #[test]
    fn an_svc_file_never_onboarded_is_flipped_and_nothing_else_moves() {
        let d = tempfile::tempdir().unwrap();
        with_svc(d.path());
        let p = d.path().join(CLIENT_CONFIG);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let before = "# Simple Voice Chat client config v2.6.27\r\nconfig_version=1\r\nonboarding_finished=false\r\nvoice_chat_volume=1.5\r\nmicrophone_activation_type=VOICE\r\n";
        std::fs::write(&p, before).unwrap();
        assert_eq!(
            preconfigure(&d.path().join("mods"), d.path()).unwrap(),
            Done::Finished
        );
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            before.replace("onboarding_finished=false", "onboarding_finished=true"),
            "the player's volume and activation type stay"
        );
    }

    #[test]
    fn a_finished_file_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        with_svc(d.path());
        let p = d.path().join(CLIENT_CONFIG);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(
            &p,
            "config_version=1\nonboarding_finished=true\nmuted=true\n",
        )
        .unwrap();
        assert_eq!(
            preconfigure(&d.path().join("mods"), d.path()).unwrap(),
            Done::Unchanged
        );
    }
}
