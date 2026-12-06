//! osu! `.osu` beatmap reader for osu!mania (`Mode: 3`) charts.
//!
//! Column = `floor(x / (512f / keys))`; hold notes have type bit 128 and their end time as
//! the first `:`-separated value of the sixth field. Converted (non-mania) beatmaps are
//! rejected: their judgement rules and column generation differ.

use crate::error::{Error, Result};
use crate::model::{Chart, ChartNote, Game, TimingPoint};
use crate::quaver::md5_hex;
use serde::{Deserialize, Serialize};

pub const MAX_OSU_BYTES: usize = 16 * 1024 * 1024;
const MAX_NOTES: usize = 200_000;
/// osu! shifts every object in beatmap format versions below 5 by this much (stable/lazer).
pub(super) const EARLY_VERSION_TIMING_OFFSET: i32 = 24;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsuBeatmapMeta {
    pub format_version: u32,
    pub overall_difficulty: f64,
    pub hp_drain: f64,
    pub audio_lead_in_ms: i32,
    pub preview_time_ms: Option<i32>,
    /// Exact song-time bounds indexed by the normalized chart note index.
    #[serde(default)]
    pub note_times: Vec<(f64, Option<f64>)>,
}

/// True when the bytes look like an `.osu` file (used to sniff lazer's hashed file store).
pub fn looks_like_osu(head: &[u8]) -> bool {
    let h = head.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(head);
    h.starts_with(b"osu file format v")
}

pub fn parse_beatmap(bytes: &[u8]) -> Result<(Chart, OsuBeatmapMeta)> {
    if bytes.len() > MAX_OSU_BYTES {
        return Err(Error::Format("beatmap is larger than 16 MiB".into()));
    }
    if !looks_like_osu(&bytes[..bytes.len().min(32)]) {
        return Err(Error::Format("not an osu! beatmap (missing 'osu file format' header)".into()));
    }
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default().trim_start_matches('\u{feff}');
    let format_version: u32 = first.trim().rsplit('v').next().and_then(|v| v.trim().parse().ok()).unwrap_or(14);

    let mut section = String::new();
    let mut mode = 0i32;
    let (mut title, mut title_unicode, mut artist, mut artist_unicode) = (String::new(), String::new(), String::new(), String::new());
    let (mut creator, mut version) = (String::new(), String::new());
    let (mut map_id, mut set_id) = (None, None);
    let (mut cs, mut od, mut hp) = (4.0f64, 5.0f64, 5.0f64);
    let mut audio_file = None;
    let mut background_file = None;
    let mut lead_in = 0i32;
    let mut preview = None;
    let mut timing_points = Vec::new();
    let mut raw_objects = Vec::new();
    let mut slider_multiplier = 1.4f64;
    let mut slider_timing = Vec::new();

    for raw in lines {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_string();
            continue;
        }
        match section.as_str() {
            "General" | "Metadata" | "Difficulty" => {
                let Some((k, v)) = line.split_once(':') else { continue };
                let v = v.trim();
                match k.trim() {
                    "Mode" => mode = v.parse().unwrap_or(0),
                    "AudioFilename" => audio_file = Some(v.to_string()).filter(|s| !s.is_empty()),
                    "AudioLeadIn" => lead_in = v.parse().unwrap_or(0),
                    "PreviewTime" => preview = v.parse::<i32>().ok().filter(|&p| p >= 0),
                    "Title" => title = v.to_string(),
                    "TitleUnicode" => title_unicode = v.to_string(),
                    "Artist" => artist = v.to_string(),
                    "ArtistUnicode" => artist_unicode = v.to_string(),
                    "Creator" => creator = v.to_string(),
                    "Version" => version = v.to_string(),
                    "BeatmapID" => map_id = v.parse::<i64>().ok().filter(|&id| id > 0),
                    "BeatmapSetID" => set_id = v.parse::<i64>().ok().filter(|&id| id > 0),
                    "CircleSize" => cs = v.parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(cs),
                    "SliderMultiplier" => {
                        slider_multiplier = v.parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(slider_multiplier).clamp(0.4, 3.6)
                    }
                    "OverallDifficulty" => od = v.parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(od).clamp(0.0, 10.0),
                    "HPDrainRate" => hp = v.parse().unwrap_or(hp),
                    _ => {}
                }
            }
            "Events" => {
                // Background: `0,0,"file.jpg",x,y`
                let parts: Vec<&str> = line.split(',').collect();
                if background_file.is_none() && parts.len() >= 3 && parts[0].trim() == "0" {
                    background_file = Some(parts[2].trim().trim_matches('"').to_string()).filter(|s| !s.is_empty());
                }
            }
            "TimingPoints" => {
                let parts: Vec<&str> = line.split(',').collect();
                if parts.len() < 2 {
                    continue;
                }
                let (Ok(t), Ok(beat_len)) = (parts[0].trim().parse::<f64>(), parts[1].trim().parse::<f64>()) else { continue };
                let uninherited = parts.get(6).map(|s| s.trim() != "0").unwrap_or(true);
                if t.is_finite() && beat_len.is_finite() {
                    slider_timing.push((t, beat_len, uninherited));
                }
                if uninherited && beat_len > 0.0 && beat_len.is_finite() && t.is_finite() {
                    timing_points.push(TimingPoint { start_ms: t, bpm: 60_000.0 / beat_len });
                }
            }
            "HitObjects" => {
                if raw_objects.len() >= MAX_NOTES {
                    return Err(Error::Format(format!("beatmap has more than {MAX_NOTES} objects")));
                }
                let parts: Vec<&str> = line.split(',').collect();
                if parts.len() < 4 {
                    continue;
                }
                let (Ok(x), Ok(t), Ok(kind)) =
                    (parts[0].trim().parse::<f32>(), parts[2].trim().parse::<f64>(), parts[3].trim().parse::<u32>())
                else {
                    continue;
                };
                if !x.is_finite() || !t.is_finite() {
                    continue;
                }
                let end = if kind & 1 != 0 {
                    ObjectEnd::Tap
                } else if kind & 2 != 0 {
                    let spans = parts.get(6).and_then(|p| p.trim().parse::<u32>().ok()).unwrap_or(1).max(1);
                    let length = parts.get(7).and_then(|p| p.trim().parse::<f64>().ok()).filter(|p| p.is_finite()).unwrap_or(0.0);
                    ObjectEnd::Slider { spans, length }
                } else if kind & (8 | 128) != 0 {
                    let end = parts
                        .get(5)
                        .and_then(|p| p.split(':').next())
                        .and_then(|p| p.trim().parse::<f64>().ok())
                        .filter(|p| p.is_finite())
                        .unwrap_or(t);
                    ObjectEnd::Hold(end.max(t))
                } else {
                    continue;
                };
                raw_objects.push((x, t, end));
            }
            _ => {}
        }
    }

    if mode != 3 {
        return Err(Error::Unsupported(format!("osu! beatmap mode {mode} is not osu!mania; converted beatmaps are not supported")));
    }
    let keys = cs.clamp(1.0, 18.0).round_ties_even() as u8;
    let shift = if format_version < 5 { EARLY_VERSION_TIMING_OFFSET as f64 } else { 0.0 };
    slider_timing.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut timing = slider_timing.into_iter().peekable();
    let (mut beat_len, mut velocity) = (1000.0, 1.0);
    let column = |x: f32| ((x / (512.0f32 / keys as f32)).floor() as i32).clamp(0, keys as i32 - 1) as u8 + 1;
    raw_objects.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| column(a.0).cmp(&column(b.0))));
    let mut note_times = Vec::with_capacity(raw_objects.len());
    let notes = raw_objects
        .into_iter()
        .enumerate()
        .map(|(index, (x, start, end))| {
            while timing.peek().is_some_and(|point| point.0 <= start) {
                let (_, len, uninherited) = timing.next().unwrap();
                if uninherited {
                    if len > 0.0 {
                        beat_len = len;
                    }
                    velocity = 1.0;
                } else {
                    velocity = if len < 0.0 { 100.0 / (-len).clamp(10.0, 1000.0) } else { 1.0 };
                }
            }
            let end = match end {
                ObjectEnd::Tap => None,
                ObjectEnd::Hold(end) => Some(end),
                ObjectEnd::Slider { spans, length } => {
                    Some(start + beat_len * length.max(0.0) * spans as f64 / (100.0 * slider_multiplier * velocity))
                }
            };
            let start = start + shift;
            let end = end.map(|end| end + shift);
            note_times.push((start, end));
            ChartNote { index, start_ms: start.round() as i32, end_ms: end.map(|end| end.round() as i32), lane: column(x), is_mine: false }
        })
        .collect();
    for p in &mut timing_points {
        p.start_ms += shift;
    }
    let pick = |plain: String, unicode: String| if plain.is_empty() { unicode } else { plain };
    let chart = Chart {
        game: Game::OsuMania,
        hash: md5_hex(bytes),
        title: pick(title, title_unicode),
        artist: pick(artist, artist_unicode),
        creator,
        difficulty_name: version,
        key_count: keys,
        has_scratch: false,
        audio_file,
        background_file,
        notes,
        timing_points,
        map_id,
        mapset_id: set_id,
    };
    Ok((
        chart,
        OsuBeatmapMeta {
            format_version,
            overall_difficulty: od,
            hp_drain: hp,
            audio_lead_in_ms: lead_in,
            preview_time_ms: preview,
            note_times,
        },
    ))
}

enum ObjectEnd {
    Tap,
    Hold(f64),
    Slider { spans: u32, length: f64 },
}

/// Fixture builder: a minimal osu!mania `.osu` (lane, start, optional end) for tests.
#[doc(hidden)]
pub fn sample_osu(keys: u8, od: f64, objects: &[(u8, i32, Option<i32>)]) -> String {
    let mut s = format!(
        "osu file format v14\n\n[General]\nAudioFilename: audio.mp3\nAudioLeadIn: 0\nMode: 3\n\n[Metadata]\nTitle:Test Song\nArtist:Tester\nCreator:mapper\nVersion:Hard\nBeatmapID:123\nBeatmapSetID:45\n\n[Difficulty]\nHPDrainRate:8\nCircleSize:{keys}\nOverallDifficulty:{od}\n\n[Events]\n0,0,\"bg.jpg\",0,0\n\n[TimingPoints]\n0,500,4,2,0,40,1,0\n\n[HitObjects]\n"
    );
    for &(lane, t, end) in objects {
        let x = ((lane as f64 - 0.5) * 512.0 / keys as f64).floor() as i32;
        match end {
            Some(e) => s.push_str(&format!("{x},192,{t},128,0,{e}:0:0:0:0:\n")),
            None => s.push_str(&format!("{x},192,{t},1,0,0:0:0:0:\n")),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mania_columns_holds_metadata_and_hash() {
        let text = sample_osu(7, 8.0, &[(1, 1000, None), (7, 1000, Some(1600)), (4, 1250, None)]);
        let (chart, meta) = parse_beatmap(text.as_bytes()).unwrap();
        assert_eq!(chart.game, Game::OsuMania);
        assert_eq!(chart.key_count, 7);
        assert_eq!(chart.title, "Test Song");
        assert_eq!(chart.difficulty_name, "Hard");
        assert_eq!(chart.background_file.as_deref(), Some("bg.jpg"));
        assert_eq!((chart.map_id, chart.mapset_id), (Some(123), Some(45)));
        assert_eq!(meta.overall_difficulty, 8.0);
        let lanes: Vec<u8> = chart.notes.iter().map(|n| n.lane).collect();
        assert_eq!(lanes, vec![1, 7, 4]);
        assert_eq!(chart.notes[1].end_ms, Some(1600));
        assert_eq!(chart.hash, md5_hex(text.as_bytes()));
        assert!((chart.dominant_bpm() - 120.0).abs() < 1e-9);
    }

    #[test]
    fn native_objects_keep_duration_and_clamp_difficulty() {
        let mut map = sample_osu(4, 12.0, &[]).replace("CircleSize:4", "CircleSize:4.5");
        map.push_str("256,192,1000.25,128,0,1000.25:0:0:0:0:\n");
        map.push_str("256,192,2000,8,0,2500\n");
        map.push_str("256,192,3000,2,0,L|356:192,2,140\n");
        map.push_str("256,192,4500,129,0,5000:0:0:0:0:\n");
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        assert_eq!(chart.key_count, 4);
        assert_eq!(meta.overall_difficulty, 10.0);
        assert_eq!(meta.note_times[0], (1000.25, Some(1000.25)));
        assert_eq!(chart.notes.iter().map(|n| n.end_ms).collect::<Vec<_>>(), [Some(1000), Some(2500), Some(4000), None]);
    }

    #[test]
    fn native_columns_are_computed_at_single_precision() {
        let mut map = sample_osu(3, -1.0, &[]);
        map.push_str("170.666665,192,1000,1,0,0:0:0:0:\n");
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        assert_eq!(chart.notes[0].lane, 2);
        assert_eq!(meta.overall_difficulty, 0.0);
    }

    #[test]
    fn rejects_converts_and_non_beatmaps() {
        let text = sample_osu(4, 8.0, &[(1, 1000, None)]).replace("Mode: 3", "Mode: 0");
        assert!(matches!(parse_beatmap(text.as_bytes()), Err(Error::Unsupported(_))));
        assert!(parse_beatmap(b"hello").is_err());
        assert!(looks_like_osu(b"\xEF\xBB\xBFosu file format v14"));
    }
}
