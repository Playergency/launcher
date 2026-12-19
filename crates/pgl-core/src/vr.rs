//! Whether VR can run here: the OpenVR runtime (SteamVR) that Vivecraft, the VR pack's mod, loads through LWJGL's
//! lwjgl-openvr. Never starts anything: it only reads the file OpenVR itself reads.
//!
//! OpenVR's own lookup (ValveSoftware/openvr `src/vrcore/vrpathregistry_public.cpp` and `src/openvr_api_public.cpp`):
//! - the path registry is `openvrpaths.vrpath` in the OpenVR config folder: `$XDG_CONFIG_HOME/openvr` (else
//!   `~/.config/openvr`) on Linux, `%LOCALAPPDATA%\openvr` on Windows; `VR_PATHREG_OVERRIDE` names another file;
//! - its `runtime` list's first entry is the runtime folder (SteamVR writes it, e.g. `/opt/steamvr` on the Steam
//!   Frame, `~/.local/share/Steam/steamapps/common/SteamVR` on a Linux PC);
//! - the client library in it: `bin/linux64/vrclient.so` (Linux x86_64), `bin/linuxarm64/vrclient.so` (Linux aarch64),
//!   `bin\vrclient_x64.dll` (Windows x86_64).
//!
//! The file outlives an uninstall of SteamVR, so the runtime counts only when its client library is there.
//! An OpenXR runtime alone does not count: Vivecraft 26.3 speaks OpenVR only.

use std::path::{Path, PathBuf};

/// The path registry's file name in the OpenVR config folder.
pub const VRPATH_FILE: &str = "openvrpaths.vrpath";
/// OpenVR's own override of the registry's location (a file).
pub const VRPATH_OVERRIDE_ENV: &str = "VR_PATHREG_OVERRIDE";

/// The platforms VR is offered on (the VR pack's Vivecraft jar carries lwjgl-openvr natives for these).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    LinuxX86_64,
    LinuxAarch64,
    WindowsX86_64,
}

impl Platform {
    /// This build's platform; `None` where VR is not offered (macOS, 32-bit, other CPUs).
    pub fn current() -> Option<Self> {
        if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Platform::LinuxX86_64)
        } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
            Some(Platform::LinuxAarch64)
        } else if cfg!(all(windows, target_arch = "x86_64")) {
            Some(Platform::WindowsX86_64)
        } else {
            None
        }
    }

    /// The runtime's client library below its folder, as OpenVR looks for it.
    pub fn client_library(self) -> &'static [&'static str] {
        match self {
            Platform::LinuxX86_64 => &["bin", "linux64", "vrclient.so"],
            Platform::LinuxAarch64 => &["bin", "linuxarm64", "vrclient.so"],
            Platform::WindowsX86_64 => &["bin", "vrclient_x64.dll"],
        }
    }
}

/// The path registry's location from the environment `var` (OpenVR's rule above); `None` when the variables it
/// needs are not set.
pub fn vrpath_file(platform: Platform, var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |k: &str| var(k).filter(|v| !v.trim().is_empty());
    if let Some(file) = set(VRPATH_OVERRIDE_ENV) {
        return Some(PathBuf::from(file));
    }
    let config = match platform {
        Platform::WindowsX86_64 => PathBuf::from(set("LOCALAPPDATA")?),
        Platform::LinuxX86_64 | Platform::LinuxAarch64 => match set("XDG_CONFIG_HOME") {
            Some(x) => PathBuf::from(x),
            None => PathBuf::from(set("HOME")?).join(".config"),
        },
    };
    Some(config.join("openvr").join(VRPATH_FILE))
}

/// The runtime folder the registry's text `json` names (its `runtime` list's first entry, as OpenVR takes it), when
/// that folder holds `platform`'s client library (`exists` asks the file system).
pub fn runtime_in(
    json: &str,
    platform: Platform,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let first = v.get("runtime")?.as_array()?.first()?.as_str()?;
    let dir = PathBuf::from(first);
    let lib = (platform.client_library().iter()).fold(dir.clone(), |p, part| p.join(part));
    exists(&lib).then_some(dir)
}

/// The OpenVR runtime on this machine for this build, when there is one ([`runtime_in`] of the registry at
/// [`vrpath_file`]). Quick: one small file read and one stat.
pub fn detect() -> Option<PathBuf> {
    let platform = Platform::current()?;
    let file = vrpath_file(platform, |k| std::env::var(k).ok())?;
    let json = std::fs::read_to_string(file).ok()?;
    runtime_in(&json, platform, |p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            (pairs.iter())
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn the_registry_is_where_openvr_reads_it() {
        let linux = Platform::LinuxAarch64;
        assert_eq!(
            vrpath_file(linux, vars(&[("HOME", "/home/steamos")])),
            Some(PathBuf::from(
                "/home/steamos/.config/openvr/openvrpaths.vrpath"
            ))
        );
        assert_eq!(
            vrpath_file(linux, vars(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "/x")])),
            Some(PathBuf::from("/x/openvr/openvrpaths.vrpath"))
        );
        // An empty XDG_CONFIG_HOME is not set.
        assert_eq!(
            vrpath_file(linux, vars(&[("HOME", "/h"), ("XDG_CONFIG_HOME", " ")])),
            Some(PathBuf::from("/h/.config/openvr/openvrpaths.vrpath"))
        );
        assert_eq!(vrpath_file(linux, vars(&[])), None);
        let win = Platform::WindowsX86_64;
        assert_eq!(
            vrpath_file(win, vars(&[("LOCALAPPDATA", "C:/L"), ("HOME", "/h")])),
            Some(PathBuf::from("C:/L").join("openvr").join(VRPATH_FILE))
        );
        assert_eq!(vrpath_file(win, vars(&[("HOME", "/h")])), None);
        // OpenVR's own override wins everywhere.
        assert_eq!(
            vrpath_file(
                win,
                vars(&[(VRPATH_OVERRIDE_ENV, "/o.vrpath"), ("LOCALAPPDATA", "C:/L")])
            ),
            Some(PathBuf::from("/o.vrpath"))
        );
    }

    /// The Steam Frame's own file (`~steamos/.config/openvr/openvrpaths.vrpath`).
    const FRAME: &str = r#"{
        "config" : [ "/home/steamos/.config/openvr/config", "/home/steamos/.local/share/Steam/config" ],
        "external_drivers" : null, "jsonid" : "vrpathreg",
        "log" : [ "/home/steamos/.local/share/Steam/logs" ],
        "runtime" : [ "/opt/steamvr" ], "version" : 1 }"#;

    #[test]
    fn a_runtime_counts_only_with_its_client_library_for_this_platform() {
        let on = |want: &'static str| move |p: &Path| p == Path::new(want);
        // The Frame: aarch64, SteamVR's linuxarm64 client.
        assert_eq!(
            runtime_in(
                FRAME,
                Platform::LinuxAarch64,
                on("/opt/steamvr/bin/linuxarm64/vrclient.so")
            ),
            Some(PathBuf::from("/opt/steamvr"))
        );
        // The same folder without an x86_64 client is no runtime for an x86_64 build.
        assert_eq!(
            runtime_in(
                FRAME,
                Platform::LinuxX86_64,
                on("/opt/steamvr/bin/linuxarm64/vrclient.so")
            ),
            None
        );
        assert_eq!(
            runtime_in(
                FRAME,
                Platform::LinuxX86_64,
                on("/opt/steamvr/bin/linux64/vrclient.so")
            ),
            Some(PathBuf::from("/opt/steamvr"))
        );
        // SteamVR uninstalled: the file stays, the library is gone.
        assert_eq!(runtime_in(FRAME, Platform::LinuxAarch64, |_| false), None);
        // Windows: bin\vrclient_x64.dll of the first runtime only (OpenVR takes the first).
        let win = r#"{"runtime":["C:/Steam/steamapps/common/SteamVR","D:/Other"],"version":1}"#;
        assert_eq!(
            runtime_in(
                win,
                Platform::WindowsX86_64,
                on("C:/Steam/steamapps/common/SteamVR/bin/vrclient_x64.dll")
            ),
            Some(PathBuf::from("C:/Steam/steamapps/common/SteamVR"))
        );
        assert_eq!(
            runtime_in(
                win,
                Platform::WindowsX86_64,
                on("D:/Other/bin/vrclient_x64.dll")
            ),
            None
        );
        // No runtime listed, a broken file, or not JSON at all.
        for bad in [
            r#"{"runtime":[]}"#,
            r#"{"runtime":null}"#,
            "{}",
            "not json",
            "",
        ] {
            assert_eq!(
                runtime_in(bad, Platform::LinuxX86_64, |_| true),
                None,
                "{bad}"
            );
        }
    }

    #[test]
    fn vr_is_offered_on_linux_and_windows_x86_64_and_linux_aarch64() {
        let here = Platform::current();
        if cfg!(any(
            all(
                target_os = "linux",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ),
            all(windows, target_arch = "x86_64")
        )) {
            assert!(here.is_some());
        } else {
            assert_eq!(here, None);
        }
    }

    #[test]
    fn a_runtime_on_disk_is_found_through_a_real_registry_file() {
        // Only where VR is offered (detect itself reads the process environment, which a test does not change).
        let Some(p) = Platform::current() else { return };
        let dir = tempfile::tempdir().unwrap();
        let rt = dir.path().join("SteamVR");
        let lib = (p.client_library().iter()).fold(rt.clone(), |x, part| x.join(part));
        std::fs::create_dir_all(lib.parent().unwrap()).unwrap();
        std::fs::write(&lib, b"x").unwrap();
        let reg = dir.path().join(VRPATH_FILE);
        let json = serde_json::json!({ "runtime": [rt] }).to_string();
        std::fs::write(&reg, json).unwrap();
        let found = runtime_in(&std::fs::read_to_string(&reg).unwrap(), p, |x| x.is_file());
        assert_eq!(found, Some(rt));
    }
}
