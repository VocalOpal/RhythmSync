//! osu! `.osu` beatmap reader for osu!mania (`Mode: 3`) charts.
//!
//! Column = `floor(x * keys / 512)`; hold notes have type bit 128 and their end time as
//! the first `:`-separated value of the sixth field. Converted (non-mania) beatmaps are
//! rejected: their judgement rules and column generation differ.

use crate::error::{Error, Result};
use crate::model::{Chart, ChartNote, Game, TimingPoint};
use crate::quaver::md5_hex;
use serde::{Deserialize, Serialize};

pub const MAX_OSU_BYTES: usize = 16 * 1024 * 1024;
const MAX_NOTES: usize = 200_000;
/// osu! shifts every object in beatmap format versions below 5 by this much (stable/lazer).
const EARLY_VERSION_TIMING_OFFSET: i32 = 24;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsuBeatmapMeta {
    pub format_version: u32,
    pub overall_difficulty: f64,
    pub hp_drain: f64,
    pub audio_lead_in_ms: i32,
    pub preview_time_ms: Option<i32>,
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
    let mut raw_objects: Vec<(f64, i32, u32, Option<i32>)> = Vec::new();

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
                    "CircleSize" => cs = v.parse().unwrap_or(cs),
                    "OverallDifficulty" => od = v.parse().unwrap_or(od),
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
                if uninherited && beat_len > 0.0 && t.is_finite() {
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
                let (Ok(x), Ok(t), Ok(kind)) = (parts[0].trim().parse::<f64>(), parts[2].trim().parse::<f64>(), parts[3].trim().parse::<u32>()) else {
                    continue;
                };
                let end = if kind & 128 != 0 {
                    parts.get(5).and_then(|p| p.split(':').next()).and_then(|e| e.trim().parse::<f64>().ok()).map(|e| e.round() as i32)
                } else {
                    None
                };
                raw_objects.push((x, t.round() as i32, kind, end));
            }
            _ => {}
        }
    }

    if mode != 3 {
        return Err(Error::Unsupported(format!(
            "osu! beatmap mode {mode} is not osu!mania; converted beatmaps are not supported"
        )));
    }
    let keys = cs.round();
    if !(1.0..=18.0).contains(&keys) {
        return Err(Error::Format(format!("implausible osu!mania key count {cs}")));
    }
    let keys = keys as u8;
    let shift = if format_version < 5 { EARLY_VERSION_TIMING_OFFSET } else { 0 };
    let mut notes: Vec<ChartNote> = raw_objects
        .into_iter()
        .map(|(x, t, _, end)| {
            let col = ((x * keys as f64 / 512.0).floor() as i64).clamp(0, keys as i64 - 1) as u8;
            ChartNote {
                index: 0,
                start_ms: t + shift,
                end_ms: end.map(|e| e + shift).filter(|&e| e > t + shift),
                lane: col + 1,
                is_mine: false,
            }
        })
        .collect();
    notes.sort_by_key(|n| (n.start_ms, n.lane));
    for (i, n) in notes.iter_mut().enumerate() {
        n.index = i;
    }
    for p in &mut timing_points {
        p.start_ms += shift as f64;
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
        OsuBeatmapMeta { format_version, overall_difficulty: od, hp_drain: hp, audio_lead_in_ms: lead_in, preview_time_ms: preview },
    ))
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
    fn rejects_converts_and_non_beatmaps() {
        let text = sample_osu(4, 8.0, &[(1, 1000, None)]).replace("Mode: 3", "Mode: 0");
        assert!(matches!(parse_beatmap(text.as_bytes()), Err(Error::Unsupported(_))));
        assert!(parse_beatmap(b"hello").is_err());
        assert!(looks_like_osu(b"\xEF\xBB\xBFosu file format v14"));
    }
}
