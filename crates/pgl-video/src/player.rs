//! A looping clip: a decoder thread fills a small ring of BGRA frames ahead of the screen; the UI takes the frame the
//! clock says is due.
//!
//! Memory is bounded by the ring (`PlayerOpts::ring` frames) plus the frame being converted and the decoder's own
//! references. When the UI stops taking frames (paused, hidden, window inactive) the ring fills and the thread blocks
//! on it: no CPU at all until frames are taken again. Dropping the player stops and joins the thread.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::decode::{Decoder, Picture, Rav1d};
use crate::pacing::Pacer;
use crate::webm::{ClipInfo, Source};
use crate::yuv;

/// One frame ready for the screen.
#[derive(Debug)]
pub struct Frame {
    /// The frame's number since playback started, counting on across loops.
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, BGRA.
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// No frame shown yet.
    Starting,
    Playing,
    /// The clip cannot be played (the poster stays); the reason for the log.
    Failed(String),
}

#[derive(Clone, Copy, Debug)]
pub struct PlayerOpts {
    /// The decoder's worker threads.
    pub threads: u32,
    /// Show every `step`th frame (1: all; 2: 30 fps from a 60 fps clip, half the conversion and upload work).
    pub step: u64,
    /// Frames decoded ahead of the screen (at least 2).
    pub ring: usize,
}

impl PlayerOpts {
    /// A card's small loop.
    pub const TILE: Self = Self {
        threads: 1,
        step: 1,
        ring: 3,
    };
    /// The large loop. One thread: with `max_frame_delay` 1 and single-tile streams more threads measured no gain;
    /// frame threading is the step for the hero when it gets a place.
    pub const HERO: Self = Self {
        threads: 1,
        step: 1,
        ring: 3,
    };
}

#[derive(Default)]
struct State {
    frames: VecDeque<Frame>,
    cap: usize,
    stop: bool,
    failed: Option<String>,
    info: Option<ClipInfo>,
    /// Pictures the decoder produced (tests: the thread really parks).
    decoded: u64,
    /// Whole passes through the file.
    loops: u64,
}

struct Shared {
    state: Mutex<State>,
    cond: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for room and adds the frame; `false` once the player is dropped.
    fn push(&self, frame: Frame) -> bool {
        let mut s = self.lock();
        while s.frames.len() >= s.cap && !s.stop {
            s = self.cond.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
        if s.stop {
            return false;
        }
        s.frames.push_back(frame);
        true
    }

    fn stopped(&self) -> bool {
        self.lock().stop
    }
}

pub struct Player {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    pacer: Option<Pacer>,
    step: u64,
    playing: bool,
    shown: bool,
}

/// Makes the decoder on the player's thread.
pub type MakeDecoder = Box<dyn FnOnce() -> Result<Box<dyn Decoder>, String> + Send>;

impl Player {
    /// Starts decoding `source` with rav1d. Playback waits for [`Player::set_playing`].
    pub fn open(source: Source, opts: PlayerOpts) -> Self {
        let threads = opts.threads;
        Self::with_decoder(
            source,
            opts,
            Box::new(move || Ok(Box::new(Rav1d::new(threads)?) as Box<dyn Decoder>)),
        )
    }

    pub fn with_decoder(source: Source, opts: PlayerOpts, make: MakeDecoder) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                cap: opts.ring.max(2),
                ..State::default()
            }),
            cond: Condvar::new(),
        });
        let step = opts.step.max(1);
        let worker = shared.clone();
        let thread = std::thread::Builder::new()
            .name("pgl-video".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    decode_loop(&worker, &source, step, make)
                }));
                let why = match result {
                    Ok(Ok(())) => return,
                    Ok(Err(why)) => why,
                    Err(_) => "the decoder panicked".to_string(),
                };
                let mut s = worker.lock();
                s.failed = Some(why);
                s.frames.clear();
                drop(s);
                worker.cond.notify_all();
            });
        let thread = match thread {
            Ok(t) => Some(t),
            Err(e) => {
                shared.lock().failed = Some(format!("no decoder thread: {e}"));
                None
            }
        };
        Self {
            shared,
            thread,
            pacer: None,
            step,
            playing: false,
            shown: false,
        }
    }

    pub fn status(&self) -> Status {
        match (&self.shared.lock().failed, self.shown) {
            (Some(why), _) => Status::Failed(why.clone()),
            (None, false) => Status::Starting,
            (None, true) => Status::Playing,
        }
    }

    /// The clip's header, once the thread has read it.
    pub fn info(&self) -> Option<ClipInfo> {
        self.shared.lock().info
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// Plays or pauses at `now`. A paused player keeps its frame and its place; its thread parks on the full ring.
    pub fn set_playing(&mut self, on: bool, now: Instant) {
        if on == self.playing {
            return;
        }
        self.playing = on;
        if let Some(p) = self.pacer.as_mut() {
            if on { p.resume(now) } else { p.pause(now) }
        }
    }

    /// The frame to show at `now` when it differs from the one shown before; frames due earlier are dropped unseen.
    pub fn poll(&mut self, now: Instant) -> Option<Frame> {
        if !self.playing {
            return None;
        }
        let mut s = self.shared.lock();
        if s.failed.is_some() {
            return None;
        }
        if self.pacer.is_none() {
            let info = s.info?;
            self.pacer = Some(Pacer::new(info.frame_ns, self.step));
        }
        let pacer = self.pacer.as_mut()?;
        if !pacer.started() {
            // The clock starts when the first frame can be shown, so a slow start never skips the clip's opening.
            s.frames.front()?;
            pacer.start(now);
        }
        let mut due = pacer.due(now)?;
        // The screen fell more than a ring behind the clock (no frame was taken for a while although playing: the
        // window hidden so its frame clock stopped, a long stall): continue from the next decoded frame instead of
        // racing through the backlog at decode speed.
        if let Some(front) = s.frames.front().map(|f| f.seq)
            && front.saturating_add(s.cap as u64 * self.step) < due
        {
            pacer.rebase(now, front);
            due = front;
        }
        let mut newest = None;
        while s.frames.front().is_some_and(|f| f.seq <= due) {
            newest = s.frames.pop_front();
        }
        drop(s);
        if newest.is_some() {
            self.shown = true;
            self.shared.cond.notify_all();
        }
        newest
    }

    /// How long until [`Player::poll`] may have a new frame; `None` when paused or failed (no wake-up needed).
    pub fn next_in(&self, now: Instant) -> Option<Duration> {
        if !self.playing || self.shared.lock().failed.is_some() {
            return None;
        }
        match &self.pacer {
            Some(p) if p.started() => p.next_in(now),
            // Waiting for the first frame: look again in a few milliseconds.
            _ => Some(Duration::from_millis(8)),
        }
    }

    /// Frames waiting in the ring (tests and diagnostics).
    pub fn buffered(&self) -> usize {
        self.shared.lock().frames.len()
    }

    /// Pictures decoded so far and whole loops finished (tests and diagnostics).
    pub fn decoded(&self) -> (u64, u64) {
        let s = self.shared.lock();
        (s.decoded, s.loops)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.cond.notify_all();
        if let Some(t) = self.thread.take() {
            // The thread checks `stop` after every picture and while it waits for room: this returns within one
            // picture's decode.
            let _ = t.join();
        }
    }
}

/// The clip's first frame, decoded on the calling thread: the poster shown until playback starts, so the change to
/// the moving picture is invisible (the first frame shown is this one).
pub fn first_frame(source: &Source) -> Result<Frame, String> {
    let mut demux = source.open()?;
    let mut decoder = Rav1d::new(1)?;
    let mut pictures: Vec<Box<dyn Picture>> = Vec::new();
    loop {
        let end = match demux.next_packet()? {
            Some(packet) => {
                decoder.decode(packet, &mut pictures)?;
                false
            }
            None => {
                decoder.drain(&mut pictures)?;
                true
            }
        };
        if let Some(picture) = pictures.first() {
            let mut bgra = Vec::new();
            let mut size = (0, 0);
            picture.with_yuv(&mut |y| {
                size = (y.width, y.height);
                yuv::to_bgra(y, &mut bgra)
            })?;
            return Ok(Frame {
                seq: 0,
                width: size.0,
                height: size.1,
                bgra,
            });
        }
        if end {
            return Err("the clip has no frames".into());
        }
    }
}

fn decode_loop(
    shared: &Shared,
    source: &Source,
    step: u64,
    make: MakeDecoder,
) -> Result<(), String> {
    let mut decoder = make()?;
    let mut seq = 0u64;
    let mut pictures: Vec<Box<dyn Picture>> = Vec::new();
    loop {
        let mut demux = source.open()?;
        shared.lock().info.get_or_insert(demux.info());
        let first = seq;
        loop {
            let end = match demux.next_packet()? {
                Some(packet) => {
                    decoder.decode(packet, &mut pictures)?;
                    false
                }
                None => {
                    decoder.drain(&mut pictures)?;
                    true
                }
            };
            for picture in pictures.drain(..) {
                let this = seq;
                seq += 1;
                shared.lock().decoded += 1;
                if !this.is_multiple_of(step) {
                    // Not shown at this rate: decoded (AV1 needs every frame as a reference), never converted.
                    if shared.stopped() {
                        return Ok(());
                    }
                    continue;
                }
                let mut bgra = Vec::new();
                let mut size = (0, 0);
                picture.with_yuv(&mut |y| {
                    size = (y.width, y.height);
                    yuv::to_bgra(y, &mut bgra)
                })?;
                let frame = Frame {
                    seq: this,
                    width: size.0,
                    height: size.1,
                    bgra,
                };
                if !shared.push(frame) {
                    return Ok(());
                }
            }
            if end {
                break;
            }
            if shared.stopped() {
                return Ok(());
            }
        }
        if seq == first {
            return Err("the clip has no frames".into());
        }
        shared.lock().loops += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::tests::INDEX12;

    const F60: Duration = Duration::from_nanos(16_666_667);

    /// The fixture's frame index from a BGRA frame (luma 16 + 16k, limited range, grey).
    fn index(f: &Frame) -> u64 {
        let grey = f64::from(f.bgra[0]);
        ((grey * 219.0 / 255.0) / 16.0).round() as u64
    }

    /// Polls at `at` until the decoder has the frame (the fake clock stands still meanwhile).
    fn poll_at(p: &mut Player, at: Instant) -> Option<Frame> {
        let give_up = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(f) = p.poll(at) {
                return Some(f);
            }
            if !matches!(p.status(), Status::Starting | Status::Playing) || Instant::now() > give_up
            {
                return None;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn wait_until(mut ok: impl FnMut() -> bool) -> bool {
        let give_up = Instant::now() + Duration::from_secs(10);
        while !ok() {
            if Instant::now() > give_up {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    #[test]
    fn the_loop_seam_has_no_gap_and_no_duplicate_over_ten_loops() {
        let mut p = Player::open(Source::Bytes(INDEX12.into()), PlayerOpts::TILE);
        let t0 = Instant::now();
        p.set_playing(true, t0);
        assert_eq!(p.status(), Status::Starting);
        let mut seen = Vec::new();
        for k in 0..120u32 {
            let f = poll_at(&mut p, t0 + F60 * k)
                .unwrap_or_else(|| panic!("frame {k}: {:?}", p.status()));
            assert_eq!(f.seq, u64::from(k), "every frame once, in order");
            assert_eq!((f.width, f.height, f.bgra.len()), (64, 64, 64 * 64 * 4));
            seen.push(index(&f));
            // Bounded: never more than the ring ahead of the screen, however long it plays.
            assert!(p.buffered() <= PlayerOpts::TILE.ring);
        }
        let want: Vec<u64> = (0..120).map(|k| k % 12).collect();
        assert_eq!(seen, want, "11 is followed by 0 at every seam");
        assert_eq!(p.status(), Status::Playing);
        assert!(p.decoded().1 >= 9, "{:?}", p.decoded());
    }

    #[test]
    fn a_slow_screen_skips_frames_instead_of_slowing_down() {
        let mut p = Player::open(Source::Bytes(INDEX12.into()), PlayerOpts::TILE);
        let t0 = Instant::now();
        p.set_playing(true, t0);
        assert_eq!(poll_at(&mut p, t0).map(|f| f.seq), Some(0));
        assert!(wait_until(|| p.buffered() == 3));
        // 50 ms later frame 3 is due: 1 and 2 are dropped unseen.
        assert_eq!(p.poll(t0 + F60 * 3).map(|f| f.seq), Some(3));
        assert!(
            p.poll(t0 + F60 * 3).is_none(),
            "the same frame is not given twice"
        );
    }

    #[test]
    fn a_long_gap_without_a_pause_continues_instead_of_racing() {
        let mut p = Player::open(Source::Bytes(INDEX12.into()), PlayerOpts::TILE);
        let t0 = Instant::now();
        p.set_playing(true, t0);
        for k in 0..3u32 {
            assert_eq!(
                poll_at(&mut p, t0 + F60 * k).map(|f| f.seq),
                Some(u64::from(k))
            );
        }
        assert!(wait_until(|| p.buffered() == 3));
        // A minute with no poll and no pause (a hidden window's frame clock stops), then frames again.
        let back = t0 + Duration::from_secs(60);
        let mut seqs = Vec::new();
        for k in 0..6u32 {
            seqs.push(poll_at(&mut p, back + F60 * k).unwrap().seq);
        }
        assert_eq!(
            seqs,
            [3, 4, 5, 6, 7, 8],
            "on from where it was, one frame per frame"
        );
        assert!(p.decoded().0 < 20, "{:?}: no backlog decoded", p.decoded());
    }

    #[test]
    fn step_two_shows_even_frames_only() {
        let opts = PlayerOpts {
            step: 2,
            ..PlayerOpts::TILE
        };
        let mut p = Player::open(Source::Bytes(INDEX12.into()), opts);
        let t0 = Instant::now();
        p.set_playing(true, t0);
        let mut seqs = Vec::new();
        for k in 0..13u32 {
            seqs.push(poll_at(&mut p, t0 + F60 * (2 * k)).unwrap().seq);
        }
        assert_eq!(seqs, (0..13).map(|k| 2 * k).collect::<Vec<_>>());
    }

    #[test]
    fn a_paused_player_parks_its_thread_and_resumes_in_place() {
        let mut p = Player::open(Source::Bytes(INDEX12.into()), PlayerOpts::TILE);
        let t0 = Instant::now();
        p.set_playing(true, t0);
        assert_eq!(poll_at(&mut p, t0).map(|f| f.seq), Some(0));
        p.set_playing(false, t0 + F60 / 2);
        assert!(p.poll(t0 + F60 * 50).is_none(), "paused: no frame");
        assert_eq!(p.next_in(t0 + F60 * 50), None, "paused: no wake-up");
        // The ring fills, then the thread blocks: the count of decoded pictures stops growing.
        assert!(wait_until(|| p.buffered() == 3));
        // The ring can be full while the thread still finishes the picture in hand (CI run 1623 read 4, then 5): take
        // the count only once it has held still for 20 ms, i.e. the thread is blocked.
        let mut parked = p.decoded().0;
        assert!(wait_until(|| {
            std::thread::sleep(Duration::from_millis(20));
            let now = p.decoded().0;
            std::mem::replace(&mut parked, now) == now
        }));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(p.decoded().0, parked, "no decoding while paused");
        assert!(
            parked <= 1 + 3 + 1,
            "{parked}: the shown frame, the ring, one in hand"
        );
        // A minute later it continues with frame 1, not frame 3600.
        let back = t0 + Duration::from_secs(60);
        p.set_playing(true, back);
        assert_eq!(poll_at(&mut p, back + F60).map(|f| f.seq), Some(1));
    }

    #[test]
    fn dropping_a_player_stops_its_thread_promptly() {
        let mut p = Player::open(Source::Bytes(INDEX12.into()), PlayerOpts::TILE);
        p.set_playing(true, Instant::now());
        assert!(
            wait_until(|| p.buffered() == 3),
            "the thread is blocked on a full ring"
        );
        let started = Instant::now();
        drop(p);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_damaged_file_fails_and_never_shows_a_frame() {
        // The fixture cut in half: the header reads, the clusters end mid-block.
        let cut: Arc<[u8]> = INDEX12[..INDEX12.len() / 2].into();
        let mut p = Player::open(Source::Bytes(cut), PlayerOpts::TILE);
        p.set_playing(true, Instant::now());
        let failed = wait_until(|| matches!(p.status(), Status::Failed(_)));
        // A file cut inside a block either fails outright or yields only the frames before the cut and then loops
        // them; it must never hang or panic. Only the outright failure gives the poster.
        if failed {
            assert!(p.poll(Instant::now()).is_none());
            assert_eq!(p.next_in(Instant::now()), None);
        }
        let mut garbage = Player::open(Source::Bytes(vec![0x1a; 64].into()), PlayerOpts::TILE);
        garbage.set_playing(true, Instant::now());
        assert!(wait_until(|| matches!(garbage.status(), Status::Failed(_))));
        assert!(garbage.poll(Instant::now()).is_none());
    }

    #[test]
    fn the_first_frame_is_frame_zero() {
        let f = first_frame(&Source::Bytes(INDEX12.into())).unwrap();
        assert_eq!((f.seq, f.width, f.height, index(&f)), (0, 64, 64, 0));
        assert!(first_frame(&Source::Bytes(vec![0; 10].into())).is_err());
    }

    struct Panics;
    impl Decoder for Panics {
        fn decode(&mut self, _: Vec<u8>, _: &mut Vec<Box<dyn Picture>>) -> Result<(), String> {
            panic!("a decoder bug")
        }
        fn drain(&mut self, _: &mut Vec<Box<dyn Picture>>) -> Result<(), String> {
            Ok(())
        }
    }

    struct NoPictures;
    impl Decoder for NoPictures {
        fn decode(&mut self, _: Vec<u8>, _: &mut Vec<Box<dyn Picture>>) -> Result<(), String> {
            Ok(())
        }
        fn drain(&mut self, _: &mut Vec<Box<dyn Picture>>) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn a_decoder_that_panics_or_makes_nothing_gives_the_poster() {
        let source = Source::Bytes(INDEX12.into());
        let mut p = Player::with_decoder(
            source.clone(),
            PlayerOpts::TILE,
            Box::new(|| Ok(Box::new(Panics))),
        );
        p.set_playing(true, Instant::now());
        assert!(wait_until(
            || p.status() == Status::Failed("the decoder panicked".into())
        ));
        let mut p = Player::with_decoder(
            source.clone(),
            PlayerOpts::TILE,
            Box::new(|| Ok(Box::new(NoPictures))),
        );
        p.set_playing(true, Instant::now());
        assert!(wait_until(
            || p.status() == Status::Failed("the clip has no frames".into())
        ));
        let p = Player::with_decoder(
            source,
            PlayerOpts::TILE,
            Box::new(|| Err("no decoder here".into())),
        );
        assert!(wait_until(
            || p.status() == Status::Failed("no decoder here".into())
        ));
    }
}
