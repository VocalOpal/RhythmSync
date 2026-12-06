//! osu!mania import: discover osu!lazer / osu!stable files, preserve originals, reconstruct, analyse.
//!
//! osu!lazer keeps every file in a content-addressed store (`files/<a>/<ab>/<sha256>`, no
//! extensions) indexed by a Realm database we deliberately do not parse. Instead replays and
//! beatmaps are recognised by their first bytes. osu!stable uses plain `Songs/` folders and
//! `.osr` files under `Data/r` and `Replays`.

use crate::db::{self, now_ms};
use crate::import::{
    chart_stats, device_at, read_quaver_file, read_source_result, safe_child_path, save_derived, sha256, store_source, ChartCache, Derived,
    ImportReport, Store,
};
use rhythm_core::analysis::{analyse_with_inputs, attach_context};
use rhythm_core::model::{Chart, ValidationStatus, ANALYSIS_VERSION};
use rhythm_core::osu::{self, sim, OsuBeatmapMeta, OsuReplay, MAX_OSR_BYTES, MAX_OSU_BYTES};
use rhythm_core::patterns::classify;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const GAME: &str = "osu_mania";
const OSU_PARSER_VERSION: &str = "osu-parser/2";

/// Hard cap on files examined in one lazer store walk.
const MAX_STORE_FILES: usize = 400_000;

#[derive(Debug, Clone, Default, Serialize)]
pub struct OsuDirs {
    pub lazer: Option<PathBuf>,
    pub stable: Option<PathBuf>,
}

impl OsuDirs {
    pub fn any(&self) -> bool {
        self.lazer.is_some() || self.stable.is_some()
    }
}

fn is_lazer_dir(p: &Path) -> bool {
    p.join("files").is_dir() && (p.join("client.realm").is_file() || p.join("framework.ini").is_file())
}

fn is_stable_dir(p: &Path) -> bool {
    p.join("Songs").is_dir() && (p.join("osu!.exe").is_file() || p.join("osu!.db").is_file())
}

/// `%APPDATA%/osu`, following lazer's `storage.ini` (`FullPath = ...`) when storage was moved.
pub fn detect_lazer_dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").map(PathBuf::from)?.join("osu");
    if let Ok(ini) = std::fs::read_to_string(base.join("storage.ini")) {
        for line in ini.lines() {
            if let Some((k, v)) = line.split_once('=')
                && k.trim().eq_ignore_ascii_case("FullPath")
            {
                let custom = PathBuf::from(v.trim());
                if is_lazer_dir(&custom) {
                    return Some(custom);
                }
            }
        }
    }
    is_lazer_dir(&base).then_some(base)
}

pub fn detect_stable_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?.join("osu!");
    is_stable_dir(&local).then_some(local)
}

pub fn osu_dirs(conn: &Connection) -> OsuDirs {
    let pick = |key: &str, ok: fn(&Path) -> bool, detect: fn() -> Option<PathBuf>| {
        db::get_setting(conn, key).map(PathBuf::from).filter(|p| ok(p)).or_else(detect)
    };
    OsuDirs { lazer: pick("osu_lazer_dir", is_lazer_dir, detect_lazer_dir), stable: pick("osu_stable_dir", is_stable_dir, detect_stable_dir) }
}

/// Validate a user-picked folder: returns which client it is.
pub fn classify_dir(p: &Path) -> Option<&'static str> {
    if is_lazer_dir(p) {
        Some("lazer")
    } else if is_stable_dir(p) {
        Some("stable")
    } else {
        None
    }
}

fn read_head(path: &Path, n: usize) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; n];
    let got = f.read(&mut buf).ok()?;
    buf.truncate(got);
    Some(buf)
}

/// Returns true if there were more matching files than the scan budget.
fn walk_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, ext: Option<&str>) -> bool {
    if depth == 0 {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let p = entry.path();
        if ft.is_dir() {
            if walk_files(&p, depth - 1, out, ext) {
                return true;
            }
        } else if ft.is_file() && ext.is_none_or(|x| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(x))) {
            if out.len() == MAX_STORE_FILES {
                return true;
            }
            out.push(p);
        }
    }
    false
}

#[derive(Default)]
struct DiscoveredFiles {
    beatmaps: Vec<PathBuf>,
    replays: Vec<PathBuf>,
    beatmaps_truncated: bool,
}

fn discover(dirs: &OsuDirs, include_replays: bool) -> DiscoveredFiles {
    let mut files = DiscoveredFiles::default();
    if let Some(stable) = &dirs.stable {
        files.beatmaps_truncated = walk_files(&stable.join("Songs"), 3, &mut files.beatmaps, Some("osu"));
        if include_replays {
            walk_files(&stable.join("Data").join("r"), 1, &mut files.replays, Some("osr"));
            walk_files(&stable.join("Replays"), 1, &mut files.replays, Some("osr"));
        }
    }
    if let Some(lazer) = &dirs.lazer {
        if include_replays {
            walk_files(&lazer.join("exports"), 2, &mut files.replays, Some("osr"));
        }
    }
    files.replays.retain(|p| read_head(p, 8).is_some_and(|h| osu::looks_like_mania_replay(&h)));
    if let Some(lazer) = &dirs.lazer {
        let mut store = Vec::new();
        files.beatmaps_truncated |= walk_files(&lazer.join("files"), 3, &mut store, None);
        for path in store {
            let Some(head) = read_head(&path, 20) else { continue };
            if osu::looks_like_osu(&head) {
                files.beatmaps.push(path);
            } else if include_replays && osu::looks_like_mania_replay(&head) {
                files.replays.push(path);
            }
        }
    }
    files
}

/// MD5 -> beatmap path, cached in chart_index by (path, mtime, size).
pub fn index_beatmaps(conn: &Connection, dirs: &OsuDirs) -> HashMap<String, PathBuf> {
    index_beatmap_files(conn, discover(dirs, false).beatmaps)
}

fn index_beatmap_files(conn: &Connection, files: Vec<PathBuf>) -> HashMap<String, PathBuf> {
    let mut cached: HashMap<String, (String, i64, i64)> = HashMap::new();
    if let Ok(mut st) = conn.prepare("SELECT path, hash, mtime, size FROM chart_index")
        && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))
    {
        cached.extend(rows.flatten());
    }
    let mut out = HashMap::new();
    let mut upserts: Vec<(String, String, i64, i64)> = Vec::new();
    for f in files {
        let Ok(meta) = std::fs::metadata(&f) else { continue };
        if meta.len() > MAX_OSU_BYTES as u64 {
            continue;
        }
        let mtime = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        let size = meta.len() as i64;
        let key = f.to_string_lossy().to_string();
        let hash = match cached.get(&key) {
            Some((h, m, s)) if *m == mtime && *s == size => h.clone(),
            _ => {
                let Ok(b) = read_quaver_file(&f, MAX_OSU_BYTES) else { continue };
                let h = rhythm_core::quaver::md5_hex(&b);
                upserts.push((key, h.clone(), mtime, size));
                h
            }
        };
        out.insert(hash, f);
    }
    if !upserts.is_empty()
        && let Ok(tx) = conn.unchecked_transaction()
    {
        if let Ok(mut st) = tx.prepare(
            "INSERT INTO chart_index(path, hash, mtime, size) VALUES (?1,?2,?3,?4)
             ON CONFLICT(path) DO UPDATE SET hash=excluded.hash, mtime=excluded.mtime, size=excluded.size",
        ) {
            for (k, h, m, s) in upserts {
                let _ = st.execute(params![k, h, m, s]);
            }
        }
        let _ = tx.commit();
    }
    out
}

fn parse_osu_replay(bytes: &[u8]) -> rhythm_core::error::Result<OsuReplay> {
    osu::parse_replay(bytes, |json| {
        serde_json::from_slice(json).map_err(|e| rhythm_core::error::Error::Format(format!("invalid lazer score data: {e}")))
    })
}

/// Load (or import) the osu!mania beatmap with this MD5.
pub fn ensure_chart(
    store: &Store,
    cache: &mut ChartCache,
    hash: &str,
    index: &HashMap<String, PathBuf>,
) -> Result<Option<(i64, Chart, OsuBeatmapMeta)>, String> {
    let key = hash.to_ascii_lowercase();
    if let Some(c) = cache.osu.get(&key) {
        return Ok(Some(c.clone()));
    }
    let existing: Option<(i64, i64)> = store
        .conn
        .query_row("SELECT id, source_file_id FROM charts WHERE game=?1 AND LOWER(hash)=?2", params![GAME, key], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((id, src)) = existing {
        let bytes = read_source_result(store, src)?;
        let (chart, meta) = osu::parse_beatmap(&bytes).map_err(|e| e.to_string())?;
        cache.osu.insert(key, (id, chart.clone(), meta.clone()));
        return Ok(Some((id, chart, meta)));
    }
    let Some(path) = index.get(&key).or_else(|| index.get(hash)) else { return Ok(None) };
    let bytes = read_quaver_file(path, MAX_OSU_BYTES).map_err(|e| format!("{}: {e}", path.display()))?;
    let (chart, meta) = osu::parse_beatmap(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let (src, _) = store_source(store, "osu_chart", path, &bytes, "osu").map_err(|e| e.to_string())?;
    let (nc, lns, avg, peak) = chart_stats(&chart);
    // Lazer's hashed store has no folder structure to resolve a background from.
    let bg = chart
        .background_file
        .as_deref()
        .filter(|_| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("osu")))
        .and_then(|b| path.parent().and_then(|d| safe_child_path(d, b)))
        .map(|p| p.to_string_lossy().to_string());
    store
        .conn
        .execute(
            "INSERT INTO charts(game, hash, title, artist, creator, difficulty_name, key_count, note_count, ln_count, length_ms, dominant_bpm, avg_nps, peak_nps, map_id, mapset_id, local_offset_ms, online_offset_ms, game_difficulty, source_file_id, path, background_path, parser_version, is_practice)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,NULL,NULL,NULL,?16,?17,?18,?19,0)",
            params![
                GAME, chart.hash, chart.title, chart.artist, chart.creator, chart.difficulty_name, chart.key_count, nc as i64, lns as i64,
                chart.length_ms(), chart.dominant_bpm(), avg, peak, chart.map_id, chart.mapset_id, src, path.to_string_lossy(), bg, OSU_PARSER_VERSION
            ],
        )
        .map_err(|e| e.to_string())?;
    let id = store.conn.last_insert_rowid();
    cache.osu.insert(key, (id, chart.clone(), meta.clone()));
    Ok(Some((id, chart, meta)))
}

pub fn derive(chart: &Chart, meta: &OsuBeatmapMeta, replay: &OsuReplay) -> Result<Derived, String> {
    osu::check_compat(chart, replay).map_err(|e| e.to_string())?;
    let rec = osu::reconstruct(chart, meta, replay);
    let ctx = classify(&rec.played_notes, chart.key_count, rec.rate);
    let events = attach_context(&rec.events, &ctx);
    let analysis = analyse_with_inputs(&events, &rec.inputs, chart.key_count, rec.rate, rec.windows_ms);
    Ok(Derived {
        status: rec.validation.status,
        detail: rec.validation.notes.join(" "),
        accuracy: rec.validation.reconstructed_accuracy,
        ended_early: rec.ended_early_at_ms.is_some(),
        validation_json: serde_json::json!({
            "validation": rec.validation,
            "windows_ms": rec.windows_ms,
            "rate": rec.rate,
            "ended_early_at_ms": rec.ended_early_at_ms,
        })
        .to_string(),
        events,
        analysis,
    })
}

fn recorded_json(r: &OsuReplay, chart: Option<&Chart>) -> String {
    let rules = sim::detect_rules(chart, r);
    let counts = r.recorded_counts();
    serde_json::json!({
        "game_version": r.version, "score": r.score, "accuracy": sim::accuracy(&counts, rules), "max_combo": r.max_combo,
        "counts": [counts.marv, counts.perf, counts.great, counts.good, counts.okay, counts.miss], "mods": r.mods, "perfect": r.perfect, "frames": r.frames.len(),
        "malformed_frames": r.malformed_frames, "client": if r.is_lazer() { "lazer" } else { "stable" },
        "lazer_score": r.lazer_score,
    })
    .to_string()
}

pub fn import_replay(store: &Store, cache: &mut ChartCache, path: &Path, index: &HashMap<String, PathBuf>, report: &mut ImportReport) {
    report.scanned += 1;
    let bytes = match read_quaver_file(path, MAX_OSR_BYTES) {
        Ok(b) => b,
        Err(e) => return report.errors.push(format!("{}: {e}", path.display())),
    };
    let file_hash = sha256(&bytes);
    if store
        .conn
        .query_row("SELECT 1 FROM source_files sf JOIN plays p ON p.source_file_id = sf.id WHERE sf.sha256=?1 LIMIT 1", [&file_hash], |_| Ok(()))
        .optional()
        .ok()
        .flatten()
        .is_some()
    {
        report.duplicates += 1;
        return;
    }
    let replay = match parse_osu_replay(&bytes) {
        Ok(r) if r.mode == osu::MODE_MANIA => r,
        Ok(r) => {
            report.unsupported += 1;
            return report.errors.push(format!("{}: osu! mode {} replay skipped (osu!mania only)", path.display(), r.mode));
        }
        Err(e) => return report.errors.push(format!("{}: {e}", path.display())),
    };
    // The same play exported twice (lazer store + exports folder) shares replay MD5 and time.
    if !replay.replay_md5.is_empty()
        && store
            .conn
            .query_row("SELECT 1 FROM plays WHERE game=?1 AND replay_hash=?2 AND played_at=?3", params![GAME, replay.replay_md5, replay.played_at_ms], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    {
        report.duplicates += 1;
        return;
    }
    let (src, _) = match store_source(store, "osu_replay", path, &bytes, "osr") {
        Ok(x) => x,
        Err(e) => return report.errors.push(format!("{}: {e}", path.display())),
    };
    let chart = match ensure_chart(store, cache, &replay.beatmap_md5, index) {
        Ok(c) => c,
        Err(e) => {
            report.errors.push(format!("beatmap for {}: {e}", path.display()));
            None
        }
    };
    let ins = store.conn.execute(
        "INSERT INTO plays(game, source_file_id, replay_hash, chart_hash, chart_id, player_name, played_at, mods, mod_names, rate, recorded_json, status, device_profile_id, frame_quant_ms, parser_version, imported_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'chart_missing',?12,?13,?14,?15)",
        params![
            GAME, src, replay.replay_md5, replay.beatmap_md5.to_ascii_lowercase(), chart.as_ref().map(|c| c.0), replay.player_name, replay.played_at_ms,
            replay.mods as i64, replay.mod_names().join(" "), replay.rate(), recorded_json(&replay, chart.as_ref().map(|c| &c.1)),
            device_at(&store.conn, replay.played_at_ms), replay.estimate_frame_step_ms(), OSU_PARSER_VERSION, now_ms()
        ],
    );
    if let Err(e) = ins {
        return report.errors.push(format!("{}: {e}", path.display()));
    }
    let play_id = store.conn.last_insert_rowid();
    report.imported += 1;
    let Some((_, chart, meta)) = chart else {
        report.chart_missing += 1;
        let _ = store.conn.execute(
            "UPDATE plays SET status_detail=?2 WHERE id=?1",
            params![play_id, format!("Beatmap with MD5 {} was not found. Make sure it is installed in osu!.", replay.beatmap_md5)],
        );
        return;
    };
    apply_derived(store, play_id, derive(&chart, &meta, &replay), report, path);
}

fn apply_derived(store: &Store, play_id: i64, d: Result<Derived, String>, report: &mut ImportReport, label: &Path) -> bool {
    match d {
        Ok(d) => {
            if let Err(e) = save_derived(&store.conn, play_id, &d) {
                report.errors.push(format!("{}: {e}", label.display()));
                return false;
            }
            match d.status {
                ValidationStatus::Verified => report.verified += 1,
                ValidationStatus::Approximate => report.approximate += 1,
                ValidationStatus::Mismatch => report.mismatch += 1,
                ValidationStatus::Unsupported => report.unsupported += 1,
            }
            true
        }
        Err(e) => {
            let _ = store.conn.execute("UPDATE plays SET status='error', status_detail=?2 WHERE id=?1", params![play_id, e]);
            report.errors.push(format!("{}: {e}", label.display()));
            false
        }
    }
}

/// Re-analyse osu! plays that are stale, failed, or were waiting for their beatmap.
pub fn recompute(store: &Store, only_missing_or_stale: bool, index: &HashMap<String, PathBuf>) -> ImportReport {
    let mut report = ImportReport::default();
    let mut cache = ChartCache::default();
    let rows: Vec<(i64, i64, String, String, Option<String>)> = {
        let Ok(mut st) = store.conn.prepare(
            "SELECT p.id, p.source_file_id, p.chart_hash, p.parser_version, d.analysis_version FROM plays p LEFT JOIN play_derived d ON d.play_id = p.id WHERE p.game = ?1",
        ) else {
            return report;
        };
        st.query_map([GAME], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
    };
    let tx = store.conn.unchecked_transaction().ok();
    for (id, src, hash, parser, ver) in rows {
        if only_missing_or_stale && parser == OSU_PARSER_VERSION && ver.as_deref() == Some(ANALYSIS_VERSION) {
            continue;
        }
        report.scanned += 1;
        let replay = match read_source_result(store, src).and_then(|b| parse_osu_replay(&b).map_err(|e| e.to_string())) {
            Ok(r) => r,
            Err(e) => {
                report.errors.push(format!("play {id}: {e}"));
                continue;
            }
        };
        match ensure_chart(store, &mut cache, &hash, index) {
            Ok(Some((cid, chart, meta))) => {
                let label = format!("play {id}");
                if apply_derived(store, id, derive(&chart, &meta, &replay), &mut report, Path::new(&label))
                    && let Err(e) = store.conn.execute(
                        "UPDATE plays SET chart_id=?2, parser_version=?3, mods=?4, mod_names=?5,
                         rate=?6, recorded_json=?7 WHERE id=?1",
                        params![id, cid, OSU_PARSER_VERSION, replay.mods, replay.mod_names().join(" "),
                            replay.rate(), recorded_json(&replay, Some(&chart))],
                    )
                {
                    report.errors.push(format!("{label}: {e}"));
                }
            }
            Ok(None) => report.chart_missing += 1,
            Err(e) => report.errors.push(format!("play {id}: {e}")),
        }
    }
    if let Some(tx) = tx {
        let _ = tx.commit();
    }
    report
}

/// Full osu! sync: index beatmaps, import new replays, then retry plays waiting for a beatmap.
pub fn sync(store: &Store, dirs: &OsuDirs) -> ImportReport {
    let files = discover(dirs, true);
    let index = index_beatmap_files(&store.conn, files.beatmaps);
    let mut report = ImportReport::default();
    let mut cache = ChartCache::default();
    if let Ok(tx) = store.conn.unchecked_transaction() {
        for path in &files.replays {
            import_replay(store, &mut cache, path, &index, &mut report);
        }
        let _ = tx.commit();
    }
    let retry = recompute(store, true, &index);
    report.errors.extend(retry.errors);
    if let Err(e) = update_catalog(&store.conn, &index, !files.beatmaps_truncated) {
        report.errors.push(format!("osu! beatmap catalogue: {e}"));
    }
    report
}

/// Beatmaps already hashed by earlier syncs (no folder walk): MD5 -> path, osu! files only.
fn cached_index(conn: &Connection) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    if let Ok(mut st) = conn.prepare("SELECT path, hash FROM chart_index")
        && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
    {
        for (path, hash) in rows.flatten() {
            let p = PathBuf::from(path);
            let osu_like = p.extension().is_none_or(|e| e.eq_ignore_ascii_case("osu"));
            if osu_like && p.is_file() {
                out.insert(hash.to_ascii_lowercase(), p);
            }
        }
    }
    out
}

/// Live update from the folder watcher: import only the files that changed. New beatmaps are
/// hashed and catalogued first, so a replay saved together with a new map resolves at once.
pub fn import_changed(store: &Store, pending: &crate::watcher::OsuPending) -> ImportReport {
    match pending {
        crate::watcher::OsuPending::Paths(paths) => import_paths(store, paths),
        crate::watcher::OsuPending::FullSync => sync(store, &osu_dirs(&store.conn)),
    }
}

fn import_paths(store: &Store, paths: &[PathBuf]) -> ImportReport {
    let mut report = ImportReport::default();
    let mut new_maps: HashMap<String, PathBuf> = HashMap::new();
    let mut replays = Vec::new();
    for p in paths {
        let Some(head) = read_head(p, 32) else { continue };
        if osu::looks_like_mania_replay(&head) {
            replays.push(p.clone());
        } else if osu::looks_like_osu(&head)
            && let Ok(b) = read_quaver_file(p, MAX_OSU_BYTES)
        {
            new_maps.insert(rhythm_core::quaver::md5_hex(&b), p.clone());
        }
    }
    if replays.is_empty() && new_maps.is_empty() {
        return report;
    }
    if !new_maps.is_empty() {
        if let Ok(tx) = store.conn.unchecked_transaction() {
            for (h, p) in &new_maps {
                let key = p.to_string_lossy().to_string();
                let (mtime, size) = std::fs::metadata(p)
                    .map(|m| (m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0), m.len() as i64))
                    .unwrap_or((0, 0));
                let _ = tx.execute(
                    "INSERT INTO chart_index(path, hash, mtime, size) VALUES (?1,?2,?3,?4)
                     ON CONFLICT(path) DO UPDATE SET hash=excluded.hash, mtime=excluded.mtime, size=excluded.size",
                    params![key, h, mtime, size],
                );
            }
            let _ = tx.commit();
        }
        if let Err(e) = update_catalog(&store.conn, &new_maps, false) {
            report.errors.push(format!("osu! beatmap catalogue: {e}"));
        }
    }
    let mut index = cached_index(&store.conn);
    index.extend(new_maps);
    let mut cache = ChartCache::default();
    if let Ok(tx) = store.conn.unchecked_transaction() {
        for p in &replays {
            import_replay(store, &mut cache, p, &index, &mut report);
        }
        let _ = tx.commit();
    }
    let retry = recompute(store, true, &index);
    report.errors.extend(retry.errors);
    report
}

/// Import loose `.osu` beatmaps and `.osr` replays (drag-and-drop / file picker).
pub fn import_files(store: &Store, beatmaps: &[PathBuf], replays: &[PathBuf], dirs: &OsuDirs, report: &mut ImportReport) {
    let mut cache = ChartCache::default();
    let mut index: HashMap<String, PathBuf> = HashMap::new();
    for p in beatmaps {
        report.scanned += 1;
        match read_quaver_file(p, MAX_OSU_BYTES) {
            Ok(b) => {
                let h = rhythm_core::quaver::md5_hex(&b);
                index.insert(h.clone(), p.clone());
                if let Err(e) = ensure_chart(store, &mut cache, &h, &index) {
                    report.errors.push(e);
                }
            }
            Err(e) => report.errors.push(format!("{}: {e}", p.display())),
        }
    }
    if !replays.is_empty() {
        index.extend(index_beatmaps(&store.conn, dirs));
    }
    for p in replays {
        import_replay(store, &mut cache, p, &index, report);
    }
}

/// True when an `.osu` file's header declares osu!mania (`Mode: 3`), read from its first bytes.
fn head_is_mania(path: &Path) -> bool {
    read_head(path, 4096).is_some_and(|h| {
        let t = String::from_utf8_lossy(&h);
        t.lines().any(|l| l.split_once(':').is_some_and(|(k, v)| k.trim() == "Mode" && v.trim() == "3"))
    })
}

/// `prune: false` only adds/refreshes the given beatmaps (used for live, single-file updates).
fn update_catalog(conn: &Connection, index: &HashMap<String, PathBuf>, prune: bool) -> Result<usize, String> {
    use rhythm_core::chart_profile::{extract_chart_profile, CHART_PROFILE_VERSION};
    let mut existing: HashMap<String, (i64, String)> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT LOWER(md5), file_mtime, profile_version FROM chart_catalog WHERE game = ?1").map_err(|e| e.to_string())?;
        let rows = st.query_map([GAME], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?)))).map_err(|e| e.to_string())?;
        existing.extend(rows.flatten());
    }
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    for (md5, path) in index {
        let md5 = md5.to_ascii_lowercase();
        let Some(mtime) = std::fs::metadata(path).ok().and_then(|m| m.modified().ok()).and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)
        else {
            continue;
        };
        if let Some((m, v)) = existing.get(&md5)
            && *m == mtime
            && v == CHART_PROFILE_VERSION
        {
            seen.insert(md5);
            continue;
        }
        if !head_is_mania(path) {
            continue;
        }
        let Ok(bytes) = read_quaver_file(path, MAX_OSU_BYTES) else { continue };
        let Ok((chart, _)) = osu::parse_beatmap(&bytes) else { continue };
        let profile = extract_chart_profile(&chart, None);
        let Ok(profile_json) = serde_json::to_string(&profile) else { continue };
        let bg = chart
            .background_file
            .as_deref()
            .filter(|_| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("osu")))
            .and_then(|b| path.parent().and_then(|d| safe_child_path(d, b)))
            .map(|p| p.to_string_lossy().to_string());
        tx.execute(
            "INSERT INTO chart_catalog(md5, game, key_count, map_id, mapset_id, title, artist, difficulty_name, creator, qua_path, background_path,
                                       length_ms, bpm, difficulties_json, profile_version, profile_json, file_mtime, indexed_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,'[]',?14,?15,?16,?17)
             ON CONFLICT(md5) DO UPDATE SET key_count=excluded.key_count, title=excluded.title, artist=excluded.artist,
                difficulty_name=excluded.difficulty_name, creator=excluded.creator, qua_path=excluded.qua_path,
                background_path=excluded.background_path, length_ms=excluded.length_ms, bpm=excluded.bpm,
                profile_version=excluded.profile_version, profile_json=excluded.profile_json, file_mtime=excluded.file_mtime,
                indexed_at=excluded.indexed_at",
            params![
                md5, GAME, chart.key_count as i64, chart.map_id, chart.mapset_id, chart.title, chart.artist, chart.difficulty_name, chart.creator,
                path.to_string_lossy(), bg, profile.length_ms, profile.dominant_bpm, CHART_PROFILE_VERSION, profile_json, mtime, now_ms()
            ],
        )
        .map_err(|e| e.to_string())?;
        seen.insert(md5);
    }
    for old in existing.keys().filter(|k| prune && !seen.contains(*k)) {
        tx.execute("DELETE FROM chart_catalog WHERE game = ?1 AND LOWER(md5) = ?2", params![GAME, old]).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(seen.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_client_folders() {
        let tmp = std::env::temp_dir().join(format!("rs-osu-dirs-{}", std::process::id()));
        let lazer = tmp.join("lazer");
        std::fs::create_dir_all(lazer.join("files")).unwrap();
        std::fs::write(lazer.join("client.realm"), b"x").unwrap();
        let stable = tmp.join("stable");
        std::fs::create_dir_all(stable.join("Songs")).unwrap();
        std::fs::write(stable.join("osu!.db"), b"x").unwrap();
        assert_eq!(classify_dir(&lazer), Some("lazer"));
        assert_eq!(classify_dir(&stable), Some("stable"));
        assert_eq!(classify_dir(&tmp), None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Manual check against the local osu! install (read-only; writes only a temp database).
    #[test]
    #[ignore]
    fn real_install_smoke() {
        let dirs = OsuDirs { lazer: detect_lazer_dir(), stable: detect_stable_dir() };
        let tmp = std::env::temp_dir().join(format!("rs-osu-real-{}", now_ms()));
        std::fs::create_dir_all(&tmp).unwrap();
        let store = Store::new(crate::db::open(&tmp.join("rhythmsync.db")).unwrap(), tmp.clone());
        let t = std::time::Instant::now();
        let report = sync(&store, &dirs);
        let catalog: Vec<(i64, i64)> = {
            let mut st = store.conn.prepare("SELECT key_count, COUNT(*) FROM chart_catalog WHERE game='osu_mania' GROUP BY key_count").unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect()
        };
        println!("dirs={dirs:?} replays_found={} report={report:?} catalog={catalog:?} took={:?}", discover(&dirs, true).replays.len(), t.elapsed());
        let t2 = std::time::Instant::now();
        let again = sync(&store, &dirs);
        println!("second sync took={:?} errors={}", t2.elapsed(), again.errors.len());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn syncs_stable_folder_end_to_end() {
        use rhythm_core::osu::beatmap::sample_osu;
        use rhythm_core::osu::osr::{encode_fixture, OsuFrame};
        let tmp = std::env::temp_dir().join(format!("rs-osu-sync-{}-{}", std::process::id(), now_ms()));
        let stable = tmp.join("osu!");
        let song = stable.join("Songs").join("1 Artist - Song");
        std::fs::create_dir_all(&song).unwrap();
        std::fs::create_dir_all(stable.join("Data").join("r")).unwrap();
        std::fs::write(stable.join("osu!.db"), b"x").unwrap();
        // A native 5K map exercises both replay import and catalog indexing outside 4K/7K.
        let map = sample_osu(5, 8.0, &[(1, 1000, None), (2, 1500, None), (3, 2000, None), (5, 2500, None)]);
        std::fs::write(song.join("map.osu"), &map).unwrap();
        let md5 = rhythm_core::quaver::md5_hex(map.as_bytes());
        let mut frames = Vec::new();
        for (lane, t) in [(1u32, 1000), (2, 1500), (3, 2000), (5, 2500)] {
            frames.push(OsuFrame { time: t, keys: 1 << (lane - 1) });
            frames.push(OsuFrame { time: t + 50, keys: 0 });
        }
        let replay = OsuReplay {
            mode: osu::MODE_MANIA,
            version: 20240101,
            beatmap_md5: md5.clone(),
            player_name: "tester".into(),
            replay_md5: "fedcba9876543210fedcba9876543210".into(),
            count_300: 0,
            count_100: 0,
            count_50: 0,
            count_geki: 4,
            count_katu: 0,
            count_miss: 0,
            score: 1_000_000,
            max_combo: 4,
            perfect: true,
            mods: 0,
            played_at_ms: 1_764_200_000_000,
            online_score_id: 0,
            lazer_score: None,
            frames,
            malformed_frames: 0,
        };
        let replay_path = stable.join("Data").join("r").join("play.osr");
        let bytes = encode_fixture(&replay);
        std::fs::write(&replay_path, &bytes).unwrap();

        let store = Store::new(crate::db::open(&tmp.join("rhythmsync.db")).unwrap(), tmp.clone());
        let dirs = OsuDirs { lazer: None, stable: Some(stable.clone()) };
        let report = sync(&store, &dirs);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!((report.imported, report.verified), (1, 1));
        let (game, status, acc): (String, String, f64) = store
            .conn
            .query_row("SELECT p.game, p.status, d.accuracy FROM plays p JOIN play_derived d ON d.play_id = p.id", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!((game.as_str(), status.as_str()), (GAME, "verified"));
        assert!((acc - 100.0).abs() < 1e-9);
        let catalog_keys: i64 = store.conn.query_row("SELECT key_count FROM chart_catalog WHERE game = 'osu_mania'", [], |r| r.get(0)).unwrap();
        assert_eq!(catalog_keys, 5);

        // Re-sync is a no-op; a Quaver catalogue sync must not delete osu! rows.
        let again = sync(&store, &dirs);
        assert_eq!((again.imported, again.duplicates), (0, 1));

        // A parser-version change alone triggers reconstruction without importing another play.
        store.conn.execute("UPDATE plays SET parser_version='osu-parser/1' WHERE game=?1", [GAME]).unwrap();
        let retry = recompute(&store, true, &HashMap::new());
        assert!(retry.errors.is_empty(), "{:?}", retry.errors);
        assert_eq!((retry.scanned, retry.imported, retry.verified), (1, 0, 1));
        let parser: String = store.conn.query_row("SELECT parser_version FROM plays WHERE game=?1", [GAME], |r| r.get(0)).unwrap();
        assert_eq!(parser, OSU_PARSER_VERSION);
        assert_eq!(recompute(&store, true, &HashMap::new()).scanned, 0);

        // A same-sized replacement at the original path still imports on a live update.
        let later = OsuReplay { played_at_ms: replay.played_at_ms + 60_000, replay_md5: "00112233445566778899aabbccddeeff".into(), ..replay.clone() };
        let replacement = encode_fixture(&later);
        assert_eq!(bytes.len(), replacement.len());
        std::fs::write(&replay_path, replacement).unwrap();
        let live = import_paths(&store, &[replay_path, song.join("map.osu")]);
        assert!(live.errors.is_empty(), "{:?}", live.errors);
        assert_eq!((live.imported, live.verified), (1, 1));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
