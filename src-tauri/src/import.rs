//! Import pipeline: discover game files, preserve originals, reconstruct, analyse, store.

use crate::db::now_ms;
use rhythm_core::analysis::{analyse_with_inputs, attach_context, AnalysedEvent, SessionAnalysis};
use rhythm_core::model::{Chart, ValidationStatus, ANALYSIS_VERSION, PARSER_VERSION};
use rhythm_core::patterns::classify;
use rhythm_core::quaver::{self, mods, qr::MAX_QR_BYTES, qua::MAX_QUA_BYTES, QuaverReplay};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub struct Store {
    pub conn: Connection,
    pub data_dir: PathBuf,
    pub generation: u64,
}

impl Store {
    pub fn new(conn: Connection, data_dir: PathBuf) -> Self {
        Self {
            conn,
            data_dir,
            generation: 0,
        }
    }

    pub fn originals(&self) -> PathBuf {
        self.data_dir.join("originals")
    }
}

#[derive(Debug, Default, Serialize, Clone)]
pub struct ImportReport {
    pub scanned: usize,
    pub imported: usize,
    pub duplicates: usize,
    pub verified: usize,
    pub approximate: usize,
    pub mismatch: usize,
    pub unsupported: usize,
    pub chart_missing: usize,
    pub errors: Vec<String>,
}

pub(crate) fn sha256(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn file_size_error(max_bytes: usize) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("file exceeds {} MiB input limit", max_bytes / (1024 * 1024)),
    )
}

pub(crate) fn read_quaver_file(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len > max_bytes as u64 {
        return Err(file_size_error(max_bytes));
    }
    let mut bytes = Vec::with_capacity(len as usize);
    // The file may grow after the metadata check.
    file.take(max_bytes as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(file_size_error(max_bytes));
    }
    Ok(bytes)
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    walk_depth(dir, ext, 0, out);
}

fn walk_depth(dir: &Path, ext: &str, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 {
        return;
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                walk_depth(&p, ext, depth + 1, out);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)) {
                out.push(p);
            }
        }
    }
}

/// Resolve a chart-relative asset path (audio/background) and ensure it stays strictly
/// inside `base_dir` (blocking absolute paths, `..` traversal, and escaping symlinks).
pub fn safe_child_path(base_dir: &Path, rel: &str) -> Option<PathBuf> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rel_path = Path::new(trimmed);
    if rel_path.is_absolute() {
        return None;
    }
    for comp in rel_path.components() {
        match comp {
            std::path::Component::Normal(_) | std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    let base_canon = base_dir.canonicalize().ok()?;
    let cand = base_dir.join(rel_path).canonicalize().ok()?;
    (cand.starts_with(&base_canon) && cand.is_file()).then_some(cand)
}

pub fn is_practice_chart(chart: &Chart) -> bool {
    chart.creator == "RhythmSync"
        && chart.map_id.is_none()
        && chart.mapset_id.is_none()
        && chart.title.contains("[Drill ")
}

// ---------------------------------------------------------------------------
// Quaver discovery
// ---------------------------------------------------------------------------

fn is_quaver_dir(p: &Path) -> bool {
    p.join("Quaver.exe").exists() || (p.join("Songs").is_dir() && p.join("Data").is_dir())
}

/// Find Quaver via Steam's library list (cached per process so we never spawn `reg` repeatedly).
pub fn detect_quaver_dir() -> Option<PathBuf> {
    static DETECTED: OnceLock<Option<PathBuf>> = OnceLock::new();
    DETECTED
        .get_or_init(|| {
            let mut steam_roots: Vec<PathBuf> = vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"C:\Program Files\Steam"),
            ];
            #[cfg(windows)]
            if let Ok(out) = std::process::Command::new("reg")
                .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
                .output()
            {
                let s = String::from_utf8_lossy(&out.stdout);
                if let Some(line) = s.lines().find(|l| l.contains("SteamPath")) {
                    if let Some(v) = line.split("REG_SZ").nth(1) {
                        steam_roots.insert(0, PathBuf::from(v.trim().replace('/', "\\")));
                    }
                }
            }
            let mut libraries: Vec<PathBuf> = Vec::new();
            for root in &steam_roots {
                libraries.push(root.clone());
                if let Ok(vdf) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
                    for line in vdf.lines() {
                        let t = line.trim();
                        if t.starts_with("\"path\"") {
                            if let Some(p) = t.split('"').nth(3) {
                                libraries.push(PathBuf::from(p.replace("\\\\", "\\")));
                            }
                        }
                    }
                }
            }
            libraries
                .into_iter()
                .map(|l| l.join("steamapps").join("common").join("Quaver"))
                .find(|p| is_quaver_dir(p))
        })
        .clone()
}

pub fn snapshot_quaver_settings(conn: &Connection, dir: &Path) {
    let Some(cfg) = crate::system::read_quaver_config(dir) else { return };
    let audio = cfg.global_audio_offset;
    let visual = cfg.visual_offset;
    let raw = serde_json::json!({
        "GlobalAudioOffset": cfg.global_audio_offset,
        "VisualOffset": cfg.visual_offset,
        "ScrollSpeed4K": cfg.scroll_speed_4k,
        "ScrollSpeed7K": cfg.scroll_speed_7k,
        "Skin": cfg.skin,
        "BackgroundBrightness": cfg.background_brightness,
        "VolumeEffect": cfg.volume_effect,
        "VolumeGlobal": cfg.volume_global,
        "FpsLimiterType": cfg.fps_limiter_type,
        "CustomFpsLimit": cfg.custom_fps_limit,
        "SmoothAudioTimingGameplay": cfg.smooth_audio_timing,
    })
    .to_string();
    let last: Option<String> = conn
        .query_row(
            "SELECT raw_json FROM game_settings_snapshots WHERE game='quaver' ORDER BY captured_at DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if last.as_deref() != Some(raw.as_str()) {
        let _ = conn.execute(
            "INSERT INTO game_settings_snapshots(game, captured_at, audio_offset_ms, visual_offset_ms, raw_json) VALUES ('quaver', ?1, ?2, ?3, ?4)",
            params![now_ms(), audio, visual, raw],
        );
    }
}

struct QuaverDbMeta {
    local_offset: Option<i64>,
    online_offset: Option<i64>,
    difficulty: Option<f64>,
}

fn quaver_db_meta(dir: Option<&Path>, md5: &str) -> Option<QuaverDbMeta> {
    let db = dir?.join("quaver.db");
    let c = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    c.query_row(
        "SELECT LocalOffset, OnlineOffset, Difficulty10X FROM Map WHERE Md5Checksum = ?1 LIMIT 1",
        [md5],
        |r| Ok(QuaverDbMeta { local_offset: r.get(0).ok(), online_offset: r.get(1).ok(), difficulty: r.get(2).ok() }),
    )
    .ok()
}

/// Look up exact per-play `ScrollSpeed` (e.g. `293` = 29.3) from Quaver's own `Score` table.
fn quaver_db_score_scroll_speed(dir: Option<&Path>, replay_path: &Path, map_md5: &str, accuracy: f32) -> Option<i64> {
    let db = dir?.join("quaver.db");
    let c = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    // 1. Exact Score.Id match when imported from Quaver/Data/r/<id>.qr
    if let Some(stem) = replay_path.file_stem().and_then(|s| s.to_str()) {
        if let Ok(score_id) = stem.parse::<i64>() {
            if let Ok(spd) = c.query_row(
                "SELECT ScrollSpeed FROM Score WHERE Id = ?1 AND MapMd5 = ?2",
                params![score_id, map_md5],
                |r| r.get::<_, i64>(0),
            ) {
                if spd > 0 {
                    return Some(spd);
                }
            }
        }
    }
    // 2. Fallback: closest Accuracy match for the same MapMd5 within 0.05%.
    c.query_row(
        "SELECT ScrollSpeed FROM Score WHERE MapMd5 = ?1 AND ABS(Accuracy - ?2) < 0.05 ORDER BY ABS(Accuracy - ?2) ASC, Id DESC LIMIT 1",
        params![map_md5, accuracy as f64],
        |r| r.get::<_, i64>(0),
    )
    .ok()
    .filter(|&s| s > 0)
}

#[derive(Default)]
struct PlaySettingsSnapshot {
    offset_ms: Option<i64>,
    visual_offset_ms: Option<i64>,
    offset_source: Option<&'static str>,
    scroll_speed_4k: Option<i64>,
    scroll_speed_7k: Option<i64>,
    skin: Option<String>,
    fps_limit: Option<i64>,
    volume_effect: Option<i64>,
    bg_dim: Option<i64>,
}

fn parse_snapshot_row(offset: Option<i64>, raw_json: &str, src: &'static str) -> PlaySettingsSnapshot {
    let v: serde_json::Value = serde_json::from_str(raw_json).unwrap_or(serde_json::Value::Null);
    let fps_limit = match v["FpsLimiterType"].as_str() {
        Some("Unlimited") => Some(0),
        Some("Limited") => Some(240),
        Some("Vsync") | Some("WaylandVsync") => None,
        _ => v["CustomFpsLimit"].as_i64(),
    };
    PlaySettingsSnapshot {
        offset_ms: offset,
        visual_offset_ms: v["VisualOffset"].as_i64(),
        offset_source: Some(src),
        scroll_speed_4k: v["ScrollSpeed4K"].as_i64(),
        scroll_speed_7k: v["ScrollSpeed7K"].as_i64(),
        skin: v["Skin"].as_str().map(String::from),
        fps_limit,
        volume_effect: v["VolumeEffect"].as_i64(),
        bg_dim: v["BackgroundBrightness"].as_i64(),
    }
}

fn settings_at(conn: &Connection, played_at: i64) -> PlaySettingsSnapshot {
    let before: Option<(Option<i64>, String)> = conn
        .query_row(
            "SELECT audio_offset_ms, raw_json FROM game_settings_snapshots WHERE game='quaver' AND captured_at <= ?1 ORDER BY captured_at DESC LIMIT 1",
            [played_at],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    if let Some((off, raw)) = before {
        return parse_snapshot_row(off, &raw, "snapshot");
    }
    let first: Option<(Option<i64>, String)> = conn
        .query_row(
            "SELECT audio_offset_ms, raw_json FROM game_settings_snapshots WHERE game='quaver' ORDER BY captured_at ASC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    match first {
        Some((off, raw)) => parse_snapshot_row(off, &raw, "assumed_current"),
        None => PlaySettingsSnapshot::default(),
    }
}

/// Refresh per-map LocalOffset/OnlineOffset/Difficulty from quaver.db and backfill
/// missing `scroll_speed` / `frame_quant_ms` on existing plays (single transaction, diff-only updates).
pub fn backfill_quaver_metadata(store: &Store, quaver_dir: Option<&Path>) {
    let qconn = quaver_dir.and_then(|dir| {
        let db = dir.join("quaver.db");
        Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()
    });
    let tx = store.conn.unchecked_transaction().ok();
    if let Some(ref qconn) = qconn {
        let chart_rows: Vec<(i64, String, Option<i64>, Option<i64>, Option<f64>)> = store
            .conn
            .prepare("SELECT id, hash, local_offset_ms, online_offset_ms, game_difficulty FROM charts WHERE game='quaver'")
            .ok()
            .map(|mut st| {
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                    .ok()
                    .map(|it| it.flatten().collect())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        for (cid, hash, cur_loc, cur_onl, cur_diff) in chart_rows {
            if let Ok((loc, onl, diff)) = qconn.query_row(
                "SELECT LocalOffset, OnlineOffset, Difficulty10X FROM Map WHERE Md5Checksum = ?1 LIMIT 1",
                [&hash],
                |r| Ok((r.get::<_, Option<i64>>(0).ok().flatten(), r.get::<_, Option<i64>>(1).ok().flatten(), r.get::<_, Option<f64>>(2).ok().flatten())),
            ) {
                let next_diff = diff.or(cur_diff);
                if loc != cur_loc || onl != cur_onl || next_diff != cur_diff {
                    let _ = store.conn.execute(
                        "UPDATE charts SET local_offset_ms=?2, online_offset_ms=?3, game_difficulty=COALESCE(?4, game_difficulty) WHERE id=?1",
                        params![cid, loc, onl, diff],
                    );
                }
            }
        }
    }

    // Backfill plays missing scroll_speed or frame_quant_ms.
    let rows: Vec<(i64, i64, String, String, String, Option<i64>, Option<f64>)> = store
        .conn
        .prepare(
            "SELECT p.id, p.source_file_id, sf.original_path, p.chart_hash, p.recorded_json, p.scroll_speed, p.frame_quant_ms
             FROM plays p JOIN source_files sf ON sf.id = p.source_file_id
             WHERE p.game='quaver' AND (p.scroll_speed IS NULL OR p.frame_quant_ms IS NULL)",
        )
        .ok()
        .map(|mut st| {
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
                .ok()
                .map(|it| it.flatten().collect())
                .unwrap_or_default()
        })
        .unwrap_or_default();

    for (pid, src_id, orig_path, chart_hash, rec_json, cur_spd, cur_quant) in rows {
        let mut spd = cur_spd;
        if spd.is_none() {
            if let Some(ref qc) = qconn {
                let acc = serde_json::from_str::<serde_json::Value>(&rec_json)
                    .ok()
                    .and_then(|v| v["accuracy"].as_f64())
                    .unwrap_or(0.0) as f32;
                let p = Path::new(&orig_path);
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    if let Ok(score_id) = stem.parse::<i64>() {
                        if let Ok(s) = qc.query_row(
                            "SELECT ScrollSpeed FROM Score WHERE Id = ?1 AND MapMd5 = ?2",
                            params![score_id, &chart_hash],
                            |r| r.get::<_, i64>(0),
                        ) {
                            if s > 0 {
                                spd = Some(s);
                            }
                        }
                    }
                }
                if spd.is_none() {
                    spd = qc
                        .query_row(
                            "SELECT ScrollSpeed FROM Score WHERE MapMd5 = ?1 AND ABS(Accuracy - ?2) < 0.05 ORDER BY ABS(Accuracy - ?2) ASC, Id DESC LIMIT 1",
                            params![&chart_hash, acc as f64],
                            |r| r.get::<_, i64>(0),
                        )
                        .ok()
                        .filter(|&s| s > 0);
                }
            }
        }
        let mut quant = cur_quant;
        if quant.is_none() {
            if let Some(bytes) = read_source(store, src_id) {
                if let Ok(r) = quaver::parse_replay(&bytes) {
                    quant = r.estimate_frame_step_ms();
                }
            }
        }
        if spd != cur_spd || quant != cur_quant {
            let _ = store.conn.execute(
                "UPDATE plays SET scroll_speed=COALESCE(?2, scroll_speed), frame_quant_ms=COALESCE(?3, frame_quant_ms) WHERE id=?1",
                params![pid, spd, quant],
            );
        }
    }
    if let Some(tx) = tx {
        let _ = tx.commit();
    }
}

/// MD5 -> .qua path for every chart under Songs, cached by (path, mtime, size).
pub fn index_charts(conn: &Connection, songs: &Path) -> HashMap<String, PathBuf> {
    let mut files = Vec::new();
    walk(songs, "qua", &mut files);
    let mut cached: HashMap<String, (String, i64, i64)> = HashMap::new();
    if let Ok(mut st) = conn.prepare("SELECT path, hash, mtime, size FROM chart_index") {
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))) {
            cached.extend(rows.flatten());
        }
    }
    let mut out = HashMap::new();
    let mut to_upsert: Vec<(String, String, i64, i64)> = Vec::new();
    for f in files {
        let Ok(meta) = std::fs::metadata(&f) else { continue };
        if meta.len() > MAX_QUA_BYTES as u64 {
            continue;
        }
        let mtime = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        let size = meta.len() as i64;
        let key = f.to_string_lossy().to_string();
        let hash = match cached.get(&key) {
            Some((h, m, s)) if *m == mtime && *s == size => h.clone(),
            _ => {
                let Ok(b) = read_quaver_file(&f, MAX_QUA_BYTES) else { continue };
                let h = quaver::md5_hex(&b);
                to_upsert.push((key, h.clone(), mtime, size));
                h
            }
        };
        out.insert(hash, f);
    }
    if !to_upsert.is_empty() {
        if let Ok(tx) = conn.unchecked_transaction() {
            if let Ok(mut st) = tx.prepare(
                "INSERT INTO chart_index(path, hash, mtime, size) VALUES (?1,?2,?3,?4)
                 ON CONFLICT(path) DO UPDATE SET hash=excluded.hash, mtime=excluded.mtime, size=excluded.size",
            ) {
                for (key, h, mtime, size) in to_upsert {
                    let _ = st.execute(params![key, h, mtime, size]);
                }
            }
            let _ = tx.commit();
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Storage helpers
// ---------------------------------------------------------------------------

pub(crate) fn store_source(store: &Store, kind: &str, original: &Path, bytes: &[u8], ext: &str) -> rusqlite::Result<(i64, bool)> {
    let h = sha256(bytes);
    if let Some(id) = store.conn.query_row("SELECT id FROM source_files WHERE sha256 = ?1", [&h], |r| r.get(0)).optional()? {
        return Ok((id, false));
    }
    let name = format!("{h}.{ext}");
    let dest = store.originals().join(&name);
    if !dest.exists() {
        std::fs::create_dir_all(store.originals()).ok();
        std::fs::write(&dest, bytes).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    }
    store.conn.execute(
        "INSERT INTO source_files(sha256, kind, original_path, stored_name, size, imported_at) VALUES (?1,?2,?3,?4,?5,?6)",
        params![h, kind, original.to_string_lossy(), name, bytes.len() as i64, now_ms()],
    )?;
    Ok((store.conn.last_insert_rowid(), true))
}

pub fn read_source(store: &Store, source_id: i64) -> Option<Vec<u8>> {
    read_source_result(store, source_id).ok()
}

pub(crate) fn read_source_result(store: &Store, source_id: i64) -> Result<Vec<u8>, String> {
    let (name, kind): (String, String) = store
        .conn
        .query_row(
            "SELECT stored_name, kind FROM source_files WHERE id = ?1",
            [source_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("stored source {source_id}: {e}"))?;
    let max_bytes = match kind.as_str() {
        "quaver_chart" => MAX_QUA_BYTES,
        "osu_chart" => rhythm_core::osu::MAX_OSU_BYTES,
        "osu_replay" => rhythm_core::osu::MAX_OSR_BYTES,
        _ => MAX_QR_BYTES,
    };
    let path = store.originals().join(name);
    read_quaver_file(&path, max_bytes).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn chart_stats(c: &Chart) -> (usize, usize, f64, f64) {
    let notes: Vec<i32> = c.notes.iter().filter(|n| !n.is_mine).map(|n| n.start_ms).collect();
    let lns = c.notes.iter().filter(|n| n.is_long() && !n.is_mine).count();
    let span = (c.length_ms() - notes.first().copied().unwrap_or(0)).max(1) as f64 / 1000.0;
    let mut peak = 0usize;
    let mut j = 0;
    for i in 0..notes.len() {
        while j < notes.len() && notes[j] < notes[i] + 2000 {
            j += 1;
        }
        peak = peak.max(j - i);
    }
    (notes.len(), lns, notes.len() as f64 / span, peak as f64 / 2.0)
}

#[derive(Default)]
pub struct ChartCache {
    pub by_hash: HashMap<String, (i64, Chart)>,
    pub osu: HashMap<String, (i64, Chart, rhythm_core::osu::OsuBeatmapMeta)>,
}

/// Load (or import) the chart with this hash. Returns its row id and parsed chart.
fn ensure_chart(store: &Store, cache: &mut ChartCache, hash: &str, index: &HashMap<String, PathBuf>, quaver_dir: Option<&Path>) -> Result<Option<(i64, Chart)>, String> {
    if let Some(c) = cache.by_hash.get(hash) {
        return Ok(Some(c.clone()));
    }
    let existing: Option<(i64, i64)> = store
        .conn
        .query_row("SELECT id, source_file_id FROM charts WHERE game='quaver' AND hash=?1", [hash], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((id, src)) = existing {
        let bytes = read_source_result(store, src)?;
        let chart = quaver::parse_chart(&bytes).map_err(|e| e.to_string())?;
        cache.by_hash.insert(hash.into(), (id, chart.clone()));
        return Ok(Some((id, chart)));
    }
    let Some(path) = index.get(hash) else { return Ok(None) };
    let bytes = read_quaver_file(path, MAX_QUA_BYTES).map_err(|e| format!("{}: {e}", path.display()))?;
    let chart = quaver::parse_chart(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let (src, _) = store_source(store, "quaver_chart", path, &bytes, "qua").map_err(|e| e.to_string())?;
    let (nc, lns, avg, peak) = chart_stats(&chart);
    let meta = quaver_db_meta(quaver_dir, hash);
    let practice_flag = is_practice_chart(&chart) as i64;
    let bg_safe = chart
        .background_file
        .as_deref()
        .and_then(|b| path.parent().and_then(|d| safe_child_path(d, b)))
        .map(|p| p.to_string_lossy().to_string());
    store
        .conn
        .execute(
            "INSERT INTO charts(game, hash, title, artist, creator, difficulty_name, key_count, note_count, ln_count, length_ms, dominant_bpm, avg_nps, peak_nps, map_id, mapset_id, local_offset_ms, online_offset_ms, game_difficulty, source_file_id, path, background_path, parser_version, is_practice)
             VALUES ('quaver',?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
            params![
                hash, chart.title, chart.artist, chart.creator, chart.difficulty_name, chart.key_count, nc as i64, lns as i64,
                chart.length_ms(), chart.dominant_bpm(), avg, peak, chart.map_id, chart.mapset_id,
                meta.as_ref().and_then(|m| m.local_offset), meta.as_ref().and_then(|m| m.online_offset), meta.as_ref().and_then(|m| m.difficulty),
                src, path.to_string_lossy(),
                bg_safe,
                PARSER_VERSION,
                practice_flag
            ],
        )
        .map_err(|e| e.to_string())?;
    let id = store.conn.last_insert_rowid();
    cache.by_hash.insert(hash.into(), (id, chart.clone()));
    Ok(Some((id, chart)))
}

pub struct Derived {
    pub status: ValidationStatus,
    pub detail: String,
    pub accuracy: f64,
    pub ended_early: bool,
    pub validation_json: String,
    pub events: Vec<AnalysedEvent>,
    pub analysis: SessionAnalysis,
}

pub fn derive(chart: &Chart, replay: &QuaverReplay) -> Result<Derived, String> {
    quaver::check_compat(chart, replay).map_err(|e| e.to_string())?;
    let rec = quaver::reconstruct(chart, replay);
    let ctx = classify(&rec.played_notes, chart.key_count, rec.rate);
    let events = attach_context(&rec.events, &ctx);
    let analysis = analyse_with_inputs(&events, &rec.inputs, chart.key_count, rec.rate, rec.windows_ms);
    Ok(Derived {
        status: rec.validation.status,
        detail: rec.validation.notes.join(" "),
        accuracy: rec.validation.reconstructed_accuracy,
        ended_early: rec.ended_early_at_ms.is_some(),
        validation_json: serde_json::to_string(&serde_json::json!({
            "validation": rec.validation,
            "windows_ms": rec.windows_ms,
            "rate": rec.rate,
            "ended_early_at_ms": rec.ended_early_at_ms,
        }))
        .unwrap(),
        events,
        analysis,
    })
}

pub(crate) fn status_str(s: ValidationStatus) -> &'static str {
    match s {
        ValidationStatus::Verified => "verified",
        ValidationStatus::Approximate => "approximate",
        ValidationStatus::Mismatch => "mismatch",
        ValidationStatus::Unsupported => "unsupported",
    }
}

pub(crate) fn device_at(conn: &Connection, played_at: i64) -> Option<i64> {
    conn.query_row(
        "SELECT id FROM device_profiles WHERE activated_at IS NOT NULL AND activated_at <= ?1 ORDER BY activated_at DESC LIMIT 1",
        [played_at],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn save_derived(conn: &Connection, play_id: i64, d: &Derived) -> rusqlite::Result<()> {
    let events_json = serde_json::to_string(&d.events).unwrap_or_else(|_| "[]".to_string());
    let analysis_json = serde_json::to_string(&d.analysis).unwrap_or_else(|_| "{}".to_string());
    conn.execute_batch("SAVEPOINT save_derived_sp")?;
    let res = (|| -> rusqlite::Result<()> {
        conn.execute(
            "INSERT INTO play_derived(play_id, analysis_version, accuracy, head_median, head_mad, ended_early, validation_json, events_json, analysis_json, computed_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(play_id) DO UPDATE SET analysis_version=excluded.analysis_version, accuracy=excluded.accuracy, head_median=excluded.head_median, head_mad=excluded.head_mad, ended_early=excluded.ended_early, validation_json=excluded.validation_json, events_json=excluded.events_json, analysis_json=excluded.analysis_json, computed_at=excluded.computed_at",
            params![
                play_id, ANALYSIS_VERSION, d.accuracy,
                d.analysis.heads.median.is_finite().then_some(d.analysis.heads.median),
                d.analysis.heads.mad.is_finite().then_some(d.analysis.heads.mad),
                d.ended_early, d.validation_json, events_json, analysis_json, now_ms()
            ],
        )?;
        conn.execute("UPDATE plays SET status=?2, status_detail=?3 WHERE id=?1", params![play_id, status_str(d.status), d.detail])?;
        Ok(())
    })();
    match res {
        Ok(()) => {
            if let Err(err) = conn.execute_batch("RELEASE SAVEPOINT save_derived_sp") {
                let _ = conn.execute_batch("ROLLBACK TO SAVEPOINT save_derived_sp; RELEASE SAVEPOINT save_derived_sp");
                return Err(err);
            }
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK TO SAVEPOINT save_derived_sp; RELEASE SAVEPOINT save_derived_sp");
            Err(err)
        }
    }
}

fn recorded_json(r: &QuaverReplay) -> String {
    serde_json::json!({
        "version": r.version, "score": r.score, "accuracy": r.accuracy, "max_combo": r.max_combo,
        "counts": [r.count_marv, r.count_perf, r.count_great, r.count_good, r.count_okay, r.count_miss],
        "mine_hits": r.count_mine_hit, "pause_count": r.pause_count, "frames": r.frames.len(),
        "malformed_frames": r.malformed_frames, "randomize_seed": r.randomize_seed,
    })
    .to_string()
}

/// Import one replay file. Duplicates (same path+size or same bytes) are skipped before LZMA parsing.
pub fn import_replay(store: &Store, cache: &mut ChartCache, path: &Path, index: &HashMap<String, PathBuf>, quaver_dir: Option<&Path>, report: &mut ImportReport) {
    report.scanned += 1;
    // Fast path: skip already-imported replays by (original_path, file size) without reading or LZMA-parsing.
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() > MAX_QR_BYTES as u64 {
            return report.errors.push(format!("{}: {}", path.display(), file_size_error(MAX_QR_BYTES)));
        }
        let orig = path.to_string_lossy();
        let sz = meta.len() as i64;
        if store
            .conn
            .query_row(
                "SELECT 1 FROM source_files sf JOIN plays p ON p.source_file_id = sf.id WHERE sf.kind='quaver_replay' AND sf.original_path=?1 AND sf.size=?2 LIMIT 1",
                params![orig.as_ref(), sz],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
        {
            report.duplicates += 1;
            return;
        }
    }
    let bytes = match read_quaver_file(path, MAX_QR_BYTES) {
        Ok(b) => b,
        Err(e) => return report.errors.push(format!("{}: {e}", path.display())),
    };
    // Fast sha256 dedupe BEFORE expensive LZMA replay parsing.
    let file_hash = sha256(&bytes);
    if store
        .conn
        .query_row(
            "SELECT 1 FROM source_files sf JOIN plays p ON p.source_file_id = sf.id WHERE sf.sha256=?1 LIMIT 1",
            [&file_hash],
            |_| Ok(()),
        )
        .optional()
        .ok()
        .flatten()
        .is_some()
    {
        report.duplicates += 1;
        return;
    }
    let replay = match quaver::parse_replay(&bytes) {
        Ok(r) => r,
        Err(e) => return report.errors.push(format!("{}: {e}", path.display())),
    };
    let (src, new) = match store_source(store, "quaver_replay", path, &bytes, "qr") {
        Ok(x) => x,
        Err(e) => return report.errors.push(format!("{}: {e}", path.display())),
    };
    if !new && store.conn.query_row("SELECT 1 FROM plays WHERE source_file_id=?1", [src], |_| Ok(())).optional().ok().flatten().is_some() {
        report.duplicates += 1;
        return;
    }
    // Same play exported twice under different file bytes? Quaver's replay MD5 identifies it.
    if !replay.replay_md5.is_empty()
        && store.conn.query_row("SELECT 1 FROM plays WHERE game='quaver' AND replay_hash=?1 AND played_at=?2", params![replay.replay_md5, replay.time_played], |_| Ok(())).optional().ok().flatten().is_some()
    {
        report.duplicates += 1;
        return;
    }
    let chart = match ensure_chart(store, cache, &replay.map_md5, index, quaver_dir) {
        Ok(c) => c,
        Err(e) => {
            report.errors.push(format!("chart for {}: {e}", path.display()));
            None
        }
    };
    let snap = settings_at(&store.conn, replay.time_played);
    let key_count = chart.as_ref().map(|(_, c)| c.key_count).or_else(|| quaver::qua::key_count_for_mode_id(replay.mode));
    let fallback_spd = match key_count {
        Some(7) => snap.scroll_speed_7k,
        Some(4) => snap.scroll_speed_4k,
        _ => None,
    };
    let scroll_speed = quaver_db_score_scroll_speed(quaver_dir, path, &replay.map_md5, replay.accuracy).or(fallback_spd);
    let frame_quant_ms = replay.estimate_frame_step_ms();
    let map_meta = quaver_db_meta(quaver_dir, &replay.map_md5);
    let ins = store.conn.execute(
        "INSERT INTO plays(game, source_file_id, replay_hash, chart_hash, chart_id, player_name, played_at, mods, mod_names, rate, recorded_json, status, device_profile_id, game_offset_ms, game_offset_source, scroll_speed, skin, fps_limit, volume_effect, bg_dim, frame_quant_ms, parser_version, imported_at, chart_local_offset_ms, chart_online_offset_ms, visual_offset_ms)
         VALUES ('quaver',?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'chart_missing',?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24)",
        params![
            src, replay.replay_md5, replay.map_md5, chart.as_ref().map(|c| c.0), replay.player_name, replay.time_played, replay.mods,
            mods::mod_names(replay.mods).join(" "), mods::rate_from_mods(replay.mods), recorded_json(&replay),
            device_at(&store.conn, replay.time_played), snap.offset_ms, snap.offset_source,
            scroll_speed, snap.skin, snap.fps_limit, snap.volume_effect, snap.bg_dim, frame_quant_ms,
            PARSER_VERSION, now_ms(),
            map_meta.as_ref().and_then(|m| m.local_offset),
            map_meta.as_ref().and_then(|m| m.online_offset),
            snap.visual_offset_ms
        ],
    );
    if let Err(e) = ins {
        return report.errors.push(format!("{}: {e}", path.display()));
    }
    let play_id = store.conn.last_insert_rowid();
    report.imported += 1;
    let Some((_, chart)) = chart else {
        report.chart_missing += 1;
        let _ = store.conn.execute("UPDATE plays SET status_detail=?2 WHERE id=?1", params![play_id, format!("Chart with MD5 {} was not found. Import the .qua file or point RhythmSync at your Quaver folder.", replay.map_md5)]);
        return;
    };
    match derive(&chart, &replay) {
        Ok(d) => {
            match d.status {
                ValidationStatus::Verified => report.verified += 1,
                ValidationStatus::Approximate => report.approximate += 1,
                ValidationStatus::Mismatch => report.mismatch += 1,
                ValidationStatus::Unsupported => report.unsupported += 1,
            }
            if let Err(e) = save_derived(&store.conn, play_id, &d) {
                report.errors.push(format!("{}: {e}", path.display()));
            }
        }
        Err(e) => {
            let _ = store.conn.execute("UPDATE plays SET status='error', status_detail=?2 WHERE id=?1", params![play_id, e]);
            report.errors.push(format!("{}: {e}", path.display()));
        }
    }
}

/// Import a loose `.qua` so replays waiting for it can be analysed.
pub fn import_chart_file(store: &Store, cache: &mut ChartCache, path: &Path, report: &mut ImportReport) -> Option<String> {
    report.scanned += 1;
    let bytes = read_quaver_file(path, MAX_QUA_BYTES)
        .map_err(|e| report.errors.push(format!("{}: {e}", path.display())))
        .ok()?;
    let hash = quaver::md5_hex(&bytes);
    let mut idx = HashMap::new();
    idx.insert(hash.clone(), path.to_path_buf());
    match ensure_chart(store, cache, &hash, &idx, None) {
        Ok(Some(_)) => Some(hash),
        Ok(None) => None,
        Err(e) => {
            report.errors.push(e);
            None
        }
    }
}

/// Re-run reconstruction + analysis for stale or missing plays using parallel worker threads.
#[cfg(test)]
pub fn recompute(store: &Store, only_missing_or_stale: bool, index: &HashMap<String, PathBuf>, quaver_dir: Option<&Path>) -> ImportReport {
    let mut report = ImportReport::default();
    let mut cache = ChartCache::default();
    let rows: Vec<(i64, i64, String, Option<String>)> = {
        let mut st = store
            .conn
            .prepare("SELECT p.id, p.source_file_id, p.chart_hash, d.analysis_version FROM plays p LEFT JOIN play_derived d ON d.play_id = p.id WHERE p.game='quaver'")
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().flatten().collect()
    };

    // Phase 1: gather replay bytes + charts from disk/DB.
    let mut jobs: Vec<(i64, i64, Chart, QuaverReplay)> = Vec::new();
    for (id, src, hash, ver) in rows {
        if only_missing_or_stale && ver.as_deref() == Some(ANALYSIS_VERSION) {
            continue;
        }
        report.scanned += 1;
        let bytes = match read_source_result(store, src) {
            Ok(bytes) => bytes,
            Err(err) => {
                report.errors.push(format!("play {id}: {err}"));
                continue;
            }
        };
        let replay = match quaver::parse_replay(&bytes) {
            Ok(replay) => replay,
            Err(err) => {
                report.errors.push(format!("play {id}: {err}"));
                continue;
            }
        };
        match ensure_chart(store, &mut cache, &hash, index, quaver_dir) {
            Ok(Some((cid, chart))) => jobs.push((id, cid, chart, replay)),
            Ok(None) => report.chart_missing += 1,
            Err(e) => report.errors.push(format!("play {id}: {e}")),
        }
    }
    if jobs.is_empty() {
        return report;
    }

    // Phase 2: derive plays in parallel across CPU cores.
    let n_workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 6).min(jobs.len());
    let chunk_sz = jobs.len().div_ceil(n_workers).max(1);
    let results: Vec<(i64, i64, Result<Derived, String>)> = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for chunk in jobs.chunks(chunk_sz) {
            handles.push(s.spawn(move || {
                chunk
                    .iter()
                    .map(|(id, cid, chart, replay)| (*id, *cid, derive(chart, replay)))
                    .collect::<Vec<_>>()
            }));
        }
        let mut all = Vec::with_capacity(jobs.len());
        for h in handles {
            all.extend(h.join().unwrap());
        }
        all
    });

    // Phase 3: write all derived rows in one fast transaction.
    let tx = store.conn.unchecked_transaction().ok();
    for (id, cid, res) in results {
        let _ = store.conn.execute("UPDATE plays SET chart_id=?2 WHERE id=?1", params![id, cid]);
        match res {
            Ok(d) => {
                let _ = save_derived(&store.conn, id, &d);
                report.imported += 1;
            }
            Err(e) => report.errors.push(format!("play {id}: {e}")),
        }
    }
    if let Some(tx) = tx {
        let _ = tx.commit();
    }
    report
}

/// Lock-free parallel recompute: holds the writer mutex only during fast DB reads/writes
/// and releases it completely during CPU-bound `derive()` across cores, emitting progress updates.
pub fn recompute_unlocked<F: Fn(usize, usize) + Send + Sync>(
    writer: &Arc<Mutex<Store>>,
    only_missing_or_stale: bool,
    index: &HashMap<String, PathBuf>,
    quaver_dir: Option<&Path>,
    on_progress: F,
) -> ImportReport {
    let mut report = ImportReport::default();
    let (generation, jobs) = {
        let s = writer.lock().unwrap_or_else(|p| p.into_inner());
        let mut cache = ChartCache::default();
        let rows: Vec<(i64, i64, String, Option<String>)> = {
            let mut st = s
                .conn
                .prepare("SELECT p.id, p.source_file_id, p.chart_hash, d.analysis_version FROM plays p LEFT JOIN play_derived d ON d.play_id = p.id WHERE p.game='quaver'")
                .unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().flatten().collect()
        };
        let mut out = Vec::new();
        for (id, src, hash, ver) in rows {
            if only_missing_or_stale && ver.as_deref() == Some(ANALYSIS_VERSION) {
                continue;
            }
            report.scanned += 1;
            let bytes = match read_source_result(&s, src) {
                Ok(bytes) => bytes,
                Err(err) => {
                    report.errors.push(format!("play {id}: {err}"));
                    continue;
                }
            };
            let replay = match quaver::parse_replay(&bytes) {
                Ok(replay) => replay,
                Err(err) => {
                    report.errors.push(format!("play {id}: {err}"));
                    continue;
                }
            };
            match ensure_chart(&s, &mut cache, &hash, index, quaver_dir) {
                Ok(Some((cid, chart))) => out.push((id, cid, chart, replay)),
                Ok(None) => report.chart_missing += 1,
                Err(e) => report.errors.push(format!("play {id}: {e}")),
            }
        }
        (s.generation, out)
    }; // Writer mutex released!

    let total = jobs.len();
    if total == 0 {
        return report;
    }
    on_progress(0, total);
    let done_count = std::sync::atomic::AtomicUsize::new(0);
    let on_prog_ref = &on_progress;
    let done_ref = &done_count;

    // Derive in batches of 16 so progress persists incrementally and memory stays low.
    let n_workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 6);
    for batch in jobs.chunks(16) {
        let w = n_workers.min(batch.len());
        let chunk_sz = batch.len().div_ceil(w).max(1);
        let batch_res: Vec<(i64, i64, Option<f64>, Result<Derived, String>)> = std::thread::scope(|sc| {
            let mut handles = Vec::new();
            for chunk in batch.chunks(chunk_sz) {
                handles.push(sc.spawn(move || {
                    chunk
                        .iter()
                        .map(|(id, cid, chart, replay)| {
                            let quant = replay.estimate_frame_step_ms();
                            let r = derive(chart, replay);
                            let d = done_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                            on_prog_ref(d, total);
                            (*id, *cid, quant, r)
                        })
                        .collect::<Vec<_>>()
                }));
            }
            let mut all = Vec::with_capacity(batch.len());
            for h in handles {
                all.extend(h.join().unwrap());
            }
            all
        });

        let s = writer.lock().unwrap_or_else(|p| p.into_inner());
        if s.generation != generation {
            report.errors.push(
                "Database changed during a backup restore. Run recompute again.".into(),
            );
            break;
        }
        let tx = match s.conn.unchecked_transaction() {
            Ok(tx) => tx,
            Err(err) => {
                report.errors.push(format!("recompute batch transaction begin failed: {err}"));
                continue;
            }
        };
        let mut batch_saved = 0usize;
        let mut tx_aborted = false;
        for (id, cid, quant, res) in batch_res {
            if let Err(err) = tx.execute(
                "UPDATE plays SET chart_id=?2, frame_quant_ms=COALESCE(?3, frame_quant_ms) WHERE id=?1",
                params![id, cid, quant],
            ) {
                report.errors.push(format!("play {id}: {err}"));
                if tx.is_autocommit() {
                    tx_aborted = true;
                    break;
                }
                continue;
            }
            match res {
                Ok(d) => match save_derived(&tx, id, &d) {
                    Ok(()) => batch_saved += 1,
                    Err(err) => {
                        report.errors.push(format!("play {id}: {err}"));
                        if tx.is_autocommit() {
                            tx_aborted = true;
                            break;
                        }
                    }
                },
                Err(e) => report.errors.push(format!("play {id}: {e}")),
            }
        }
        if !tx_aborted {
            match tx.commit() {
                Ok(()) => report.imported += batch_saved,
                Err(err) => report.errors.push(format!("recompute batch commit failed: {err}")),
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../crates/core/tests/fixtures/quaver").join(name)
    }

    #[test]
    fn imports_report_oversized_replay_and_chart_files() {
        let dir = std::env::temp_dir().join(format!("rhythmsync-import-limits-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let replay = dir.join("oversized.qr");
        let chart = dir.join("oversized.qua");
        std::fs::File::create(&replay).unwrap().set_len(32 * 1024 * 1024 + 1).unwrap();
        std::fs::File::create(&chart).unwrap().set_len(16 * 1024 * 1024 + 1).unwrap();
        let store = Store::new(crate::db::open(&dir.join("rhythmsync.db")).unwrap(), dir.clone());
        let mut cache = ChartCache::default();
        let mut report = ImportReport::default();

        import_replay(&store, &mut cache, &replay, &HashMap::new(), None, &mut report);
        let chart_result = import_chart_file(&store, &mut cache, &chart, &mut report);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);

        assert!(chart_result.is_none());
        assert_eq!(report.imported, 0);
        assert!(matches!(report.errors.as_slice(), [qr, qua] if qr.contains("32 MiB") && qua.contains("16 MiB")), "{:?}", report.errors);
    }

    #[test]
    fn recompute_discards_pending_batch_after_backup_restore() {
        let dir = std::env::temp_dir().join(format!("rhythmsync-recompute-restore-{}-{}", std::process::id(), now_ms()));
        let backups = dir.join("backups");
        std::fs::create_dir_all(&backups).unwrap();
        let store = Store::new(crate::db::open(&dir.join("rhythmsync.db")).unwrap(), dir.clone());
        let mut cache = ChartCache::default();
        let mut initial = ImportReport::default();
        let index = HashMap::new();
        import_replay(&store, &mut cache, &fixture("pass_ln.qr"), &index, None, &mut initial);
        assert_eq!(initial.chart_missing, 1, "{:?}", initial.errors);
        assert!(import_chart_file(&store, &mut cache, &fixture("pass_ln.qua"), &mut initial).is_some());
        let backup = backups.join("snapshot.db");
        store.conn.execute("VACUUM INTO ?1", [backup.to_string_lossy()]).unwrap();

        let writer = Arc::new(Mutex::new(store));
        let report = recompute_unlocked(&writer, true, &index, None, |done, _| {
            if done == 0 {
                crate::commands::restore_backup_into(&mut writer.lock().unwrap(), &backup).unwrap();
            }
        });
        let (status, derived): (String, i64) = writer.lock().unwrap().conn.query_row(
            "SELECT status, (SELECT COUNT(*) FROM play_derived) FROM plays",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!((status.as_str(), derived), ("chart_missing", 0));
        assert_eq!(report.imported, 0);
        assert!(report.errors.iter().any(|err| err.contains("backup restore")), "{:?}", report.errors);
    }

    #[test]
    fn import_dedupe_missing_chart_recompute_and_persistence() {
        let dir = std::env::temp_dir().join(format!("rhythmsync-test-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("t.db");
        let store = Store::new(crate::db::open(&db_path).unwrap(), dir.clone());
        let mut cache = ChartCache::default();
        let empty = HashMap::new();

        // Replay without its chart: kept, flagged chart_missing.
        let mut rep = ImportReport::default();
        import_replay(&store, &mut cache, &fixture("pass_ln.qr"), &empty, None, &mut rep);
        assert_eq!((rep.imported, rep.chart_missing), (1, 1));
        let st: String = store.conn.query_row("SELECT status FROM plays", [], |r| r.get(0)).unwrap();
        assert_eq!(st, "chart_missing");

        // Same file again: duplicate.
        import_replay(&store, &mut cache, &fixture("pass_ln.qr"), &empty, None, &mut rep);
        assert_eq!(rep.duplicates, 1);

        // Chart arrives: recompute resolves it and verifies.
        import_chart_file(&store, &mut cache, &fixture("pass_ln.qua"), &mut rep);
        let r2 = recompute(&store, true, &empty, None);
        assert_eq!(r2.imported, 1, "{:?}", r2.errors);
        let (st, acc): (String, f64) = store.conn.query_row("SELECT p.status, d.accuracy FROM plays p JOIN play_derived d ON d.play_id=p.id", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(st, "verified");
        assert!((acc - 90.3312).abs() < 0.01);

        // Originals are preserved byte-for-byte.
        let src: i64 = store.conn.query_row("SELECT source_file_id FROM plays", [], |r| r.get(0)).unwrap();
        assert_eq!(read_source(&store, src).unwrap(), std::fs::read(fixture("pass_ln.qr")).unwrap());

        // A failed play with its chart in the index imports directly.
        let mut idx = HashMap::new();
        idx.insert(quaver::md5_hex(&std::fs::read(fixture("failed.qua")).unwrap()), fixture("failed.qua"));
        let mut rep = ImportReport::default();
        import_replay(&store, &mut cache, &fixture("failed.qr"), &idx, None, &mut rep);
        assert_eq!(rep.verified + rep.approximate, 1, "{:?}", rep);

        // Persistence across reopen.
        drop(store);
        let conn = crate::db::open(&db_path).unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM play_derived", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
