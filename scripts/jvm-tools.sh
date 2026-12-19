# Sourced by rig/probe-mod/build.sh and mod/build.sh: a pinned Temurin JDK and a pinned Gradle, downloaded once into
# $PGL_RIG_TOOLS (default ~/.cache/pgl-rig/tools) and checked by sha256 before use. No Gradle wrapper jar is kept in
# git. After sourcing: JAVA_HOME, GRADLE_USER_HOME and the function `gradle` are set.
JDK_URL=https://github.com/adoptium/temurin25-binaries/releases/download/jdk-25.0.5.1%2B2/OpenJDK25U-jdk_x64_linux_hotspot_25.0.5.1_2.tar.gz
JDK_SHA256=760f91b22c3efc9bd1b64ff950598231be82928cc807e30691a0e7a2995a62c0
JDK_DIR=jdk-25.0.5.1+2
GRADLE_URL=https://services.gradle.org/distributions/gradle-9.8.2-bin.zip
GRADLE_SHA256=21bd5da2de49b642904077f38c0efdc7778e92b3ed0889392dca61b97e389607
GRADLE_DIR=gradle-9.8.2

TOOLS=${PGL_RIG_TOOLS:-$HOME/.cache/pgl-rig/tools}
mkdir -p "$TOOLS"

pgl_fetch() { # url sha256 file
  local url=$1 sum=$2 file=$TOOLS/$3
  if [ ! -f "$file" ] || ! echo "$sum  $file" | sha256sum -c --quiet - 2>/dev/null; then
    curl -fsSL --retry 3 -o "$file.part" "$url"
    echo "$sum  $file.part" | sha256sum -c --quiet -
    mv "$file.part" "$file"
  fi
}

if [ ! -x "$TOOLS/$JDK_DIR/bin/javac" ]; then
  pgl_fetch "$JDK_URL" "$JDK_SHA256" jdk.tar.gz
  tar -xzf "$TOOLS/jdk.tar.gz" -C "$TOOLS"
fi
if [ ! -x "$TOOLS/$GRADLE_DIR/bin/gradle" ]; then
  pgl_fetch "$GRADLE_URL" "$GRADLE_SHA256" gradle.zip
  # unzip where it exists (not in every build image); else the JDK's own jar tool, which drops the exec bit.
  if command -v unzip >/dev/null; then
    (cd "$TOOLS" && unzip -q -o gradle.zip)
  else
    (cd "$TOOLS" && "$TOOLS/$JDK_DIR/bin/jar" xf gradle.zip && chmod +x "$GRADLE_DIR/bin/gradle")
  fi
fi

export JAVA_HOME=$TOOLS/$JDK_DIR
export GRADLE_USER_HOME=$TOOLS/gradle-home
gradle() {
  local mode=(--no-daemon)
  if [ "${PGL_GRADLE_DAEMON:-0}" = 1 ]; then
    # Amortize startup across the standalone Ornithe builds in one CI job.
    mode=(--daemon -Dorg.gradle.daemon.idletimeout=45000)
  fi
  "$TOOLS/$GRADLE_DIR/bin/gradle" "${mode[@]}" --quiet "$@"
}
