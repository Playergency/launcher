//! A channel's manifest: one signed JSON document per channel, fetched with one GET.
//!
//! The file served is an envelope, `{"manifest": "<the manifest's JSON text>", "minisig": "<a minisign
//! signature of exactly that text>"}`, so the text and its signature always arrive together (the update host
//! registry replaces a file by delete and upload; two files could be read half old, half new). The manifest
//! names its channel, so a test manifest replayed on the stable channel is refused.

use serde::{Deserialize, Serialize};

use crate::Version;

/// The manifest format this launcher reads.
pub const FORMAT: u32 = 1;
/// The largest artifact a manifest may name (the launcher is about 60 MB).
pub const MAX_SIZE: u64 = 512 * 1024 * 1024;
/// The largest envelope read.
pub const MAX_ENVELOPE: usize = 256 * 1024;
/// The most data files a manifest may name, and their largest total size.
pub const MAX_MEDIA: usize = 64;
pub const MAX_MEDIA_BYTES: u64 = 512 * 1024 * 1024;

/// What the release script writes and signs. Unknown fields are ignored (never refused), so a later format can add
/// one (`expires`) without stranding the launchers already installed; the text is signed either way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub channel: String,
    pub version: String,
    /// The oldest version that may install this one directly.
    pub min_from: String,
    /// `linux-x86_64`, `windows-x86_64`: [`crate::TARGET`].
    pub target: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub changelog: Changelog,
    /// When it was published (RFC 3339; shown in no UI, for people reading the file).
    #[serde(default)]
    pub published: String,
    /// The data files shipped beside the program (the packs' clips): content-named, so the
    /// updater fetches only the ones not there yet. Launchers before it ignore the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<MediaEntry>,
}

/// One data file in the manifest, as the release script writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaEntry {
    pub file: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// A checked data file of an offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFile {
    /// A plain file name (never a path): [`safe_media_name`].
    pub file: String,
    pub url: String,
    pub sha256: [u8; 32],
    pub size: u64,
}

/// A data file's name: letters, digits, `.`, `_`, `-`, not starting with a dot, at most 128 bytes – never a path.
pub fn safe_media_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changelog {
    pub pl: String,
    pub en: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub manifest: String,
    pub minisig: String,
}

/// A newer version this launcher may install: a manifest that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub channel: String,
    pub version: Version,
    pub url: String,
    pub sha256: [u8; 32],
    pub size: u64,
    pub changelog: Changelog,
    /// The data files beside the program the new version comes with (checked: names, origin, sizes).
    pub media: Vec<MediaFile>,
}

/// What a check of a channel found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    UpToDate,
    Available(Offer),
    /// The newest version rolled back on this machine before; not offered again until a newer one appears.
    KnownBad(Version),
    /// This version is too old to install the new one directly (`min_from`): a manual install is needed.
    TooOld {
        latest: Version,
        min_from: Version,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("the update file is not a signed manifest: {0}")]
    Malformed(String),
    #[error("the manifest's signature does not match the launcher's key")]
    Signature,
    #[error("the manifest is for channel {found:?}, not {expected:?}")]
    WrongChannel { expected: String, found: String },
    #[error("the manifest is for {found:?}, not {expected:?}")]
    WrongTarget { expected: String, found: String },
    #[error("the manifest names {0} bytes, more than allowed")]
    TooLarge(u64),
    #[error("the manifest's download address is not allowed: {0}")]
    BadUrl(String),
}

/// The public key's minisign text: its base64 line alone or the whole `.pub` file.
#[derive(Clone)]
pub struct PublicKey(minisign_verify::PublicKey);

impl PublicKey {
    pub fn parse(text: &str) -> Result<PublicKey, ManifestError> {
        let line = text
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty() && !l.starts_with("untrusted comment:"))
            .unwrap_or("");
        minisign_verify::PublicKey::from_base64(line)
            .map(PublicKey)
            .map_err(|_| ManifestError::Malformed("the public key cannot be read".into()))
    }
}

impl std::fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PublicKey(..)")
    }
}

/// What a manifest is checked against.
#[derive(Debug, Clone)]
pub struct Expect<'a> {
    pub key: &'a PublicKey,
    pub channel: &'a str,
    pub target: &'a str,
    pub current: &'a Version,
    /// Versions that rolled back on this machine.
    pub bad: &'a [String],
    /// The download must be on this origin (`https://host[:port]`), the manifest's own.
    pub origin: &'a str,
}

/// A channel's manifest that passed the signature, format, channel and target checks, whatever version it names:
/// what [`check`] decides an offer from, and what a running version reads its own install's files from
/// ([`crate::complete`]): the channel may already name a newer (or, after a channel switch, an older) version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed {
    pub manifest: Manifest,
    pub version: Version,
    /// The data files it names, each checked like the binary (names, origin, sizes).
    pub media: Vec<MediaFile>,
}

/// Reads a channel's envelope: the signature first, then the manifest it carries (format, channel, target, version
/// text, data files). No version order is applied here.
pub fn read(
    envelope: &[u8],
    key: &PublicKey,
    channel: &str,
    target: &str,
    origin: &str,
) -> Result<Signed, ManifestError> {
    let malformed = |what: &str| ManifestError::Malformed(what.to_string());
    if envelope.len() > MAX_ENVELOPE {
        return Err(malformed("too large"));
    }
    let env: Envelope = serde_json::from_slice(envelope).map_err(|_| malformed("not JSON"))?;
    let sig = minisign_verify::Signature::decode(&env.minisig)
        .map_err(|_| malformed("the signature cannot be read"))?;
    // Legacy (non-prehashed) signatures are allowed too: both are ed25519 by the same key.
    key.0
        .verify(env.manifest.as_bytes(), &sig, true)
        .map_err(|_| ManifestError::Signature)?;
    let m: Manifest =
        serde_json::from_str(&env.manifest).map_err(|e| malformed(&format!("manifest: {e}")))?;
    if m.format != FORMAT {
        return Err(malformed("unknown format"));
    }
    if m.channel != channel {
        return Err(ManifestError::WrongChannel {
            expected: channel.into(),
            found: m.channel,
        });
    }
    if m.target != target {
        return Err(ManifestError::WrongTarget {
            expected: target.into(),
            found: m.target,
        });
    }
    let version: Version = m.version.parse().map_err(|_| malformed("version"))?;
    let media = check_media(&m.media, origin)?;
    Ok(Signed {
        manifest: m,
        version,
        media,
    })
}

/// Checks the envelope's signature first, and only then reads the manifest it carries.
pub fn check(envelope: &[u8], expect: &Expect<'_>) -> Result<Found, ManifestError> {
    let malformed = |what: &str| ManifestError::Malformed(what.to_string());
    let Signed {
        manifest: m,
        version,
        media,
    } = read(
        envelope,
        expect.key,
        expect.channel,
        expect.target,
        expect.origin,
    )?;
    let min_from: Version = m.min_from.parse().map_err(|_| malformed("min_from"))?;
    // Anti-rollback: only a version above the running one is ever offered.
    if version <= *expect.current {
        return Ok(Found::UpToDate);
    }
    if expect.bad.iter().any(|b| b == &version.to_string()) {
        return Ok(Found::KnownBad(version));
    }
    if *expect.current < min_from {
        return Ok(Found::TooOld {
            latest: version,
            min_from,
        });
    }
    if m.size == 0 || m.size > MAX_SIZE {
        return Err(ManifestError::TooLarge(m.size));
    }
    let sha = hex::decode(&m.sha256)
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .ok_or_else(|| malformed("sha256"))?;
    if !same_origin(&m.url, expect.origin) {
        return Err(ManifestError::BadUrl(m.url));
    }
    Ok(Found::Available(Offer {
        channel: m.channel,
        version,
        url: m.url,
        sha256: sha,
        size: m.size,
        changelog: m.changelog,
        media,
    }))
}

/// The manifest's data files, each checked as strictly as the binary (a bad entry refuses the whole manifest: it
/// is signed, so it is a release's mistake, never something to half-install).
fn check_media(entries: &[MediaEntry], origin: &str) -> Result<Vec<MediaFile>, ManifestError> {
    let malformed = |what: String| ManifestError::Malformed(what);
    if entries.len() > MAX_MEDIA {
        return Err(malformed(format!("{} media files", entries.len())));
    }
    let mut total = 0u64;
    let mut out: Vec<MediaFile> = Vec::with_capacity(entries.len());
    for e in entries {
        if !safe_media_name(&e.file) || out.iter().any(|o| o.file == e.file) {
            return Err(malformed(format!("media file name {:?}", e.file)));
        }
        if e.size == 0 {
            return Err(malformed(format!("media file {} is empty", e.file)));
        }
        total = total.saturating_add(e.size);
        if total > MAX_MEDIA_BYTES {
            return Err(ManifestError::TooLarge(total));
        }
        let sha256 = hex::decode(&e.sha256)
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b).ok())
            .ok_or_else(|| malformed(format!("media file {} sha256", e.file)))?;
        if !same_origin(&e.url, origin) {
            return Err(ManifestError::BadUrl(e.url.clone()));
        }
        out.push(MediaFile {
            file: e.file.clone(),
            url: e.url.clone(),
            sha256,
            size: e.size,
        });
    }
    Ok(out)
}

/// `https://host[:port]` of a URL, lower case; `None` for anything else (or plain http, unless the origin
/// itself is http: the tests' local server).
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(format!("{scheme}://{}", authority.to_ascii_lowercase()))
}

/// Whether `url` is on `origin` (scheme, host and port all equal).
pub fn same_origin(url: &str, origin: &str) -> bool {
    origin_of(url).is_some_and(|o| o == origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        assert_eq!(
            origin_of("https://Relay.example/api/x?y").as_deref(),
            Some("https://relay.example")
        );
        assert_eq!(
            origin_of("http://127.0.0.1:8080/a").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(origin_of("https://user@evil/a"), None);
        assert_eq!(origin_of("file:///etc/passwd"), None);
        assert!(same_origin("https://a.example/x", "https://a.example"));
        assert!(!same_origin(
            "https://a.example.evil/x",
            "https://a.example"
        ));
        assert!(!same_origin("http://a.example/x", "https://a.example"));
        assert!(!same_origin("https://a.example:444/x", "https://a.example"));
    }

    fn entry(file: &str, url: &str) -> MediaEntry {
        MediaEntry {
            file: file.into(),
            url: url.into(),
            sha256: "ab".repeat(32),
            size: 10,
        }
    }

    #[test]
    fn media_entries_are_checked_like_the_binary() {
        let o = "https://relay.example";
        let ok = check_media(
            &[entry(
                "shadery-tile-31769ac82e9b.webm",
                "https://relay.example/p/1/t",
            )],
            o,
        )
        .unwrap();
        assert_eq!(ok[0].sha256, [0xab; 32]);
        assert!(
            check_media(&[], o).unwrap().is_empty(),
            "an old manifest: none"
        );
        for bad in ["../evil", "a/b", "a\\b", ".hidden", "", "c:x"] {
            assert!(
                check_media(&[entry(bad, "https://relay.example/x")], o).is_err(),
                "{bad:?}"
            );
        }
        assert_eq!(
            check_media(&[entry("a.webm", "https://evil.example/a")], o),
            Err(ManifestError::BadUrl("https://evil.example/a".into()))
        );
        let twice = [
            entry("a.webm", "https://relay.example/a"),
            entry("a.webm", "https://relay.example/b"),
        ];
        assert!(check_media(&twice, o).is_err(), "one name once");
        let mut short_sha = entry("a.webm", "https://relay.example/a");
        short_sha.sha256 = "ab".into();
        assert!(check_media(&[short_sha], o).is_err());
        let mut huge = entry("a.webm", "https://relay.example/a");
        huge.size = MAX_MEDIA_BYTES + 1;
        assert!(matches!(
            check_media(&[huge], o),
            Err(ManifestError::TooLarge(_))
        ));
    }

    #[test]
    fn a_manifest_without_media_still_reads_and_old_readers_ignore_it() {
        let text = r#"{"format":1,"channel":"test","version":"1.0.0","min_from":"0.0.0","target":"linux-x86_64",
            "url":"https://g/x","sha256":"00","size":1,"changelog":{"pl":"","en":""}}"#;
        let m: Manifest = serde_json::from_str(text).unwrap();
        assert!(m.media.is_empty());
        assert!(!serde_json::to_string(&m).unwrap().contains("media"));
    }
}
