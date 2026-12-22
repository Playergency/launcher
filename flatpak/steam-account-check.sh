#!/bin/bash
# The built Flatpak adds the launcher to every Steam account, proved with a fixture Steam under a fixture HOME: both
# accounts get the entry, whichever loginusers.vdf says signed in last, and the same with that file taken away
# (--nofilesystem). Installs the bundle into the user installation only when no
# com.playergency.Launcher is there, and uninstalls it after; never touches the real Steam. Run where the bundle was
# built:  flatpak/steam-account-check.sh [BUNDLE]
set -u
B=${1:-$(cd "$(dirname "$0")/.." && pwd)/target/flatpak/com.playergency.Launcher.flatpak}
export FLATPAK_USER_DIR=$HOME/.local/share/flatpak
FX=$(mktemp -d /tmp/steamone-fp.XXXX)
H=$FX/home; S=$H/.local/share/Steam
mkdir -p "$S/userdata/11111111/config" "$S/userdata/22222222/config" "$S/config"
base=76561197960265728
printf '"users"\n{\n\t"%s"\n\t{\n\t\t"PersonaName"\t\t"Fixture A"\n\t\t"MostRecent"\t\t"0"\n\t}\n\t"%s"\n\t{\n\t\t"PersonaName"\t\t"Fixture B"\n\t\t"MostRecent"\t\t"1"\n\t}\n}\n' $((base+11111111)) $((base+22222222)) > "$S/config/loginusers.vdf"
flatpak --user list --app --columns=application | grep -qx com.playergency.Launcher && { echo "an install is there already: not touched"; exit 2; }
flatpak --user install -y --noninteractive --bundle "$B" >/dev/null 2>&1 || { echo install failed; exit 1; }
echo "--- with the manifest's grant"
HOME=$H flatpak run --command=playergency-launcher com.playergency.Launcher --add-to-steam; rc1=$?; echo "exit $rc1"
w1=$(ls "$S"/userdata/*/config/shortcuts.vdf 2>/dev/null | sed "s|$S/||"); echo "written: $w1"
rm -f "$S"/userdata/*/config/shortcuts.vdf; rm -rf "$S"/userdata/*/config/grid
echo "--- the same, loginusers.vdf taken away (--nofilesystem)"
HOME=$H flatpak run --nofilesystem='~/.local/share/Steam/config/loginusers.vdf' --command=playergency-launcher com.playergency.Launcher --add-to-steam; rc2=$?; echo "exit $rc2"
w2=$(ls "$S"/userdata/*/config/shortcuts.vdf 2>/dev/null | sed "s|$S/||"); echo "written: $w2"
flatpak --user uninstall -y --noninteractive com.playergency.Launcher >/dev/null 2>&1
echo "uninstalled: $(flatpak --user list --app --columns=application | grep -cx com.playergency.Launcher) left"
rm -rf "$FX"
both=$'userdata/11111111/config/shortcuts.vdf\nuserdata/22222222/config/shortcuts.vdf'
if [ "$rc1" = 0 ] && [ "$w1" = "$both" ] && [ "$rc2" = 0 ] && [ "$w2" = "$both" ]; then
  echo "steam-account-check: OK"
else
  echo "steam-account-check: FAILED"; exit 1
fi
