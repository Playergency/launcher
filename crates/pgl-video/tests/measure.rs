//! Decode cost of real clips, repeatable. Ignored by default; run in release:
//!
//!   PGL_VIDEO_CLIPS=a.webm,b.webm [PGL_VIDEO_THREADS=1,2] \
//!     cargo test -p pgl-video --release --test measure -- --ignored --nocapture
//!
//! Prints per clip and thread count: frames, decode and conversion milliseconds per frame (mean and p95), the
//! frames per second one decoder reaches, the CPU time per second of playback at the clip's own rate (process CPU
//! time, so rav1d's worker threads count), and the process's peak resident memory.

use std::time::{Duration, Instant};

use pgl_video::decode::{Decoder, Picture, Rav1d};
use pgl_video::{Source, yuv};

fn cpu_time() -> Duration {
    // utime + stime of the whole process from /proc/self/stat (fields 14 and 15, clock ticks of 1/100 s on Linux).
    // After the ")" closing the command name the fields start at 3 (state), so utime is token 11, stime token 12.
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit_once(')').map(|(_, r)| r).unwrap_or("");
    let f: Vec<&str> = after.split_whitespace().collect();
    let tick = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    Duration::from_millis((tick(11) + tick(12)) * 10)
}

fn peak_rss_mb() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap_or(0)
        / 1024
}

fn p95(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() * 95 / 100).copied().unwrap_or(0.0)
}

#[test]
#[ignore = "a measurement: needs PGL_VIDEO_CLIPS and a release build"]
fn measure() {
    let clips = std::env::var("PGL_VIDEO_CLIPS").expect("PGL_VIDEO_CLIPS=a.webm,b.webm");
    let threads: Vec<u32> = std::env::var("PGL_VIDEO_THREADS")
        .unwrap_or_else(|_| "1".into())
        .split(',')
        .filter_map(|t| t.parse().ok())
        .collect();
    for clip in clips.split(',') {
        for &n in &threads {
            let source = Source::File(clip.into());
            let mut demux = source.open().expect("open");
            let info = demux.info();
            let mut dec = Rav1d::new(n).expect("decoder");
            let mut pics: Vec<Box<dyn Picture>> = Vec::new();
            let (mut dec_ms, mut conv_ms) = (Vec::new(), Vec::new());
            let mut bgra = Vec::new();
            let (wall0, cpu0) = (Instant::now(), cpu_time());
            let mut converted = |pics: &mut Vec<Box<dyn Picture>>, conv_ms: &mut Vec<f64>| {
                for p in pics.drain(..) {
                    let t = Instant::now();
                    p.with_yuv(&mut |y| yuv::to_bgra(y, &mut bgra))
                        .expect("convert");
                    conv_ms.push(t.elapsed().as_secs_f64() * 1e3);
                }
            };
            loop {
                let t = Instant::now();
                let end = match demux.next_packet().expect("demux") {
                    Some(p) => {
                        dec.decode(p, &mut pics).expect("decode");
                        false
                    }
                    None => {
                        dec.drain(&mut pics).expect("drain");
                        true
                    }
                };
                // With frame threads a packet may yield no picture: the time still counts as decode time.
                dec_ms.push(t.elapsed().as_secs_f64() * 1e3);
                converted(&mut pics, &mut conv_ms);
                if end {
                    break;
                }
            }
            let (wall, cpu) = (wall0.elapsed(), cpu_time() - cpu0);
            let frames = conv_ms.len();
            let play_s = frames as f64 * info.frame_ns as f64 / 1e9;
            let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
            println!(
                "{clip}: {}x{} {:.0} fps, {frames} frames, threads {n}: decode {:.2} ms/frame (p95 {:.2}), \
                 BGRA {:.2} ms/frame (p95 {:.2}); {:.0} fps reached; CPU {:.2} s per s of playback \
                 (= {:.0} % of one core); peak RSS {} MB",
                info.width,
                info.height,
                1e9 / info.frame_ns as f64,
                mean(&dec_ms),
                p95(&mut dec_ms.clone()),
                mean(&conv_ms),
                p95(&mut conv_ms.clone()),
                frames as f64 / wall.as_secs_f64(),
                cpu.as_secs_f64() / play_s,
                cpu.as_secs_f64() / play_s * 100.0,
                peak_rss_mb(),
            );
        }
    }
}
