//! The launcher's looping clip player without the UI (the recommended packs' clips play smoothly
//! in the launcher).
//!
//! WebM file → [`webm`] demux → AV1 decode ([`decode`], rav1d) → BGRA ([`yuv`]) → a bounded ring on a background
//! thread ([`player`]) → the frame the clock says is due ([`pacing`]). pgl-app turns each frame into a GPUI image.
//! No `unsafe` here: the decoder's own stays inside rav1d.

pub mod decode;
pub mod media;
pub mod pacing;
pub mod player;
pub mod webm;
pub mod yuv;

pub use player::{Frame, Player, PlayerOpts, Status, first_frame};
pub use webm::{ClipInfo, Source};
