//! Clip a Quaver `.qua` chart to a focused training section, rebasing timing
//! points, slider velocities, and hit objects to match a sliced audio track.

use crate::error::{Error, Result};
use crate::quaver::qua::MAX_QUA_BYTES;
use yaml_rust2::yaml::Hash;
use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

#[derive(Debug, Clone)]
pub struct ClipOptions {
    /// Earliest hit object StartTime to keep (ms, song time; includes lead-in).
    pub keep_from_ms: i32,
    /// Latest hit object StartTime to keep (ms, song time).
    pub keep_to_ms: i32,
    /// Exact start timestamp (ms, song time) of the sliced audio file (t = 0 in the clip).
    pub audio_start_ms: f64,
    /// Exact duration (ms) of one sliced audio pass (used when `loops > 1`).
    pub audio_duration_ms: f64,
    /// Number of back-to-back passes (1..=3).
    pub loops: usize,
    /// Replacement `AudioFile` name inside the `.qp` package (None = keep original).
    pub audio_file: Option<String>,
    /// Label appended to Title / DifficultyName (e.g. `"0:42-1:02"` / `"Jacks"`).
    pub range_label: String,
    pub focus_label: String,
}

#[derive(Debug, Clone)]
pub struct ClippedQua {
    pub yaml: String,
    pub note_count: usize,
    pub title: String,
    pub difficulty_name: String,
}

fn key(k: &str) -> Yaml {
    Yaml::String(k.into())
}

fn val_f64(m: &Hash, k: &str) -> Option<f64> {
    m.get(&key(k)).and_then(|v| match v {
        Yaml::Integer(i) => Some(*i as f64),
        Yaml::Real(s) => s.parse::<f64>().ok(),
        _ => None,
    })
}

fn val_i32(m: &Hash, k: &str) -> Option<i32> {
    val_f64(m, k).map(|f| f.round() as i32)
}

fn set_str(m: &mut Hash, k: &str, v: impl Into<String>) {
    m.insert(key(k), Yaml::String(v.into()));
}

fn set_i64(m: &mut Hash, k: &str, v: i64) {
    m.insert(key(k), Yaml::Integer(v));
}

fn set_f64(m: &mut Hash, k: &str, v: f64) {
    let val = if (v - v.round()).abs() < 1e-4 {
        Yaml::Integer(v.round() as i64)
    } else {
        let rounded = (v * 100.0).round() / 100.0;
        if (rounded - rounded.round()).abs() < 1e-9 {
            Yaml::Integer(rounded.round() as i64)
        } else {
            Yaml::Real(format!("{rounded}"))
        }
    };
    m.insert(key(k), val);
}

/// Produce a standalone, Quaver-valid `.qua` YAML containing only the chosen
/// section (optionally repeated `loops` times), rebased so `audio_start_ms` -> `0 ms`.
pub fn clip_qua_yaml(raw_qua: &[u8], opts: &ClipOptions) -> Result<ClippedQua> {
    if raw_qua.len() > MAX_QUA_BYTES {
        return Err(Error::Format(format!(
            "chart exceeds {} MiB input limit",
            MAX_QUA_BYTES / (1024 * 1024)
        )));
    }
    let text = std::str::from_utf8(raw_qua)
        .map_err(|_| Error::Format("chart is not valid UTF-8".into()))?
        .trim_start_matches('\u{feff}');
    let docs = YamlLoader::load_from_str(text)
        .map_err(|e| Error::Format(format!("qua YAML: {e}")))?;
    let mut doc = docs
        .into_iter()
        .next()
        .ok_or_else(|| Error::Format("qua YAML: empty document".into()))?;
    let root = match &mut doc {
        Yaml::Hash(h) => h,
        _ => return Err(Error::Format("qua root must be a YAML mapping".into())),
    };

    let orig_title = root
        .get(&key("Title"))
        .and_then(Yaml::as_str)
        .unwrap_or("Untitled")
        .to_string();
    let orig_diff = root
        .get(&key("DifficultyName"))
        .and_then(Yaml::as_str)
        .unwrap_or("Normal")
        .to_string();
    let orig_tags = root
        .get(&key("Tags"))
        .and_then(Yaml::as_str)
        .unwrap_or("")
        .to_string();

    let loops = opts.loops.clamp(1, 3);
    let loop_tag = if loops > 1 { format!(" x{loops}") } else { String::new() };
    let new_title = format!("{orig_title} [Drill {}{loop_tag}]", opts.range_label);
    let new_diff = if opts.focus_label.trim().is_empty() {
        format!("{orig_diff} · Practice")
    } else {
        format!("{orig_diff} · {}", opts.focus_label.trim())
    };

    set_str(root, "Title", &new_title);
    set_str(root, "DifficultyName", &new_diff);
    set_str(root, "Creator", "RhythmSync");
    set_i64(root, "MapId", -1);
    set_i64(root, "MapSetId", -1);
    set_i64(root, "SongPreviewTime", 0);
    if let Some(af) = &opts.audio_file {
        set_str(root, "AudioFile", af);
    }
    let tags = if orig_tags.is_empty() {
        "rhythmsync, practice, drill".into()
    } else {
        format!("{orig_tags}, rhythmsync, practice, drill")
    };
    set_str(root, "Tags", tags);
    set_str(
        root,
        "Description",
        format!("RhythmSync training clip ({}, {loops}x) from {orig_title} [{orig_diff}].", opts.range_label),
    );

    let shift = opts.audio_start_ms;
    let clip_end_rel = (opts.keep_to_ms as f64 - shift).max(1.0);
    // Keep notes aligned with the actual audio loop duration when known so multi-pass
    // clips never drift relative to the repeated audio buffer.
    let loop_stride = if opts.audio_duration_ms > 0.0 {
        opts.audio_duration_ms
    } else {
        clip_end_rel + 500.0
    };

    // Helper: sort a timeline of YAML mappings by StartTime, carry active entry at `shift`
    // onto t = 0 (optionally inserting a default entry at t = 0 when looping so later passes
    // reset cleanly), and repeat across `loops` passes.
    let rebase_timeline = |seq: Option<&Yaml>, default_at_zero: Option<(&str, f64)>, always_need_first: bool| -> Vec<Yaml> {
        let mut orig: Vec<Hash> = seq
            .and_then(Yaml::as_vec)
            .map(|s| s.iter().filter_map(|v| v.as_hash().cloned()).collect())
            .unwrap_or_default();
        orig.sort_by(|a, b| {
            val_f64(a, "StartTime")
                .unwrap_or(0.0)
                .total_cmp(&val_f64(b, "StartTime").unwrap_or(0.0))
        });

        let mut base: Vec<Hash> = Vec::new();
        let mut active: Option<Hash> = None;
        for item in &orig {
            let t = val_f64(item, "StartTime").unwrap_or(0.0);
            if t <= shift + 0.5 {
                active = Some(item.clone());
            } else if t <= opts.keep_to_ms as f64 {
                let mut copy = item.clone();
                set_f64(&mut copy, "StartTime", t - shift);
                base.push(copy);
            }
        }
        if let Some(mut first) = active {
            set_f64(&mut first, "StartTime", 0.0);
            base.insert(0, first);
        } else if always_need_first && base.is_empty() {
            if let Some(mut first) = orig.first().cloned() {
                set_f64(&mut first, "StartTime", 0.0);
                base.push(first);
            }
        } else if let Some((field, default_val)) = default_at_zero {
            // If changes occur inside the clip and we repeat passes, insert a baseline reset
            // at t = 0 so pass 2+ does not inherit the end-of-pass multiplier from pass 1.
            if loops > 1 && !base.is_empty() {
                let mut reset = Hash::new();
                set_f64(&mut reset, "StartTime", 0.0);
                set_f64(&mut reset, field, default_val);
                base.insert(0, reset);
            }
        }

        let mut out: Vec<Yaml> = Vec::new();
        for pass in 0..loops {
            let off = pass as f64 * loop_stride;
            for item in &base {
                let mut m = item.clone();
                let t = val_f64(&m, "StartTime").unwrap_or(0.0);
                set_f64(&mut m, "StartTime", t + off);
                out.push(Yaml::Hash(m));
            }
        }
        out
    };

    let init_sv = val_f64(root, "InitialScrollVelocity").unwrap_or(1.0);

    // 1. Rebase TimingPoints: carry the active BPM at `audio_start_ms` onto t = 0.
    let out_tps = rebase_timeline(root.get(&key("TimingPoints")), None, true);
    root.insert(key("TimingPoints"), Yaml::Array(out_tps));

    // 2. Rebase SliderVelocities: carry active SV onto t = 0 and reset per pass when looping.
    let out_svs = rebase_timeline(
        root.get(&key("SliderVelocities")),
        Some(("Multiplier", init_sv)),
        false,
    );
    root.insert(key("SliderVelocities"), Yaml::Array(out_svs));

    // 2b. Rebase top-level ScrollSpeedFactors if present (modern Quaver .qua feature).
    if let Some(ssf_val) = root.get(&key("ScrollSpeedFactors")).cloned() {
        let out_ssfs = rebase_timeline(Some(&ssf_val), Some(("Multiplier", 1.0)), false);
        root.insert(key("ScrollSpeedFactors"), Yaml::Array(out_ssfs));
    }

    // 2c. Rebase per-group ScrollVelocities & ScrollSpeedFactors inside TimingGroups if present.
    if let Some(Yaml::Hash(tgs)) = root.get(&key("TimingGroups")).cloned() {
        let mut new_tgs = Hash::new();
        for (gk, gv) in tgs {
            if let Yaml::Hash(mut gm) = gv {
                let g_init_sv = val_f64(&gm, "InitialScrollVelocity").unwrap_or(init_sv);
                if let Some(g_svs) = gm.get(&key("ScrollVelocities")).cloned() {
                    let rebased = rebase_timeline(Some(&g_svs), Some(("Multiplier", g_init_sv)), false);
                    gm.insert(key("ScrollVelocities"), Yaml::Array(rebased));
                }
                if let Some(g_ssfs) = gm.get(&key("ScrollSpeedFactors")).cloned() {
                    let rebased = rebase_timeline(Some(&g_ssfs), Some(("Multiplier", 1.0)), false);
                    gm.insert(key("ScrollSpeedFactors"), Yaml::Array(rebased));
                }
                new_tgs.insert(gk, Yaml::Hash(gm));
            } else {
                new_tgs.insert(gk, gv);
            }
        }
        root.insert(key("TimingGroups"), Yaml::Hash(new_tgs));
    }

    // 3. Filter and rebase HitObjects (sorted by StartTime first).
    let mut orig_hos: Vec<Hash> = root
        .get(&key("HitObjects"))
        .and_then(Yaml::as_vec)
        .map(|s| s.iter().filter_map(|v| v.as_hash().cloned()).collect())
        .unwrap_or_default();
    orig_hos.sort_by_key(|ho| val_i32(ho, "StartTime").unwrap_or(0));

    let mut base_hos: Vec<Hash> = Vec::new();
    for ho in &orig_hos {
        let st = val_i32(ho, "StartTime").unwrap_or(0);
        if st < opts.keep_from_ms || st > opts.keep_to_ms {
            continue;
        }
        let new_st = ((st as f64 - shift).round() as i32).max(0);
        let mut copy = ho.clone();
        set_i64(&mut copy, "StartTime", new_st as i64);
        if let Some(end) = val_i32(ho, "EndTime") {
            if end > st {
                let clamped_end = end.min(opts.keep_to_ms);
                let new_end = ((clamped_end as f64 - shift).round() as i32).max(new_st);
                if new_end - new_st >= 40 {
                    set_i64(&mut copy, "EndTime", new_end as i64);
                } else {
                    // Too short after clamping at section end: turn into a clean tap note.
                    copy.remove(&key("EndTime"));
                }
            } else {
                // Malformed EndTime <= StartTime: drop EndTime so it doesn't shift into a corrupt LN.
                copy.remove(&key("EndTime"));
            }
        }
        base_hos.push(copy);
    }
    if base_hos.is_empty() {
        return Err(Error::Format(
            "Selected section has no hit objects. Widen the start/end range.".into(),
        ));
    }

    let mut out_hos: Vec<Yaml> = Vec::new();
    for pass in 0..loops {
        let off = (pass as f64 * loop_stride).round() as i64;
        for ho in &base_hos {
            let mut m = ho.clone();
            let st = val_i32(&m, "StartTime").unwrap_or(0) as i64;
            set_i64(&mut m, "StartTime", st + off);
            if let Some(end) = val_i32(&m, "EndTime") {
                if end > 0 {
                    set_i64(&mut m, "EndTime", end as i64 + off);
                }
            }
            out_hos.push(Yaml::Hash(m));
        }
    }
    let note_count = out_hos.len();
    root.insert(key("HitObjects"), Yaml::Array(out_hos));

    // Clear SoundEffects outside window so no stray audio effects trigger late.
    root.insert(key("SoundEffects"), Yaml::Array(Vec::new()));

    let mut emitted = String::new();
    YamlEmitter::new(&mut emitted)
        .dump(&doc)
        .map_err(|e| Error::Format(format!("serialise clipped qua: {e}")))?;
    let mut yaml = emitted
        .strip_prefix("---\n")
        .unwrap_or(&emitted)
        .to_string();
    if !yaml.ends_with('\n') {
        yaml.push('\n');
    }

    Ok(ClippedQua {
        yaml,
        note_count,
        title: new_title,
        difficulty_name: new_diff,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quaver::parse_chart;

    #[test]
    fn clips_rebases_clamps_lns_and_loops() {
        let raw = r#"
AudioFile: audio.mp3
Mode: Keys4
Title: Demo Song
Artist: Artist
Creator: Mapper
DifficultyName: Hard
MapId: 999
MapSetId: 123
TimingPoints:
- StartTime: 1000
  Bpm: 180
- StartTime: 12000
  Bpm: 200
SliderVelocities:
- StartTime: 5000
  Multiplier: 1.5
HitObjects:
- StartTime: 2000
  Lane: 1
- StartTime: 10000
  Lane: 2
- StartTime: 12500
  Lane: 3
  EndTime: 16000
- StartTime: 18000
  Lane: 4
"#;
        let clipped = clip_qua_yaml(
            raw.as_bytes(),
            &ClipOptions {
                keep_from_ms: 10000,
                keep_to_ms: 14000,
                audio_start_ms: 8500.0,
                audio_duration_ms: 7000.0,
                loops: 2,
                audio_file: Some("clip.mp3".into()),
                range_label: "0:10-0:14".into(),
                focus_label: "Jacks".into(),
            },
        )
        .unwrap();

        // Must re-parse cleanly through RhythmSync's own Quaver parser.
        let parsed = parse_chart(clipped.yaml.as_bytes()).unwrap();
        assert_eq!(parsed.key_count, 4);
        assert_eq!(parsed.notes.len(), 4); // 2 notes * 2 loops
        assert_eq!(parsed.notes[0].start_ms, 1500); // 10000 - 8500
        assert_eq!(parsed.notes[1].start_ms, 4000); // 12500 - 8500
        assert_eq!(parsed.notes[1].end_ms, Some(5500)); // clamped 14000 - 8500
        assert_eq!(parsed.notes[2].start_ms, 8500); // 1500 + 7000
        assert_eq!(parsed.notes[3].end_ms, Some(12500)); // 5500 + 7000
        assert_eq!(parsed.timing_points[0].start_ms, 0.0);
        assert_eq!(parsed.timing_points[0].bpm, 180.0);
        assert_eq!(parsed.map_id, None);
    }

    #[test]
    fn rebases_unsorted_points_resets_sv_on_loops_and_cleans_bad_lns() {
        let raw = r#"
AudioFile: audio.mp3
Mode: Keys4
Title: SV Edge
InitialScrollVelocity: 1.25
TimingPoints:
- StartTime: 12000
  Bpm: 200
- StartTime: 1000
  Bpm: 150
SliderVelocities:
- StartTime: 11500
  Multiplier: 0.5
ScrollSpeedFactors:
- StartTime: 11000
  Multiplier: 2.0
HitObjects:
- StartTime: 12000
  Lane: 2
  EndTime: 11000
- StartTime: 10000
  Lane: 1
"#;
        let clipped = clip_qua_yaml(
            raw.as_bytes(),
            &ClipOptions {
                keep_from_ms: 10000,
                keep_to_ms: 13000,
                audio_start_ms: 9000.0,
                audio_duration_ms: 5000.0,
                loops: 2,
                audio_file: Some("clip.mp3".into()),
                range_label: "0:10-0:13".into(),
                focus_label: "SV".into(),
            },
        )
        .unwrap();

        let docs = YamlLoader::load_from_str(&clipped.yaml).unwrap();
        let doc = &docs[0];
        let svs = doc["SliderVelocities"].as_vec().unwrap();
        // Should have reset to InitialScrollVelocity (1.25) at t=0 and t=5000, plus 0.5 at 2500 and 7500.
        assert_eq!(svs.len(), 4);
        assert_eq!(val_f64(svs[0].as_hash().unwrap(), "StartTime").unwrap(), 0.0);
        assert_eq!(val_f64(svs[0].as_hash().unwrap(), "Multiplier").unwrap(), 1.25);
        assert_eq!(val_f64(svs[2].as_hash().unwrap(), "StartTime").unwrap(), 5000.0);
        assert_eq!(val_f64(svs[2].as_hash().unwrap(), "Multiplier").unwrap(), 1.25);
        // Unsorted TimingPoints should carry 150 BPM onto t=0 (not 200 BPM).
        let tps = doc["TimingPoints"].as_vec().unwrap();
        assert_eq!(val_f64(tps[0].as_hash().unwrap(), "Bpm").unwrap(), 150.0);
        // Malformed EndTime <= StartTime must be dropped (not kept as an invalid LN).
        let parsed = parse_chart(clipped.yaml.as_bytes()).unwrap();
        assert!(parsed.notes.iter().all(|n| n.end_ms.is_none()));
    }
}
