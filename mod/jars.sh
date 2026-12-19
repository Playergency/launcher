# Reads mod/jars.toml (the one list of the pad jars). Source it, then:
#   jars_rows    one line per jar, fields separated by '|':
#                key|variant|ids_fn|lock|dir|family|task|default_ids   (empty where a jar has none)
# The file is a plain list of [[jar]] tables with `name = "value"` lines; this reads exactly that, nothing more.
JARS_TOML="${JARS_TOML:-$(dirname "${BASH_SOURCE[0]}")/jars.toml}"
jars_rows() {
  awk '
    function flush() { if (n) print key "|" variant "|" ids_fn "|" lock "|" dir "|" family "|" task "|" default_ids }
    /^\[\[jar\]\]/ { flush(); n = 1; key = variant = ids_fn = lock = dir = family = task = default_ids = ""; next }
    /^[a-z_]+ = "/ {
      name = $1; v = $0; sub(/^[a-z_]+ = "/, "", v); sub(/"[ \t]*$/, "", v)
      if (name == "key") key = v; else if (name == "variant") variant = v; else if (name == "ids_fn") ids_fn = v
      else if (name == "lock") lock = v; else if (name == "dir") dir = v; else if (name == "family") family = v
      else if (name == "task") task = v; else if (name == "default_ids") default_ids = v
    }
    END { flush() }' "$JARS_TOML"
}
# The released jars (the shipped launcher embeds only these; crates/pgl-core/build.rs applies the
# same rule): a jar whose lock's `minecraft` lists an id of a module with `released = true` in
# crates/pgl-core/data/modules.toml (its `ids`, else its `version`). The rig and the dev build embed every jar
# (pgl-core feature `all-jars`); the Flatpak manifest, the release jars and the public export take these only.
#   jars_released_ids    one Mojang id per line
#   jars_released_rows   jars_rows, released jars only
MODULES_TOML="${MODULES_TOML:-$(dirname "${BASH_SOURCE[0]}")/../crates/pgl-core/data/modules.toml}"
jars_released_ids() {
  awk '
    function flush() {
      if (inmod && rel) { if (ids != "") { n = split(ids, a, /[", ]+/); for (i = 1; i <= n; i++) if (a[i] != "") print a[i] } else print version }
      inmod = rel = 0; ids = version = ""
    }
    /^\[\[/ { flush(); inmod = ($0 == "[[module]]"); next }
    inmod && /^version = "/ { version = $0; sub(/^version = "/, "", version); sub(/".*/, "", version) }
    inmod && /^released = true/ { rel = 1 }
    inmod && /^ids = \[/ {
      if ($0 !~ /\][ \t]*$/) { print "jars.sh: " FILENAME ": a module ids list must be on one line" > "/dev/stderr"; exit 1 }
      ids = $0; sub(/^ids = \[/, "", ids); sub(/\][ \t]*$/, "", ids)
    }
    END { flush() }' "$MODULES_TOML"
}
jars_released_rows() {
  local ids row lock id
  ids=$(jars_released_ids) || return 1
  while IFS= read -r row; do
    IFS='|' read -r _ _ _ lock _ <<<"$row"
    for id in $(sed -n 's/^minecraft = "\(.*\)"$/\1/p' "$(dirname "$JARS_TOML")/$lock"); do
      if grep -qxF -- "$id" <<<"$ids"; then printf '%s\n' "$row"; break; fi
    done
  done < <(jars_rows)
}
