#!/usr/bin/env bash
# Writes the two jar blocks of the Flatpak manifest (flatpak/com.playergency.Launcher.yml) from mod/jars.toml and the
# locks (the file names), between the `# BEGIN jars:skip` / `# BEGIN jars:sources` markers, so adding a jar never
# means editing the manifest by hand. The Flatpak is a shipped build: only the released jars (mod/jars.sh
# jars_released_rows, the rule of pgl-core's build.rs) are its sources; an unreleased jar's whole folder is skipped. `--check` only compares (flatpak/jars-check.sh and scripts/jars-agree.sh run it).
#   scripts/jars-sync.sh            rewrite the blocks
#   scripts/jars-sync.sh --check    exit 1 and show the diff when the manifest differs
set -euo pipefail
cd "$(dirname "$0")/.."
. mod/jars.sh
manifest=flatpak/com.playergency.Launcher.yml
released=$(jars_released_rows)
skip() {
  while IFS='|' read -r key variant ids_fn lock dir family task default_ids; do
    if grep -qxF -- "$key|$variant|$ids_fn|$lock|$dir|$family|$task|$default_ids" <<<"$released"; then
      printf '          - mod/%s/build\n          - mod/%s/.gradle\n' "$dir" "$dir"
    else
      printf '          - mod/%s\n' "$dir"
    fi
  done < <(jars_rows)
}
sources() {
  while IFS='|' read -r key variant ids_fn lock dir family task default_ids; do
    file=$(sed -n 's/^file = "\(.*\)"$/\1/p' "mod/$lock")
    [ -n "$file" ] || { echo "jars-sync: mod/$lock has no file" >&2; exit 1; }
    printf '      # mod/%s (mod/jars.toml key %s)\n      - type: file\n        path: ../mod/%s/build/libs/%s\n        dest: mod/%s/build/libs\n' \
      "$lock" "$key" "$dir" "$file" "$dir"
  done <<<"$released"
}
# replace the lines between "# BEGIN jars:NAME" and "# END jars:NAME" (markers kept, indented as in the file)
render() {
  # the blocks travel in the environment (no `awk -v`: mawk refuses newlines in -v values)
  JARS_SKIP="$(skip)" JARS_SOURCES="$(sources)" awk '
    /# BEGIN jars:skip/ { print; print ENVIRON["JARS_SKIP"]; inblock = 1; next }
    /# BEGIN jars:sources/ { print; print ENVIRON["JARS_SOURCES"]; inblock = 1; next }
    /# END jars:/ { inblock = 0 }
    !inblock { print }' "$manifest"
}
if [ "${1:-}" = --check ]; then
  if ! diff <(render) "$manifest" >&2; then
    echo "jars-sync: $manifest differs from mod/jars.toml; run scripts/jars-sync.sh" >&2
    exit 1
  fi
else
  render > "$manifest.new"
  mv "$manifest.new" "$manifest"
fi
