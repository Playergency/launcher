//! Records the git commit for `--version` when `PGL_GIT_SHA` is not set (CI sets it).

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Cargo treats a missing `rerun-if-changed` path as always stale (a rebuild on every build),
/// so only paths that exist are watched.
fn watch(path: &str) {
    if Path::new(path).exists() {
        println!("cargo:rerun-if-changed={path}");
    }
}

/// `PGL_SWAY_BUNDLE` (the release build's): the installed binary's own sway (scripts/sway-bundle.sh's tar),
/// embedded so the one signed file the updater fetches carries it (`pgl_app::sway_bundle`). Without it the build
/// embeds nothing and split screen uses the system's sway.
fn sway_bundle() {
    println!("cargo:rerun-if-env-changed=PGL_SWAY_BUNDLE");
    let out =
        std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("sway_bundle.rs");
    let code = match std::env::var("PGL_SWAY_BUNDLE")
        .ok()
        .filter(|p| !p.is_empty())
    {
        Some(path) => {
            let abs = std::fs::canonicalize(&path).expect("PGL_SWAY_BUNDLE");
            println!("cargo:rerun-if-changed={}", abs.display());
            format!(
                "pub const BUNDLE: Option<&[u8]> = Some(include_bytes!({:?}));\n",
                abs.display().to_string()
            )
        }
        None => "pub const BUNDLE: Option<&[u8]> = None;\n".to_string(),
    };
    std::fs::write(out, code).expect("sway_bundle.rs");
}

/// `0.1.1-test.25` → `0,1,1,25` for the version resource's numeric fields (a pre-release's last number, else 0).
fn version_quad(v: &str) -> [u16; 4] {
    let (core, pre) = v.split_once('-').unwrap_or((v, ""));
    let mut q = [0u16; 4];
    for (slot, part) in q.iter_mut().zip(core.split('.')) {
        *slot = part.parse().unwrap_or(0);
    }
    q[3] = pre
        .rsplit('.')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    q
}

/// Windows: the program's icon (resource 1, which GPUI's window class and the taskbar load) and its version
/// resource (publisher, product, version: what Explorer's properties, Task Manager and "Installed apps" show). GPUI's
/// own build embeds the manifest (asInvoker, per-monitor v2 DPI awareness), so none is added here.
fn windows_resources() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir =
        std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    // The test build (PGL_IDENTITY=test) carries the violet mark (scripts/make-test-art.sh).
    println!("cargo:rerun-if-env-changed=PGL_IDENTITY");
    let test = std::env::var("PGL_IDENTITY").as_deref() == Ok("test");
    let icon = dir.join("assets").join("windows").join(if test {
        "playergency-test.ico"
    } else {
        "playergency.ico"
    });
    let product = if test {
        "Playergency Launcher Test"
    } else {
        "Playergency Launcher"
    };
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = std::env::var("PGL_VERSION")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION"));
    let [a, b, c, d] = version_quad(&version);
    let icon_rc = icon.display().to_string().replace('\\', "\\\\");
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon_rc}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},{d}
PRODUCTVERSION {a},{b},{c},{d}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Bogusław Witek bwitek.dev"
      VALUE "FileDescription", "{product}"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "playergency-launcher"
      VALUE "LegalCopyright", "Copyright (C) 2026 Bogusław Witek (bwitek.dev). GPL-3.0-or-later."
      VALUE "OriginalFilename", "playergency-launcher.exe"
      VALUE "ProductName", "{product}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out =
        std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("playergency.rc");
    std::fs::write(&out, rc).expect("playergency.rc");
    embed_resource::compile_for(&out, ["playergency-launcher"], embed_resource::NONE)
        .manifest_optional()
        .expect("the Windows resources");
}

fn main() {
    sway_bundle();
    windows_resources();
    println!("cargo:rerun-if-env-changed=PGL_GIT_SHA");
    println!("cargo:rerun-if-env-changed=PGL_VERSION");
    if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
        // HEAD moves on checkout; the branch ref (loose, or in packed-refs) moves on commit.
        watch(&format!("{dir}/HEAD"));
        let common = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .unwrap_or_else(|| dir.clone());
        watch(&format!("{common}/packed-refs"));
        if let Some(head_ref) = git(&["symbolic-ref", "-q", "HEAD"]) {
            watch(&format!("{common}/{head_ref}"));
        }
    }
    // No git, not a checkout, or "dubious ownership" in a container: `--version` then shows
    // only the crate version.
    if let Some(sha) = git(&["rev-parse", "--short=12", "HEAD"]) {
        println!("cargo:rustc-env=PGL_BUILD_SHA={sha}");
    }
}
