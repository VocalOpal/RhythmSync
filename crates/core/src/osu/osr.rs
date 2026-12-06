//! osu! `.osr` replay reader (stable and lazer exports).
//!
//! Layout per the osu! wiki "osr (file format)" and ppy/osu `LegacyScoreDecoder` (MIT):
//! mode byte, version, beatmap/player/replay strings, six u16 hit counts, score, combo,
//! perfect flag, mods, life graph, Windows-ticks timestamp, an LZMA-"alone" frame stream,
//! the online score id, and (lazer, version >= 30000001) an LZMA-compressed JSON blob.
//!
//! Frames are `w|x|y|z` with `w` a delta in ms (accumulated into song time); for osu!mania
//! `x` is a bitmask of held columns (bit 0 = column 1).

use super::mods;
use crate::error::{Error, Result};
use crate::model::{InputEvent, InputKind, JudgementCounts};
use crate::quaver::qr::decompress_lzma;
use serde::{Deserialize, Serialize};

pub const MAX_OSR_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_OSR_FRAMES: usize = 2_000_000;
pub const MODE_MANIA: u8 = 3;
/// First osu!lazer replay version (lazer writes 30000000+).
pub const FIRST_LAZER_VERSION: i32 = 30_000_000;
const TICKS_AT_UNIX_EPOCH: i64 = 621_355_968_000_000_000;
const MANIA_KEY_MASK: u32 = (1 << 20) - 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsuFrame {
    /// Accumulated song time, ms.
    pub time: i32,
    /// Held columns, bit 0 = column 1.
    pub keys: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsuReplay {
    pub mode: u8,
    pub version: i32,
    pub beatmap_md5: String,
    pub player_name: String,
    pub replay_md5: String,
    pub count_300: u16,
    pub count_100: u16,
    pub count_50: u16,
    pub count_geki: u16,
    pub count_katu: u16,
    pub count_miss: u16,
    pub score: i64,
    pub max_combo: u16,
    pub perfect: bool,
    pub mods: u32,
    /// Unix epoch milliseconds.
    pub played_at_ms: i64,
    pub online_score_id: i64,
    /// Custom speed from the lazer score JSON (e.g. DT at 1.2×), when present.
    pub lazer_rate: Option<f64>,
    pub frames: Vec<OsuFrame>,
    pub malformed_frames: usize,
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.p.checked_add(n).is_none_or(|end| end > self.b.len()) {
            return Err(Error::Format(format!("unexpected end of .osr at byte {}", self.p)));
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// osu! string: 0x00 = empty, 0x0b = ULEB128 length + UTF-8 bytes.
    fn string(&mut self, max: usize) -> Result<String> {
        match self.u8()? {
            0x00 => Ok(String::new()),
            0x0b => {
                let mut len: usize = 0;
                let mut shift = 0;
                loop {
                    let byte = self.u8()?;
                    len |= ((byte & 0x7f) as usize) << shift;
                    if byte & 0x80 == 0 {
                        break;
                    }
                    shift += 7;
                    if shift > 28 {
                        return Err(Error::Format("bad string length in .osr".into()));
                    }
                }
                if len > max {
                    return Err(Error::Format(format!("implausible .osr string length {len}")));
                }
                Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
            }
            other => Err(Error::Format(format!("bad .osr string marker 0x{other:02x}"))),
        }
    }
}

pub fn parse_replay(bytes: &[u8]) -> Result<OsuReplay> {
    if bytes.len() > MAX_OSR_BYTES {
        return Err(Error::Format(format!("replay is larger than {} MiB", MAX_OSR_BYTES / (1024 * 1024))));
    }
    let mut r = Reader { b: bytes, p: 0 };
    let mode = r.u8()?;
    if mode > 3 {
        return Err(Error::Format(format!("not an osu! replay (mode byte {mode})")));
    }
    let version = r.i32()?;
    let beatmap_md5 = r.string(64)?;
    let player_name = r.string(256)?;
    let replay_md5 = r.string(64)?;
    let count_300 = r.u16()?;
    let count_100 = r.u16()?;
    let count_50 = r.u16()?;
    let count_geki = r.u16()?;
    let count_katu = r.u16()?;
    let count_miss = r.u16()?;
    let score = r.i32()? as i64;
    let max_combo = r.u16()?;
    let perfect = r.u8()? != 0;
    let mods = r.i32()? as u32;
    let _life = r.string(MAX_OSR_BYTES)?;
    let ticks = r.i64()?;
    let played_at_ms = (ticks - TICKS_AT_UNIX_EPOCH) / 10_000;
    let len = r.i32()?;
    if len < 0 {
        return Err(Error::Format("negative replay data length".into()));
    }
    let compressed = r.take(len as usize)?;
    let online_score_id = if version >= 20140721 {
        r.i64().unwrap_or(0)
    } else if version >= 20121008 {
        r.i32().unwrap_or(0) as i64
    } else {
        0
    };
    let lazer_rate = if version > FIRST_LAZER_VERSION {
        r.i32()
            .ok()
            .filter(|&n| n > 0)
            .and_then(|n| r.take(n as usize).ok())
            .and_then(|blob| decompress_lzma(blob, "lazer score data").ok())
            .and_then(|json| lazer_speed(&String::from_utf8_lossy(&json)))
    } else {
        None
    };

    let (frames, malformed_frames) = if mode == MODE_MANIA && !compressed.is_empty() {
        parse_frames(&decompress_lzma(compressed, "replay frame stream")?)?
    } else {
        (Vec::new(), 0)
    };
    Ok(OsuReplay {
        mode,
        version,
        beatmap_md5,
        player_name,
        replay_md5,
        count_300,
        count_100,
        count_50,
        count_geki,
        count_katu,
        count_miss,
        score,
        max_combo,
        perfect,
        mods,
        played_at_ms,
        online_score_id,
        lazer_rate,
        frames,
        malformed_frames,
    })
}

/// Mirrors `LegacyScoreDecoder.readLegacyReplay`: accumulate deltas, skip the RNG seed frame,
/// drop stable's two (256, -500) lead-in frames, repair the first-frame ordering quirks and
/// discard frames that go back in time.
fn parse_frames(raw: &[u8]) -> Result<(Vec<OsuFrame>, usize)> {
    let text = String::from_utf8_lossy(raw);
    let mut parsed: Vec<(i64, f64, f64)> = Vec::new();
    let mut malformed = 0usize;
    let mut t: i64 = 0;
    for f in text.split(',') {
        if f.trim().is_empty() {
            continue;
        }
        if parsed.len() + malformed >= MAX_OSR_FRAMES {
            return Err(Error::Format(format!("replay exceeds {MAX_OSR_FRAMES} frames")));
        }
        let parts: Vec<&str> = f.split('|').collect();
        if parts.len() < 4 {
            malformed += 1;
            continue;
        }
        if parts[0].trim() == "-12345" {
            continue;
        }
        let w = parts[0].trim();
        let delta = w.parse::<i64>().ok().or_else(|| w.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.round() as i64));
        let (Some(delta), Ok(x), Ok(y)) = (delta, parts[1].trim().parse::<f64>(), parts[2].trim().parse::<f64>()) else {
            malformed += 1;
            continue;
        };
        t = t.saturating_add(delta);
        parsed.push((t, x, y));
    }
    let lead_in = |f: &(i64, f64, f64)| f.1 == 256.0 && f.2 == -500.0;
    if parsed.len() > 1 && lead_in(&parsed[1]) {
        parsed.remove(1);
    }
    if !parsed.is_empty() && lead_in(&parsed[0]) {
        parsed.remove(0);
    }
    if parsed.len() > 1 && parsed[1].0 < parsed[0].0 {
        parsed[1].0 = parsed[0].0;
        parsed[0].0 = 0;
    }
    if parsed.len() > 2 && parsed[0].0 > parsed[2].0 {
        parsed[0].0 = parsed[2].0;
        parsed[1].0 = parsed[2].0;
    }
    let mut frames: Vec<OsuFrame> = Vec::with_capacity(parsed.len());
    for (time, x, _) in parsed {
        if frames.last().is_some_and(|f| (time as i32) < f.time) {
            continue;
        }
        let keys = if x.is_finite() && x >= 0.0 { (x as u64 as u32) & MANIA_KEY_MASK } else { 0 };
        frames.push(OsuFrame { time: time.clamp(i32::MIN as i64, i32::MAX as i64) as i32, keys });
    }
    Ok((frames, malformed))
}

/// Pull a custom speed (`"speed_change": 1.2`) for DT/NC/HT/DC out of lazer's score JSON
/// without a JSON dependency. Returns `None` when no rate mod carries a custom speed.
fn lazer_speed(json: &str) -> Option<f64> {
    for acronym in ["DT", "NC", "HT", "DC"] {
        let key = format!("\"acronym\":\"{acronym}\"");
        let compact: String = json.chars().filter(|c| !c.is_whitespace()).collect();
        let Some(pos) = compact.find(&key) else { continue };
        let rest = &compact[pos..];
        let obj_end = rest.find('}').map(|i| {
            // settings is a nested object: extend to the closing brace of the mod object.
            rest[i + 1..].find('}').map_or(i, |j| i + 1 + j)
        });
        let scope = &rest[..obj_end.unwrap_or(rest.len()).min(rest.len())];
        if let Some(sp) = scope.find("\"speed_change\":") {
            let num: String = scope[sp + 15..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            if let Ok(v) = num.parse::<f64>()
                && v.is_finite()
                && v > 0.0
            {
                return Some(v);
            }
        }
        return Some(if acronym == "HT" || acronym == "DC" { 0.75 } else { 1.5 });
    }
    None
}

impl OsuReplay {
    pub fn is_lazer(&self) -> bool {
        self.version >= FIRST_LAZER_VERSION
    }

    pub fn rate(&self) -> f64 {
        self.lazer_rate.unwrap_or_else(|| mods::rate_from_mods(self.mods))
    }

    /// The game's own counts in RhythmSync's tier order (MAX, 300, 200, 100, 50, miss).
    pub fn recorded_counts(&self) -> JudgementCounts {
        JudgementCounts {
            marv: self.count_geki as u32,
            perf: self.count_300 as u32,
            great: self.count_katu as u32,
            good: self.count_100 as u32,
            okay: self.count_50 as u32,
            miss: self.count_miss as u32,
        }
    }

    /// Key transitions as press/release events (columns 1-based, song time).
    pub fn input_events(&self) -> Vec<InputEvent> {
        let mut out = Vec::new();
        let mut prev = 0u32;
        for f in &self.frames {
            let changed = f.keys ^ prev;
            for bit in 0..20u8 {
                if changed & (1 << bit) != 0 {
                    let kind = if f.keys & (1 << bit) != 0 { InputKind::Press } else { InputKind::Release };
                    out.push(InputEvent { time_ms: f.time, lane: bit + 1, kind });
                }
            }
            prev = f.keys;
        }
        out
    }

    /// Typical gap between frames (replays are sampled, not continuous).
    pub fn estimate_frame_step_ms(&self) -> Option<f64> {
        let mut gaps: Vec<f64> = self.frames.windows(2).map(|w| (w[1].time - w[0].time) as f64).filter(|g| *g > 0.0).collect();
        if gaps.len() < 20 {
            return None;
        }
        gaps.sort_by(f64::total_cmp);
        Some(gaps[gaps.len() / 2])
    }
}

/// Test/fixture encoder: builds a minimal valid stable `.osr` for a mania play.
#[doc(hidden)]
pub fn encode_fixture(r: &OsuReplay) -> Vec<u8> {
    fn s(out: &mut Vec<u8>, v: &str) {
        if v.is_empty() {
            out.push(0);
            return;
        }
        out.push(0x0b);
        let mut n = v.len();
        loop {
            let mut b = (n & 0x7f) as u8;
            n >>= 7;
            if n != 0 {
                b |= 0x80;
            }
            out.push(b);
            if n == 0 {
                break;
            }
        }
        out.extend_from_slice(v.as_bytes());
    }
    let mut out = vec![r.mode];
    out.extend_from_slice(&r.version.to_le_bytes());
    s(&mut out, &r.beatmap_md5);
    s(&mut out, &r.player_name);
    s(&mut out, &r.replay_md5);
    for c in [r.count_300, r.count_100, r.count_50, r.count_geki, r.count_katu, r.count_miss] {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.extend_from_slice(&(r.score as i32).to_le_bytes());
    out.extend_from_slice(&r.max_combo.to_le_bytes());
    out.push(r.perfect as u8);
    out.extend_from_slice(&r.mods.to_le_bytes());
    s(&mut out, "");
    out.extend_from_slice(&(r.played_at_ms * 10_000 + TICKS_AT_UNIX_EPOCH).to_le_bytes());
    // Stable's two lead-in frames; the second carries a -1 ms delta that later frames build on.
    let mut text = String::from("0|256|-500|0,-1|256|-500|0,");
    let mut last = -1;
    for f in &r.frames {
        text.push_str(&format!("{}|{}|0|0,", f.time - last, f.keys));
        last = f.time;
    }
    text.push_str("-12345|0|0|1234,");
    let mut compressed = Vec::new();
    lzma_rs::lzma_compress(&mut text.as_bytes(), &mut compressed).unwrap();
    out.extend_from_slice(&(compressed.len() as i32).to_le_bytes());
    out.extend_from_slice(&compressed);
    out.extend_from_slice(&r.online_score_id.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> OsuReplay {
        OsuReplay {
            mode: MODE_MANIA,
            version: 20240101,
            beatmap_md5: "0123456789abcdef0123456789abcdef".into(),
            player_name: "tester".into(),
            replay_md5: "fedcba9876543210fedcba9876543210".into(),
            count_300: 10,
            count_100: 1,
            count_50: 0,
            count_geki: 30,
            count_katu: 2,
            count_miss: 1,
            score: 912_345,
            max_combo: 40,
            perfect: false,
            mods: mods::MIRROR,
            played_at_ms: 1_764_200_000_000,
            online_score_id: 0,
            lazer_rate: None,
            frames: vec![OsuFrame { time: 1000, keys: 0b0001 }, OsuFrame { time: 1060, keys: 0 }, OsuFrame { time: 1500, keys: 0b1010 }, OsuFrame { time: 1580, keys: 0b0010 }, OsuFrame { time: 1700, keys: 0 }],
            malformed_frames: 0,
        }
    }

    #[test]
    fn round_trips_header_counts_timestamp_and_frames() {
        let src = sample();
        let parsed = parse_replay(&encode_fixture(&src)).unwrap();
        assert_eq!(parsed.mode, MODE_MANIA);
        assert_eq!(parsed.beatmap_md5, src.beatmap_md5);
        assert_eq!(parsed.player_name, "tester");
        assert_eq!(parsed.played_at_ms, src.played_at_ms);
        assert_eq!(parsed.recorded_counts().as_array(), [30, 10, 2, 1, 0, 1]);
        assert_eq!(parsed.mods, mods::MIRROR);
        // Lead-in (256, -500) frames and the seed frame are dropped.
        assert_eq!(parsed.frames.len(), 5);
        assert_eq!(parsed.frames[0].time, 1000);
        assert_eq!(parsed.frames[2].keys, 0b1010);
        let ev = parsed.input_events();
        assert_eq!(ev.len(), 6);
        assert_eq!((ev[0].lane, ev[0].kind), (1, InputKind::Press));
        assert_eq!((ev[2].lane, ev[2].kind, ev[2].time_ms), (2, InputKind::Press, 1500));
    }

    #[test]
    fn rejects_garbage_and_truncation() {
        assert!(parse_replay(&[9, 0, 0, 0, 0]).is_err());
        let bytes = encode_fixture(&sample());
        assert!(parse_replay(&bytes[..bytes.len() / 2]).is_err());
    }

    #[test]
    fn reads_lazer_custom_speed() {
        let json = r#"{"mods":[{"acronym":"DT","settings":{"speed_change":1.2}},{"acronym":"MR"}]}"#;
        assert_eq!(lazer_speed(json), Some(1.2));
        assert_eq!(lazer_speed(r#"{"mods":[{"acronym":"HT"}]}"#), Some(0.75));
        assert_eq!(lazer_speed(r#"{"mods":[{"acronym":"MR"}]}"#), None);
    }
}
