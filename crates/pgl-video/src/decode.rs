//! The AV1 decoder behind a small trait: rav1d (pure Rust) in the product, a fake in the player's tests.

use re_rav1d::dav1d::{self, PixelLayout, PlanarImageComponent, pixel};

use crate::yuv::{Matrix, Yuv420};

/// A decoded picture the player converts to BGRA.
pub trait Picture: Send {
    /// The picture as 8-bit 4:2:0 planes; an error for any other format (the clip then shows its poster).
    fn with_yuv(&self, f: &mut dyn FnMut(&Yuv420) -> Result<(), String>) -> Result<(), String>;
}

/// Turns a clip's packets (AV1 temporal units, in decode order) into pictures in display order.
pub trait Decoder: Send {
    /// Feeds one packet; pictures it completed are appended to `out`.
    fn decode(&mut self, packet: Vec<u8>, out: &mut Vec<Box<dyn Picture>>) -> Result<(), String>;
    /// At the end of the file: the pictures still held back, then ready for the next loop's first keyframe.
    fn drain(&mut self, out: &mut Vec<Box<dyn Picture>>) -> Result<(), String>;
}

/// rav1d through its dav1d-compatible safe API (`re_rav1d::dav1d`).
pub struct Rav1d {
    dec: dav1d::Decoder,
}

impl Rav1d {
    /// `threads`: rav1d's worker threads (1 for a card's 640x360 loop, 2-4 for the large 1600x900 one).
    pub fn new(threads: u32) -> Result<Self, String> {
        let mut s = dav1d::Settings::new();
        s.set_n_threads(threads.max(1));
        // Lowest latency: a picture comes out as soon as it is decoded (no frame-parallel look-ahead), which keeps the
        // loop seam and the memory bounded; the ring ahead of the screen absorbs the decode time.
        s.set_max_frame_delay(1);
        // No film grain in our clips; skip the pass if a stream ever has it signalled.
        s.set_apply_grain(false);
        // Our largest clip is 1600x900: a stream that claims more is not ours (and would allocate a lot).
        s.set_frame_size_limit(3840 * 2160);
        let dec = dav1d::Decoder::with_settings(&s).map_err(|e| format!("AV1 decoder: {e}"))?;
        Ok(Self { dec })
    }

    fn pending(&mut self, out: &mut Vec<Box<dyn Picture>>) -> Result<(), String> {
        loop {
            match self.dec.get_picture() {
                Ok(p) => out.push(Box::new(Rav1dPicture(p))),
                Err(e) if e.is_again() => return Ok(()),
                Err(e) => return Err(format!("AV1 decode: {e}")),
            }
        }
    }
}

impl Decoder for Rav1d {
    fn decode(&mut self, packet: Vec<u8>, out: &mut Vec<Box<dyn Picture>>) -> Result<(), String> {
        match self.dec.send_data(packet, None, None, None) {
            Ok(()) => {}
            Err(e) if e.is_again() => loop {
                // The decoder is full: take its pictures, then hand it the rest of the packet.
                self.pending(out)?;
                match self.dec.send_pending_data() {
                    Ok(()) => break,
                    Err(e) if e.is_again() => continue,
                    Err(e) => return Err(format!("AV1 decode: {e}")),
                }
            },
            Err(e) => return Err(format!("AV1 decode: {e}")),
        }
        self.pending(out)
    }

    fn drain(&mut self, out: &mut Vec<Box<dyn Picture>>) -> Result<(), String> {
        self.pending(out)?;
        // Nothing is held back any more; flush resets the reference state so the next loop starts cleanly at its
        // keyframe (with `max_frame_delay` 1 there is nothing in flight to lose).
        self.dec.flush();
        Ok(())
    }
}

struct Rav1dPicture(dav1d::Picture);

impl Picture for Rav1dPicture {
    fn with_yuv(&self, f: &mut dyn FnMut(&Yuv420) -> Result<(), String>) -> Result<(), String> {
        let p = &self.0;
        if p.pixel_layout() != PixelLayout::I420 || p.bit_depth() != 8 {
            return Err(format!(
                "{:?} {}-bit video is not supported (8-bit 4:2:0 only)",
                p.pixel_layout(),
                p.bit_depth()
            ));
        }
        let (y, u, v) = (
            p.plane(PlanarImageComponent::Y),
            p.plane(PlanarImageComponent::U),
            p.plane(PlanarImageComponent::V),
        );
        f(&Yuv420 {
            width: p.width(),
            height: p.height(),
            y: &y,
            y_stride: p.stride(PlanarImageComponent::Y) as usize,
            u: &u,
            v: &v,
            uv_stride: p.stride(PlanarImageComponent::U) as usize,
            matrix: matrix_of(p.matrix_coefficients()),
            full_range: p.color_range() == pixel::YUVRange::Full,
        })
    }
}

/// The stream's matrix. Untagged (unspecified) means BT.601: our clips are made by ffmpeg's `format=yuv420p` from RGB
/// frames, which uses swscale's default BT.601 matrix and writes no tag (scripts/pack-clips).
fn matrix_of(m: pixel::MatrixCoefficients) -> Matrix {
    use pixel::MatrixCoefficients as M;
    match m {
        M::BT709 => Matrix::Bt709,
        M::BT2020NonConstantLuminance | M::BT2020ConstantLuminance => Matrix::Bt2020,
        _ => Matrix::Bt601,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::webm::Source;

    pub const INDEX12: &[u8] = include_bytes!("../tests/fixtures/index12.webm");

    /// The mean luma of a picture's top-left 8x8 block: the fixture's frame k has luma 16 + 16k.
    pub fn luma(p: &dyn Picture) -> u8 {
        let mut mean = 0;
        p.with_yuv(&mut |y| {
            let sum: u32 = (0..8)
                .flat_map(|r| y.y[r * y.y_stride..][..8].iter())
                .map(|&v| u32::from(v))
                .sum();
            mean = (sum / 64) as u8;
            Ok(())
        })
        .unwrap();
        mean
    }

    pub fn index_of(p: &dyn Picture) -> usize {
        ((i32::from(luma(p)) - 16 + 8) / 16) as usize
    }

    #[test]
    fn rav1d_decodes_the_fixture_in_order_and_again_after_a_drain() {
        let mut dec = Rav1d::new(1).unwrap();
        for pass in 0..2 {
            let mut d = Source::Bytes(INDEX12.into()).open().unwrap();
            let mut pics = Vec::new();
            while let Some(p) = d.next_packet().unwrap() {
                dec.decode(p, &mut pics).unwrap();
            }
            dec.drain(&mut pics).unwrap();
            let order: Vec<usize> = pics.iter().map(|p| index_of(p.as_ref())).collect();
            assert_eq!(order, (0..12).collect::<Vec<_>>(), "pass {pass}");
            let mut size = (0, 0);
            pics[0]
                .with_yuv(&mut |y| {
                    size = (y.width, y.height);
                    assert_eq!(y.matrix, Matrix::Bt601, "untagged is BT.601");
                    assert!(!y.full_range);
                    Ok(())
                })
                .unwrap();
            assert_eq!(size, (64, 64));
        }
    }

    #[test]
    fn garbage_packets_are_an_error_not_a_panic() {
        let mut dec = Rav1d::new(1).unwrap();
        let mut pics = Vec::new();
        let r = dec
            .decode(vec![0xff; 300], &mut pics)
            .and_then(|()| dec.drain(&mut pics));
        assert!(r.is_err() || pics.is_empty(), "no picture from garbage");
    }
}
