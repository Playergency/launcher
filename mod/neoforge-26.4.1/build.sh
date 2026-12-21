#!/usr/bin/env bash
# Builds Playergency Pad for Minecraft 26.4.1 on NeoForge with the pinned JDK and Gradle of
# scripts/jvm-tools.sh; prints the jar.
#   mod/neoforge-26.4.1/build.sh           build the jar, print its path
#   mod/neoforge-26.4.1/build.sh --lock    build, then write $LOCK (version, the Mojang ids it runs on, the NeoForge it was
#                                        built against, file, sha256)
#   mod/neoforge-26.4.1/build.sh --check   build, then fail unless the jar is the one $LOCK pins and no class or resource in
#                                        it names the rig, the probe or the dev build
# The lock is mod/dist-neoforge-26.4.1.lock (mod/jars.toml key neoforge-26.4.1, family neoforge; pgl-core embeds the jar it
# pins; suite session covers it). mod/build.sh runs this builder with --lock / --check.
# Its inputs, for mod/build.sh's skip hash (it reads the ../ names in this file): ../core ../input-sdl ../input-evdev
# ../fabric-26.3 ../fabric-26.4 ../neoforge-26.4/src ../neoforge-shared.gradle ../gradle.properties (the build files name them indirectly).
set -euo pipefail
cd "$(dirname "$0")"
. ../../scripts/jvm-tools.sh
LOCKFILE=../dist-neoforge-26.4.1.lock
prop() { sed -n "s/^$1=//p" "${2:-gradle.properties}"; }
gradle jar >&2
JAR=$PWD/build/libs/playergency-pad-$(prop mod_version ../gradle.properties)+neoforge-26.4.1.jar
case "${1:-}" in
  "" ) echo "$JAR"; exit 0 ;;
  --lock | --check) ;;
  *) echo "usage: mod/neoforge-26.4.1/build.sh [--lock|--check]" >&2; exit 2 ;;
esac
SUM=$(sha256sum "$JAR" | cut -d' ' -f1)
LOCK=$(printf '%s\n' \
  "# Written by mod/neoforge-26.4.1/build.sh --lock: the NeoForge 26.4.1 Playergency Pad jar that pgl-core embeds." \
  "version = \"$(prop mod_version ../gradle.properties)\"" \
  "minecraft = \"26.4.1\"" \
  "loader = \"$(prop neo_version)\"" \
  "file = \"$(basename "$JAR")\"" \
  "sha256 = \"$SUM\"")
if [ "$1" = --lock ]; then
  printf '%s\n' "$LOCK" > "$LOCKFILE"
  echo "mod/dist-neoforge-26.4.1.lock: $SUM" >&2
else
  if [ "$(printf '%s\n' "$LOCK")" != "$(cat "$LOCKFILE" 2>/dev/null)" ]; then
    echo "mod/dist-neoforge-26.4.1.lock does not match the built jar (sha256 $SUM); run mod/neoforge-26.4.1/build.sh --lock" >&2
    diff <(cat "$LOCKFILE" 2>/dev/null) <(printf '%s\n' "$LOCK") >&2 || true
    exit 1
  fi
  python3 -I ../../scripts/check-pad-jars.py "$JAR"
fi
echo "$JAR"
