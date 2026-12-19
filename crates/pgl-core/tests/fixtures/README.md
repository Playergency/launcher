# Fixtures

Real files from Mojang, downloaded once with curl.

- `version_manifest_v2.json` – from `https://piston-meta.mojang.com/mc/game/version_manifest_v2.json`,
  trimmed to the latest snapshot (26.4-snapshot-10), the latest release (26.3) and 26.2, 1.21.11, 1.8.9.
  `latest` is untouched. Entries are otherwise unmodified.
- `26.3.json` – the full, unmodified version JSON of release 26.3 from
  `https://piston-meta.mojang.com/v1/packages/ead839cbccf0ddf013c3f935f2840080b5cb0d26/26.3.json`
  (sha1 `ead839cbccf0ddf013c3f935f2840080b5cb0d26`).
- `fabric-26.3-0.20.1.json` – the unmodified Fabric launcher profile for game 26.3 with loader 0.20.1
  (latest stable), from `https://meta.fabricmc.net/v2/versions/loader/26.3/0.20.1/profile/json`,
  downloaded once with curl. Fabric already supports 26.3, so it pairs with `26.3.json`.
- `quilt-26.3-0.30.2.json` – the unmodified Quilt launcher profile for game 26.3 with Quilt Loader 0.30.2 (newest
  stable), from `https://meta.quiltmc.org/v3/versions/loader/26.3/0.30.2/profile/json`, downloaded once with curl. Its libraries carry URLs only; the launcher takes the loader jar's sha512 from the
  single-version entry and the other jars' sha1 from the mavens' sidecars.

Old versions, downloaded with curl from the URLs Mojang's manifest names (each file's sha1 is the
one the manifest lists):

- `b1.7.3.json` (`44f69693…`), `a1.2.6.json` (`1c888e4d…`), `1.7.10.json` (`ed5d8789…`), `1.12.2.json`
  (`832d95b9…`) – unmodified version JSONs from `https://piston-meta.mojang.com/v1/packages/<sha1>/<id>.json`:
  the old format (`minecraftArguments`), natives classifiers, `jre-legacy`, the old `launcher.mojang.com` hosts.
- `pre-1.6.json` – the unmodified pre-1.6 asset index (`map_to_resources`), sha1 `3d8e5548…`.
- `version_manifest_full.json` – the whole unmodified `version_manifest_v2.json` of that day (103 releases, 762
  snapshots, 26 old_beta, 35 old_alpha).

Alpha with Ornithe, downloaded with curl:

- `a1.0.4.json` (`16c818f1…`) – unmodified, from Mojang's manifest as above: the oldest Alpha Mojang serves.
- `ornithe-a1.0.4-launcher-0.20.1.json` – the unmodified Ornithe (gen2) profile for Fabric loader 0.20.1 on Ornithe's
  `a1.0.4-launcher` (Ornithe's name for Mojang's a1.0.4 jar, sha1 `e5838277…`; `data/ornithe-games.tsv`), from
  `https://meta.ornithemc.net/v3/versions/gen2/fabric-loader/a1.0.4-launcher/0.20.1/profile/json`.

1.2.5 and 1.6.4, downloaded with curl (the pre-1.6 token test, `launch.rs`):

- `1.2.5.json` (`5158765c…`), `1.6.4.json` (`b71bae44…`) – unmodified, from Mojang's manifest as above.
- `ornithe-1.2.5-0.20.1.json` – the unmodified Ornithe (gen2) profile for Fabric loader 0.20.1 on 1.2.5, from
  `https://meta.ornithemc.net/v3/versions/gen2/fabric-loader/1.2.5/0.20.1/profile/json`.
- `ornithe-1.2.5-0.20.1-server.json` – the unmodified Ornithe server profile for the same, from
  `https://meta.ornithemc.net/v3/versions/gen2/fabric-loader/1.2.5/0.20.1/server/json` (`legacyserver.rs`).

Old-version mods, downloaded with curl or unpacked from a downloaded instance zip:

- `bta-8_0_1-mmc-pack.json`, `bta-8_0_1-net.minecraft.json`, `bta-8_0_1-org.lwjgl.json`,
  `bta-8_0_1-custom.jarmod.bta.json` – unmodified, `mmc-pack.json` and `patches/*.json` of Better than Adventure's
  `bta.v8.0.1.mmc.zip` (GitHub Releases of `Better-than-Adventure/bta-download-repo`); its 25 MB `jarmods/bta.jar`
  is never committed (the tests build a tiny jar mod).
- `1.8.9.json` – unmodified, from Mojang's manifest as above.
- `legacyfabric-1.8.9-0.20.1.json` – the unmodified Legacy Fabric profile, from
  `https://meta.legacyfabric.net/v2/versions/loader/1.8.9/0.20.1/profile/json`.
- `babric-b1.7.3-0.20.1.json` – the unmodified Babric profile, from
  `https://meta.babric.glass-launcher.net/v2/versions/loader/b1.7.3/0.20.1/profile/json`.
