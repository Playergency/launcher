//! What a Play needs on this machine before the game is started, and the checks of it that do not depend on how
//! the game is started. A backend checks its own list ([`Component`] names each item) and refuses Play with the
//! missing ones, so the launcher can say what is missing and how to fix it instead of failing without a word.
//!
//! Two stages: what no install brings (checked before the install, so a first Play does not download for minutes
//! and then fail) and what the install brings (checked after it, before the start).

use crate::os::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;

/// One thing a Play needs. The UI has a name and a fix line for each (no `_` arm there).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Component {
    /// A screen the game may open its window on (a display, and this machine allowing the game a window).
    Window,
    /// The sandbox tool the game is started in (`bwrap`).
    Sandbox,
    /// The graphics card's render node (`/dev/dri/renderD*`).
    GpuNode,
    /// The sound server's socket (PipeWire or PulseAudio) in the user's runtime folder.
    Sound,
    /// The Java runtime of the installed game.
    JavaRuntime,
    /// The installed game's files and their install record.
    GameFiles,
    /// The launcher's gamepad mod in the game folder.
    PadMod,
    /// The launcher's data folder (the game folder, the logs) cannot be written.
    DataFolder,
}

impl Component {
    /// Every component, in the order the UI lists them.
    pub const ALL: [Component; 8] = [
        Component::Window,
        Component::Sandbox,
        Component::GpuNode,
        Component::Sound,
        Component::JavaRuntime,
        Component::GameFiles,
        Component::PadMod,
        Component::DataFolder,
    ];
}

/// When a check runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Before the install: what no install brings.
    Host,
    /// After the install, before the start: what the install brought too.
    Start,
}

/// The sound sockets a game can use, under `$XDG_RUNTIME_DIR` (`/run/user/<uid>`).
pub const SOUND_SOCKETS: [&str; 2] = ["pipewire-0", "pulse/native"];

/// Whether `name` is an executable file in one of `dirs` (a `PATH` value, `:`-separated).
pub fn tool_on_path(name: &str, dirs: &str) -> bool {
    dirs.split(':')
        .filter(|d| !d.is_empty())
        .any(|d| executable(&Path::new(d).join(name)))
}

/// Whether `path` is a regular file with an execute bit (symlinks followed).
pub fn executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Whether one of [`SOUND_SOCKETS`] is a socket in `runtime_dir`.
pub fn sound_socket(runtime_dir: &Path) -> bool {
    SOUND_SOCKETS.iter().any(|name| {
        std::fs::symlink_metadata(runtime_dir.join(name)).is_ok_and(|m| m.file_type().is_socket())
    })
}

/// Whether `class_drm` (`/sys/class/drm`) lists any render node.
pub fn any_render_node(class_drm: &Path) -> bool {
    std::fs::read_dir(class_drm).is_ok_and(|rd| {
        rd.flatten().any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("renderD"))
        })
    })
}

/// Whether the gamepad mod is where it should be: its jar in `mods_dir` when one applies to the instance
/// ([`crate::pad::jar_for`]), else not needed.
pub fn pad_mod_in(mods_dir: &Path, jar: Option<crate::pad::Jar>) -> bool {
    jar.is_none_or(|j| std::fs::metadata(mods_dir.join(j.file())).is_ok_and(|m| m.is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_tool_counts_only_as_an_executable_file_on_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let dirs = format!("/nonexistent:{}", bin.display());
        assert!(!tool_on_path("bwrap", &dirs));
        std::fs::write(bin.join("bwrap"), "").unwrap();
        assert!(!tool_on_path("bwrap", &dirs), "not executable");
        std::fs::set_permissions(bin.join("bwrap"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        assert!(tool_on_path("bwrap", &dirs));
        std::fs::create_dir(bin.join("dir")).unwrap();
        assert!(!tool_on_path("dir", &dirs), "a folder is no tool");
        assert!(executable(&bin.join("bwrap")) && !executable(&bin.join("none")));
    }

    #[cfg(unix)]
    #[test]
    fn sound_needs_a_real_socket() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!sound_socket(dir.path()));
        std::fs::write(dir.path().join("pipewire-0"), "").unwrap();
        assert!(!sound_socket(dir.path()), "a plain file is no socket");
        std::fs::create_dir(dir.path().join("pulse")).unwrap();
        let _l = std::os::unix::net::UnixListener::bind(dir.path().join("pulse/native")).unwrap();
        assert!(sound_socket(dir.path()));
    }

    #[test]
    fn render_nodes_and_the_pad_mod() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!any_render_node(dir.path()));
        std::fs::create_dir(dir.path().join("card0")).unwrap();
        assert!(!any_render_node(dir.path()));
        std::fs::create_dir(dir.path().join("renderD128")).unwrap();
        assert!(any_render_node(dir.path()));
        assert!(!any_render_node(&dir.path().join("none")));

        let mods = dir.path().join("mods");
        assert!(pad_mod_in(&mods, None), "not needed for another version");
        assert!(!pad_mod_in(&mods, Some(crate::pad::Jar::Modern)));
        std::fs::create_dir(&mods).unwrap();
        std::fs::write(mods.join(crate::pad::FILE), "jar").unwrap();
        assert!(pad_mod_in(&mods, Some(crate::pad::Jar::Modern)));
    }
}
