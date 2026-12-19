# Source it. pgl_input_hash PATH…: one sha256 over the content and relative path of every file under the PATHs, build
# outputs left out (folders named build, build-*, .gradle; *.jar files). Works without .git (the hosts' trees have
# none). mod/build.sh and rig/probe-mod/build.sh use it to skip a Gradle build whose inputs did not change since the
# jar was built (their stamp files beside the jar); a skip never replaces the full scripts/check.sh, which rebuilds
# every jar and compares it with its lock.
pgl_input_hash() {
  find "$@" \( -type d \( -name build -o -name 'build-*' -o -name .gradle \) -prune \) -o \( -type f ! -name '*.jar' -print0 \) \
    | LC_ALL=C sort -z | xargs -0 -r sha256sum | sha256sum | cut -c1-64
}
