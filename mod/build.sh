#!/usr/bin/env bash
# Builds Playergency Pad (the launcher's own gamepad mod) with the pinned JDK and Gradle of scripts/jvm-tools.sh.
#   mod/build.sh           build the jar, print its path
#   mod/build.sh test      unit and architecture tests (PackArtTest: the pack PNGs are what PackArt draws)
#   mod/build.sh art       redraw the resource pack's PNGs from core's PackArt and every pack's pack.png (our logo,
#                          BrandIcon) (then --lock: the jar changes), and the on-screen keyboard's play-check
#                          scripts rig/measure/mc/osk_*.toml from core's keyboard model (OskScripts), and the
#                          launcher's pad pictures crates/pgl-app/assets/pad/ (PNGs + pad.json) from core's
#                          PadPicture, mod/layout.md and the lang files (PadArt)
#   mod/build.sh --lock    build, then write mod/dist.lock (version, Minecraft, loader, file, sha256)
#   mod/build.sh --check   build, then fail unless the jar's sha256 is the one in mod/dist.lock and no class or
#                          resource in the (deflated) jar names the rig, the probe or the dev build
#   mod/build.sh --lock --all, mod/build.sh --all
#                          as without --all, but every Ornithe/join builder runs even when its inputs did not change
# Skip (speed): the Ornithe and join builders are separate Gradle builds (--no-daemon; 2-5 s each on an
# idle AMD test machine, far more on a loaded host). Each records in its build/.pgl-inputs the hash of its inputs (its folder, the mod/ folders its
# Gradle files and build.sh name as ../X, scripts/jvm-tools.sh; scripts/input-hash.sh), the jar and its sha256, and,
# after --lock or --check, the lock file's sha256. A plain build skips a builder whose inputs and jar are unchanged;
# --lock skips one only when, in addition, its lock file is the one that build wrote or checked. --check never skips:
# it rebuilds and compares every jar (the full scripts/check.sh runs it), so a missed input cannot hide there.
# Every mode builds (and locks or checks) every jar listed in mod/jars.toml: the 26.3 jar, the 26.x sources built for
# 26.2, 26.1 and the older 1.21.x/1.20.x/1.19.4 games (mod/dist-<key>.lock; their `minecraft` lists the Mojang ids the
# range check passed: scripts/modern-range.sh), and through the folders' own build.sh the Ornithe modules (Alpha, Beta,
# 1.0-1.2.5, 1.7.10, 1.8.9, 1.9-1.10.2, 1.12.2) and the Alpha multiplayer jar. A new jar is one entry in mod/jars.toml
# .
# The jar is reproducible (no file times, fixed order), so --check passes on any machine with these tools.
# The jar is never committed; pgl-core embeds it at build time against dist.lock.
set -euo pipefail
cd "$(dirname "$0")"
. ../scripts/jvm-tools.sh
prop() { sed -n "s/^$1=//p" gradle.properties; }
VERSION=$(prop mod_version)
JAR=$PWD/fabric-26.3/build/libs/playergency-pad-$VERSION.jar

case "${1:-}" in
  test)
    gradle test >&2
    exit 0
    ;;
  art)
    gradle :core:test --rerun --tests 'gg.playergency.pad.core.glyph.PackArtTest' --tests 'gg.playergency.pad.core.glyph.PackIconTest' --tests 'gg.playergency.pad.core.osk.OskScriptsTest' --tests 'gg.playergency.pad.core.glyph.PadArtTest' -PpackWrite=1 >&2
    echo "pack art written; preview: ~/.cache/pgl-m1/pack-preview.png" >&2
    exit 0
    ;;
  "" | --lock | --check | --all) ;;
  *)
    echo "usage: mod/build.sh [test|art|--lock [--all]|--check|--all]" >&2
    exit 2
    ;;
esac
MODE=${1:-} ALL=
[ "$MODE" = --all ] && MODE=
[ "${1:-}" = --all ] || [ "${2:-}" = --all ] && ALL=1

# Which jars exist, and how each is built, locked and chosen: mod/jars.toml (one [[jar]] per jar, read by mod/jars.sh).
# 26.3 and the 26.x-source jars (family modern/fabric) are built by the one Gradle call below (1.21.11, 1.21.9-1.21.10 and
# the older 1.21.x/1.20.x/1.19.4 are obfuscated games: remapJar is the shipped jar, build/libs; the named one is in
# devlibs; mod/same-jar.sh, mod/same-1.21.9.sh say which ids share a jar); the Ornithe modules (family ornithe) and the Alpha
# multiplayer jar (family join) each have their own build.sh with the same --lock/--check.
. ./jars.sh
TASKS=()
ROWS=$(jars_rows)
while IFS='|' read -r key variant ids_fn lock dir family task default_ids; do
  case "$family" in modern | fabric) TASKS+=(":$dir:$task") ;; esac
done <<<"$ROWS"
. ../scripts/input-hash.sh
# Skip of the main Gradle call (speed: it cost 15-22 s of a warm rig-build). Its inputs are everything under
# mod/ except the Ornithe/join folders (their own builders), the locks and build outputs, scripts/jvm-tools.sh, the
# pinned JDK/Gradle ids and the `release` file of the JDK in use. The stamp (fabric-26.3/build/.pgl-main-inputs) holds
# that hash and the sha256 of every jar the call makes; it skips only when the hash matches and every jar is there with
# that sha256. --check and --all never skip, so a missed input cannot hide in the full check; PGL_MOD_GRADLE=1 forces it.
MAINJARS=()
while IFS='|' read -r key variant ids_fn lock dir family task default_ids; do
  case "$family" in
    modern) MAINJARS+=("$PWD/$dir/build/libs/playergency-pad-$VERSION.jar") ;;
    fabric) MAINJARS+=("$PWD/$dir/build/libs/playergency-pad-$VERSION+$key.jar") ;;
  esac
done <<<"$ROWS"
MAINSTAMP=fabric-26.3/build/.pgl-main-inputs
main_hash() {
  local d=()
  for f in *; do
    case "$f" in ornithe-* | neoforge-* | dist*.lock | build) ;; *) d+=("$f") ;; esac
  done
  {
    pgl_input_hash "${d[@]}"
    cd .. && pgl_input_hash scripts/jvm-tools.sh
    printf '%s %s\n' "${JDK_SHA256:-}" "${GRADLE_SHA256:-}"
    cat "$JAVA_HOME/release" 2>/dev/null
    printf '%s\n' "${TASKS[@]}"
  } | sha256sum | cut -c1-64
}
jars_sum() { for j in "${MAINJARS[@]}"; do [ -f "$j" ] || { echo missing; return; }; sha256sum < "$j"; done | sha256sum | cut -c1-64; }
MH=$(main_hash)
if [ -z "$ALL" ] && [ "$MODE" != --check ] && [ -z "${PGL_MOD_GRADLE:-}" ] && [ -f "$MAINSTAMP" ] \
  && read -r sh ssum < "$MAINSTAMP" && [ "$sh" = "$MH" ] && [ "$ssum" = "$(jars_sum)" ]; then
  echo "mod/build.sh: Gradle skipped, ${#MAINJARS[@]} jars unchanged" >&2
else
  rm -f "$MAINSTAMP"
  gradle_start=$SECONDS
  gradle "${TASKS[@]}" >&2
  if [ "$MODE" = --check ]; then
    echo "mod/build.sh: main Gradle tasks took $((SECONDS - gradle_start)) s" >&2
  fi
  mkdir -p "$(dirname "$MAINSTAMP")"
  printf '%s %s\n' "$MH" "$(jars_sum)" > "$MAINSTAMP"
fi
# inputs_of DIR: what an Ornithe/join jar is built from (see "Skip" above).
inputs_of() {
  local r
  printf '%s\n' "$1" ../scripts/jvm-tools.sh
  for r in $(grep -ohE '\.\./[A-Za-z0-9._-]+' "$1"/*.gradle "$1"/build.sh "$1"/gradle.properties 2>/dev/null | sort -u); do
    r=${r#../}
    case "$r" in .. | dist*.lock) ;; *) [ -e "$r" ] && printf '%s\n' "$r" ;; esac
  done
}
sum_of() { sha256sum < "$1" | cut -c1-64; }
# build_one KEY DIR LOCK HASH: one builder, then its stamp; its output goes to $LOGS/KEY.err, "KEY Ns" to KEY.ok.
build_one() {
  local t jar slock stamp=$2/build/.pgl-inputs
  t=$(date +%s)
  rm -f "$stamp"
  jar=$("$2/build.sh" $MODE </dev/null 2>"$LOGS/$1.err" | tail -n 1)
  [ -f "$jar" ] || return 1
  slock=-
  [ -z "$MODE" ] || slock=$(sum_of "$3")
  printf '%s %s %s %s\n' "$4" "$jar" "$(sum_of "$jar")" "$slock" > "$stamp"
  echo "$1 $(($(date +%s) - t))s" > "$LOGS/$1.ok"
}
# PGL_MOD_JOBS builders at a time (default 3). The projects have separate outputs
# and Gradle locks its shared user home. Report failures with each builder's output.
JOBS=${PGL_MOD_JOBS:-3}
LOGS=$(mktemp -d)
trap 'rm -rf "$LOGS"' EXIT
SKIPPED=() TODO=() FAILED=()
while IFS='|' read -r key variant ids_fn lock dir family task default_ids; do
  case "$family" in ornithe | join | neoforge) ;; *) continue ;; esac
  stamp=$dir/build/.pgl-inputs
  # shellcheck disable=SC2046
  h=$(pgl_input_hash $(inputs_of "$dir" | sort -u))
  if [ -z "$ALL" ] && [ "$MODE" != --check ] && [ -f "$stamp" ] && read -r sh sj ssum slock < "$stamp" \
    && [ "$sh" = "$h" ] && [ -f "$sj" ] && [ "$(sum_of "$sj")" = "$ssum" ] \
    && { [ "$MODE" != --lock ] || [ "$slock" = "$(sum_of "$lock" 2>/dev/null)" ]; }; then
    SKIPPED+=("$key")
    continue
  fi
  TODO+=("$key|$dir|$lock|$h")
done <<<"$ROWS"
t0=$(date +%s)
# Builders that set up the same minecraft_version (inf and inf-net, beta and beta-mp, ...) share one Loom cache entry.
# Started together on a cold cache they race on it ("Failed to read tiny jar info", "Failed to process CLIENT only
# jar": CI run 1580), so each group of them runs as one chain, one builder after another.
declare -A CHAIN=()
ORDER=()
for row in ${TODO[@]+"${TODO[@]}"}; do
  IFS='|' read -r key dir lock h <<<"$row"
  mc=$(sed -n 's/^minecraft_version=//p' "$dir/gradle.properties" 2>/dev/null)
  mc=${mc:-$key}
  [ -n "${CHAIN[$mc]+x}" ] || ORDER+=("$mc")
  CHAIN[$mc]+="$row "
done
build_chain() {
  local row key dir lock h
  for row in $1; do
    IFS='|' read -r key dir lock h <<<"$row"
    build_one "$key" "$dir" "$lock" "$h" || true
  done
}
# Seed (CI runs 1580 and 1583: "could not download versions manifest, and no cache exists!", "unable to read
# versions manifest" at `minecraft "com.mojang:minecraft:..."`): every Ploceus builder of one intermediary generation
# reads the same file, caches/fabric-loom/ornithe-gen<N>_versions_manifest.json in the shared Gradle home, and downloads it
# when it is missing or older than one day. Ploceus guards that download with a lock inside its own JVM only, and Loom's
# downloader treats another process's lock file as a crashed download: it deletes it, writes the same .part file and, when
# its move fails, deletes the finished manifest. Separate Gradle builds started together therefore break each other (on a
# cold home Gradle's own cache locks release them in step: CI hit it twice in two runs; a throttled link reproduces it in
# every round with three builders, never with one:). So when two or more builders are queued and the
# manifest of a generation they use is missing or older than 20 h, one builder of that generation runs alone first and
# writes it; the fan-out then finds it fresh. PGL_MOD_SEED=always|never overrides the check (selftests).
ornithe_gen() { # DIR: the intermediary generation a Ploceus builder uses, empty for a builder without Ploceus
  grep -q "id 'ploceus'" "$1/build.gradle" 2>/dev/null || return 0
  local g; g=$(grep -ho 'setIntermediaryGeneration([0-9]*)' "$1/build.gradle" | head -n1 | tr -dc 0-9)
  echo "${g:-1}"
}
manifest_fresh() { # GEN
  [ -n "$(find "$GRADLE_USER_HOME/caches/fabric-loom" -maxdepth 1 -name "ornithe-gen$1_versions_manifest.json" -mmin -1200 2>/dev/null)" ]
}
if [ ${#TODO[@]} -ge 2 ] && [ "${PGL_MOD_SEED:-auto}" != never ]; then
  declare -A SEEDED=()
  for mc in "${ORDER[@]}"; do
    read -r row rest <<<"${CHAIN[$mc]}"
    IFS='|' read -r key dir lock h <<<"$row"
    g=$(ornithe_gen "$dir")
    [ -n "$g" ] && [ -z "${SEEDED[$g]+x}" ] || continue
    SEEDED[$g]=1
    if [ "${PGL_MOD_SEED:-auto}" = always ] || ! manifest_fresh "$g"; then
      echo "mod/build.sh: $key alone first (it writes the Ornithe gen$g versions manifest the other builders read)" >&2
      build_one "$key" "$dir" "$lock" "$h" || true
      CHAIN[$mc]=$rest
    fi
  done
fi
running=0
for mc in ${ORDER[@]+"${ORDER[@]}"}; do
  [ -n "${CHAIN[$mc]// /}" ] || continue
  if [ "$running" -ge "$JOBS" ]; then wait -n || true; running=$((running - 1)); fi
  build_chain "${CHAIN[$mc]}" &
  running=$((running + 1))
done
wait || true
BUILT=()
for row in ${TODO[@]+"${TODO[@]}"}; do
  key=${row%%|*}
  if [ -f "$LOGS/$key.ok" ]; then BUILT+=("$(cat "$LOGS/$key.ok")"); else FAILED+=("$key"); fi
done
echo "mod/build.sh: Ornithe/join built: ${BUILT[*]:-none} (${#TODO[@]} in $(($(date +%s) - t0)) s, $JOBS at a time); unchanged, skipped: ${#SKIPPED[@]}${ALL:+ (--all)}" >&2
if [ ${#FAILED[@]} -gt 0 ]; then
  for key in "${FAILED[@]}"; do echo "--- $key failed:" >&2; cat "$LOGS/$key.err" >&2; done
  exit 1
fi
# lock_text JAR MINECRAFT: the lock file's text for one built 26.x jar.
lock_text() {
  printf '%s\n' \
    "# Written by mod/build.sh --lock: the Playergency Pad jar that pgl-core embeds (checked at its build)." \
    "version = \"$VERSION\"" \
    "minecraft = \"$2\"" \
    "loader = \"$(prop loader_version)\"" \
    "file = \"$(basename "$1")\"" \
    "sha256 = \"$(sha256sum "$1" | cut -d' ' -f1)\""
}
# The 26.x-source jars: their ids stay as locked (the range check sets them), only file and sum follow the build; a
# jar with no lock yet gets its default_ids.
lock_ids() { sed -n 's/^minecraft = "\(.*\)"$/\1/p' "$1" 2>/dev/null || true; }
# One entry per fabric/modern jar: "lock file:the file's lock text", and the jar paths for the rig-name scan.
PAIRS=()
JARFILES=()
LOCKS=()
while IFS='|' read -r key variant ids_fn lock dir family task default_ids; do
  case "$family" in
    modern)
      jar=$PWD/$dir/build/libs/playergency-pad-$VERSION.jar
      text=$(lock_text "$jar" "$(prop minecraft_version)")
      ;;
    fabric)
      jar=$PWD/$dir/build/libs/playergency-pad-$VERSION+$key.jar
      ids=$(lock_ids "$lock")
      text=$(lock_text "$jar" "${ids:-$default_ids}")
      ;;
    *) continue ;;
  esac
  PAIRS+=("$lock") JARFILES+=("$jar") LOCKS+=("$text")
done <<<"$ROWS"
SUM=$(sha256sum "$JAR" | cut -d' ' -f1)
case "$MODE" in
  --lock)
    for i in "${!PAIRS[@]}"; do printf '%s\n' "${LOCKS[$i]}" > "${PAIRS[$i]}"; done
    echo "dist.lock: $SUM" >&2
    ;;
  --check)
    for i in "${!PAIRS[@]}"; do
      f=${PAIRS[$i]} want=${LOCKS[$i]}
      if [ "$want" != "$(cat "$f" 2>/dev/null)" ]; then
        echo "mod/$f does not match the built jar; run mod/build.sh --lock and commit it" >&2
        diff <(cat "$f" 2>/dev/null) <(printf '%s\n' "$want") >&2 || true
        exit 1
      fi
    done
    # scripts/shipped-clean.sh greps the launcher binary, where the jars sit deflated: read the jars' entries here.
    scan_start=$SECONDS
    python3 -I ../scripts/check-pad-jars.py "${JARFILES[@]}"
    echo "mod/build.sh: scanned ${#JARFILES[@]} main JARs in $((SECONDS - scan_start)) s" >&2
    ;;
esac
echo "$JAR"
