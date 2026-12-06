//! Installed Quaver chart catalog indexer.
//!
//! Reads Quaver's `quaver.db` `Map` table (read-only, including `Difficulty05X`..`Difficulty20X`)
//! and walks `<Quaver>/Songs` for any unindexed `.qua` charts, incrementally computing and
//! caching `ChartProfile` in RhythmSync's `chart_catalog` table across CPU cores.

use crate::db::now_ms;
use crate::import::{is_practice_chart, safe_child_path};
use rhythm_core::chart_profile::{extract_chart_profile, CHART_PROFILE_VERSION};
use rhythm_core::quaver;
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct CatalogSyncReport {
    pub total: usize,
    pub newly_indexed: usize,
    pub updated: usize,
    pub removed: usize,
    pub skipped: usize,
}

/// All 31 standard Quaver `Map` rate-difficulty columns from 0.5x to 2.0x in 0.05x steps.
const RATE_COLUMNS: &[(f64, &str)] = &[
    (0.50, "Difficulty05X"),
    (0.55, "Difficulty055X"),
    (0.60, "Difficulty06X"),
    (0.65, "Difficulty065X"),
    (0.70, "Difficulty07X"),
    (0.75, "Difficulty075X"),
    (0.80, "Difficulty08X"),
    (0.85, "Difficulty085X"),
    (0.90, "Difficulty09X"),
    (0.95, "Difficulty095X"),
    (1.00, "Difficulty10X"),
    (1.05, "Difficulty105X"),
    (1.10, "Difficulty11X"),
    (1.15, "Difficulty115X"),
    (1.20, "Difficulty12X"),
    (1.25, "Difficulty125X"),
    (1.30, "Difficulty13X"),
    (1.35, "Difficulty135X"),
    (1.40, "Difficulty14X"),
    (1.45, "Difficulty145X"),
    (1.50, "Difficulty15X"),
    (1.55, "Difficulty155X"),
    (1.60, "Difficulty16X"),
    (1.65, "Difficulty165X"),
    (1.70, "Difficulty17X"),
    (1.75, "Difficulty175X"),
    (1.80, "Difficulty18X"),
    (1.85, "Difficulty185X"),
    (1.90, "Difficulty19X"),
    (1.95, "Difficulty195X"),
    (2.00, "Difficulty20X"),
];

pub fn parse_difficulties_json(raw: &str) -> Vec<(f64, f64)> {
    let mut pairs: Vec<(f64, f64)> = serde_json::from_str::<Vec<(f64, f64)>>(raw)
        .unwrap_or_default()
        .into_iter()
        .filter(|(r, d)| r.is_finite() && *r > 0.0 && d.is_finite() && *d > 0.0)
        .collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    pairs
}

/// Look up game difficulty at `rate`: exact match within 0.011x, or linear interpolation
/// between the two surrounding rates when bracketed.
pub fn difficulty_at_rate(diffs: &[(f64, f64)], rate: f64) -> Option<f64> {
    if diffs.is_empty() || !rate.is_finite() || rate <= 0.0 {
        return None;
    }
    if let Some(&(_, d)) = diffs.iter().find(|(r, _)| (r - rate).abs() <= 0.011) {
        return Some(d);
    }
    let mut below: Option<(f64, f64)> = None;
    let mut above: Option<(f64, f64)> = None;
    for &(r, d) in diffs {
        if r < rate {
            if below.is_none_or(|(br, _)| r > br) {
                below = Some((r, d));
            }
        } else if r > rate && above.is_none_or(|(ar, _)| r < ar) {
            above = Some((r, d));
        }
    }
    match (below, above) {
        (Some((r0, d0)), Some((r1, d1))) if (r1 - r0).abs() > 1e-9 => {
            let t = (rate - r0) / (r1 - r0);
            Some(d0 + t * (d1 - d0))
        }
        _ => None,
    }
}

struct DiscoveredChart {
    md5: String,
    qua_path: PathBuf,
    file_mtime: i64,
    map_id: Option<i64>,
    mapset_id: Option<i64>,
    db_bg_rel: Option<String>,
    difficulties: Vec<(f64, f64)>,
}

fn file_mtime_secs(path: &Path) -> Option<(i64, i64)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Some((mtime, md.len() as i64))
}

fn walk_qua_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            walk_qua_files(&p, depth + 1, out);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("qua")) {
            out.push(p);
        }
    }
}

fn is_practice_meta(creator: &str, title: &str, map_id: Option<i64>, mapset_id: Option<i64>) -> bool {
    creator == "RhythmSync"
        && map_id.unwrap_or(-1) <= 0
        && mapset_id.unwrap_or(-1) <= 0
        && title.contains("[Drill ")
}

fn read_quaver_db_maps(quaver_dir: &Path) -> Vec<DiscoveredChart> {
    let db_path = quaver_dir.join("quaver.db");
    if !db_path.is_file() {
        return Vec::new();
    }
    let Ok(qconn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Vec::new();
    };
    let _ = qconn.busy_timeout(Duration::from_millis(5000));

    let cols: HashSet<String> = qconn
        .prepare("PRAGMA table_info(Map)")
        .ok()
        .and_then(|mut st| {
            st.query_map([], |r| r.get::<_, String>(1))
                .ok()
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    if !cols.contains("Md5Checksum") || !cols.contains("Directory") || !cols.contains("Path") {
        return Vec::new();
    }

    let rate_cols: Vec<(f64, &str)> = RATE_COLUMNS
        .iter()
        .copied()
        .filter(|(_, name)| cols.contains(*name))
        .collect();

    let sel = |name: &str| if cols.contains(name) { name.to_string() } else { "NULL".to_string() };
    let mut select_parts = vec![
        "Md5Checksum".to_string(),
        "Directory".to_string(),
        "Path".to_string(),
        sel("MapId"),
        sel("MapSetId"),
        sel("Title"),
        sel("Creator"),
        sel("Mode"),
        sel("BackgroundPath"),
    ];
    for (_, rc) in &rate_cols {
        select_parts.push((*rc).to_string());
    }
    let sql = format!("SELECT {} FROM Map WHERE Md5Checksum IS NOT NULL", select_parts.join(", "));
    let Ok(mut stmt) = qconn.prepare(&sql) else {
        return Vec::new();
    };

    let songs_dir = quaver_dir.join("Songs");
    let mut out = Vec::new();
    let Ok(rows) = stmt.query_map([], |r| {
        let md5: String = r.get(0)?;
        let dir: String = r.get::<_, Option<String>>(1)?.unwrap_or_default();
        let rel: String = r.get::<_, Option<String>>(2)?.unwrap_or_default();
        let map_id: Option<i64> = r.get::<_, Option<i64>>(3).ok().flatten().filter(|&v| v > 0);
        let mapset_id: Option<i64> = r.get::<_, Option<i64>>(4).ok().flatten().filter(|&v| v > 0);
        let title: String = r.get::<_, Option<String>>(5)?.unwrap_or_default();
        let creator: String = r.get::<_, Option<String>>(6)?.unwrap_or_default();
        let mode: Option<i64> = r.get::<_, Option<i64>>(7).ok().flatten();
        let bg_rel: Option<String> = r.get::<_, Option<String>>(8).ok().flatten();
        let mut diffs = Vec::new();
        for (idx, &(rate, _)) in rate_cols.iter().enumerate() {
            if let Ok(Some(d)) = r.get::<_, Option<f64>>(9 + idx) {
                if d.is_finite() && d > 0.0 {
                    diffs.push((rate, d));
                }
            }
        }
        Ok((md5, dir, rel, map_id, mapset_id, title, creator, mode, bg_rel, diffs))
    }) else {
        return Vec::new();
    };

    let Ok(songs_canon) = songs_dir.canonicalize() else {
        return Vec::new();
    };
    let is_safe_rel = |p: &str| {
        let path = Path::new(p);
        !path.is_absolute()
            && path.components().all(|c| matches!(c, std::path::Component::Normal(_)))
    };

    for row in rows.flatten() {
        let (md5, dir, rel, map_id, mapset_id, title, creator, mode, bg_rel, diffs) = row;
        if let Some(m) = mode {
            // Quaver GameMode: 1 = Keys4, 2 = Keys7. Skip unknown modes if specified.
            if m != 0 && m != 1 && m != 2 {
                continue;
            }
        }
        if is_practice_meta(&creator, &title, map_id, mapset_id) {
            continue;
        }
        let trimmed_md5 = md5.trim().to_ascii_lowercase();
        let dir_t = dir.trim();
        let rel_t = rel.trim();
        if trimmed_md5.is_empty() || dir_t.is_empty() || rel_t.is_empty() || !is_safe_rel(dir_t) || !is_safe_rel(rel_t) {
            continue;
        }
        let qua_path = songs_dir.join(dir_t).join(rel_t);
        let Ok(qua_canon) = qua_path.canonicalize() else {
            continue;
        };
        if !qua_canon.starts_with(&songs_canon)
            || !qua_canon.is_file()
            || qua_canon.extension().and_then(|e| e.to_str()).map(|s| s.eq_ignore_ascii_case("qua")) != Some(true)
        {
            continue;
        }
        let Some((mtime, _)) = file_mtime_secs(&qua_canon) else { continue };
        out.push(DiscoveredChart {
            md5: trimmed_md5,
            qua_path: qua_canon,
            file_mtime: mtime,
            map_id,
            mapset_id,
            db_bg_rel: bg_rel,
            difficulties: diffs,
        });
    }
    out
}

struct ProfiledRow {
    md5: String,
    key_count: u8,
    map_id: Option<i64>,
    mapset_id: Option<i64>,
    title: String,
    artist: String,
    difficulty_name: String,
    creator: String,
    qua_path: String,
    background_path: Option<String>,
    length_ms: i32,
    bpm: f64,
    difficulties_json: String,
    profile_version: String,
    profile_json: String,
    file_mtime: i64,
    was_existing: bool,
}

/// Incrementally index and profile all installed Quaver charts (`quaver.db` + `<Quaver>/Songs`)
/// into RhythmSync's `chart_catalog` table.
pub fn sync_catalog<F>(conn: &Connection, quaver_dir: &Path, on_progress: F) -> Result<CatalogSyncReport, String>
where
    F: Fn(usize, usize) + Send + Sync,
{
    let mut by_md5: HashMap<String, DiscoveredChart> = HashMap::new();
    let mut seen_paths: HashSet<String> = HashSet::new();

    for item in read_quaver_db_maps(quaver_dir) {
        let pkey = item.qua_path.to_string_lossy().to_ascii_lowercase();
        seen_paths.insert(pkey);
        by_md5.entry(item.md5.clone()).or_insert(item);
    }

    // Fallback walk of <Quaver>/Songs to catch newly dropped/unindexed .qua files.
    let songs_dir = quaver_dir.join("Songs");
    if songs_dir.is_dir() {
        let mut disk_files = Vec::new();
        walk_qua_files(&songs_dir, 0, &mut disk_files);

        let mut cached_index: HashMap<String, (String, i64, i64)> = HashMap::new();
        if let Ok(mut st) = conn.prepare("SELECT path, hash, mtime, size FROM chart_index") {
            if let Ok(rows) = st.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, (r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))
            }) {
                cached_index.extend(rows.flatten());
            }
        }

        for f in disk_files {
            let pkey = f
                .canonicalize()
                .unwrap_or_else(|_| f.clone())
                .to_string_lossy()
                .to_ascii_lowercase();
            if seen_paths.contains(&pkey) {
                continue;
            }
            let Some((mtime, size)) = file_mtime_secs(&f) else { continue };
            let path_str = f.to_string_lossy().to_string();
            let md5 = match cached_index.get(&path_str) {
                Some((h, m, s)) if *m == mtime && *s == size => h.to_ascii_lowercase(),
                _ => {
                    let Ok(bytes) = std::fs::read(&f) else { continue };
                    quaver::md5_hex(&bytes).to_ascii_lowercase()
                }
            };
            by_md5.entry(md5.clone()).or_insert(DiscoveredChart {
                md5,
                qua_path: f,
                file_mtime: mtime,
                map_id: None,
                mapset_id: None,
                db_bg_rel: None,
                difficulties: Vec::new(),
            });
        }
    }

    // Load existing chart_catalog state to avoid redundant .qua re-parsing.
    struct ExistingRow {
        file_mtime: i64,
        profile_version: String,
        difficulties_json: String,
        map_id: Option<i64>,
        mapset_id: Option<i64>,
        background_path: Option<String>,
    }
    let mut existing: HashMap<String, ExistingRow> = HashMap::new();
    {
        let mut st = conn
            .prepare(
                "SELECT md5, file_mtime, profile_version, difficulties_json, map_id, mapset_id, background_path
                 FROM chart_catalog WHERE game = 'quaver'",
            )
            .map_err(|e| format!("Could not read chart_catalog: {e}"))?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    ExistingRow {
                        file_mtime: r.get(1)?,
                        profile_version: r.get(2)?,
                        difficulties_json: r.get(3)?,
                        map_id: r.get(4)?,
                        mapset_id: r.get(5)?,
                        background_path: r.get(6)?,
                    },
                ))
            })
            .map_err(|e| format!("Could not query chart_catalog: {e}"))?;
        for (md5, row) in rows.flatten() {
            existing.insert(md5.to_ascii_lowercase(), row);
        }
    }

    let mut to_parse: Vec<(DiscoveredChart, bool)> = Vec::new();
    let mut meta_updates: Vec<(String, String, Option<i64>, Option<i64>, Option<String>)> = Vec::new();
    let discovered_keys: HashSet<String> = by_md5.keys().cloned().collect();

    for (md5, disc) in by_md5 {
        if let Some(ex) = existing.get(&md5) {
            if ex.file_mtime == disc.file_mtime && ex.profile_version == CHART_PROFILE_VERSION {
                let diffs_json = serde_json::to_string(&disc.difficulties).unwrap_or_else(|_| "[]".into());
                let resolved_bg = disc
                    .db_bg_rel
                    .as_deref()
                    .and_then(|rel| disc.qua_path.parent().and_then(|p| safe_child_path(p, rel)))
                    .map(|p| p.to_string_lossy().into_owned())
                    .or_else(|| ex.background_path.clone());
                let next_map_id = disc.map_id.or(ex.map_id);
                let next_mapset_id = disc.mapset_id.or(ex.mapset_id);
                if diffs_json != ex.difficulties_json
                    || next_map_id != ex.map_id
                    || next_mapset_id != ex.mapset_id
                    || resolved_bg != ex.background_path
                {
                    meta_updates.push((md5, diffs_json, next_map_id, next_mapset_id, resolved_bg));
                }
                continue;
            }
            to_parse.push((disc, true));
        } else {
            to_parse.push((disc, false));
        }
    }

    // Parallel .qua parsing and ChartProfile extraction across CPU cores.
    let total_to_parse = to_parse.len();
    let done_counter = AtomicUsize::new(0);
    let skipped_counter = AtomicUsize::new(0);
    let mut profiled: Vec<ProfiledRow> = Vec::with_capacity(total_to_parse);

    if !to_parse.is_empty() {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, 8)
            .min(total_to_parse);
        let chunk_size = total_to_parse.div_ceil(workers);
        let prog = &on_progress;
        let done_ref = &done_counter;
        let skip_ref = &skipped_counter;

        let partials: Vec<Vec<ProfiledRow>> = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(workers);
            for chunk in to_parse.chunks(chunk_size) {
                handles.push(s.spawn(move || {
                    let mut local = Vec::with_capacity(chunk.len());
                    for (disc, was_existing) in chunk {
                        let parsed = (|| -> Option<ProfiledRow> {
                            let bytes = std::fs::read(&disc.qua_path).ok()?;
                            let chart = quaver::parse_chart(&bytes).ok()?;
                            if chart.key_count != 4 && chart.key_count != 7 {
                                return None;
                            }
                            if is_practice_chart(&chart) {
                                return None;
                            }
                            let diff_1x = difficulty_at_rate(&disc.difficulties, 1.0);
                            let profile = extract_chart_profile(&chart, diff_1x);
                            let profile_json = serde_json::to_string(&profile).ok()?;
                            let difficulties_json =
                                serde_json::to_string(&disc.difficulties).unwrap_or_else(|_| "[]".into());
                            let bg_path = chart
                                .background_file
                                .as_deref()
                                .or(disc.db_bg_rel.as_deref())
                                .and_then(|rel| disc.qua_path.parent().and_then(|p| safe_child_path(p, rel)))
                                .map(|p| p.to_string_lossy().into_owned());
                            Some(ProfiledRow {
                                md5: disc.md5.clone(),
                                key_count: chart.key_count,
                                map_id: disc.map_id.or(chart.map_id),
                                mapset_id: disc.mapset_id.or(chart.mapset_id),
                                title: chart.title,
                                artist: chart.artist,
                                difficulty_name: chart.difficulty_name,
                                creator: chart.creator,
                                qua_path: disc.qua_path.to_string_lossy().into_owned(),
                                background_path: bg_path,
                                length_ms: profile.length_ms,
                                bpm: profile.dominant_bpm,
                                difficulties_json,
                                profile_version: CHART_PROFILE_VERSION.to_string(),
                                profile_json,
                                file_mtime: disc.file_mtime,
                                was_existing: *was_existing,
                            })
                        })();

                        match parsed {
                            Some(row) => local.push(row),
                            None => {
                                skip_ref.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        let d = done_ref.fetch_add(1, Ordering::Relaxed) + 1;
                        if d == total_to_parse || d % 12 == 0 {
                            prog(d, total_to_parse);
                        }
                    }
                    local
                }));
            }
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        for part in partials {
            profiled.extend(part);
        }
    }

    // Commit upserts, metadata-only updates, and stale removals in one transaction.
    let mut report = CatalogSyncReport {
        skipped: skipped_counter.load(Ordering::Relaxed),
        ..Default::default()
    };
    let indexed_at = now_ms();
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("Could not start chart_catalog transaction: {e}"))?;

    // Remove deleted / uninstalled charts.
    for old_md5 in existing.keys() {
        if !discovered_keys.contains(old_md5) {
            tx.execute("DELETE FROM chart_catalog WHERE LOWER(md5)=?1", [old_md5])
                .map_err(|e| format!("Could not delete removed chart: {e}"))?;
            report.removed += 1;
        }
    }

    // Apply metadata-only refreshes.
    if !meta_updates.is_empty() {
        let mut upd = tx
            .prepare(
                "UPDATE chart_catalog
                 SET difficulties_json=?2, map_id=?3, mapset_id=?4, background_path=?5, indexed_at=?6
                 WHERE LOWER(md5)=?1",
            )
            .map_err(|e| format!("Could not prepare metadata update: {e}"))?;
        for (md5, diffs_json, map_id, mapset_id, bg) in meta_updates {
            upd.execute(params![md5, diffs_json, map_id, mapset_id, bg, indexed_at])
                .map_err(|e| format!("Could not update chart metadata: {e}"))?;
            report.updated += 1;
        }
    }

    // Upsert newly profiled rows.
    if !profiled.is_empty() {
        let mut ins = tx
            .prepare(
                "INSERT INTO chart_catalog(
                    md5, game, key_count, map_id, mapset_id, title, artist, difficulty_name, creator,
                    qua_path, background_path, length_ms, bpm, difficulties_json,
                    profile_version, profile_json, file_mtime, indexed_at
                 ) VALUES (?1,'quaver',?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
                 ON CONFLICT(md5) DO UPDATE SET
                    key_count=excluded.key_count,
                    map_id=COALESCE(excluded.map_id, chart_catalog.map_id),
                    mapset_id=COALESCE(excluded.mapset_id, chart_catalog.mapset_id),
                    title=excluded.title,
                    artist=excluded.artist,
                    difficulty_name=excluded.difficulty_name,
                    creator=excluded.creator,
                    qua_path=excluded.qua_path,
                    background_path=excluded.background_path,
                    length_ms=excluded.length_ms,
                    bpm=excluded.bpm,
                    difficulties_json=excluded.difficulties_json,
                    profile_version=excluded.profile_version,
                    profile_json=excluded.profile_json,
                    file_mtime=excluded.file_mtime,
                    indexed_at=excluded.indexed_at",
            )
            .map_err(|e| format!("Could not prepare catalog upsert: {e}"))?;
        for row in profiled {
            ins.execute(params![
                row.md5,
                row.key_count as i64,
                row.map_id,
                row.mapset_id,
                row.title,
                row.artist,
                row.difficulty_name,
                row.creator,
                row.qua_path,
                row.background_path,
                row.length_ms,
                row.bpm,
                row.difficulties_json,
                row.profile_version,
                row.profile_json,
                row.file_mtime,
                indexed_at,
            ])
            .map_err(|e| format!("Could not upsert catalog row: {e}"))?;
            if row.was_existing {
                report.updated += 1;
            } else {
                report.newly_indexed += 1;
            }
        }
    }

    let total: i64 = tx
        .query_row("SELECT COUNT(*) FROM chart_catalog", [], |r| r.get(0))
        .unwrap_or(0);
    tx.commit()
        .map_err(|e| format!("Could not commit chart_catalog sync: {e}"))?;
    report.total = total.max(0) as usize;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use rhythm_core::chart_profile::ChartProfile;

    fn sample_qua(title: &str, creator: &str, mode: &str, notes: usize) -> String {
        let mut s = format!(
            "AudioFile: audio.mp3\nMode: {mode}\nTitle: {title}\nArtist: TestArtist\nCreator: {creator}\nDifficultyName: Hard\nTimingPoints:\n- Bpm: 180\nHitObjects:\n"
        );
        let lanes = if mode == "Keys7" { 7 } else { 4 };
        for i in 0..notes {
            let t = i * 120;
            let lane = (i % lanes) + 1;
            s.push_str(&format!("- StartTime: {t}\n  Lane: {lane}\n"));
        }
        s
    }

    #[test]
    fn difficulty_at_rate_matches_and_interpolates() {
        let diffs = vec![(0.8, 12.0), (1.0, 16.0), (1.2, 22.0)];
        assert_eq!(difficulty_at_rate(&diffs, 1.0), Some(16.0));
        assert!((difficulty_at_rate(&diffs, 1.1).unwrap() - 19.0).abs() < 1e-9);
        assert_eq!(difficulty_at_rate(&diffs, 1.5), None);
    }

    #[test]
    fn sync_catalog_indexes_caches_adds_and_prunes_charts() {
        let root = std::env::temp_dir().join(format!("rhythmsync-cat-test-{}", now_ms()));
        let songs = root.join("Songs");
        let dir_a = songs.join("set_a");
        let dir_b = songs.join("set_b");
        let dir_drill = songs.join("drill_set");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        std::fs::create_dir_all(&dir_drill).unwrap();

        let qua_4k = sample_qua("Alpha Stream", "MapperA", "Keys4", 120);
        let qua_7k = sample_qua("Beta Seven", "MapperB", "Keys7", 120);
        let qua_drill = sample_qua("Alpha [Drill 1]", "RhythmSync", "Keys4", 40);

        let path_4k = dir_a.join("alpha.qua");
        let path_7k = dir_b.join("beta.qua");
        let path_drill = dir_drill.join("drill.qua");
        std::fs::write(&path_4k, &qua_4k).unwrap();
        std::fs::write(&path_7k, &qua_7k).unwrap();
        std::fs::write(&path_drill, &qua_drill).unwrap();

        let md5_4k = quaver::md5_hex(qua_4k.as_bytes());
        let md5_7k = quaver::md5_hex(qua_7k.as_bytes());
        let md5_drill = quaver::md5_hex(qua_drill.as_bytes());

        // Mock quaver.db with Map table including rate difficulty columns.
        let qdb = Connection::open(root.join("quaver.db")).unwrap();
        qdb.execute_batch(
            "CREATE TABLE Map(
                Md5Checksum TEXT, Directory TEXT, Path TEXT, MapId INTEGER, MapSetId INTEGER,
                Title TEXT, Artist TEXT, Creator TEXT, DifficultyName TEXT, Mode INTEGER,
                SongLength INTEGER, Bpm REAL, BackgroundPath TEXT,
                Difficulty08X REAL, Difficulty10X REAL, Difficulty12X REAL
            );",
        )
        .unwrap();
        qdb.execute(
            "INSERT INTO Map VALUES (?1,'set_a','alpha.qua',101,10,'Alpha Stream','TestArtist','MapperA','Hard',1,15000,180.0,NULL,14.0,18.5,24.0)",
            [&md5_4k],
        )
        .unwrap();
        qdb.execute(
            "INSERT INTO Map VALUES (?1,'set_b','beta.qua',102,11,'Beta Seven','TestArtist','MapperB','Hard',2,15000,180.0,NULL,11.0,15.0,20.0)",
            [&md5_7k],
        )
        .unwrap();
        qdb.execute(
            "INSERT INTO Map VALUES (?1,'drill_set','drill.qua',-1,-1,'Alpha [Drill 1]','TestArtist','RhythmSync','Drill',1,5000,180.0,NULL,10.0,12.0,14.0)",
            [&md5_drill],
        )
        .unwrap();
        drop(qdb);

        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();

        // 1. Initial sync indexes 4K & 7K and skips practice drill clip.
        let r1 = sync_catalog(&conn, &root, |_, _| {}).unwrap();
        assert_eq!(r1.newly_indexed, 2);
        assert_eq!(r1.total, 2);
        assert_eq!(r1.removed, 0);

        let (diffs_raw, prof_raw): (String, String) = conn
            .query_row(
                "SELECT difficulties_json, profile_json FROM chart_catalog WHERE md5=?1",
                [&md5_4k],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let diffs = parse_difficulties_json(&diffs_raw);
        assert_eq!(difficulty_at_rate(&diffs, 1.0), Some(18.5));
        assert_eq!(difficulty_at_rate(&diffs, 1.2), Some(24.0));
        let prof: ChartProfile = serde_json::from_str(&prof_raw).unwrap();
        assert_eq!(prof.key_count, 4);
        assert_eq!(prof.note_count, 120);

        // 2. Second sync with no changes is an incremental no-op.
        let r2 = sync_catalog(&conn, &root, |_, _| {}).unwrap();
        assert_eq!(r2.newly_indexed, 0);
        assert_eq!(r2.updated, 0);
        assert_eq!(r2.removed, 0);
        assert_eq!(r2.total, 2);

        // 3. Adding a new .qua on disk (not even in quaver.db yet) is picked up automatically.
        let dir_c = songs.join("set_c");
        std::fs::create_dir_all(&dir_c).unwrap();
        let path_c = dir_c.join("gamma.qua");
        std::fs::write(&path_c, sample_qua("Gamma New", "MapperC", "Keys4", 90)).unwrap();
        let r3 = sync_catalog(&conn, &root, |_, _| {}).unwrap();
        assert_eq!(r3.newly_indexed, 1);
        assert_eq!(r3.total, 3);

        // 4. Deleting a chart prunes it from chart_catalog.
        std::fs::remove_file(&path_c).unwrap();
        let r4 = sync_catalog(&conn, &root, |_, _| {}).unwrap();
        assert_eq!(r4.removed, 1);
        assert_eq!(r4.total, 2);

        let _ = std::fs::remove_dir_all(&root);
    }
}
