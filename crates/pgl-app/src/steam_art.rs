//! The five Steam library images of the launcher's own shortcut, built into the binary.
//!
//! They are composed by `scripts/make-steam-art.sh` from the brand files in `assets/brand/`
//! (see `assets/steam/README.md` for what each shows and where the sizes come from) and
//! committed, so a build needs neither ImageMagick nor the script.

use pgl_core::steam::shortcut::Artwork;

/// The production launcher's pictures.
pub const PRODUCTION: Artwork = Artwork {
    portrait: include_bytes!("../assets/steam/portrait.png"),
    wide: include_bytes!("../assets/steam/wide.png"),
    hero: include_bytes!("../assets/steam/hero.png"),
    logo: include_bytes!("../assets/steam/logo.png"),
    icon: include_bytes!("../assets/steam/icon.png"),
};

/// The test build's: the same pictures with the Playergency mark in the test violet (`scripts/make-test-art.sh`).
pub const TEST: Artwork = Artwork {
    portrait: include_bytes!("../assets/steam-test/portrait.png"),
    wide: include_bytes!("../assets/steam-test/wide.png"),
    hero: include_bytes!("../assets/steam-test/hero.png"),
    logo: include_bytes!("../assets/steam-test/logo.png"),
    icon: include_bytes!("../assets/steam-test/icon.png"),
};

/// What `pgl_core::steam::shortcut::apply` writes into each Steam account's `config/grid/`: this build's identity's.
pub const ARTWORK: Artwork = if crate::IDENTITY.is_test() {
    TEST
} else {
    PRODUCTION
};

/// The eight bytes every PNG starts with.
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The 13 data bytes of the IHDR chunk, which the format puts first: after the signature come
/// the chunk's length (4 bytes) and its name, so the data is bytes 16..29.
fn ihdr(bytes: &[u8]) -> Option<&[u8]> {
    if !bytes.starts_with(PNG_SIGNATURE) || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    bytes.get(16..29)
}

/// Width and height of a PNG, read from its IHDR chunk (big-endian, bytes 16..24); `None` when
/// the bytes are not a PNG.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let ihdr = ihdr(bytes)?;
    let be = |at: usize| Some(u32::from_be_bytes(ihdr.get(at..at + 4)?.try_into().ok()?));
    Some((be(0)?, be(4)?))
}

/// The IHDR colour type of a PNG (2 is RGB, 3 palette, 6 RGB with alpha).
pub fn png_colour_type(bytes: &[u8]) -> Option<u8> {
    ihdr(bytes)?.get(9).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RGB: u8 = 2;
    const RGBA: u8 = 6;

    /// The signature and an IHDR chunk, as every PNG starts.
    fn png_head(width: u32, height: u32, colour_type: u8) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        b.extend_from_slice(&13u32.to_be_bytes());
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&[8, colour_type, 0, 0, 0]);
        b
    }

    #[test]
    fn png_size_reads_the_header() {
        let head = png_head(3840, 1240, RGB);
        assert_eq!(png_size(&head), Some((3840, 1240)));
        assert_eq!(png_colour_type(&head), Some(RGB));
        assert_eq!(png_colour_type(&png_head(1, 1, RGBA)), Some(RGBA));
    }

    #[test]
    fn png_size_refuses_what_is_not_a_png() {
        let head = png_head(600, 900, RGB);
        assert_eq!(png_size(&[]), None);
        assert_eq!(png_size(head.get(..23).unwrap_or_default()), None);
        assert_eq!(png_colour_type(head.get(..25).unwrap_or_default()), None);
        let mut jpeg = head.clone();
        jpeg[0] = 0xff;
        assert_eq!(png_size(&jpeg), None);
        let mut other_chunk = head;
        other_chunk[12..16].copy_from_slice(b"IDAT");
        assert_eq!(png_size(&other_chunk), None);
    }

    /// The sizes Steam's library expects (`assets/steam/README.md`).
    #[test]
    fn artwork_has_steam_sizes() {
        for art in [PRODUCTION, TEST] {
            assert_eq!(png_size(art.portrait), Some((600, 900)));
            assert_eq!(png_size(art.wide), Some((920, 430)));
            assert_eq!(png_size(art.logo), Some((1280, 720)));
            assert_eq!(png_size(art.icon), Some((256, 256)));
        }
        // The two differ where the mark is; the hero shows no mark.
        assert_ne!(PRODUCTION.icon, TEST.icon);
        assert_ne!(PRODUCTION.portrait, TEST.portrait);
        assert_eq!(png_size(ARTWORK.portrait), Some((600, 900)));
        assert_eq!(png_size(ARTWORK.wide), Some((920, 430)));
        assert_eq!(png_size(ARTWORK.hero), Some((3840, 1240)));
        assert_eq!(png_size(ARTWORK.logo), Some((1280, 720)));
        assert_eq!(png_size(ARTWORK.icon), Some((256, 256)));
    }

    /// The logo is drawn over the hero and the icon over Steam's own lists, so both must be
    /// see-through; the three pictures fill their frame and carry no alpha.
    #[test]
    fn logo_and_icon_are_transparent_and_the_pictures_are_not() {
        assert_eq!(png_colour_type(ARTWORK.logo), Some(RGBA));
        assert_eq!(png_colour_type(ARTWORK.icon), Some(RGBA));
        for picture in [ARTWORK.portrait, ARTWORK.wide, ARTWORK.hero] {
            assert_eq!(png_colour_type(picture), Some(RGB));
        }
    }
}
