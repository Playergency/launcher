#!/usr/bin/env python3
"""Writes flatpak/cargo-sources.json from Cargo.lock: every crates.io package as a Flatpak archive source (the
.crate file from static.crates.io, checked against Cargo.lock's sha256), its .cargo-checksum.json, and the cargo
config that points crates-io at the vendored folder. The same output as flatpak-builder-tools'
flatpak-cargo-generator for a lock with crates.io packages only (ours has no git source; a git source fails here),
with the standard library alone and no network, so it runs anywhere and its output only changes with Cargo.lock.

  flatpak/cargo-sources.py            (from the repository root; scripts/check.sh's flatpak line checks it is current)
  flatpak/cargo-sources.py --check    exit 1 when cargo-sources.json is not what Cargo.lock gives
"""
import json
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "flatpak" / "cargo-sources.json"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def sources():
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())
    out = []
    for p in sorted(lock["package"], key=lambda p: (p["name"], p["version"])):
        src = p.get("source")
        if src is None:
            continue  # a workspace member or a path dependency (vendor/evdev): in the source tree
        if src != REGISTRY:
            sys.exit(f"cargo-sources: {p['name']} {p['version']} comes from {src}, not crates.io")
        name, ver, sha = p["name"], p["version"], p["checksum"]
        dest = f"cargo/vendor/{name}-{ver}"
        out.append({
            "type": "archive",
            "archive-type": "tar-gzip",
            "url": f"https://static.crates.io/crates/{name}/{name}-{ver}.crate",
            "sha256": sha,
            "dest": dest,
        })
        out.append({
            "type": "inline",
            "contents": json.dumps({"package": sha, "files": {}}),
            "dest": dest,
            "dest-filename": ".cargo-checksum.json",
        })
    out.append({
        "type": "inline",
        "contents": '[source.vendored-sources]\ndirectory = "cargo/vendor"\n\n'
                    '[source.crates-io]\nreplace-with = "vendored-sources"\n',
        "dest": "cargo",
        "dest-filename": "config.toml",
    })
    return json.dumps(out, indent=2) + "\n"


def main():
    text = sources()
    if sys.argv[1:] == ["--check"]:
        if not OUT.exists() or OUT.read_text() != text:
            sys.exit("cargo-sources: flatpak/cargo-sources.json is not Cargo.lock's (run flatpak/cargo-sources.py)")
        return
    OUT.write_text(text)
    print(f"cargo-sources: {OUT.relative_to(ROOT)} ({text.count('static.crates.io')} crates)")


if __name__ == "__main__":
    main()
