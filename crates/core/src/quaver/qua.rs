//! Quaver `.qua` chart reader (YAML). Fields mirror `Quaver.API/Maps/Qua.cs`.
//! YamlDotNet omits default values, so every field has a default.

use crate::error::{Error, Result};
use crate::model::{Chart, ChartNote, Game, TimingPoint};
use md5::{Digest, Md5};
use yaml_rust2::parser::{Event, Parser};
use yaml_rust2::scanner::TScalarStyle;

pub const MAX_QUA_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_QUA_NOTES: usize = 250_000;
pub const MAX_QUA_TIMING_POINTS: usize = 100_000;

#[derive(Default)]
struct RawQua {
    audio_file: Option<String>,
    background_file: Option<String>,
    map_id: Option<i64>,
    map_set_id: Option<i64>,
    mode: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    creator: Option<String>,
    difficulty_name: Option<String>,
    has_scratch_key: bool,
    timing_points: Vec<RawTimingPoint>,
    hit_objects: Vec<RawHitObject>,
}

#[derive(Default)]
struct RawTimingPoint {
    start_time: f64,
    bpm: f64,
}

enum RawType {
    Num(i64),
    Name(String),
}

#[derive(Default)]
struct RawHitObject {
    start_time: i32,
    lane: i32,
    end_time: i32,
    kind: Option<RawType>,
}

fn next_event(parser: &mut Parser<std::str::Chars<'_>>) -> Result<Event> {
    parser
        .next_token()
        .map(|(ev, _)| ev)
        .map_err(|e| Error::Format(format!("qua YAML: {e}")))
}

fn is_yaml_null(val: &str, style: TScalarStyle) -> bool {
    style == TScalarStyle::Plain
        && (val.is_empty() || val == "~" || val.eq_ignore_ascii_case("null"))
}

fn skip_event_value(first: Event, parser: &mut Parser<std::str::Chars<'_>>) -> Result<()> {
    let mut depth: usize = match first {
        Event::MappingStart(..) | Event::SequenceStart(..) => 1,
        Event::Scalar(..) | Event::Alias(..) | Event::Nothing => return Ok(()),
        other => {
            return Err(Error::Format(format!(
                "qua YAML: unexpected token {other:?} in value"
            )));
        }
    };
    while depth > 0 {
        match next_event(parser)? {
            Event::MappingStart(..) | Event::SequenceStart(..) => depth += 1,
            Event::MappingEnd | Event::SequenceEnd => depth -= 1,
            Event::StreamEnd | Event::DocumentEnd => {
                return Err(Error::Format("qua YAML: unexpected end of document".into()));
            }
            _ => {}
        }
    }
    Ok(())
}

fn read_opt_string(parser: &mut Parser<std::str::Chars<'_>>) -> Result<Option<String>> {
    match next_event(parser)? {
        Event::Scalar(v, style, _, _) => {
            if is_yaml_null(&v, style) {
                Ok(None)
            } else {
                Ok(Some(v))
            }
        }
        other => Err(Error::Format(format!("qua YAML: expected string scalar, got {other:?}"))),
    }
}

fn read_opt_i64(parser: &mut Parser<std::str::Chars<'_>>) -> Result<Option<i64>> {
    match next_event(parser)? {
        Event::Scalar(v, style, _, _) => {
            if is_yaml_null(&v, style) {
                Ok(None)
            } else {
                v.trim()
                    .parse::<i64>()
                    .map(Some)
                    .map_err(|e| Error::Format(format!("qua YAML: invalid integer {v:?}: {e}")))
            }
        }
        other => Err(Error::Format(format!("qua YAML: expected integer scalar, got {other:?}"))),
    }
}

fn read_i32_default(parser: &mut Parser<std::str::Chars<'_>>) -> Result<i32> {
    match next_event(parser)? {
        Event::Scalar(v, style, _, _) => {
            if is_yaml_null(&v, style) {
                Ok(0)
            } else {
                v.trim()
                    .parse::<i32>()
                    .map_err(|e| Error::Format(format!("qua YAML: invalid integer {v:?}: {e}")))
            }
        }
        other => Err(Error::Format(format!("qua YAML: expected integer scalar, got {other:?}"))),
    }
}

fn read_f64_default(parser: &mut Parser<std::str::Chars<'_>>) -> Result<f64> {
    match next_event(parser)? {
        Event::Scalar(v, style, _, _) => {
            if is_yaml_null(&v, style) {
                Ok(0.0)
            } else {
                match v.trim() {
                    ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => Ok(f64::INFINITY),
                    "-.inf" | "-.Inf" | "-.INF" => Ok(f64::NEG_INFINITY),
                    ".nan" | ".NaN" | ".NAN" => Ok(f64::NAN),
                    s => s
                        .parse::<f64>()
                        .map_err(|e| Error::Format(format!("qua YAML: invalid float {v:?}: {e}"))),
                }
            }
        }
        other => Err(Error::Format(format!("qua YAML: expected float scalar, got {other:?}"))),
    }
}

fn read_bool_default(parser: &mut Parser<std::str::Chars<'_>>) -> Result<bool> {
    match next_event(parser)? {
        Event::Scalar(v, style, _, _) => {
            if is_yaml_null(&v, style) {
                Ok(false)
            } else if v.eq_ignore_ascii_case("true") {
                Ok(true)
            } else if v.eq_ignore_ascii_case("false") {
                Ok(false)
            } else {
                Err(Error::Format(format!("qua YAML: invalid boolean {v:?}")))
            }
        }
        other => Err(Error::Format(format!("qua YAML: expected boolean scalar, got {other:?}"))),
    }
}

fn read_timing_points(parser: &mut Parser<std::str::Chars<'_>>) -> Result<Vec<RawTimingPoint>> {
    match next_event(parser)? {
        Event::Scalar(v, style, _, _) if is_yaml_null(&v, style) => return Ok(Vec::new()),
        Event::SequenceStart(..) => {}
        other => {
            return Err(Error::Format(format!(
                "qua YAML: expected TimingPoints sequence, got {other:?}"
            )));
        }
    }
    let mut items = Vec::new();
    loop {
        match next_event(parser)? {
            Event::SequenceEnd => return Ok(items),
            Event::MappingStart(..) => {
                if items.len() >= MAX_QUA_TIMING_POINTS {
                    return Err(Error::Format(format!(
                        "chart exceeds {MAX_QUA_TIMING_POINTS} timing points"
                    )));
                }
                let mut tp = RawTimingPoint::default();
                loop {
                    match next_event(parser)? {
                        Event::MappingEnd => break,
                        Event::Scalar(key, _, _, _) => match key.as_str() {
                            "StartTime" => tp.start_time = read_f64_default(parser)?,
                            "Bpm" => tp.bpm = read_f64_default(parser)?,
                            _ => {
                                let v = next_event(parser)?;
                                skip_event_value(v, parser)?;
                            }
                        },
                        other => {
                            skip_event_value(other, parser)?;
                            let v = next_event(parser)?;
                            skip_event_value(v, parser)?;
                        }
                    }
                }
                items.push(tp);
            }
            other => {
                return Err(Error::Format(format!(
                    "qua YAML: expected mapping in TimingPoints, got {other:?}"
                )));
            }
        }
    }
}

fn read_hit_objects(parser: &mut Parser<std::str::Chars<'_>>) -> Result<Vec<RawHitObject>> {
    match next_event(parser)? {
        Event::Scalar(v, style, _, _) if is_yaml_null(&v, style) => return Ok(Vec::new()),
        Event::SequenceStart(..) => {}
        other => {
            return Err(Error::Format(format!(
                "qua YAML: expected HitObjects sequence, got {other:?}"
            )));
        }
    }
    let mut items = Vec::new();
    loop {
        match next_event(parser)? {
            Event::SequenceEnd => return Ok(items),
            Event::MappingStart(..) => {
                if items.len() >= MAX_QUA_NOTES {
                    return Err(Error::Format(format!(
                        "chart exceeds {MAX_QUA_NOTES} hit objects"
                    )));
                }
                let mut ho = RawHitObject::default();
                loop {
                    match next_event(parser)? {
                        Event::MappingEnd => break,
                        Event::Scalar(key, _, _, _) => match key.as_str() {
                            "StartTime" => ho.start_time = read_i32_default(parser)?,
                            "Lane" => ho.lane = read_i32_default(parser)?,
                            "EndTime" => ho.end_time = read_i32_default(parser)?,
                            "Type" => match next_event(parser)? {
                                Event::Scalar(v, style, _, _) => {
                                    if is_yaml_null(&v, style) {
                                        ho.kind = None;
                                    } else if style == TScalarStyle::Plain {
                                        if let Ok(n) = v.trim().parse::<i64>() {
                                            ho.kind = Some(RawType::Num(n));
                                        } else {
                                            ho.kind = Some(RawType::Name(v));
                                        }
                                    } else {
                                        ho.kind = Some(RawType::Name(v));
                                    }
                                }
                                other => {
                                    return Err(Error::Format(format!(
                                        "qua YAML: expected scalar for HitObject.Type, got {other:?}"
                                    )));
                                }
                            },
                            _ => {
                                let v = next_event(parser)?;
                                skip_event_value(v, parser)?;
                            }
                        },
                        other => {
                            skip_event_value(other, parser)?;
                            let v = next_event(parser)?;
                            skip_event_value(v, parser)?;
                        }
                    }
                }
                items.push(ho);
            }
            other => {
                return Err(Error::Format(format!(
                    "qua YAML: expected mapping in HitObjects, got {other:?}"
                )));
            }
        }
    }
}

fn parse_raw_qua(text: &str) -> Result<RawQua> {
    let mut parser = Parser::new_from_str(text);
    loop {
        match next_event(&mut parser)? {
            Event::StreamStart | Event::DocumentStart => continue,
            Event::MappingStart(..) => break,
            Event::StreamEnd | Event::DocumentEnd => {
                return Err(Error::Format("qua YAML: empty document".into()));
            }
            other => {
                return Err(Error::Format(format!(
                    "qua YAML: expected root mapping, got {other:?}"
                )));
            }
        }
    }

    let mut raw = RawQua::default();
    loop {
        match next_event(&mut parser)? {
            Event::MappingEnd => break,
            Event::Scalar(key, _, _, _) => match key.as_str() {
                "AudioFile" => raw.audio_file = read_opt_string(&mut parser)?,
                "BackgroundFile" => raw.background_file = read_opt_string(&mut parser)?,
                "MapId" => raw.map_id = read_opt_i64(&mut parser)?,
                "MapSetId" => raw.map_set_id = read_opt_i64(&mut parser)?,
                "Mode" => raw.mode = read_opt_string(&mut parser)?,
                "Title" => raw.title = read_opt_string(&mut parser)?,
                "Artist" => raw.artist = read_opt_string(&mut parser)?,
                "Creator" => raw.creator = read_opt_string(&mut parser)?,
                "DifficultyName" => raw.difficulty_name = read_opt_string(&mut parser)?,
                "HasScratchKey" => raw.has_scratch_key = read_bool_default(&mut parser)?,
                "TimingPoints" => raw.timing_points = read_timing_points(&mut parser)?,
                "HitObjects" => raw.hit_objects = read_hit_objects(&mut parser)?,
                _ => {
                    let v = next_event(&mut parser)?;
                    skip_event_value(v, &mut parser)?;
                }
            },
            other => {
                skip_event_value(other, &mut parser)?;
                let v = next_event(&mut parser)?;
                skip_event_value(v, &mut parser)?;
            }
        }
    }
    Ok(raw)
}

pub fn md5_hex(bytes: &[u8]) -> String {
    let d = Md5::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// Quaver `GameMode` name -> key count.
pub fn key_count_for_mode(mode: &str) -> Option<u8> {
    let n: u8 = mode.strip_prefix("Keys")?.parse().ok()?;
    (1..=10).contains(&n).then_some(n)
}

/// Quaver `GameMode` numeric value (as stored in replays) -> key count.
pub fn key_count_for_mode_id(id: i32) -> Option<u8> {
    Some(match id {
        1 => 4,
        2 => 7,
        3 => 1,
        4 => 2,
        5 => 3,
        6 => 5,
        7 => 6,
        8 => 8,
        9 => 9,
        10 => 10,
        _ => return None,
    })
}

pub fn parse_chart(bytes: &[u8]) -> Result<Chart> {
    if bytes.len() > MAX_QUA_BYTES {
        return Err(Error::Format(format!(
            "chart exceeds {} MiB input limit",
            MAX_QUA_BYTES / (1024 * 1024)
        )));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| Error::Format("chart is not valid UTF-8".into()))?;
    let text = text.trim_start_matches('\u{feff}');
    let raw = parse_raw_qua(text)?;
    let mode = raw
        .mode
        .as_deref()
        .ok_or_else(|| Error::Format("qua has no Mode".into()))?;
    let base_keys =
        key_count_for_mode(mode).ok_or_else(|| Error::Unsupported(format!("mode {mode}")))?;
    let key_count = base_keys + u8::from(raw.has_scratch_key);
    if raw.hit_objects.is_empty() {
        return Err(Error::Format("chart has no hit objects".into()));
    }

    let mut objs: Vec<(i32, i32, i32, bool)> = Vec::with_capacity(raw.hit_objects.len());
    for h in &raw.hit_objects {
        if h.lane < 1 || h.lane > key_count as i32 {
            return Err(Error::Format(format!(
                "hit object at {} has lane {} outside 1..={key_count}",
                h.start_time, h.lane
            )));
        }
        let is_mine = match &h.kind {
            Some(RawType::Num(n)) => *n == 1,
            Some(RawType::Name(s)) => s.eq_ignore_ascii_case("mine"),
            None => false,
        };
        objs.push((h.start_time, h.end_time, h.lane, is_mine));
    }
    // Quaver sorts with a stable sort on StartTime.
    objs.sort_by_key(|o| o.0);

    let notes = objs
        .into_iter()
        .enumerate()
        .map(|(index, (s, e, lane, is_mine))| ChartNote {
            index,
            start_ms: s,
            end_ms: (e > 0).then_some(e),
            lane: lane as u8,
            is_mine,
        })
        .collect();

    let mut tps: Vec<TimingPoint> = raw
        .timing_points
        .iter()
        .filter(|t| t.bpm.is_finite() && t.bpm > 0.0)
        .map(|t| TimingPoint {
            start_ms: t.start_time,
            bpm: t.bpm,
        })
        .collect();
    tps.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));

    Ok(Chart {
        game: Game::Quaver,
        hash: md5_hex(bytes),
        title: raw.title.unwrap_or_default(),
        artist: raw.artist.unwrap_or_default(),
        creator: raw.creator.unwrap_or_default(),
        difficulty_name: raw.difficulty_name.unwrap_or_default(),
        key_count,
        has_scratch: raw.has_scratch_key,
        audio_file: raw.audio_file,
        background_file: raw.background_file.filter(|s| !s.trim().is_empty()),
        notes,
        timing_points: tps,
        map_id: raw.map_id.filter(|&i| i > 0),
        mapset_id: raw.map_set_id.filter(|&i| i > 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_chart_over_16_mib() {
        let mut bytes = b"Mode: Keys4\nHitObjects:\n- Lane: 1\n".to_vec();
        bytes.resize(16 * 1024 * 1024 + 1, b' ');
        let err = parse_chart(&bytes).err().expect("oversized chart accepted").to_string();
        assert!(err.contains("16 MiB"), "{err}");
    }

    #[test]
    fn rejects_chart_with_more_than_250000_hit_objects() {
        let mut yaml = String::from("Mode: Keys4\nHitObjects:\n");
        yaml.push_str(&"- Lane: 1\n".repeat(250_001));
        let err = parse_chart(yaml.as_bytes()).err().expect("excess hit objects accepted").to_string();
        assert!(err.contains("250000 hit objects"), "{err}");
    }

    #[test]
    fn rejects_chart_with_more_than_100000_timing_points() {
        let mut yaml = String::from("Mode: Keys4\nHitObjects:\n- Lane: 1\nTimingPoints:\n");
        yaml.push_str(&"- Bpm: 120\n".repeat(100_001));
        let err = parse_chart(yaml.as_bytes()).err().expect("excess timing points accepted").to_string();
        assert!(err.contains("100000 timing points"), "{err}");
    }

    #[test]
    fn parses_minimal_chart_with_omitted_defaults() {
        let y = "Mode: Keys4\nTitle: T\nTimingPoints:\n- Bpm: 120\nHitObjects:\n- Lane: 1\n- StartTime: 500\n  Lane: 2\n  EndTime: 900\n- StartTime: 250\n  Lane: 4\n  Type: Mine\n";
        let c = parse_chart(y.as_bytes()).unwrap();
        assert_eq!(c.key_count, 4);
        assert_eq!(c.notes.len(), 3);
        assert_eq!(c.notes[0].start_ms, 0); // StartTime omitted => 0
        assert!(c.notes[1].is_mine && c.notes[1].start_ms == 250); // sorted
        assert_eq!(c.notes[2].end_ms, Some(900));
        assert_eq!(c.timing_points[0].start_ms, 0.0);
    }

    #[test]
    fn rejects_bad_lane_and_garbage() {
        assert!(parse_chart(b"Mode: Keys4\nHitObjects:\n- Lane: 9\n").is_err());
        assert!(parse_chart(b"\x00\x01\x02").is_err());
        assert!(parse_chart(b"Mode: Keys4\nHitObjects: []\n").is_err());
    }
}
