//! 8-bit 4:2:0 YUV to BGRA (GPUI's `RenderImage` byte order), in safe Rust with fixed-point integer maths.
//!
//! Each output row is converted on its own with plain slices, which the compiler vectorises well enough for our sizes
//! . Chroma is taken from the nearest sample (no interpolation): at 640x360 and up the
//! difference is not visible in a moving landscape, and it keeps the conversion at about a millisecond a frame.

/// Which YUV→RGB matrix the stream was encoded with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Bt601,
    Bt709,
    Bt2020,
}

/// One decoded 4:2:0 picture, borrowed from the decoder.
#[derive(Clone, Copy, Debug)]
pub struct Yuv420<'a> {
    pub width: u32,
    pub height: u32,
    pub y: &'a [u8],
    pub y_stride: usize,
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub uv_stride: usize,
    pub matrix: Matrix,
    /// Full range (0-255) rather than limited (16-235, chroma 16-240).
    pub full_range: bool,
}

/// Fixed-point factors (14 fractional bits).
struct Coeffs {
    y_mul: i32,
    y_off: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

const SHIFT: u32 = 14;

fn coeffs(matrix: Matrix, full_range: bool) -> Coeffs {
    let (kr, kb) = match matrix {
        Matrix::Bt601 => (0.299, 0.114),
        Matrix::Bt709 => (0.2126, 0.0722),
        Matrix::Bt2020 => (0.2627, 0.0593),
    };
    let kg = 1.0 - kr - kb;
    let (y_scale, c_scale, y_off) = if full_range {
        (1.0, 1.0, 0)
    } else {
        (255.0 / 219.0, 255.0 / 224.0, 16)
    };
    let one = f64::from(1u32 << SHIFT);
    let fix = |v: f64| (v * one).round() as i32;
    Coeffs {
        y_mul: fix(y_scale),
        y_off,
        rv: fix(2.0 * (1.0 - kr) * c_scale),
        gu: fix(2.0 * kb * (1.0 - kb) / kg * c_scale),
        gv: fix(2.0 * kr * (1.0 - kr) / kg * c_scale),
        bu: fix(2.0 * (1.0 - kb) * c_scale),
    }
}

/// The picture as BGRA, `width * height * 4` bytes, written into `out` (resized as needed).
pub fn to_bgra(p: &Yuv420, out: &mut Vec<u8>) -> Result<(), String> {
    let (w, h) = (p.width as usize, p.height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    if w == 0 || h == 0 {
        return Err("empty picture".into());
    }
    let fits = |plane: &[u8], stride: usize, row: usize, rows: usize| {
        stride >= row && plane.len() >= stride * (rows - 1) + row
    };
    if !fits(p.y, p.y_stride, w, h)
        || !fits(p.u, p.uv_stride, cw, ch)
        || !fits(p.v, p.uv_stride, cw, ch)
    {
        return Err(format!("planes too small for {w}x{h}"));
    }
    out.resize(w * h * 4, 0);
    let c = coeffs(p.matrix, p.full_range);
    let round = 1 << (SHIFT - 1);
    for (row, dst) in out.chunks_exact_mut(w * 4).enumerate() {
        let y_row = &p.y[row * p.y_stride..][..w];
        let crow = row / 2;
        let u_row = &p.u[crow * p.uv_stride..][..cw];
        let v_row = &p.v[crow * p.uv_stride..][..cw];
        for (x, (px, &y)) in dst.as_chunks_mut::<4>().0.iter_mut().zip(y_row).enumerate() {
            let yy = (i32::from(y) - c.y_off) * c.y_mul + round;
            let u = i32::from(u_row[x / 2]) - 128;
            let v = i32::from(v_row[x / 2]) - 128;
            let r = (yy + c.rv * v) >> SHIFT;
            let g = (yy - c.gu * u - c.gv * v) >> SHIFT;
            let b = (yy + c.bu * u) >> SHIFT;
            px[0] = b.clamp(0, 255) as u8;
            px[1] = g.clamp(0, 255) as u8;
            px[2] = r.clamp(0, 255) as u8;
            px[3] = 255;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(y: u8, u: u8, v: u8, matrix: Matrix, full: bool) -> [u8; 4] {
        let p = Yuv420 {
            width: 1,
            height: 1,
            y: &[y],
            y_stride: 1,
            u: &[u],
            v: &[v],
            uv_stride: 1,
            matrix,
            full_range: full,
        };
        let mut out = Vec::new();
        to_bgra(&p, &mut out).unwrap();
        [out[0], out[1], out[2], out[3]]
    }

    #[test]
    fn black_white_and_grey_in_both_ranges() {
        for m in [Matrix::Bt601, Matrix::Bt709, Matrix::Bt2020] {
            assert_eq!(one(16, 128, 128, m, false), [0, 0, 0, 255]);
            assert_eq!(one(235, 128, 128, m, false), [255, 255, 255, 255]);
            assert_eq!(one(0, 128, 128, m, true), [0, 0, 0, 255]);
            assert_eq!(one(255, 128, 128, m, true), [255, 255, 255, 255]);
            assert_eq!(one(128, 128, 128, m, true), [128, 128, 128, 255]);
        }
    }

    /// Limited-range primaries as ffmpeg's swscale writes them (BT.601: red is Y 81, U 90, V 240).
    #[test]
    fn primaries_come_back_within_two_steps() {
        let close = |got: [u8; 4], want: [u8; 3]| {
            (0..3).all(|i| (i32::from(got[i]) - i32::from(want[i])).abs() <= 2)
        };
        // BGRA order.
        assert!(close(one(81, 90, 240, Matrix::Bt601, false), [0, 0, 255]));
        assert!(close(one(145, 54, 34, Matrix::Bt601, false), [0, 255, 0]));
        assert!(close(one(41, 240, 110, Matrix::Bt601, false), [255, 0, 0]));
        // BT.709 red: Y 63, U 102, V 240.
        assert!(close(one(63, 102, 240, Matrix::Bt709, false), [0, 0, 255]));
    }

    #[test]
    fn odd_sizes_and_padded_strides_use_the_right_samples() {
        // 3x3 with a stride of 8: chroma 2x2; only the bottom-right chroma sample is red.
        let y = [81u8; 8 * 3];
        let mut u = [128u8; 4 * 2];
        let mut v = [128u8; 4 * 2];
        u[4 + 1] = 90;
        v[4 + 1] = 240;
        let p = Yuv420 {
            width: 3,
            height: 3,
            y: &y,
            y_stride: 8,
            u: &u,
            v: &v,
            uv_stride: 4,
            matrix: Matrix::Bt601,
            full_range: false,
        };
        let mut out = Vec::new();
        to_bgra(&p, &mut out).unwrap();
        assert_eq!(out.len(), 3 * 3 * 4);
        let px = |x: usize, y: usize| &out[(y * 3 + x) * 4..][..4];
        assert!(px(2, 2)[2] > 240 && px(2, 2)[1] < 10, "{:?}", px(2, 2));
        assert_eq!(px(0, 0)[0], px(0, 0)[2], "grey where chroma is neutral");
    }

    #[test]
    fn short_planes_are_an_error_not_a_panic() {
        let p = Yuv420 {
            width: 4,
            height: 4,
            y: &[0; 15],
            y_stride: 4,
            u: &[0; 4],
            v: &[0; 4],
            uv_stride: 2,
            matrix: Matrix::Bt709,
            full_range: false,
        };
        assert!(to_bgra(&p, &mut Vec::new()).is_err());
    }
}
