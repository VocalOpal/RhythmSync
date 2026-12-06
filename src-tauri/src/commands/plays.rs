use super::*;

// ---------------------------------------------------------------------------
// App / setup
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let qd = quaver_dir(&s);
        let player: Option<String> = s
            .conn
            .query_row("SELECT player_name FROM plays GROUP BY player_name ORDER BY COUNT(*) DESC LIMIT 1", [], |r| r.get(0))
            .optional()
            .map_err(e)?;
        let qcfg = qd.as_deref().and_then(crate::system::read_quaver_config);
        let counts: (i64, i64) = s
            .conn
            .query_row("SELECT (SELECT COUNT(*) FROM plays), (SELECT COUNT(*) FROM charts)", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(e)?;
        let games: Vec<String> = {
            let mut st = s.conn.prepare("SELECT game FROM plays GROUP BY game ORDER BY MAX(played_at) DESC").map_err(e)?;
            let rows = st.query_map([], |r| r.get(0)).map_err(e)?;
            rows.flatten().collect()
        };
        Ok(json!({
            "games": games,
            "active_game": active_game(&s.conn),
            "app_version": env!("CARGO_PKG_VERSION"),
            "data_dir": s.data_dir,
            "schema_version": db::schema_version(&s.conn),
            "parser_version": PARSER_VERSION,
            "analysis_version": ANALYSIS_VERSION,
            "quaver_dir": qd,
            "quaver_audio_offset": qcfg.as_ref().and_then(|o| o.global_audio_offset),
            "quaver_visual_offset": qcfg.as_ref().and_then(|o| o.visual_offset),
            "quaver_scroll_speed_4k": qcfg.as_ref().and_then(|o| o.scroll_speed_4k),
            "quaver_fps_limit": qcfg.as_ref().and_then(|o| o.custom_fps_limit),
            "quaver_fps_limiter_type": qcfg.as_ref().and_then(|o| o.fps_limiter_type.clone()),
            "quaver_smooth_audio_timing": qcfg.as_ref().and_then(|o| o.smooth_audio_timing),
            "quaver_device_buffer_ms": qcfg.as_ref().and_then(|o| o.device_period_ms.zip(o.device_buffer_mult).map(|(p, m)| p * m)),
            "quaver_volume_effect": qcfg.as_ref().and_then(|o| o.volume_effect),
            "player_name": player,
            "display_name": db::get_setting(&s.conn, "display_name"),
            "play_count": counts.0,
            "chart_count": counts.1,
        }))
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn inspect_system(state: State<'_, AppState>) -> R<crate::system::SystemSnapshot> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            quaver_dir(&s)
        };
        crate::system::inspect_system(dir.as_deref())
    })
    .await
    .map_err(e)
}

#[tauri::command]
pub async fn set_quaver_dir(app: tauri::AppHandle, state: State<'_, AppState>, path: String) -> R<()> {
    check_len("path", &path, 1024)?;
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&path);
        if !(p.join("Songs").is_dir() && (p.join("Data").is_dir() || p.join("Replays").is_dir())) {
            return Err("That folder doesn't look like a Quaver install (expected Songs and Data folders).".into());
        }
        {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            db::set_setting(&s.conn, "quaver_dir", &path).map_err(e)?;
        }
        crate::watcher::watch_quaver_dir(&app, p);
        Ok(())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn scan_quaver(app: tauri::AppHandle, state: State<'_, AppState>) -> R<ImportReport> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, index, mut report) = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s).ok_or("Quaver install not found. Choose its folder in Games & devices.")?;
            import::snapshot_quaver_settings(&s.conn, &dir);
            let _ = app.emit("import-progress", json!({"stage": "indexing charts"}));
            let index = import::index_charts(&s.conn, &dir.join("Songs"));
            let mut files = Vec::new();
            for sub in [dir.join("Data").join("r"), dir.join("Replays")] {
                if let Ok(rd) = std::fs::read_dir(sub) {
                    files.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("qr"))));
                }
            }
            let mut report = ImportReport::default();
            let mut cache = ChartCache::default();
            let total = files.len();
            let tx = s.conn.unchecked_transaction().map_err(e)?;
            for (i, f) in files.iter().enumerate() {
                if i % 5 == 0 {
                    let _ = app.emit("import-progress", json!({"stage": "importing", "done": i, "total": total}));
                }
                import::import_replay(&s, &mut cache, f, &index, Some(&dir), &mut report);
            }
            tx.commit().map_err(e)?;
            import::backfill_quaver_metadata(&s, Some(&dir));
            (dir, index, report)
        };
        // Recompute stale/missing plays lock-free across CPU cores so reads & UI stay instant.
        let retry = import::recompute_unlocked(&wr, true, &index, Some(&dir), |done, total| {
            let _ = app.emit("import-progress", json!({"stage": "recomputing", "done": done, "total": total}));
        });
        report.errors.extend(retry.errors);
        {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            allow_backgrounds(&app, &s);
            coach::resolve_live_predictions(&s.conn);
        }
        if report.imported > 0 {
            coach::maybe_auto_sync_playlists(&app, &wr, &dir);
        }
        let _ = app.emit("import-progress", json!({"stage": "done"}));
        Ok(report)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn import_files(app: tauri::AppHandle, state: State<'_, AppState>, paths: Vec<String>) -> R<ImportReport> {
    if paths.len() > 5000 {
        return Err("Too many files at once (max 5000).".into());
    }
    for p in &paths {
        check_len("file path", p, 2048)?;
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, index, mut report) = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s);
            let mut report = ImportReport::default();
            let mut cache = ChartCache::default();
            let has_ext = |p: &PathBuf, x: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(x));
            let all: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            let osu_maps: Vec<PathBuf> = all.iter().filter(|p| has_ext(p, "osu")).cloned().collect();
            let osu_replays: Vec<PathBuf> = all.iter().filter(|p| has_ext(p, "osr")).cloned().collect();
            if !osu_maps.is_empty() || !osu_replays.is_empty() {
                let dirs = crate::osu_import::osu_dirs(&s.conn);
                let tx = s.conn.unchecked_transaction().map_err(e)?;
                crate::osu_import::import_files(&s, &osu_maps, &osu_replays, &dirs, &mut report);
                tx.commit().map_err(e)?;
                let retry = crate::osu_import::recompute(&s, true, &crate::osu_import::index_beatmaps(&s.conn, &dirs));
                report.errors.extend(retry.errors);
            }
            let (charts, replays): (Vec<PathBuf>, Vec<PathBuf>) =
                all.into_iter().filter(|p| !has_ext(p, "osu") && !has_ext(p, "osr")).partition(|p| has_ext(p, "qua"));
            let tx = s.conn.unchecked_transaction().map_err(e)?;
            for c in &charts {
                import::import_chart_file(&s, &mut cache, c, &mut report);
            }
            let index = match &dir {
                Some(d) => import::index_charts(&s.conn, &d.join("Songs")),
                None => HashMap::new(),
            };
            for r in replays.iter().filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("qr"))) {
                import::import_replay(&s, &mut cache, r, &index, dir.as_deref(), &mut report);
            }
            tx.commit().map_err(e)?;
            for r in replays.iter().filter(|p| !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("qr"))) {
                report.errors.push(format!("{}: unsupported file type (Quaver .qr/.qua and osu! .osr/.osu are supported)", r.display()));
            }
            (dir, index, report)
        };
        let retry = import::recompute_unlocked(&wr, true, &index, dir.as_deref(), |done, total| {
            let _ = app.emit("import-progress", json!({"stage": "recomputing", "done": done, "total": total}));
        });
        report.errors.extend(retry.errors);
        {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            allow_backgrounds(&app, &s);
            coach::resolve_live_predictions(&s.conn);
        }
        if report.imported > 0 {
            if let Some(ref d) = dir {
                coach::maybe_auto_sync_playlists(&app, &wr, d);
            }
        }
        let _ = app.emit("import-progress", json!({"stage": "done"}));
        Ok(report)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn recompute_all(app: tauri::AppHandle, state: State<'_, AppState>) -> R<ImportReport> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, index) = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s);
            let index = match &dir {
                Some(d) => import::index_charts(&s.conn, &d.join("Songs")),
                None => HashMap::new(),
            };
            import::backfill_quaver_metadata(&s, dir.as_deref());
            (dir, index)
        };
        let mut rep = import::recompute_unlocked(&wr, false, &index, dir.as_deref(), |done, total| {
            let _ = app.emit("import-progress", json!({"stage": "recomputing", "done": done, "total": total}));
        });
        {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let dirs = crate::osu_import::osu_dirs(&s.conn);
            let osu = crate::osu_import::recompute(&s, false, &crate::osu_import::index_beatmaps(&s.conn, &dirs));
            rep.scanned += osu.scanned;
            rep.imported += osu.imported;
            rep.errors.extend(osu.errors);
            allow_backgrounds(&app, &s);
            coach::resolve_live_predictions(&s.conn);
        }
        let _ = app.emit("import-progress", json!({"stage": "done"}));
        Ok(rep)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn osu_info(state: State<'_, AppState>) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let dirs = crate::osu_import::osu_dirs(&s.conn);
        let plays: i64 = s.conn.query_row("SELECT COUNT(*) FROM plays WHERE game='osu_mania'", [], |r| r.get(0)).map_err(e)?;
        Ok(json!({ "lazer_dir": dirs.lazer, "stable_dir": dirs.stable, "play_count": plays }))
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn set_osu_dir(app: tauri::AppHandle, state: State<'_, AppState>, path: String) -> R<String> {
    check_len("path", &path, 1024)?;
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let kind = crate::osu_import::classify_dir(Path::new(&path))
            .ok_or("That folder doesn't look like osu!. Pick the osu!lazer data folder (with files/ and client.realm) or the osu!stable folder (with Songs/ and osu!.exe).")?;
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        db::set_setting(&s.conn, if kind == "lazer" { "osu_lazer_dir" } else { "osu_stable_dir" }, &path).map_err(e)?;
        let dirs = crate::osu_import::osu_dirs(&s.conn);
        crate::watcher::watch_osu_dirs(&app, dirs.lazer.as_deref(), dirs.stable.as_deref());
        Ok(kind.to_string())
    })
    .await
    .map_err(e)?
}

/// Auto-sync: `full` catches up on plays made while RhythmSync was closed; otherwise only the
/// files the osu! folder watcher saw change are imported.
#[tauri::command]
pub async fn poll_osu_changes(app: tauri::AppHandle, state: State<'_, AppState>, full: Option<bool>) -> R<ImportReport> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        let dirs = crate::osu_import::osu_dirs(&s.conn);
        if !dirs.any() {
            return Ok(ImportReport::default());
        }
        crate::watcher::watch_osu_dirs(&app, dirs.lazer.as_deref(), dirs.stable.as_deref());
        let report = if full == Some(true) {
            crate::watcher::take_osu_pending();
            crate::osu_import::sync(&s, &dirs)
        } else {
            let paths = crate::watcher::take_osu_pending();
            crate::osu_import::import_changed(&s, &paths)
        };
        if report.imported > 0 {
            allow_backgrounds(&app, &s);
            coach::resolve_live_predictions(&s.conn);
        }
        Ok(report)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn scan_osu(app: tauri::AppHandle, state: State<'_, AppState>) -> R<ImportReport> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        let dirs = crate::osu_import::osu_dirs(&s.conn);
        if !dirs.any() {
            return Err("osu! not found. Choose your osu!lazer or osu!stable folder in Games & devices.".into());
        }
        let _ = app.emit("import-progress", json!({"stage": "scanning osu!"}));
        let report = crate::osu_import::sync(&s, &dirs);
        allow_backgrounds(&app, &s);
        coach::resolve_live_predictions(&s.conn);
        let _ = app.emit("import-progress", json!({"stage": "done"}));
        Ok(report)
    })
    .await
    .map_err(e)?
}

// ---------------------------------------------------------------------------
// Plays
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, Clone)]
pub struct PlaySummary {
    pub id: i64,
    pub played_at: i64,
    pub status: String,
    pub status_detail: String,
    pub rate: f64,
    pub mod_names: String,
    pub tags: String,
    pub chart_id: Option<i64>,
    pub title: String,
    pub artist: String,
    pub difficulty_name: String,
    pub creator: String,
    pub key_count: Option<i64>,
    pub avg_nps: Option<f64>,
    pub game_difficulty: Option<f64>,
    pub accuracy: f64,
    pub grade: String,
    pub counts: Vec<i64>,
    pub max_combo: i64,
    pub spread: Option<f64>,
    pub bias: Option<f64>,
    pub ended_early: bool,
    pub device_profile_id: Option<i64>,
    pub device_name: Option<String>,
    pub game_offset_ms: Option<i64>,
    pub game_offset_source: Option<String>,
    pub background_path: Option<String>,
    pub scroll_speed: Option<i64>,
    pub frame_quant_ms: Option<f64>,
    pub fps_limit: Option<i64>,
    pub game: String,
}

const PLAY_SELECT: &str = "SELECT p.id, p.played_at, p.status, p.status_detail, p.rate, p.mod_names, p.tags, p.chart_id,
    COALESCE(c.title, ''), COALESCE(c.artist, ''), COALESCE(c.difficulty_name, ''), COALESCE(c.creator, ''), c.key_count, c.avg_nps, c.game_difficulty,
    p.recorded_json, d.head_mad, d.head_median, COALESCE(d.ended_early, 0), p.device_profile_id, dp.name, p.game_offset_ms, p.game_offset_source, c.background_path, p.scroll_speed, p.frame_quant_ms, p.fps_limit, p.game
    FROM plays p LEFT JOIN charts c ON c.id = p.chart_id LEFT JOIN play_derived d ON d.play_id = p.id LEFT JOIN device_profiles dp ON dp.id = p.device_profile_id";

fn row_to_summary(r: &rusqlite::Row) -> rusqlite::Result<PlaySummary> {
    let rec: Value = serde_json::from_str(&r.get::<_, String>(15)?).unwrap_or(Value::Null);
    let acc = rec["accuracy"].as_f64().unwrap_or(0.0);
    let ended: bool = r.get::<_, i64>(18)? != 0;
    let game: String = r.get(27)?;
    let mut title: String = r.get(8)?;
    if title.is_empty() {
        title = "Unknown chart".into();
    }
    Ok(PlaySummary {
        id: r.get(0)?,
        played_at: r.get(1)?,
        status: r.get(2)?,
        status_detail: r.get(3)?,
        rate: r.get(4)?,
        mod_names: r.get(5)?,
        tags: r.get(6)?,
        chart_id: r.get(7)?,
        title,
        artist: r.get(9)?,
        difficulty_name: r.get(10)?,
        creator: r.get(11)?,
        key_count: r.get(12)?,
        avg_nps: r.get(13)?,
        game_difficulty: r.get(14)?,
        accuracy: acc,
        grade: if game == crate::osu_import::GAME { osu_grade(acc, ended) } else { grade(acc, ended) }.into(),
        counts: rec["counts"].as_array().map(|a| a.iter().map(|v| v.as_i64().unwrap_or(0)).collect()).unwrap_or_default(),
        max_combo: rec["max_combo"].as_i64().unwrap_or(0),
        spread: r.get(16)?,
        bias: r.get(17)?,
        ended_early: ended,
        device_profile_id: r.get(19)?,
        device_name: r.get(20)?,
        game_offset_ms: r.get(21)?,
        game_offset_source: r.get(22)?,
        background_path: r.get(23)?,
        scroll_speed: r.get(24)?,
        frame_quant_ms: r.get(25)?,
        fps_limit: r.get(26)?,
        game,
    })
}

pub(super) fn all_plays(s: &Store) -> R<Vec<PlaySummary>> {
    let mut st = s.conn.prepare(&format!("{PLAY_SELECT} ORDER BY p.played_at DESC")).map_err(e)?;
    let rows = st.query_map([], row_to_summary).map_err(e)?;
    Ok(rows.flatten().collect())
}

#[tauri::command]
pub async fn list_plays(state: State<'_, AppState>) -> R<Vec<PlaySummary>> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        all_plays(&s)
    })
    .await
    .map_err(e)?
}

#[derive(Serialize)]
pub struct SessionResponse {
    play: PlaySummary,
    chart: Option<Value>,
    recorded: Box<serde_json::value::RawValue>,
    validation: Option<Box<serde_json::value::RawValue>>,
    analysis: Option<Box<serde_json::value::RawValue>>,
    events: Option<Box<serde_json::value::RawValue>>,
    analysis_version: Option<String>,
    plays_on_chart: i64,
    lane_keys: Vec<String>,
    pattern_rules: Vec<Value>,
    prediction_comparison: Option<coach::PlayPredictionComparison>,
    quaver_timing: Option<Value>,
    timing_baseline: Option<rhythm_core::calibration::TimingBaseline>,
}

/// This chart's timing vs the player's usual timing on other charts, under the same game offset
/// and with no per-map offsets, so a map that is simply timed early/late is not blamed on the player.
fn load_timing_baseline(s: &Store, play_id: i64) -> Option<rhythm_core::calibration::TimingBaseline> {
    let (game, chart_id, offset, local, rate): (String, i64, Option<i64>, i64, f64) = s
        .conn
        .query_row(
            "SELECT p.game, p.chart_id, p.game_offset_ms, COALESCE(p.chart_local_offset_ms, c.local_offset_ms, 0), p.rate
             FROM plays p JOIN charts c ON c.id = p.chart_id WHERE p.id = ?1",
            [play_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .ok()?;
    let mut st = s
        .conn
        .prepare_cached(
            "SELECT p.chart_id, d.head_median, COALESCE(p.chart_local_offset_ms, c.local_offset_ms, 0),
                    COALESCE(p.chart_online_offset_ms, c.online_offset_ms, 0)
             FROM plays p JOIN charts c ON c.id = p.chart_id JOIN play_derived d ON d.play_id = p.id
             WHERE p.game = ?1 AND p.game_offset_ms IS ?2 AND p.status IN ('verified','approximate')
               AND c.is_practice = 0 AND d.head_median IS NOT NULL
             ORDER BY p.played_at DESC LIMIT 600",
        )
        .ok()?;
    let rows: Vec<(i64, f64, i64, i64)> = st
        .query_map(params![game, offset], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .ok()?
        .flatten()
        .collect();
    let others: Vec<(i64, f64)> = rows
        .iter()
        .filter(|(c, _, lo, on)| *c != chart_id && *lo == 0 && *on == 0)
        .map(|(c, m, _, _)| (*c, *m))
        .collect();
    let own: Vec<f64> = rows.iter().filter(|(c, _, lo, _)| *c == chart_id && *lo == local).map(|(_, m, _, _)| *m).collect();
    rhythm_core::calibration::timing_baseline(&others, &own, rate, local)
}

fn raw_json_or_null(s: String) -> Box<serde_json::value::RawValue> {
    serde_json::value::RawValue::from_string(s)
        .unwrap_or_else(|_| serde_json::value::RawValue::from_string("null".into()).unwrap())
}

#[tauri::command]
pub async fn get_session(state: State<'_, AppState>, id: i64) -> R<SessionResponse> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let play = s.conn.query_row(&format!("{PLAY_SELECT} WHERE p.id = ?1"), [id], row_to_summary).map_err(e)?;
        let derived: Option<(String, String, String, String)> = s
            .conn
            .query_row(
                "SELECT validation_json, analysis_json, events_json, analysis_version FROM play_derived WHERE play_id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(e)?;
        let recorded: String = s.conn.query_row("SELECT recorded_json FROM plays WHERE id=?1", [id], |r| r.get(0)).map_err(e)?;
        let chart: Option<Value> = match play.chart_id {
            Some(cid) => s
                .conn
                .query_row(
                    "SELECT title, artist, creator, difficulty_name, key_count, note_count, ln_count, length_ms, dominant_bpm, avg_nps, peak_nps, local_offset_ms, online_offset_ms, game_difficulty, map_id, path FROM charts WHERE id=?1",
                    [cid],
                    |r| Ok(json!({
                        "title": r.get::<_, String>(0)?, "artist": r.get::<_, String>(1)?, "creator": r.get::<_, String>(2)?, "difficulty_name": r.get::<_, String>(3)?,
                        "key_count": r.get::<_, i64>(4)?, "note_count": r.get::<_, i64>(5)?, "ln_count": r.get::<_, i64>(6)?, "length_ms": r.get::<_, i64>(7)?,
                        "dominant_bpm": r.get::<_, f64>(8)?, "avg_nps": r.get::<_, f64>(9)?, "peak_nps": r.get::<_, f64>(10)?,
                        "local_offset_ms": r.get::<_, Option<i64>>(11)?, "online_offset_ms": r.get::<_, Option<i64>>(12)?, "game_difficulty": r.get::<_, Option<f64>>(13)?,
                        "map_id": r.get::<_, Option<i64>>(14)?, "path": r.get::<_, Option<String>>(15)?,
                    })),
                )
                .optional()
                .map_err(e)?,
            None => None,
        };
        let other_plays: i64 = match play.chart_id {
            Some(c) => s.conn.query_row("SELECT COUNT(*) FROM plays WHERE chart_id=?1", [c], |r| r.get(0)).map_err(e)?,
            None => 0,
        };
        let dev_layout: Option<String> = play
            .device_profile_id
            .or_else(|| active_device(&s))
            .and_then(|did| s.conn.query_row("SELECT key_layout FROM device_profiles WHERE id=?1", [did], |r| r.get(0)).ok())
            .filter(|l: &String| !l.trim().is_empty());
        let qdir = quaver_dir(&s);
        let comparison_snapshot = coach::load_play_comparison_snapshot(&s, id);
        let timing_baseline = load_timing_baseline(&s, id);
        drop(s);

        let (validation, analysis, events, version) = match derived {
            Some((v, a, ev, ver)) => (
                Some(raw_json_or_null(v)),
                Some(raw_json_or_null(a)),
                Some(raw_json_or_null(ev)),
                Some(ver),
            ),
            None => (None, None, None, None),
        };
        let key_count = play.key_count.and_then(|k| usize::try_from(k).ok()).filter(|&k| k > 0);
        let qcfg = qdir.as_deref().and_then(crate::system::read_quaver_config);
        let lane_keys: Vec<String> = dev_layout
            .as_deref()
            .and_then(|layout| {
                let key_count = key_count?;
                // Match the complete prefix so 1K cannot accidentally pick 11K.
                let mode = format!("{key_count}K");
                let segment = layout.split(['|', '\n']).find(|part| {
                    part.split_once(':').is_some_and(|(prefix, _)| prefix.trim().eq_ignore_ascii_case(&mode))
                });
                let layout = segment.or_else(|| (!layout.contains(':')).then_some(layout))?;
                crate::system::parse_key_layout(layout, key_count)
            })
            .or_else(|| {
                let key_count = key_count?;
                let qc = qcfg.as_ref()?;
                let raw = match key_count {
                    4 => &qc.keys_4k,
                    7 => &qc.keys_7k,
                    _ => return None,
                };
                (raw.len() == key_count).then(|| raw.iter().map(|k| crate::system::short_key_label(k)).collect())
            })
            .unwrap_or_default();
        let quaver_timing = qcfg.as_ref().map(|qc| {
            json!({
                "fps_limiter_type": qc.fps_limiter_type,
                "custom_fps_limit": qc.custom_fps_limit,
                "smooth_audio_timing": qc.smooth_audio_timing,
                "device_period_ms": qc.device_period_ms,
                "device_buffer_mult": qc.device_buffer_mult,
                "device_buffer_ms": qc.device_period_ms.zip(qc.device_buffer_mult).map(|(p, m)| p * m),
            })
        });
        let prediction_comparison = comparison_snapshot.and_then(coach::prediction_comparison_for_play);
        Ok(SessionResponse {
            play,
            chart,
            recorded: raw_json_or_null(recorded),
            validation,
            analysis,
            events,
            analysis_version: version,
            plays_on_chart: other_plays,
            lane_keys,
            pattern_rules: rhythm_core::patterns::TAG_META
                .iter()
                .map(|t| json!({"bit": t.bit, "key": t.key, "label": t.label, "rule": t.rule, "tier": t.tier, "category": t.category}))
                .collect(),
            prediction_comparison,
            quaver_timing,
            timing_baseline,
        })
    })
    .await
    .map_err(e)?
}

#[derive(Deserialize)]
pub struct PlayUpdate {
    id: i64,
    tags: Option<String>,
    device_profile_id: Option<Option<i64>>,
}

#[tauri::command]
pub async fn update_play(state: State<'_, AppState>, update: PlayUpdate) -> R<()> {
    if let Some(ref t) = update.tags {
        check_len("tags", t, 500)?;
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(t) = update.tags {
            let clean: Vec<String> = t.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
            s.conn.execute("UPDATE plays SET tags=?2 WHERE id=?1", params![update.id, clean.join(", ")]).map_err(e)?;
        }
        if let Some(d) = update.device_profile_id {
            s.conn.execute("UPDATE plays SET device_profile_id=?2 WHERE id=?1", params![update.id, d]).map_err(e)?;
        }
        Ok(())
    })
    .await
    .map_err(e)?
}


// ---------------------------------------------------------------------------
// Home
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_home(state: State<'_, AppState>) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let plays = all_plays(&s)?;
        let recent: Vec<&PlaySummary> = plays.iter().take(6).collect();
        let key_count = latest_training_key_count(&s.conn)?;
        let recs = play_records(&s.conn, key_count)?;
        let weak = training::detect_weaknesses(&recs, 20);
        let active_ex: Vec<Value> = {
            let mut st = s.conn.prepare(
                "SELECT e.id, e.title, e.created_at, e.target_reps, e.metric_key, e.practice_chart_id, e.rate, e.baseline_json
                 FROM exercises e LEFT JOIN charts c ON c.id = e.source_chart_id
                 WHERE e.status = 'active' AND COALESCE(c.key_count, json_extract(e.baseline_json, '$.key_count')) IS ?1
                 ORDER BY e.created_at DESC LIMIT 3"
            ).map_err(e)?;
            let raw: Vec<(i64, String, i64, i64, String, Option<i64>, f64, String)> = st
                .query_map([key_count], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)))
                .map_err(e)?
                .flatten()
                .collect();
            raw.into_iter()
                .map(|(id, title, created_at, target_reps, mkey, pchart, rate, base_json)| {
                    let baseline = serde_json::from_str(&base_json).unwrap_or(Value::Null);
                    let dplays = exercise_drill_plays(&s.conn, Some(id), pchart, created_at, None, &mkey).unwrap_or_default();
                    let coaching = exercise_coaching(&mkey, rate, target_reps, &baseline, &dplays);
                    json!({
                        "id": id,
                        "title": title,
                        "created_at": created_at,
                        "target_reps": target_reps,
                        "auto_reps": coaching.auto_reps,
                        "auto_clean": coaching.auto_clean,
                        "recommended_rate": coaching.recommended_rate,
                        "coaching_headline": coaching.headline,
                        "coaching_detail": coaching.detail,
                    })
                })
                .collect()
        };
        let devices: i64 = s.conn.query_row("SELECT COUNT(*) FROM device_profiles", [], |r| r.get(0)).map_err(e)?;
        let kinds: Vec<String> = {
            let mut st = s.conn.prepare("SELECT DISTINCT kind FROM calibration_runs WHERE device_profile_id IS ?1 AND json_extract(result_json, '$.sufficient') = 1").map_err(e)?;
            st.query_map([active_device(&s)], |r| r.get(0)).map_err(e)?.flatten().collect()
        };
        let mut tasks = Vec::new();
        if devices == 0 {
            tasks.push(json!({"key": "device", "title": "Describe your setup", "detail": "Create a hardware profile so measurements stay tied to the right devices.", "to": "devices"}));
        }
        for (k, t) in [("audio_tap", "Audio tap test"), ("visual_tap", "Visual tap test")] {
            if !kinds.iter().any(|x| x == k) {
                tasks.push(json!({"key": k, "title": t, "detail": "No reliable run yet for your current setup.", "to": "calibration"}));
            }
        }
        let drill_history = load_drill_history(&s, key_count);
        let now = now_ms();
        let next = if plays.is_empty() {
            json!({"title": "Import your Quaver plays", "detail": "RhythmSync reads replays directly from your Quaver folder. Nothing leaves your computer.", "action": "scan"})
        } else if !active_ex.is_empty() {
            let title = active_ex[0]["title"].as_str().unwrap_or("");
            let hl = active_ex[0]["coaching_headline"].as_str().unwrap_or("Continue drilling");
            let dt = active_ex[0]["coaching_detail"].as_str().unwrap_or("Play the section in Quaver — replays auto-grade as soon as you finish.");
            json!({"title": format!("{title}: {hl}"), "detail": dt, "action": "training"})
        } else if let Some(w) = weak.iter().find(|w| {
            w.status == training::WeaknessStatus::Verified
                && !weakness_needs_retest(w, &drill_history, now).1
        }) {
            json!({"title": format!("Work on: {}", w.title), "detail": format!("Seen in {} of your last {} measurable plays.", w.plays_present, w.plays_eligible), "action": "training"})
        } else if !tasks.is_empty() {
            json!({"title": tasks[0]["title"], "detail": tasks[0]["detail"], "action": tasks[0]["to"]})
        } else {
            json!({"title": "Keep playing", "detail": "No recurring weakness is confirmed yet. More validated plays sharpen the picture.", "action": "library"})
        };
        Ok(json!({
            "recent": recent, "key_count": key_count, "weaknesses": weak.iter().take(3).collect::<Vec<_>>(), "active_exercises": active_ex,
            "calibration_tasks": tasks, "next": next,
            "validated_plays": recs.len(), "total_plays": plays.len(), "hero_image": db::get_setting(&s.conn, "hero_image"),
        }))
    })
    .await
    .map_err(e)?
}

