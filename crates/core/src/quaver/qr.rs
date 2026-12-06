//! Quaver `.qr` replay reader.
//!
//! Port of `Quaver.API/Replays/Replay.cs` (MPL-2.0, Quaver Team):
//! a .NET `BinaryWriter` header followed by an LZMA-"alone" stream of
//! ASCII frames `"time|keys,"` where `time` is absolute song time (ms) and
//! `keys` is a bitmask of held lanes (bit 0 = lane 1).

use crate::error::{Error, Result};
use crate::model::{InputEvent, InputKind};
use serde::{Deserialize, Serialize};

pub const MAX_QR_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_QR_FRAMES: usize = 2_000_000;
const MAX_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
const MAX_LZMA_DICTIONARY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayFrame {
    pub time: i32,
    pub keys: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuaverReplay {
    pub version: String,
    pub map_md5: String,
    pub replay_md5: String,
    pub player_name: String,
    /// Unix epoch milliseconds (Quaver's `TimePlayed`).
    pub time_played: i64,
    /// Quaver `GameMode` (1 = 4K, 2 = 7K, ...).
    pub mode: i32,
    pub mods: i64,
    pub score: i32,
    pub accuracy: f32,
    pub max_combo: i32,
    pub count_marv: i32,
    pub count_perf: i32,
    pub count_great: i32,
    pub count_good: i32,
    pub count_okay: i32,
    pub count_miss: i32,
    pub count_mine_hit: i32,
    pub pause_count: i32,
    pub randomize_seed: i32,
    pub frames: Vec<ReplayFrame>,
    /// Frames that failed to parse (kept for completeness reporting).
    pub malformed_frames: usize,
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.p + n > self.b.len() {
            return Err(Error::Format(format!(
                "unexpected end of replay header at byte {}",
                self.p
            )));
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    /// .NET BinaryWriter string: 7-bit encoded length, then UTF-8 bytes.
    fn string(&mut self) -> Result<String> {
        let mut len: usize = 0;
        let mut shift = 0;
        loop {
            let byte = self.take(1)?[0];
            len |= ((byte & 0x7f) as usize) << shift;
            if byte & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift > 28 {
                return Err(Error::Format("bad string length prefix".into()));
            }
        }
        if len > 4096 {
            return Err(Error::Format(format!("implausible string length {len}")));
        }
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }
}

fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.split('.').map(|s| s.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}

pub fn parse_replay(bytes: &[u8]) -> Result<QuaverReplay> {
    if bytes.len() > MAX_QR_BYTES {
        return Err(Error::Format(format!(
            "replay exceeds {} MiB input limit",
            MAX_QR_BYTES / (1024 * 1024)
        )));
    }
    let mut r = Reader { b: bytes, p: 0 };
    let version = r.string()?;
    let ver = if version == "None" {
        None
    } else {
        Some(parse_version(&version).ok_or_else(|| {
            Error::Format(format!("unrecognised replay version {version:?}"))
        })?)
    };
    if let Some(v) = ver {
        if v > (0, 0, 3) {
            return Err(Error::Unsupported(format!(
                "replay version {version} is newer than supported (0.0.3)"
            )));
        }
    }
    let map_md5 = r.string()?;
    let replay_md5 = r.string()?;
    let player_name = r.string()?;
    let _date_string = r.string()?; // serialised incorrectly by old clients; TimePlayed is authoritative
    let time_played = r.i64()?;
    let mode = r.i32()?;
    let mods = if version == "None" || version == "0.0.1" {
        let m = r.i32()?;
        if m == -1 {
            0
        } else if m < 0 {
            // 32nd bit is Mirror
            (1i64 << 31) | ((m & !(1 << 31)) as i64)
        } else {
            m as i64
        }
    } else {
        let m = r.i64()?;
        if m == -1 { 0 } else { m }
    };
    let score = r.i32()?;
    let accuracy = r.f32()?;
    let max_combo = r.i32()?;
    let count_marv = r.i32()?;
    let count_perf = r.i32()?;
    let count_great = r.i32()?;
    let count_good = r.i32()?;
    let count_okay = r.i32()?;
    let count_miss = r.i32()?;
    let count_mine_hit = if ver.map(|v| v >= (0, 0, 3)).unwrap_or(false) {
        r.i32()?
    } else {
        0
    };
    let pause_count = r.i32()?;
    let randomize_seed = if ver.is_some() { r.i32()? } else { -1 };

    let decompressed = decompress_lzma(&bytes[r.p..], "replay frame stream")?;
    let text = String::from_utf8_lossy(&decompressed);
    let mut frames = Vec::new();
    let mut malformed = 0;
    for f in text.split(',') {
        if f.is_empty() {
            continue;
        }
        if frames.len() + malformed >= MAX_QR_FRAMES {
            return Err(Error::Format(format!("replay exceeds {MAX_QR_FRAMES} frames")));
        }
        let mut parts = f.splitn(2, '|');
        match (
            parts.next().and_then(|s| s.trim().parse::<i32>().ok()),
            parts.next().and_then(|s| s.trim().parse::<u32>().ok()),
        ) {
            (Some(time), Some(keys)) => frames.push(ReplayFrame { time, keys }),
            _ => malformed += 1,
        }
    }

    Ok(QuaverReplay {
        version,
        map_md5,
        replay_md5,
        player_name,
        time_played,
        mode,
        mods,
        score,
        accuracy,
        max_combo,
        count_marv,
        count_perf,
        count_great,
        count_good,
        count_okay,
        count_miss,
        count_mine_hit,
        pause_count,
        randomize_seed,
        frames,
        malformed_frames: malformed,
    })
}

/// LZMA-"alone" stream (5-byte properties + 8-byte size) with output and dictionary caps,
/// shared by Quaver `.qr` and osu! `.osr` replays.
pub(crate) fn decompress_lzma(mut compressed: &[u8], what: &str) -> Result<Vec<u8>> {
    // Cap LZMA output to 64 MiB to protect against corrupt headers or decompression bombs.
    struct BoundedVec {
        buf: Vec<u8>,
        limit: usize,
    }
    impl std::io::Write for BoundedVec {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            if self.buf.len().saturating_add(data.len()) > self.limit {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "decompressed stream exceeds 64 MiB limit"));
            }
            self.buf.extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut out = BoundedVec { buf: Vec::new(), limit: MAX_DECOMPRESSED_BYTES };
    let options = lzma_rs::decompress::Options { memlimit: Some(MAX_LZMA_DICTIONARY_BYTES), ..Default::default() };
    lzma_rs::lzma_decompress_with_options(&mut compressed, &mut out, &options)
        .map_err(|e| Error::Format(format!("LZMA {what}: {e}")))?;
    Ok(out.buf)
}

impl QuaverReplay {
    /// Key transitions as discrete press/release events (lanes 1-based).
    pub fn input_events(&self) -> Vec<InputEvent> {
        let mut out = Vec::new();
        let mut prev = 0u32;
        for f in &self.frames {
            let changed = prev ^ f.keys;
            if changed != 0 {
                for bit in 0..32u32 {
                    if changed & (1 << bit) != 0 {
                        out.push(InputEvent {
                            time_ms: f.time,
                            lane: (bit + 1) as u8,
                            kind: if f.keys & (1 << bit) != 0 {
                                InputKind::Press
                            } else {
                                InputKind::Release
                            },
                        });
                    }
                }
            }
            prev = f.keys;
        }
        out
    }

    /// Estimate the underlying real-time timing clock quantization step (ms) from
    /// consecutive replay frame timestamp deltas.
    ///
    /// Quaver stores `ReplayFrame.Time` as `(int)CurrentAudioOffset` (song-time ms).
    /// When `SmoothAudioTimingGameplay = False` (Quaver's default), `GameplayAudioTiming`
    /// reads `Bass.ChannelGetPosition` directly, snapping timestamps to BASS's hardware
    /// audio buffer step (~5–10 ms real-time) even at 1000 FPS. When enabled, timestamps
    /// advance at the game loop's FPS step (down to 1 ms).
    ///
    /// Detects the periodic staircase in song-time (preserving integer truncation tolerance)
    /// and divides by the replay's playback rate so results are always in real-time ms.
    /// Returns `Some(step_ms)` when a clear periodic staircase (>= 3.0 ms real-time) explains
    /// at least 80% of short deltas, or `Some(1.0)` when inputs appear unquantized.
    pub fn estimate_frame_step_ms(&self) -> Option<f64> {
        let rate = super::mods::rate_from_mods(self.mods).clamp(0.5, 2.0);
        let mut dts: Vec<i32> = Vec::new();
        for w in self.frames.windows(2) {
            let dt = w[1].time - w[0].time;
            if (1..=45).contains(&dt) {
                dts.push(dt);
            }
        }
        if dts.len() < 25 {
            return None;
        }
        let n = dts.len() as f64;
        // Scan candidate song-time step periods from 24.0 ms down to 2.5 ms in 0.1 ms steps.
        // Pick the largest period that explains >= 80% of deltas within integer-rounding tolerance
        // and whose fundamental (1x step) actually occurs in the stream.
        let mut best: Option<(f64, f64)> = None;
        for tenths in (25..=240).rev() {
            let p = tenths as f64 / 10.0;
            // Integer ms timestamps have up to ~0.72 ms residual from k*p.
            let tol = (p * 0.16).clamp(0.52, 0.78);
            let mut hits = 0usize;
            let mut fundamental = 0usize;
            for &dt in &dts {
                let f = dt as f64;
                let k = (f / p).round().max(1.0);
                if (f - k * p).abs() <= tol {
                    hits += 1;
                    if (k - 1.0).abs() < 0.5 {
                        fundamental += 1;
                    }
                }
            }
            let frac = hits as f64 / n;
            let fund_frac = fundamental as f64 / n;
            // Random uniform integers would match roughly (2 * tol / p). Require strong excess above chance.
            let chance = (2.0 * tol / p).min(0.6);
            if frac >= 0.80 && frac - chance >= 0.35 && fund_frac >= 0.03 {
                // Refine locally around the first strong peak (largest valid fundamental period).
                let better = best.is_none_or(|(bp, bf)| (bp - p).abs() < 0.8 && frac > bf);
                if best.is_none() || better {
                    best = Some((p, frac));
                } else if best.is_some_and(|(bp, _)| bp - p >= 0.8) {
                    break;
                }
            }
        }
        if let Some((p, _)) = best {
            let real_ms = p / rate;
            if real_ms >= 3.0 {
                return Some((real_ms * 10.0).round() / 10.0);
            }
            return Some(1.0);
        }
        // Check if minimum deltas reach 1-2 ms (unquantized / high FPS + smooth timing).
        let small = dts.iter().filter(|&&d| (d as f64 / rate) <= 2.2).count() as f64 / n;
        if small >= 0.05 {
            Some(1.0)
        } else {
            // Fallback to 10th percentile real-time delta for slow/sparse inputs.
            let mut s = dts;
            s.sort_unstable();
            let real_p10 = (s[s.len() / 10] as f64 / rate).min(20.0);
            Some((real_p10 * 10.0).round() / 10.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_replay_over_32_mib_before_parsing_header() {
        let bytes = vec![0; 32 * 1024 * 1024 + 1];
        let err = parse_replay(&bytes).err().expect("oversized replay accepted").to_string();
        assert!(err.contains("32 MiB"), "{err}");
    }

    #[test]
    fn rejects_replay_with_more_than_two_million_frames() {
        let mut bytes = b"\x050.0.3\0\0\0\0".to_vec();
        // The remaining 0.0.3 header fields are fixed-width numbers.
        bytes.extend([0; 68]);
        let frames = b"0|0,".repeat(2_000_001);
        lzma_rs::lzma_compress(&mut frames.as_slice(), &mut bytes).unwrap();

        let err = parse_replay(&bytes).err().expect("excess replay frames accepted").to_string();
        assert!(err.contains("2000000 frames"), "{err}");
    }

    fn synth_replay(fps: f64) -> QuaverReplay {
        let step = 1000.0 / fps;
        let mut frames = Vec::new();
        let mut frame_idx = 0i32;
        for i in 0..300 {
            // Vary gaps across 1..5 frames as happens during real key transitions.
            frame_idx += 1 + (i % 4) as i32;
            let t = (frame_idx as f64 * step).round() as i32;
            frames.push(ReplayFrame { time: t, keys: (i % 16) as u32 });
        }
        QuaverReplay {
            version: "0.0.3".into(),
            map_md5: String::new(),
            replay_md5: String::new(),
            player_name: String::new(),
            time_played: 0,
            mode: 1,
            mods: 0,
            score: 0,
            accuracy: 0.0,
            max_combo: 0,
            count_marv: 0,
            count_perf: 0,
            count_great: 0,
            count_good: 0,
            count_okay: 0,
            count_miss: 0,
            count_mine_hit: 0,
            pause_count: 0,
            randomize_seed: -1,
            frames,
            malformed_frames: 0,
        }
    }

    #[test]
    fn detects_fps_quantization_steps() {
        let q179 = synth_replay(179.0).estimate_frame_step_ms().unwrap();
        assert!((q179 - 5.6).abs() <= 0.25, "expected ~5.6ms for 179fps, got {q179}");

        let q60 = synth_replay(60.0).estimate_frame_step_ms().unwrap();
        assert!((q60 - 16.7).abs() <= 0.3, "expected ~16.7ms for 60fps, got {q60}");

        let q240 = synth_replay(240.0).estimate_frame_step_ms().unwrap();
        assert!((q240 - 4.2).abs() <= 0.25, "expected ~4.2ms for 240fps, got {q240}");

        let q1000 = synth_replay(1000.0).estimate_frame_step_ms().unwrap();
        assert!(q1000 <= 2.0, "expected <=2ms for 1000fps, got {q1000}");

        // 8.0 ms real-time BASS audio-clock step recorded at 0.85x rate produces 6.8 ms song-time deltas;
        // estimate_frame_step_ms must recover the real-time 8.0 ms clock step rather than 6.8 ms.
        let mut r085 = synth_replay(1000.0 / (8.0 * 0.85));
        r085.mods = 1i64 << 27; // Rate085
        let q085 = r085.estimate_frame_step_ms().unwrap();
        assert!((q085 - 8.0).abs() <= 0.25, "expected ~8.0ms real-time step at 0.85x, got {q085}");
    }
}
