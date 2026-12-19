# Checking a download

Every release carries `SHA256SUMS-<target>` (the sha256 of every file for that system) and its signature
`SHA256SUMS-<target>.minisig`, made with the release key. The key is in [`scripts/release.pub`](../scripts/release.pub):

```
RWT4Q3YlABQqr6Rqb/YmGd+Xb/Rav2qBgcyTz5d19kUbWaw89pJa5Wy4
```

## With minisign

[minisign](https://jedisct1.github.io/minisign/), then the checksums (Linux x86_64 shown; the other targets are
`linux-aarch64`, `windows-x86_64`, `windows-aarch64`):

```sh
minisign -Vm SHA256SUMS-linux-x86_64 -P RWT4Q3YlABQqr6Rqb/YmGd+Xb/Rav2qBgcyTz5d19kUbWaw89pJa5Wy4
sha256sum -c --ignore-missing SHA256SUMS-linux-x86_64
```

## With openssl only (SteamOS, where minisign is missing)

```sh
s=SHA256SUMS-linux-x86_64
key=RWT4Q3YlABQqr6Rqb/YmGd+Xb/Rav2qBgcyTz5d19kUbWaw89pJa5Wy4
{ printf '\060\052\060\005\006\003\053\145\160\003\041\000'; echo $key | base64 -d | tail -c 32; } > release.der
sed -n 2p $s.minisig | base64 -d | tail -c 64 > $s.sig
openssl dgst -blake2b512 -binary -out $s.b2 $s
openssl pkeyutl -verify -pubin -keyform DER -inkey release.der -rawin -in $s.b2 -sigfile $s.sig
sha256sum -c --ignore-missing $s
```

Go on only when it says `Signature Verified Successfully` and the file you downloaded is `OK`.

## Windows

The installer and the portable program carry an Authenticode signature: right-click → Properties → Digital
Signatures, or in PowerShell `Get-AuthenticodeSignature .\Playergency-Launcher-Setup-<version>.exe` (Status `Valid`).
