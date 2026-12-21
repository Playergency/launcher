# Checking a download

Every release carries `SHA256SUMS` (the sha256 of every file in it) and its signature `SHA256SUMS.minisig`,
made with the release key. The key is in [`scripts/release.pub`](../scripts/release.pub):

```
RWT4Q3YlABQqr6Rqb/YmGd+Xb/Rav2qBgcyTz5d19kUbWaw89pJa5Wy4
```

## With minisign

[minisign](https://jedisct1.github.io/minisign/), then the checksums of the files you downloaded:

```sh
minisign -Vm SHA256SUMS -P RWT4Q3YlABQqr6Rqb/YmGd+Xb/Rav2qBgcyTz5d19kUbWaw89pJa5Wy4
sha256sum -c --ignore-missing SHA256SUMS
```

## With openssl only (SteamOS, where minisign is missing)

```sh
s=SHA256SUMS
key=RWT4Q3YlABQqr6Rqb/YmGd+Xb/Rav2qBgcyTz5d19kUbWaw89pJa5Wy4
{ printf '\060\052\060\005\006\003\053\145\160\003\041\000'; echo $key | base64 -d | tail -c 32; } > release.der
sed -n 2p $s.minisig | base64 -d | tail -c 64 > $s.sig
openssl dgst -blake2b512 -binary -out $s.b2 $s
openssl pkeyutl -verify -pubin -keyform DER -inkey release.der -rawin -in $s.b2 -sigfile $s.sig
sha256sum -c --ignore-missing $s
```

Go on only when it says `Signature Verified Successfully` and the file you downloaded is `OK`.

## Windows

Check the files against `SHA256SUMS` in PowerShell: `Get-FileHash .\Playergency-Launcher-Setup-<version>.exe` gives
the sha256 to compare. The installer and the program don't carry an Authenticode signature yet: our code-signing
certificate is waiting for approval. Until then Windows Defender may warn that the app comes from an unknown
publisher: click “More info”, then “Run anyway”.
