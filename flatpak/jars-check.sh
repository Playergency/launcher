#!/usr/bin/env bash
# Checks that the Flatpak manifest (flatpak/com.playergency.Launcher.yml) carries every jar the shipped pgl-core embeds:
# for each released jar of mod/jars.toml (mod/jars.sh jars_released_rows), the jar is built (else mod/build.sh --check builds them all), its sha256 is
# the locked one, and the manifest names it as a source (the blocks scripts/jars-sync.sh writes). Fast (no Flatpak
# build); flatpak/build.sh runs it first.
#   flatpak/jars-check.sh
set -euo pipefail
cd "$(dirname "$0")/.."
manifest=flatpak/com.playergency.Launcher.yml
. mod/jars.sh
scripts/jars-sync.sh --check
built=
while IFS='|' read -r key variant ids_fn lock dir family task default_ids; do
  lock=mod/$lock dir=mod/$dir
  jar=$(sed -n 's/^file = "\(.*\)"$/\1/p' "$lock")
  sum=$(sed -n 's/^sha256 = "\(.*\)"$/\1/p' "$lock")
  if [ ! -f "$dir/build/libs/$jar" ] && [ -z "$built" ]; then
    mod/build.sh --check >/dev/null </dev/null
    built=1
  fi
  echo "$sum  $dir/build/libs/$jar" | sha256sum -c --quiet -
  grep -q "path: ../$dir/build/libs/$jar\$" "$manifest" \
    || { echo "flatpak: $manifest does not name $lock's jar $dir/build/libs/$jar" >&2; exit 1; }
  grep -q "^          - $dir/build\$" "$manifest" \
    || { echo "flatpak: $manifest does not leave out $dir/build from the sources" >&2; exit 1; }
done < <(jars_released_rows)
echo "flatpak: every embedded jar is in $manifest"
