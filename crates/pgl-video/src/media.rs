//! A clip file in the launcher's cache, checked against the size and sha256 `media.toml` gives before use.

use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

/// The file at `path` read into memory when it is exactly `bytes` long with sha256 `sha256` (hex), so the bytes used
/// are the bytes checked (a clip is played from memory, never read again from disk). A missing file or a mismatch is
/// `Ok(None)`; a file that cannot be read is an error. At most 64 MiB (our largest clip is about 50 MB).
pub fn read_verified(path: &Path, sha256: &str, bytes: u64) -> std::io::Result<Option<Vec<u8>>> {
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if file.metadata()?.len() != bytes || bytes > 64 << 20 {
        return Ok(None);
    }
    let mut data = Vec::with_capacity(bytes as usize);
    file.read_to_end(&mut data)?;
    let ok = data.len() as u64 == bytes
        && hex::encode(Sha256::digest(&data)).eq_ignore_ascii_case(sha256);
    Ok(ok.then_some(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_hash_must_both_match() {
        let dir = std::env::temp_dir().join(format!("pgl-video-media-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("clip.webm");
        std::fs::write(&f, b"abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(
            read_verified(&f, abc, 3).unwrap().as_deref(),
            Some(&b"abc"[..])
        );
        assert!(read_verified(&f, &abc.to_uppercase(), 3).unwrap().is_some());
        assert!(read_verified(&f, abc, 4).unwrap().is_none(), "size");
        assert!(
            read_verified(&f, &abc.replace('b', "c"), 3)
                .unwrap()
                .is_none(),
            "hash"
        );
        assert!(
            read_verified(&dir.join("missing"), abc, 3)
                .unwrap()
                .is_none()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
