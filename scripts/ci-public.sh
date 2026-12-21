#!/usr/bin/env bash
# The public repository's quality gate (.github/workflows/ci.yml runs exactly this): no private host, no secret, only the official download hosts (crates.io, Mojang, Fabric,
# Ornithe, Gradle, Adoptium). Needs Rust through rustup (rust-toolchain.toml pins it), cargo-deny and cargo-audit,
# python3, curl, unzip and the GUI build libraries (README "Building").
#   scripts/ci-public.sh            every step; prints one line per step with its time, exit 1 on the first red one
#   scripts/ci-public.sh STEP...    only these steps (jars fmt clippy test deny audit notices)
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TERM_COLOR=never
steps=("$@")
[ ${#steps[@]} -gt 0 ] || steps=(jars fmt clippy test deny audit notices)
summary=()
for s in "${steps[@]}"; do
  t=$SECONDS
  echo "== ci-public: $s" >&2
  case $s in
    # Every pad jar the launcher embeds, built from mod/ and checked against its lock's sha256 (crates/pgl-core's
    # build.rs refuses a missing or different jar). Fabric Loom and Ornithe download Mojang's files here.
    jars) mod/build.sh --check >/dev/null ;;
    fmt) cargo fmt --all --check ;;
    clippy) cargo clippy --workspace --all-targets --locked -- -D warnings ;;
    # One process per test (cargo-nextest, as scripts/check.sh): the GUI tests in one process climb past 20 GB
    # (a stock GitHub runner has 16), each on its own stays small. nextest runs no doctests: cargo test --doc does.
    test) cargo nextest run --workspace --locked --no-fail-fast --hide-progress-bar && cargo test --workspace --locked --doc ;;
    deny) cargo deny check ;;
    audit) cargo audit ;;
    notices) python3 -I scripts/third-party-notices --check ;;
    *) echo "ci-public: unknown step $s (jars fmt clippy test deny audit notices)" >&2; exit 2 ;;
  esac || { echo "ci-public: $s FAILED after $((SECONDS - t)) s" >&2; printf '%s\n' "${summary[@]}" >&2; exit 1; }
  summary+=("$(printf '%5d s  %s' $((SECONDS - t)) "$s")")
done
printf '%s\n' "${summary[@]}" "ci-public: all green" >&2
