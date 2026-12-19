//! The clip's container: a WebM (Matroska) file with one AV1 video track, read packet by packet.
//!
//! A loop starts over by opening the file again ([`Source::open`]): the header is a few hundred bytes, and a fresh
//! reader needs neither Cues nor `seek` (matroska-demuxer's seek searches clusters linearly without Cues).

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::PathBuf;
use std::sync::Arc;

use matroska_demuxer::{Frame, MatroskaFile, TrackType};

/// What the clip's header says about its video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipInfo {
    pub width: u32,
    pub height: u32,
    /// One frame's duration in nanoseconds (Matroska's `DefaultDuration`; ffmpeg writes 16_666_666 at 60 fps).
    pub frame_ns: u64,
}

/// Where a clip's bytes come from; opened again for every loop.
#[derive(Clone, Debug)]
pub enum Source {
    File(PathBuf),
    /// Bytes in memory (tests; a clip small enough to keep).
    Bytes(Arc<[u8]>),
}

trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// An open clip: its video track's packets (AV1 temporal units) in decode order.
pub struct Demux {
    file: MatroskaFile<Box<dyn ReadSeek>>,
    track: u64,
    info: ClipInfo,
    frame: Frame,
}

impl Source {
    /// Opens the clip and finds its AV1 track.
    pub fn open(&self) -> Result<Demux, String> {
        let reader: Box<dyn ReadSeek> = match self {
            Source::File(path) => Box::new(BufReader::with_capacity(
                1 << 16,
                File::open(path).map_err(|e| format!("{}: {e}", path.display()))?,
            )),
            Source::Bytes(bytes) => Box::new(Cursor::new(Bytes(bytes.clone()))),
        };
        let file = MatroskaFile::open(reader).map_err(|e| format!("not a WebM file: {e}"))?;
        let track = (file.tracks().iter())
            .find(|t| t.track_type() == TrackType::Video)
            .ok_or("the file has no video track")?;
        if track.codec_id() != "V_AV1" {
            return Err(format!("the video is {}, not AV1", track.codec_id()));
        }
        let video = track.video().ok_or("the video track has no size")?;
        let (width, height) = (video.pixel_width().get(), video.pixel_height().get());
        // Without a default duration the frame rate is unknown: the clips are constant-rate (pack-clips writes it).
        let frame_ns = (track.default_duration())
            .map(|d| d.get())
            .ok_or("the video track has no frame duration")?;
        // 1 fps to 240 fps; anything else is not a clip of ours.
        if !(4_166_666..=1_000_000_000).contains(&frame_ns) {
            return Err(format!("frame duration {frame_ns} ns is out of range"));
        }
        let info = ClipInfo {
            width: u32::try_from(width).map_err(|_| "width out of range")?,
            height: u32::try_from(height).map_err(|_| "height out of range")?,
            frame_ns,
        };
        Ok(Demux {
            track: track.track_number().get(),
            file,
            info,
            frame: Frame::default(),
        })
    }
}

/// `Arc<[u8]>` as `AsRef<[u8]>` for a `Cursor`.
struct Bytes(Arc<[u8]>);

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Demux {
    pub fn info(&self) -> ClipInfo {
        self.info
    }

    /// The next packet of the video track; `None` at the end of the file.
    pub fn next_packet(&mut self) -> Result<Option<Vec<u8>>, String> {
        loop {
            match self.file.next_frame(&mut self.frame) {
                Ok(false) => return Ok(None),
                Ok(true) if self.frame.track == self.track => {
                    return Ok(Some(std::mem::take(&mut self.frame.data)));
                }
                Ok(true) => continue,
                Err(e) => return Err(format!("damaged WebM: {e}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const INDEX12: &[u8] = include_bytes!("../tests/fixtures/index12.webm");

    #[test]
    fn the_fixture_has_one_av1_track_of_twelve_packets_at_60_fps() {
        let mut d = Source::Bytes(INDEX12.into()).open().unwrap();
        assert_eq!(
            d.info(),
            ClipInfo {
                width: 64,
                height: 64,
                frame_ns: 16_666_666
            }
        );
        let mut n = 0;
        while let Some(p) = d.next_packet().unwrap() {
            assert!(!p.is_empty());
            n += 1;
        }
        assert_eq!(n, 12);
        assert_eq!(d.next_packet().unwrap(), None, "the end stays the end");
    }

    #[test]
    fn a_file_that_is_not_webm_says_so() {
        let e = Source::Bytes(b"\x89PNG not a clip".as_slice().into())
            .open()
            .err()
            .unwrap();
        assert!(e.starts_with("not a WebM file"), "{e}");
        let missing = Source::File("/nonexistent/clip.webm".into()).open();
        assert!(missing.is_err());
    }
}
