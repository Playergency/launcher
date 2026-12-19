# Installing on the Steam Frame

The Frame plays Minecraft as a flat window in the headset. The install takes two steps: put the launcher in your
home folder, then add it to your Steam library. Pick one of the two ways below.

**Way A: in the headset (Desktop Mode).** Valve's
[Steam Frame guide](https://help.steampowered.com/en/faqs/view/2668-0B6E-79E0-A85B) ("Desktop Mode"): open the
dashboard menu, then **+ (Launch Program) → Desktop**. The controller is a laser pointer: the trigger is a left
click, pressing the thumbstick in is a right click.

1. Open **Konsole** from the application menu, download the launcher and its signed checksums (put the version you
   want in place of `<version>`), and check them. SteamOS has no `minisign`; these `openssl` lines check the same
   signature:

   ```sh
   v=<version>
   mkdir -p ~/Downloads && cd ~/Downloads
   base=https://github.com/Playergency/launcher/releases/download/v$v
   s=SHA256SUMS-linux-aarch64
   curl -LO $base/playergency-launcher-$v-linux-aarch64.tar.gz -LO $base/$s -LO $base/$s.minisig
   key=RWT4Q3YlABQqr6Rqb/YmGd+Xb/Rav2qBgcyTz5d19kUbWaw89pJa5Wy4
   { printf '\060\052\060\005\006\003\053\145\160\003\041\000'; echo $key | base64 -d | tail -c 32; } > release.der
   sed -n 2p $s.minisig | base64 -d | tail -c 64 > $s.sig
   openssl dgst -blake2b512 -binary -out $s.b2 $s
   openssl pkeyutl -verify -pubin -keyform DER -inkey release.der -rawin -in $s.b2 -sigfile $s.sig
   sha256sum -c --ignore-missing $s
   ```

   Go on only when it says `Signature Verified Successfully` and `…linux-aarch64.tar.gz: OK`.
2. Unpack, install and add it to Steam:

   ```sh
   tar xzf playergency-launcher-$v-linux-aarch64.tar.gz
   cd playergency-launcher-$v
   ./install.sh --add-to-steam playergency-launcher
   ```

   `install.sh` checks the binary, installs it to `~/.local/share/playergency-launcher/bin`, adds it to the
   application menu and hands that entry to SteamOS's own "Add to Steam", with our library pictures.
3. If the launcher is not in your library: in the application menu, right-click **Playergency Launcher** and choose
   **Add to Steam**.
4. Leave the desktop and go back to your library from the dashboard.

**Way B: from another computer (Developer Mode and SSH).** In the headset turn on Developer Mode
(**Steam Settings → System → Enable Developer Mode**), then in the **Developer** section **Set User Password**
([Valve: Steam Frame setup](https://partner.steamgames.com/doc/steamhardware/steamframe/setup)). On your PC,
`ssh steamos@frame` with that password and run steps 1 and 2 of Way A there. You can turn Developer Mode off again
afterwards.

**Then:** Playergency Launcher is in **Library → Non-Steam**. Start it, sign in with the code it shows, and play.

To check a download on any other computer, see [verify-downloads.md](verify-downloads.md).
