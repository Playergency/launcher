//! QR codes as a plain module grid, for a UI to draw however it likes.

use crate::error::{Error, Result};

/// A square QR code without its quiet zone: `dark[y * width + x]` is true for a dark module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    pub width: usize,
    pub dark: Vec<bool>,
}

/// Encodes `text` (a verification URL, never a secret) at the default error correction level.
pub fn qr_matrix(text: &str) -> Result<QrMatrix> {
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|e| Error::BadData(format!("cannot encode a QR code: {e}")))?;
    Ok(QrMatrix {
        width: code.width(),
        dark: code
            .to_colors()
            .into_iter()
            .map(|c| c == qrcode::Color::Dark)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_has_finder_patterns() {
        let m = qr_matrix("https://www.microsoft.com/link").unwrap();
        let w = m.width;
        assert!(w % 2 == 1 && w >= 21, "width {w}");
        // 30 bytes at the default level (M) need version 3: 29 modules (the shell sizes for it).
        assert_eq!(w, 29);
        assert_eq!(m.dark.len(), w * w);
        let at = |x: usize, y: usize| m.dark[y * w + x];
        assert!(at(0, 0));
        assert!(at(w - 1, 0));
        assert!(at(0, w - 1));
        // The corner of the top-left finder's separator ring is always light.
        assert!(!at(7, 7));
    }

    #[test]
    fn too_long_text_is_bad_data() {
        let err = qr_matrix(&"x".repeat(8000)).unwrap_err();
        assert!(matches!(err, Error::BadData(_)), "{err}");
    }
}
