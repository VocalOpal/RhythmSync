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
use std::collections::BTreeMap;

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
    #[serde(default)]
    pub lazer_score: Option<LegacyReplaySoloScoreInfo>,
    pub frames: Vec<OsuFrame>,
    pub malformed_frames: usize,
}

/// The mania-relevant fields of ppy/osu's appended score info. Keep the original statistic
/// keys and mod settings, including non-judgement results and settings we do not simulate.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyReplaySoloScoreInfo {
    pub mods: Option<Vec<LazerMod>>,
    pub statistics: Option<BTreeMap<String, u32>>,
    pub maximum_statistics: BTreeMap<String, u32>,
    pub client_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LazerMod {
    pub acronym: String,
    #[serde(default)]
    pub settings: LazerModSettings,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LazerModSettings {
    pub speed_change: Option<f64>,
    pub overall_difficulty: Option<f64>,
    #[serde(flatten)]
    pub other: BTreeMap<String, SettingValue>,
}

/// JSON-compatible values for settings outside the reconstruction model.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    Boolean(bool),
    Number(f64),
    String(String),
    List(Vec<SettingValue>),
    Object(BTreeMap<String, SettingValue>),
    Null,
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

/// Decode replay data with the caller's JSON decoder. Desktop imports supply serde_json,
/// which is already a dependency at that boundary.
pub fn parse_replay(bytes: &[u8], decode: impl FnOnce(&[u8]) -> Result<LegacyReplaySoloScoreInfo>) -> Result<OsuReplay> {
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
    let mut mods = r.i32()? as u32;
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
    let lazer_score = if version > FIRST_LAZER_VERSION && r.p < bytes.len() {
        let len = r.i32()?;
        if len < 0 {
            return Err(Error::Format("negative lazer score data length".into()));
        }
        if len > 0 {
            let json = decompress_lzma(r.take(len as usize)?, "lazer score data")?;
            Some(decode(json.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&json))?)
        } else {
            None
        }
    } else {
        None
    };
    if let Some(score_mods) = lazer_score.as_ref().and_then(|score| score.mods.as_deref()) {
        mods = score_mods.iter().fold(0, |bits, m| bits | mods::legacy_bit(&m.acronym));
    }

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
        lazer_score,
        frames,
        malformed_frames,
    })
}

/// Mirrors `LegacyScoreDecoder.readLegacyReplay`: accumulate deltas, skip the RNG seed frame,
/// repair the first-frame ordering quirks, drop stable's two (256, -500) lead-in frames and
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
        let delta = w.parse::<i64>().ok().or_else(|| w.parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v.round_ties_even() as i64));
        let (Some(delta), Ok(x), Ok(y)) = (delta, parts[1].trim().parse::<f64>(), parts[2].trim().parse::<f64>()) else {
            malformed += 1;
            continue;
        };
        t = t.saturating_add(delta);
        parsed.push((t, x, y));
    }
    if parsed.len() > 1 && parsed[1].0 < parsed[0].0 {
        parsed[1].0 = parsed[0].0;
        parsed[0].0 = 0;
    }
    if parsed.len() > 2 && parsed[0].0 > parsed[2].0 {
        parsed[0].0 = parsed[2].0;
        parsed[1].0 = parsed[2].0;
    }
    let lead_in = |f: &(i64, f64, f64)| f.1 == 256.0 && f.2 == -500.0;
    if parsed.get(1).is_some_and(lead_in) {
        parsed.remove(1);
    }
    if parsed.first().is_some_and(lead_in) {
        parsed.remove(0);
    }
    let mut frames: Vec<OsuFrame> = Vec::with_capacity(parsed.len());
    for (time, x, _) in parsed {
        let time = time.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        if frames.last().is_some_and(|f| time < f.time) {
            continue;
        }
        let keys = if x.is_finite() && x >= 0.0 { (x as u64 as u32) & MANIA_KEY_MASK } else { 0 };
        frames.push(OsuFrame { time, keys });
    }
    Ok((frames, malformed))
}

impl OsuReplay {
    pub fn is_lazer(&self) -> bool {
        self.version >= FIRST_LAZER_VERSION
    }

    pub fn rate(&self) -> f64 {
        self.lazer_mods()
            .iter()
            .find_map(|m| {
                let default = match m.acronym.as_str() {
                    "DT" | "NC" => 1.5,
                    "HT" | "DC" => 0.75,
                    _ => return None,
                };
                Some(m.settings.speed_change.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(default))
            })
            .unwrap_or_else(|| mods::rate_from_mods(self.mods))
    }

    fn lazer_mods(&self) -> &[LazerMod] {
        self.lazer_score.as_ref().and_then(|score| score.mods.as_deref()).unwrap_or_default()
    }

    pub fn has_lazer_mod(&self, acronym: &str) -> bool {
        self.lazer_mods().iter().any(|m| m.acronym == acronym)
    }

    pub fn overall_difficulty_override(&self) -> Option<f64> {
        self.lazer_mods().iter().find(|m| m.acronym == "DA")?.settings.overall_difficulty
    }

    pub fn mod_names(&self) -> Vec<&str> {
        if self.lazer_score.as_ref().is_some_and(|score| score.mods.is_some()) {
            self.lazer_mods()
                .iter()
                .map(|m| m.acronym.as_str())
                .filter(|&m| !(m == "SD" && self.mods & mods::PERFECT != 0 || m == "DT" && self.mods & mods::NIGHTCORE != 0))
                .collect()
        } else {
            mods::mod_names(self.mods)
        }
    }

    pub fn unsupported_mods(&self) -> Vec<&str> {
        let mut unsupported = mods::unsupported_mods(self.mods);
        unsupported.extend(self.lazer_mods().iter().map(|m| m.acronym.as_str()).filter(|m| mods::unsupported_lazer_mod(m)));
        unsupported
    }

    /// The game's own counts in RhythmSync's tier order (MAX, 300, 200, 100, 50, miss).
    pub fn recorded_counts(&self) -> JudgementCounts {
        if let Some(stats) = self.lazer_score.as_ref().and_then(|s| s.statistics.as_ref()) {
            let count = |key| stats.get(key).copied().unwrap_or(0);
            return JudgementCounts {
                marv: count("perfect"),
                perf: count("great"),
                great: count("good"),
                good: count("ok"),
                okay: count("meh"),
                miss: count("miss"),
            };
        }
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

    fn decode(bytes: &[u8]) -> Result<LegacyReplaySoloScoreInfo> {
        serde_json::from_slice(bytes).map_err(|err| Error::Format(err.to_string()))
    }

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
            lazer_score: None,
            frames: vec![
                OsuFrame { time: 1000, keys: 0b0001 },
                OsuFrame { time: 1060, keys: 0 },
                OsuFrame { time: 1500, keys: 0b1010 },
                OsuFrame { time: 1580, keys: 0b0010 },
                OsuFrame { time: 1700, keys: 0 },
            ],
            malformed_frames: 0,
        }
    }

    #[test]
    fn round_trips_header_counts_timestamp_and_frames() {
        let src = sample();
        let parsed = parse_replay(&encode_fixture(&src), decode).unwrap();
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
        assert!(parse_replay(&[9, 0, 0, 0, 0], decode).is_err());
        let bytes = encode_fixture(&sample());
        assert!(parse_replay(&bytes[..bytes.len() / 2], decode).is_err());
    }

    #[test]
    fn repairs_first_frame_order_before_dropping_lead_in() {
        let (frames, _) = parse_frames(b"100|256|-500|0,-50|1|0|0,20|0|0|0,40|2|0|0,").unwrap();
        assert_eq!(frames.iter().map(|f| (f.time, f.keys)).collect::<Vec<_>>(), [(100, 1), (110, 2)]);
    }

    #[test]
    fn reads_lazer_score_info_from_compressed_replay() {
        let mut bytes = encode_fixture(&OsuReplay { version: FIRST_LAZER_VERSION + 1, ..sample() });
        let json = br#"{
            "mods": [
                {"settings":{"speed_change":1.2e0},"acronym":"DT"},
                {"acronym":"CL"},
                {"acronym":"DA","settings":{"overall_difficulty":8.25}},
                {"acronym":"WU"},{"acronym":"WD"},{"acronym":"AS"},
                {"acronym":"HO"},{"acronym":"IN"},{"acronym":"NR"},
                {"acronym":"10K"},{"acronym":"SD"},{"acronym":"PF"},{"acronym":"SV2"}
            ],
            "statistics":{"perfect":70000,"great":2,"good":3,"ok":4,"meh":5,"miss":6,"combo_break":9},
            "maximum_statistics":{"perfect":70100,"ignore_hit":9},
            "client_version":"20260101"
        }"#;
        let mut blob = Vec::new();
        lzma_rs::lzma_compress(&mut json.as_slice(), &mut blob).unwrap();
        bytes.extend_from_slice(&(blob.len() as i32).to_le_bytes());
        bytes.extend_from_slice(&blob);

        let replay = parse_replay(&bytes, decode).unwrap();
        assert_eq!(replay.rate(), 1.2);
        assert_eq!(replay.mods, mods::DOUBLE_TIME | mods::SUDDEN_DEATH | mods::PERFECT | mods::SCORE_V2);
        assert_eq!(replay.overall_difficulty_override(), Some(8.25));
        assert!(replay.has_lazer_mod("CL"));
        assert!(replay.mod_names().contains(&"10K"));
        assert!(!replay.mod_names().contains(&"SD"));
        assert_eq!(replay.unsupported_mods(), ["WU", "WD", "AS", "HO", "IN", "NR"]);
        assert_eq!(replay.recorded_counts().as_array(), [70_000, 2, 3, 4, 5, 6]);
        let score = replay.lazer_score.unwrap();
        assert_eq!(score.statistics.unwrap()["combo_break"], 9);
        assert_eq!(score.maximum_statistics["perfect"], 70_100);
        assert_eq!(score.maximum_statistics["ignore_hit"], 9);
    }
}
