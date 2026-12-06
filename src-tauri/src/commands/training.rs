use super::*;

// ---------------------------------------------------------------------------
// Profile / training
// ---------------------------------------------------------------------------

pub(super) fn latest_training_key_count(conn: &rusqlite::Connection) -> R<Option<i64>> {
    conn.query_row(concat!(
        "SELECT c.key_count FROM plays p JOIN charts c ON c.id = p.chart_id
         JOIN play_derived d ON d.play_id = p.id
         WHERE p.status IN ('verified', 'approximate') AND c.is_practice = 0
           AND c.key_count > 0 AND p.game = ",
        active_game_sql!(),
        " ORDER BY p.played_at DESC, p.id DESC LIMIT 1"
    ), [], |r| r.get(0)).optional().map_err(e)
}

/// Validated non-practice plays only — never coach from mismatched, unsupported, or drill-clip reconstructions.
pub(super) fn play_records(conn: &rusqlite::Connection, key_count: Option<i64>) -> R<Vec<PlayRecord>> {
    let key_count = match key_count {
        Some(k) => Some(k),
        None => latest_training_key_count(conn)?,
    };
    let mut st = conn
        .prepare(concat!(
            "SELECT p.id, p.chart_id, c.title || ' [' || c.difficulty_name || ']', p.played_at, p.rate, d.analysis_json
             FROM plays p JOIN charts c ON c.id = p.chart_id JOIN play_derived d ON d.play_id = p.id
             WHERE p.status IN ('verified', 'approximate') AND c.is_practice = 0
               AND c.key_count = ?1 AND c.key_count > 0 AND p.game = ",
            active_game_sql!(),
            " ORDER BY p.played_at, p.id"
        ))
        .map_err(e)?;
    let rows = st
        .query_map([key_count], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, f64>(4)?, r.get::<_, String>(5)?)))
        .map_err(e)?;
    Ok(rows
        .flatten()
        .filter_map(|(id, cid, label, at, rate, a)| {
            serde_json::from_str::<SessionAnalysis>(&a).ok().map(|analysis| PlayRecord { play_id: id, chart_id: cid, chart_label: label, played_at_ms: at, rate, analysis })
        })
        .collect())
}

/// Validated plays belonging to an exercise's active window (linked drill clips + practice chart),
/// enriched with accuracy and completion flag for automatic statistical rep grading.
pub(super) fn exercise_drill_plays(
    conn: &rusqlite::Connection,
    exercise_id: Option<i64>,
    practice_chart_id: Option<i64>,
    started_at: i64,
    ended_at: Option<i64>,
    metric_key: &str,
) -> R<Vec<DrillPlayInput>> {
    let mut stmt = conn.prepare(concat!(
        "WITH clip_charts AS (
            SELECT DISTINCT c.id FROM exercise_clips ec JOIN charts c ON c.hash = ec.chart_hash
            WHERE ec.exercise_id = ?1
         )
         SELECT p.id, p.chart_id, c.title || ' [' || c.difficulty_name || ']', p.played_at, p.rate,
                p.recorded_json, d.ended_early, d.analysis_json, clip.id IS NOT NULL
         FROM plays p JOIN charts c ON c.id = p.chart_id JOIN play_derived d ON d.play_id = p.id
         LEFT JOIN clip_charts clip ON clip.id = p.chart_id
         WHERE (clip.id IS NOT NULL OR p.chart_id = ?2)
           AND p.played_at >= ?3 AND p.played_at < ?4
           AND p.status IN ('verified', 'approximate') AND p.game = ",
        active_game_sql!(),
        " ORDER BY p.played_at, p.id"
    )).map_err(e)?;
    let mut events_stmt = conn.prepare("SELECT events_json FROM play_derived WHERE play_id = ?1").map_err(e)?;
    let rows = stmt.query_map(
        params![exercise_id, practice_chart_id, started_at, ended_at.unwrap_or(i64::MAX)],
        |r| Ok((
            r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?, r.get::<_, f64>(4)?, r.get::<_, String>(5)?,
            r.get::<_, bool>(6)?, r.get::<_, String>(7)?, r.get::<_, bool>(8)?,
        )),
    ).map_err(e)?;
    let mut plays = Vec::new();
    for (play_id, chart_id, chart_label, played_at_ms, rate, recorded, ended_early, analysis, is_clip) in rows.flatten() {
        let Ok(analysis) = serde_json::from_str::<SessionAnalysis>(&analysis) else { continue };
        let accuracy = serde_json::from_str::<Value>(&recorded).ok()
            .and_then(|value| value["accuracy"].as_f64()).unwrap_or(0.0);
        let events = if training::drill_needs_events(&analysis, metric_key) {
            let json: String = events_stmt.query_row([play_id], |r| r.get(0)).map_err(e)?;
            serde_json::from_str(&json).unwrap_or_default()
        } else {
            Vec::new()
        };
        plays.push(DrillPlayInput { play_id, chart_id, chart_label, played_at_ms, rate, accuracy, ended_early, is_clip, analysis, events });
    }
    Ok(plays)
}

pub(super) fn exercise_coaching(
    metric_key: &str,
    rate: f64,
    target_reps: i64,
    baseline: &Value,
    plays: &[DrillPlayInput],
) -> training::DrillCoaching {
    training::coach_exercise(metric_key, rate, target_reps.max(1) as usize, stored_baseline_median(baseline), plays)
}

fn stored_baseline_median(baseline: &Value) -> Option<f64> {
    baseline["median"].as_f64().filter(|v| v.is_finite()).or_else(|| {
        let values: Vec<f64> = baseline["values"].as_array()?.iter().filter_map(Value::as_f64).collect();
        (!values.is_empty()).then(|| rhythm_core::stats::median(&values))
    })
}

fn latest_clean_retest(
    conn: &rusqlite::Connection,
    source_chart: Option<i64>,
    completed_at: i64,
    metric_key: &str,
    baseline: &Value,
) -> Option<i64> {
    let source_chart = source_chart?;
    let baseline = stored_baseline_median(baseline);
    exercise_drill_plays(conn, None, Some(source_chart), completed_at, None, metric_key).ok()?
        .into_iter().rev()
        .find(|play| training::grade_drill_play(play, metric_key, baseline).clean)
        .map(|play| play.played_at_ms)
}

pub(super) fn play_events(s: &Store, play_id: i64) -> Option<Vec<AnalysedEvent>> {
    let j: String = s.conn.query_row("SELECT events_json FROM play_derived WHERE play_id=?1", [play_id], |r| r.get(0)).ok()?;
    serde_json::from_str(&j).ok()
}

#[tauri::command]
pub async fn get_profile(state: State<'_, AppState>, key_count: Option<i64>) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let key_count = match key_count {
            Some(k) => Some(k),
            None => latest_training_key_count(&s.conn)?,
        };
        let recs = play_records(&s.conn, key_count)?;
        Ok(json!({ "dimensions": profile::build_profile(&recs, now_ms()), "validated_plays": recs.len(), "key_count": key_count }))
    })
    .await
    .map_err(e)?
}

const DRILL_COOLDOWN_MS: i64 = 7 * 86_400_000;

#[derive(Default)]
pub(super) struct DrillHistory {
    /// Most recent completion timestamp per weakness_key (`status = 'completed'`).
    pub completed_by_weakness: HashMap<String, i64>,
    clean_retest_by_weakness: HashMap<String, i64>,
    /// Most recent drill timestamp per `(weakness_key, source_chart_id)` across all statuses.
    pub drilled_by_weakness_chart: HashMap<(String, i64), i64>,
    /// Most recent drill timestamp per `source_chart_id` across any weakness.
    pub drilled_by_chart: HashMap<i64, i64>,
}

pub(super) fn load_drill_history(s: &Store, key_count: Option<i64>) -> DrillHistory {
    let mut h = DrillHistory::default();
    let Ok(mut st) = s.conn.prepare(
        "SELECT e.weakness_key, e.source_chart_id, e.status, e.created_at, e.completed_at, e.metric_key, e.baseline_json
         FROM exercises e LEFT JOIN charts c ON c.id = e.source_chart_id
         WHERE COALESCE(c.key_count, json_extract(e.baseline_json, '$.key_count')) = ?1
         ORDER BY COALESCE(e.completed_at, e.created_at) DESC, e.id DESC",
    ) else {
        return h;
    };
    let Ok(rows) = st.query_map([key_count], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ))
    }) else {
        return h;
    };
    for (wkey, chart_id, status, created_at, completed_at, metric_key, baseline_json) in rows.flatten() {
        let ts = completed_at.unwrap_or(created_at);
        if status == "completed" && !h.completed_by_weakness.contains_key(&wkey) {
            h.completed_by_weakness.insert(wkey.clone(), ts);
            let baseline = serde_json::from_str(&baseline_json).unwrap_or(Value::Null);
            if let Some(retest) = latest_clean_retest(&s.conn, chart_id, ts, &metric_key, &baseline) {
                h.clean_retest_by_weakness.insert(wkey.clone(), retest);
            }
        }
        if let Some(cid) = chart_id {
            let ew = h.drilled_by_weakness_chart.entry((wkey, cid)).or_insert(ts);
            if ts > *ew {
                *ew = ts;
            }
            let ec = h.drilled_by_chart.entry(cid).or_insert(ts);
            if ts > *ec {
                *ec = ts;
            }
        }
    }
    h
}

/// Suppress automatic suggestions during the retest window or after a successful retest,
/// until at least two newer full-song plays show recurrence.
pub(super) fn weakness_needs_retest(w: &training::Weakness, history: &DrillHistory, now: i64) -> (Option<i64>, bool) {
    let Some(&completed_at) = history.completed_by_weakness.get(&w.key) else {
        return (None, false);
    };
    let within_window = now.saturating_sub(completed_at) <= DRILL_COOLDOWN_MS;
    let clean_retest = history.clean_retest_by_weakness.get(&w.key).copied();
    let post_present = w.evidence.iter()
        .filter(|ev| ev.present && ev.played_at_ms > clean_retest.unwrap_or(completed_at))
        .count();
    (Some(completed_at), (within_window || clean_retest.is_some()) && post_present < 2)
}

/// Rank candidate `(chart_id, play_id, played_at_ms, from_evidence)` entries so previously drilled
/// songs are rotated out in favour of fresh charts, while still cycling oldest-drilled first if
/// every matching chart has already been drilled.
fn rank_suggestion_candidates(
    weakness_key: &str,
    candidates: Vec<(i64, i64, i64, bool)>,
    history: &DrillHistory,
    now: i64,
) -> Vec<(i64, i64, i64, bool)> {
    let mut ranked = candidates;
    ranked.sort_by(|a, b| {
        let key_of = |item: &(i64, i64, i64, bool)| {
            let (cid, _, played_at, from_ev) = *item;
            let same_weakness_ts = history.drilled_by_weakness_chart.get(&(weakness_key.to_string(), cid)).copied();
            let any_ts = history.drilled_by_chart.get(&cid).copied();
            let same_drilled = same_weakness_ts.is_some();
            let recently_drilled_any = any_ts.is_some_and(|t| now.saturating_sub(t) <= DRILL_COOLDOWN_MS);
            // Tier 0: never drilled for this weakness AND not recently drilled for any weakness (evidence first)
            // Tier 1: never drilled for this weakness (drilled recently for another weakness)
            // Tier 2: already drilled for this weakness (oldest drilled first for round-robin rotation)
            let tier: u8 = if !same_drilled && !recently_drilled_any {
                if from_ev { 0 } else { 1 }
            } else if !same_drilled {
                if from_ev { 2 } else { 3 }
            } else if from_ev {
                4
            } else {
                5
            };
            let drill_order = same_weakness_ts.or(any_ts).unwrap_or(0);
            (tier, drill_order, std::cmp::Reverse(played_at))
        };
        key_of(a).cmp(&key_of(b))
    });
    ranked
}

/// Build an ordered list of drill section suggestions for a weakness, rotating away from charts
/// that were already drilled (preferring undrilled evidence charts first, then undrilled recent
/// charts containing the target pattern, then oldest-drilled charts last).
fn suggest_sections(
    s: &Store,
    recs: &[PlayRecord],
    w: &training::Weakness,
    history: &DrillHistory,
    now: i64,
) -> Vec<Value> {
    let Some(t) = w.template.as_ref() else { return Vec::new() };
    let mut by_chart: HashMap<i64, (i64, i64, bool)> = HashMap::new();
    for ev in w.evidence.iter().filter(|e| e.present) {
        if let Some(rec) = recs.iter().find(|r| r.play_id == ev.play_id) {
            by_chart
                .entry(rec.chart_id)
                .and_modify(|cur| {
                    if rec.played_at_ms > cur.1 {
                        *cur = (rec.play_id, rec.played_at_ms, true);
                    }
                })
                .or_insert((rec.play_id, rec.played_at_ms, true));
        }
    }
    // Also add recent non-practice plays from other charts as fallback candidates so if every
    // chart in `w.evidence` was already drilled, the user still gets fresh songs with this focus.
    let mut recent_recs: Vec<&PlayRecord> = recs.iter().collect();
    recent_recs.sort_by_key(|r| std::cmp::Reverse(r.played_at_ms));
    for rec in recent_recs.into_iter().take(40) {
        by_chart.entry(rec.chart_id).or_insert((rec.play_id, rec.played_at_ms, false));
    }

    let candidates: Vec<(i64, i64, i64, bool)> = by_chart
        .into_iter()
        .map(|(cid, (pid, at, from_ev))| (cid, pid, at, from_ev))
        .collect();
    let ranked = rank_suggestion_candidates(&w.key, candidates, history, now);

    let mut out = Vec::new();
    for (cid, pid, _, _) in ranked {
        let Some(rec) = recs.iter().find(|r| r.play_id == pid) else { continue };
        let Some(events) = play_events(s, rec.play_id) else { continue };
        let bpm: f64 = s
            .conn
            .query_row("SELECT dominant_bpm FROM charts WHERE id=?1", [cid], |r| r.get(0))
            .unwrap_or(120.0);
        if let Some(sec) = training::find_section(&events, t.focus, rec.rate, bpm, 20_000.0) {
            out.push(json!({
                "play_id": rec.play_id,
                "chart_id": rec.chart_id,
                "chart_label": rec.chart_label,
                "rate": rec.rate,
                "section": sec,
            }));
            if out.len() >= 5 {
                break;
            }
        }
    }
    out
}

#[tauri::command]
pub async fn get_growth(state: State<'_, AppState>, window: Option<usize>, key_count: Option<u8>) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        // Progress is always shown for one key mode.
        let key_counts: Vec<i64> = {
            let mut st = s
                .conn
                .prepare(concat!(
                    "SELECT c.key_count FROM plays p JOIN charts c ON c.id = p.chart_id
                     WHERE p.status IN ('verified', 'approximate') AND c.is_practice = 0 AND c.key_count > 0
                       AND p.game = ",
                    active_game_sql!(),
                    " GROUP BY c.key_count ORDER BY c.key_count"
                ))
                .map_err(e)?;
            let rows = st.query_map([], |r| r.get(0)).map_err(e)?;
            rows.flatten().collect()
        };
        let kc = match key_count.filter(|&k| key_counts.contains(&i64::from(k))) {
            Some(k) => Some(i64::from(k)),
            None => latest_training_key_count(&s.conn)?,
        };
        let is_osu = active_game(&s.conn) == crate::osu_import::GAME;
        let mut st = s
            .conn
            .prepare(concat!(
                "SELECT p.id, p.chart_id, c.title || ' [' || c.difficulty_name || ']', p.played_at, p.recorded_json,
                        d.ended_early, d.head_mad, d.head_median, c.game_difficulty, p.rate, c.background_path,
                        p.scroll_speed, p.game_offset_ms, p.frame_quant_ms, d.analysis_json, p.fps_limit
                 FROM plays p JOIN charts c ON c.id = p.chart_id JOIN play_derived d ON d.play_id = p.id
                 WHERE p.status IN ('verified', 'approximate') AND c.is_practice = 0 AND c.key_count = ?1 AND p.game = ",
                active_game_sql!()
            ))
            .map_err(e)?;
        let plays: Vec<growth::GrowthPlay> = st
            .query_map([kc], |r| {
                let rec_str: String = r.get(4)?;
                let rec: Value = serde_json::from_str(&rec_str).unwrap_or(Value::Null);
                let acc: f64 = rec["accuracy"].as_f64().unwrap_or(0.0);
                let counts: Vec<i64> = rec["counts"]
                    .as_array()
                    .map(|a| a.iter().map(|v| v.as_i64().unwrap_or(0)).collect())
                    .unwrap_or_default();
                let tot_j: i64 = counts.iter().sum();
                let marv_pct = (tot_j > 0 && !counts.is_empty()).then(|| counts[0] as f64 / tot_j as f64 * 100.0);
                let ended: bool = r.get(5)?;
                let rate: f64 = r.get(9)?;
                let analysis_str: String = r.get(14)?;
                let (jack_miss_rate, jack_events, early_release_rate) =
                    if let Ok(a) = serde_json::from_str::<SessionAnalysis>(&analysis_str) {
                        let jk = a.patterns.iter().find(|p| p.key == "pattern:jack");
                        let (jm, je) = match jk {
                            Some(j) if j.n_events >= 15 => (Some(j.miss_rate), j.n_events),
                            Some(j) => (None, j.n_events),
                            None => (None, 0),
                        };
                        let er = (a.ln_count >= 15).then(|| a.early_releases as f64 / a.ln_count as f64);
                        (jm, je, er)
                    } else {
                        (None, 0, None)
                    };
                Ok(growth::GrowthPlay {
                    play_id: r.get(0)?,
                    chart_id: r.get(1)?,
                    chart_label: r.get(2)?,
                    played_at_ms: r.get(3)?,
                    accuracy: acc,
                    completed: !ended,
                    grade: if is_osu { osu_grade(acc, ended) } else { grade(acc, ended) }.into(),
                    spread: r.get::<_, Option<f64>>(6)?.unwrap_or(f64::NAN),
                    bias: r.get::<_, Option<f64>>(7)?.unwrap_or(f64::NAN),
                    // The game's rating is for 1.0x only.
                    difficulty: if (rate - 1.0).abs() < 1e-6 { r.get(8)? } else { None },
                    rate,
                    background_path: r.get(10)?,
                    marv_pct,
                    notes_judged: tot_j.max(0) as usize,
                    scroll_speed: r.get(11)?,
                    game_offset_ms: r.get(12)?,
                    jack_miss_rate,
                    jack_events,
                    early_release_rate,
                    frame_quant_ms: r.get(13)?,
                    fps_limit: r.get(15)?,
                })
            })
            .map_err(e)?
            .flatten()
            .collect();
        let w = window.unwrap_or(10).clamp(3, 50);
        let mut g = growth::build_growth(&plays, w);
        // If current quaver.cfg already enables SmoothAudioTimingGameplay with high FPS, don't
        // resurface a stale audio_clock warning from plays recorded before the setting change.
        if let Some(ref mut sitting) = g.latest_sitting {
            if sitting.timing_warning_kind.as_deref() == Some("audio_clock") {
                if let Some(qc) = quaver_dir(&s).as_deref().and_then(crate::system::read_quaver_config) {
                    if qc.smooth_audio_timing == Some(true) {
                        sitting.fps_warning = None;
                        sitting.timing_warning_kind = None;
                    }
                }
            }
        }
        let mut out = serde_json::to_value(g).map_err(e)?;
        out["key_count"] = json!(kc);
        out["key_counts"] = json!(key_counts);
        Ok(out)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn get_weaknesses(state: State<'_, AppState>, key_count: Option<i64>) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let key_count = match key_count {
            Some(k) => Some(k),
            None => latest_training_key_count(&s.conn)?,
        };
        let recs = play_records(&s.conn, key_count)?;
        let ws = training::detect_weaknesses(&recs, 20);
        let history = load_drill_history(&s, key_count);
        let now = now_ms();
        let mut items: Vec<(bool, Value)> = ws
            .iter()
            .map(|w| {
                let mut sugs = suggest_sections(&s, &recs, w, &history, now);
                let primary = if sugs.is_empty() { None } else { Some(sugs.remove(0)) };
                let (completed_at, needs_retest) = weakness_needs_retest(w, &history, now);
                let mut w = w.clone();
                if let Some(template) = &mut w.template {
                    let base = capture_drill_baseline(&recs, &template.metric_key, now);
                    template.target = training::clean_threshold(&template.metric_key, stored_baseline_median(&base)).1;
                }
                (
                    needs_retest,
                    json!({
                        "weakness": w,
                        "suggestion": primary,
                        "alternatives": sugs,
                        "recently_completed_at": completed_at,
                        "retest_goal_met_at": history.clean_retest_by_weakness.get(&w.key),
                        "needs_retest": needs_retest,
                    }),
                )
            })
            .collect();
        // Keep active/fresh weaknesses ahead of recently completed ones awaiting retest.
        items.sort_by_key(|(needs_retest, _)| *needs_retest);
        let out: Vec<Value> = items.into_iter().map(|(_, v)| v).collect();
        Ok(json!({ "weaknesses": out, "validated_plays": recs.len(), "key_count": key_count }))
    })
    .await
    .map_err(e)?
}

fn metric_points<'a>(recs: impl IntoIterator<Item = &'a PlayRecord>, metric_key: &str) -> Vec<MetricPoint> {
    recs.into_iter()
        .filter_map(|r| training::metric_value(&r.analysis, metric_key).map(|(v, n)| MetricPoint { play_id: r.play_id, chart_id: r.chart_id, played_at_ms: r.played_at_ms, value: v, n }))
        .collect()
}

fn capture_drill_baseline(recs: &[PlayRecord], metric_key: &str, captured_at: i64) -> Value {
    let mut points = metric_points(recs.iter().filter(|p| p.played_at_ms < captured_at), metric_key);
    points.retain(|p| p.value.is_finite());
    points.sort_by_key(|p| std::cmp::Reverse((p.played_at_ms, p.play_id)));
    let values: Vec<f64> = points.into_iter().take(10).map(|p| p.value).collect();
    let median = (!values.is_empty()).then(|| rhythm_core::stats::median(&values));
    json!({ "metric_key": metric_key, "values": values, "median": median, "captured_at": captured_at })
}

#[derive(Deserialize)]
pub struct NewExercise {
    weakness_key: String,
    rate: Option<f64>,
    target_reps: i64,
    rest_seconds: i64,
    notes: String,
    #[serde(default)]
    chart_id: Option<i64>,
}

#[tauri::command]
pub async fn create_exercise(state: State<'_, AppState>, input: NewExercise, key_count: Option<i64>) -> R<i64> {
    check_len("notes", &input.notes, 2000)?;
    if !(1..=50).contains(&input.target_reps) || !(0..=1800).contains(&input.rest_seconds) {
        return Err("Repetitions must be 1–50 and rest 0–1800 s.".into());
    }
    if input.rate.is_some_and(|r| !(0.5..=2.0).contains(&r)) {
        return Err("Rate must be between 0.5x and 2.0x.".into());
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        let key_count = match key_count {
            Some(k) => Some(k),
            None => latest_training_key_count(&s.conn)?,
        };
        let recs = play_records(&s.conn, key_count)?;
        let ws = training::detect_weaknesses(&recs, 20);
        let w = ws.iter().find(|w| w.key == input.weakness_key).ok_or("That weakness is no longer detected in your recent plays.")?;
        let t = w.template.as_ref().ok_or("No exercise is defined for this weakness yet.")?;
        let history = load_drill_history(&s, key_count);
        let sugs = suggest_sections(&s, &recs, w, &history, now_ms());
        let sug = input
            .chart_id
            .and_then(|cid| sugs.iter().find(|v| v["chart_id"].as_i64() == Some(cid)).cloned())
            .or_else(|| sugs.into_iter().next());
        let chart_id = sug.as_ref().and_then(|v| v["chart_id"].as_i64());
        let created_at = now_ms();
        let mut baseline = capture_drill_baseline(&recs, &t.metric_key, created_at);
        baseline["key_count"] = json!(key_count);
        let target = training::clean_threshold(&t.metric_key, stored_baseline_median(&baseline)).1;
        s.conn
            .execute(
                "INSERT INTO exercises(created_at, weakness_key, metric_key, title, purpose, instructions_json, source_chart_id, practice_chart_id, section_json, rate, target_reps, rest_seconds, target_text, baseline_json, notes)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?7,?8,?9,?10,?11,?12,?13,?14)",
                params![
                    created_at, w.key, t.metric_key, t.title, t.purpose, serde_json::to_string(&t.instructions).unwrap(), chart_id,
                    sug.as_ref().map(|v| v["section"].to_string()), input.rate.unwrap_or(t.suggested_rate), input.target_reps, input.rest_seconds,
                    target, baseline.to_string(), input.notes
                ],
            )
            .map_err(e)?;
        Ok(s.conn.last_insert_rowid())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn list_exercises(state: State<'_, AppState>) -> R<Vec<Value>> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        list_exercises_inner(&s.conn)
    })
    .await
    .map_err(e)?
}

fn load_exercise_clip_charts(conn: &rusqlite::Connection) -> R<HashMap<i64, Vec<i64>>> {
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT ec.exercise_id, c.id
             FROM exercise_clips ec JOIN charts c ON c.hash = ec.chart_hash",
        )
        .map_err(e)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).map_err(e)?;
    let mut by_exercise = HashMap::<_, Vec<_>>::new();
    for (exercise_id, chart_id) in rows.flatten() {
        by_exercise.entry(exercise_id).or_default().push(chart_id);
    }
    Ok(by_exercise)
}

#[derive(Default)]
struct ManualAttempts {
    total: i64,
    clean: i64,
    latest: Vec<Value>,
}

fn load_exercise_attempts(conn: &rusqlite::Connection) -> R<HashMap<i64, ManualAttempts>> {
    let mut stmt = conn
        .prepare(
            "SELECT exercise_id, logged_at, clean, note
             FROM exercise_attempts
             ORDER BY exercise_id DESC, logged_at DESC, id DESC",
        )
        .map_err(e)?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?))
    }).map_err(e)?;
    let mut by_exercise = HashMap::<_, ManualAttempts>::new();
    for (exercise_id, logged_at, clean, note) in rows.flatten() {
        let entry = by_exercise.entry(exercise_id).or_default();
        entry.total += 1;
        entry.clean += clean;
        if entry.latest.len() < 50 {
            entry.latest.push(json!({"logged_at": logged_at, "clean": clean != 0, "note": note}));
        }
    }
    Ok(by_exercise)
}

fn list_exercises_inner(conn: &rusqlite::Connection) -> R<Vec<Value>> {
    let mut st = conn
        .prepare(
            "SELECT e.id, e.created_at, e.weakness_key, e.metric_key, e.title, e.purpose, e.instructions_json, e.source_chart_id, e.practice_chart_id, e.section_json, e.rate,
                    e.target_reps, e.rest_seconds, e.target_text, e.baseline_json, e.status, e.completed_at, e.notes,
                    c.title || ' [' || c.difficulty_name || ']', c.length_ms,
                    COALESCE(c.key_count, json_extract(e.baseline_json, '$.key_count'))
             FROM exercises e LEFT JOIN charts c ON c.id = e.source_chart_id ORDER BY e.status = 'active' DESC, e.created_at DESC",
        )
        .map_err(e)?;
    let rows: Vec<Value> = st
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "created_at": r.get::<_, i64>(1)?, "weakness_key": r.get::<_, String>(2)?, "metric_key": r.get::<_, String>(3)?,
                "title": r.get::<_, String>(4)?, "purpose": r.get::<_, String>(5)?, "instructions": serde_json::from_str::<Value>(&r.get::<_, String>(6)?).unwrap_or(Value::Null),
                "source_chart_id": r.get::<_, Option<i64>>(7)?, "practice_chart_id": r.get::<_, Option<i64>>(8)?,
                "section": r.get::<_, Option<String>>(9)?.and_then(|x: String| serde_json::from_str::<Value>(&x).ok()),
                "rate": r.get::<_, f64>(10)?, "target_reps": r.get::<_, i64>(11)?, "rest_seconds": r.get::<_, i64>(12)?, "target": r.get::<_, String>(13)?,
                "baseline": serde_json::from_str::<Value>(&r.get::<_, String>(14)?).unwrap_or(Value::Null), "status": r.get::<_, String>(15)?,
                "completed_at": r.get::<_, Option<i64>>(16)?, "notes": r.get::<_, String>(17)?, "chart_label": r.get::<_, Option<String>>(18)?,
                "chart_length_ms": r.get::<_, Option<i64>>(19)?, "key_count": r.get::<_, Option<i64>>(20)?,
            }))
        })
        .map_err(e)?
        .flatten()
        .collect();
    if rows.is_empty() {
        return Ok(rows);
    }
    let mut history_by_mode = HashMap::new();
    let clips_by_exercise = load_exercise_clip_charts(conn)?;
    let mut attempts_by_exercise = load_exercise_attempts(conn)?;
    let mut points_by_metric = HashMap::new();
    let mut out = Vec::with_capacity(rows.len());
    for mut ex in rows {
        let id = ex["id"].as_i64().unwrap();
        let started = ex["created_at"].as_i64().unwrap();
        let ended_at = ex["completed_at"].as_i64();
        let status_str = ex["status"].as_str().unwrap_or("active");
        let is_completed = status_str == "completed";
        let pchart = ex["practice_chart_id"].as_i64();
        let mkey = ex["metric_key"].as_str().unwrap_or("");
        let key_count = ex["key_count"].as_i64();
        if let Some(k) = key_count {
            if let std::collections::hash_map::Entry::Vacant(entry) = history_by_mode.entry(k) {
                entry.insert(play_records(conn, Some(k))?);
            }
        }
        let history = key_count.and_then(|k| history_by_mode.get(&k)).map_or(&[][..], Vec::as_slice);
        let pts = points_by_metric.entry((key_count, mkey.to_owned()))
            .or_insert_with(|| metric_points(history, mkey));
        let drill_plays = exercise_drill_plays(conn, Some(id), pchart, started, ended_at, mkey)?;
        let practice_points: Vec<MetricPoint> = drill_plays.iter().filter_map(|p| {
            let (value, n) = training::drill_metric_value(p, mkey)?;
            Some(MetricPoint { play_id: p.play_id, chart_id: p.chart_id, played_at_ms: p.played_at_ms, value, n })
        }).collect();
        let mut practice_charts = clips_by_exercise.get(&id).cloned().unwrap_or_default();
        if let Some(pc) = pchart.filter(|pc| !practice_charts.contains(pc)) {
            practice_charts.push(pc);
        }
        let source_chart = ex["source_chart_id"].as_i64();
        let eval = training::evaluate_exercise_full(
            mkey, pts, &practice_points, started, ended_at, is_completed, &practice_charts, source_chart,
        );
        let manual = attempts_by_exercise.remove(&id).unwrap_or_default();
        let base_rate = ex["rate"].as_f64().unwrap_or(1.0);
        let target_reps = ex["target_reps"].as_i64().unwrap_or(5);
        let coaching = exercise_coaching(mkey, base_rate, target_reps, &ex["baseline"], &drill_plays);
        let retest_goal_met_at = ended_at.filter(|_| is_completed)
            .and_then(|ts| latest_clean_retest(conn, source_chart, ts, mkey, &ex["baseline"]));
        ex["target"] = json!(coaching.threshold_label);
        ex["retest_goal_met_at"] = json!(retest_goal_met_at);
        ex["evaluation"] = serde_json::to_value(eval).unwrap();
        ex["manual_attempts"] = json!(manual.total);
        ex["clean_attempts"] = json!(manual.clean);
        ex["imported_attempts"] = json!(coaching.auto_reps);
        ex["coaching"] = serde_json::to_value(&coaching).unwrap();
        ex["attempts"] = json!(manual.latest);
        out.push(ex);
    }
    Ok(out)
}

#[tauri::command]
pub async fn update_exercise_rate(state: State<'_, AppState>, exercise_id: i64, rate: f64) -> R<()> {
    if !rate.is_finite() || !(0.5..=2.0).contains(&rate) {
        return Err("Rate must be between 0.5x and 2.0x.".into());
    }
    let rounded = (rate * 20.0).round() / 20.0;
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        wr.lock()
            .unwrap_or_else(|p| p.into_inner())
            .conn
            .execute("UPDATE exercises SET rate=?2 WHERE id=?1", params![exercise_id, rounded])
            .map(|_| ())
            .map_err(e)
    })
    .await
    .map_err(e)?
}

fn qr_dir_fingerprint(dir: &Path) -> (usize, u128, u64) {
    let mut count = 0usize;
    let mut max_mtime = 0u128;
    let mut total_bytes = 0u64;
    for sub in [dir.join("Data").join("r"), dir.join("Replays")] {
        let Ok(rd) = std::fs::read_dir(sub) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("qr")) {
                continue;
            }
            count += 1;
            if let Ok(md) = entry.metadata() {
                total_bytes = total_bytes.saturating_add(md.len());
                if let Ok(mt) = md.modified() {
                    if let Ok(d) = mt.duration_since(std::time::UNIX_EPOCH) {
                        max_mtime = max_mtime.max(d.as_millis());
                    }
                }
            }
        }
    }
    (count, max_mtime, total_bytes)
}

fn fp_string(fp: (usize, u128, u64)) -> String {
    format!("{}:{}:{}:{}", fp.0, fp.1, fp.2, ANALYSIS_VERSION)
}

/// Lightweight live Quaver replay watcher. Checks `.qr` directory metadata in <1 ms; persists the
/// last synced fingerprint in SQLite so cold launches with no new replays and no stale analyses are
/// an instant no-op. When new/stale plays exist, recomputation runs lock-free across CPU cores.
#[tauri::command]
pub async fn poll_quaver_changes(app: tauri::AppHandle, state: State<'_, AppState>) -> R<Value> {
    let wr = state.writer.clone();
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, saved_fp, has_stale) = {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s);
            let saved_fp = db::get_setting(&s.conn, "last_qr_fingerprint");
            let stale: i64 = s
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM plays p LEFT JOIN play_derived d ON d.play_id = p.id WHERE p.game='quaver' AND (d.analysis_version IS NULL OR d.analysis_version != ?1)",
                    [ANALYSIS_VERSION],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            (dir, saved_fp, stale > 0)
        };
        let Some(dir) = dir else {
            return Ok(json!({ "changed": false, "imported": 0, "latest_rep": null }));
        };
        let fp = qr_dir_fingerprint(&dir);
        let fp_s = fp_string(fp);
        let cache = LAST_QR_FINGERPRINT.get_or_init(|| Mutex::new(None));
        if !has_stale {
            let prev = cache.lock().unwrap_or_else(|p| p.into_inner());
            if *prev == Some(fp) || saved_fp.as_deref() == Some(fp_s.as_str()) {
                drop(prev);
                *cache.lock().unwrap_or_else(|p| p.into_inner()) = Some(fp);
                return Ok(json!({ "changed": false, "imported": 0, "latest_rep": null }));
            }
        }

        let prev_max_id: i64 = {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            s.conn.query_row("SELECT COALESCE(MAX(id), 0) FROM plays", [], |r| r.get(0)).unwrap_or(0)
        };
        let rep = sync_quaver_unlocked(&wr, &dir, Some(&app))?;
        {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            allow_backgrounds(&app, &s);
            let _ = db::set_setting(&s.conn, "last_qr_fingerprint", &fp_s);
            if rep.imported > 0 {
                coach::resolve_live_predictions(&s.conn);
            }
        }
        if rep.imported > 0 {
            coach::maybe_auto_sync_playlists(&app, &wr, &dir);
        }
        {
            let mut prev = cache.lock().unwrap_or_else(|p| p.into_inner());
            *prev = Some(fp);
        }

        let mut latest_rep: Option<Value> = None;
        if rep.imported > 0 {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            if let Ok(mut ex_st) = s.conn.prepare(
                "SELECT id, created_at, metric_key, title, practice_chart_id, rate, target_reps, rest_seconds, baseline_json
                 FROM exercises WHERE status = 'active' ORDER BY created_at DESC",
            ) {
                let active: Vec<(i64, i64, String, String, Option<i64>, f64, i64, i64, String)> = ex_st
                    .query_map([], |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                            r.get(8)?,
                        ))
                    })
                    .map(|rows| rows.flatten().collect())
                    .unwrap_or_default();

                for (ex_id, started, mkey, title, pchart, rate, target_reps, rest_s, base_json) in active {
                    let Ok(drill_plays) = exercise_drill_plays(&s.conn, Some(ex_id), pchart, started, None, &mkey) else { continue };
                    if !drill_plays.iter().any(|p| p.play_id > prev_max_id) {
                        continue;
                    }
                    let baseline = serde_json::from_str(&base_json).unwrap_or(Value::Null);
                    let coaching = exercise_coaching(&mkey, rate, target_reps, &baseline, &drill_plays);
                    if let Some(newest) = coaching.graded_reps.iter().find(|g| g.play_id.is_some_and(|id| id > prev_max_id)) {
                        latest_rep = Some(json!({
                            "exercise_id": ex_id,
                            "exercise_title": title,
                            "play_id": newest.play_id,
                            "clean": newest.clean,
                            "tier": newest.tier,
                            "win": newest.win,
                            "reason": newest.reason,
                            "headline": coaching.headline,
                            "recommended_rate": coaching.recommended_rate,
                            "rest_seconds": rest_s,
                            "auto_reps": coaching.auto_reps,
                            "auto_clean": coaching.auto_clean,
                            "auto_progress": coaching.auto_progress,
                            "target_reps": target_reps,
                        }));
                        break;
                    }
                }
            }
        }

        Ok(json!({
            "changed": rep.imported > 0,
            "imported": rep.imported,
            "latest_rep": latest_rep,
        }))
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn log_attempt(state: State<'_, AppState>, exercise_id: i64, clean: bool, note: String) -> R<()> {
    check_len("note", &note, 1000)?;
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        wr.lock()
            .unwrap_or_else(|p| p.into_inner())
            .conn
            .execute("INSERT INTO exercise_attempts(exercise_id, logged_at, clean, note) VALUES (?1,?2,?3,?4)", params![exercise_id, now_ms(), clean as i64, note])
            .map(|_| ())
            .map_err(e)
    })
    .await
    .map_err(e)?
}

pub(super) fn sync_quaver_unlocked(writer: &Arc<Mutex<Store>>, dir: &Path, app: Option<&tauri::AppHandle>) -> R<ImportReport> {
    let (index, mut report) = {
        let s = writer.lock().unwrap_or_else(|p| p.into_inner());
        import::snapshot_quaver_settings(&s.conn, dir);
        let index = import::index_charts(&s.conn, &dir.join("Songs"));
        let mut files = Vec::new();
        for sub in [dir.join("Data").join("r"), dir.join("Replays")] {
            if let Ok(rd) = std::fs::read_dir(sub) {
                files.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("qr"))));
            }
        }
        let mut report = ImportReport::default();
        let mut cache = ChartCache::default();
        let tx = s.conn.unchecked_transaction().map_err(e)?;
        for f in &files {
            import::import_replay(&s, &mut cache, f, &index, Some(dir), &mut report);
        }
        tx.commit().map_err(e)?;
        import::backfill_quaver_metadata(&s, Some(dir));
        (index, report)
    };
    let retry = import::recompute_unlocked(writer, true, &index, Some(dir), |done, total| {
        if let Some(a) = app {
            let _ = a.emit("import-progress", json!({"stage": "recomputing", "done": done, "total": total}));
        }
    });
    report.imported += retry.imported;
    report.errors.extend(retry.errors);
    if let Some(a) = app {
        let _ = a.emit("import-progress", json!({"stage": "done"}));
    }
    Ok(report)
}

#[tauri::command]
pub async fn set_exercise_status(state: State<'_, AppState>, id: i64, status: String) -> R<Value> {
    if !["active", "completed", "abandoned"].contains(&status.as_str()) {
        return Err("Unknown status".into());
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (auto_clean, dir, data_dir) = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let ended = (status == "completed" || status == "abandoned").then(now_ms);
            s.conn.execute("UPDATE exercises SET status=?2, completed_at=?3 WHERE id=?1", params![id, status, ended]).map_err(e)?;
            let auto_clean = db::get_setting(&s.conn, "auto_clean_clips").as_deref() == Some("1");
            (auto_clean, quaver_dir(&s), s.data_dir.clone())
        };

        let mut cleaned: Option<crate::practice::CleanupResult> = None;
        let mut synced_plays = 0usize;
        if auto_clean && (status == "completed" || status == "abandoned") {
            if let Some(dir) = dir {
                if let Ok(rep) = sync_quaver_unlocked(&wr, &dir, None) {
                    synced_plays = rep.imported;
                }
                let (song_title, other_active) = {
                    let s = wr.lock().unwrap_or_else(|p| p.into_inner());
                    let song_title: Option<String> = s
                        .conn
                        .query_row(
                            "SELECT c.title FROM exercises e JOIN charts c ON c.id = e.source_chart_id WHERE e.id = ?1",
                            [id],
                            |r| r.get(0),
                        )
                        .optional()
                        .ok()
                        .flatten();
                    let other_active: i64 = s
                        .conn
                        .query_row(
                            "SELECT COUNT(*) FROM exercises WHERE status='active' AND id != ?1 AND source_chart_id = (SELECT source_chart_id FROM exercises WHERE id = ?1)",
                            [id],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    (song_title, other_active)
                };
                if other_active == 0 {
                    cleaned = Some(crate::practice::cleanup_quaver_clips(&dir, &data_dir, song_title.as_deref()));
                }
            }
        }
        Ok(json!({ "status": status, "synced_plays": synced_plays, "cleanup": cleaned }))
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn delete_exercise(state: State<'_, AppState>, id: i64) -> R<()> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        wr.lock()
            .unwrap_or_else(|p| p.into_inner())
            .conn
            .execute("DELETE FROM exercises WHERE id=?1", [id])
            .map(|_| ())
            .map_err(e)
    })
    .await
    .map_err(e)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhythm_core::analysis::{Confidence, Insight, InsightCategory};
    use rhythm_core::training::{Weakness, WeaknessEvidence, WeaknessStatus};

    #[test]
    fn weakness_and_profile_records_keep_lane_metrics_in_the_selected_mode() {
        use rhythm_core::model::{EventKind, JudgedEvent, Judgement};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        conn.execute_batch(
            "WITH RECURSIVE ids(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM ids WHERE i < 103)
             INSERT INTO source_files(id, sha256, kind, original_path, stored_name, size, imported_at)
             SELECT i, 'source-' || i, 'test', '', '', 0, 0 FROM ids;
             INSERT INTO charts(id, game, hash, title, artist, creator, difficulty_name, key_count,
                 note_count, ln_count, length_ms, dominant_bpm, avg_nps, peak_nps, source_file_id, parser_version, is_practice)
             SELECT id, 'quaver', 'chart-' || id, '', '', '', '', id, 120, 0, 12000, 120, 10, 10, id, 'v1', 0
             FROM source_files WHERE id IN (5, 6, 8, 9, 10);"
        ).unwrap();
        for keys in [5u8, 6, 8, 9, 10] {
            let events: Vec<_> = (0..120).map(|i| {
                let lane = if i % 2 == 0 { 1 } else { 3 };
                let spread = if lane == 3 { i32::from(keys) * 2 } else { 2 };
                let err = if i % 4 < 2 { spread } else { -spread };
                let t = i as i32 * 100;
                AnalysedEvent {
                    e: JudgedEvent { note_index: i, lane, kind: EventKind::Head,
                        target_ms: t, input_ms: Some(t + err), judgement: Judgement::Great,
                        game_hit_difference: Some(-err), hit_error_ms: Some(f64::from(err)), miss_kind: None },
                    tags: 0, local_nps: 10.0, position: i as f64 / 120.0,
                }
            }).collect();
            let mut analysis = rhythm_core::analysis::analyse_with_inputs(&events, &[], keys, 1.0, [10.0; 6]);
            analysis.insights = vec![Insight {
                key: "lane:3:spread".into(), category: InsightCategory::Observation,
                confidence: Confidence::High, title: "Lane 3 spread".into(), detail: String::new(), evidence: Vec::new(),
            }];
            let encoded = serde_json::to_string(&analysis).unwrap();
            for take in 1..=3 {
                let id = i64::from(keys) * 10 + take;
                conn.execute(
                    "INSERT INTO plays(id, game, source_file_id, replay_hash, chart_hash, chart_id, player_name,
                         played_at, mods, mod_names, rate, recorded_json, status, parser_version, imported_at)
                     VALUES (?1, 'quaver', ?1, 'replay-' || ?1, 'chart-' || ?2, ?2, 'Player', ?1, 0, '', 1, '{}', 'verified', 'v1', 0)",
                    params![id, keys],
                ).unwrap();
                conn.execute(
                    "INSERT INTO play_derived(play_id, analysis_version, accuracy, ended_early, validation_json,
                         events_json, analysis_json, computed_at)
                     VALUES (?1, 'v1', 98, 0, '{}', '[]', ?2, 0)",
                    params![id, encoded],
                ).unwrap();
            }
        }

        for keys in [5, 6, 8, 9, 10] {
            let records = play_records(&conn, Some(keys)).unwrap();
            let ids = [keys * 10 + 1, keys * 10 + 2, keys * 10 + 3];
            let weaknesses = training::detect_weaknesses(&records, 20);
            let lane = weaknesses.iter().find(|w| w.key == "lane:3:spread").unwrap();
            assert_eq!(lane.status, WeaknessStatus::Verified);
            assert_eq!(lane.evidence.iter().rev().map(|point| point.play_id).collect::<Vec<_>>(), ids);
            assert!((lane.recent_median - (keys * 2) as f64 * 1.4826).abs() < 1e-9);
            let profile = profile::build_profile(&records, 104);
            let balance = profile.iter().find(|d| d.key == "lane_balance").unwrap();
            assert_eq!(balance.points.iter().map(|point| point.play_id).collect::<Vec<_>>(), ids);
            assert!((balance.recent_median.unwrap() - (keys * 2 - 2) as f64 * 1.4826).abs() < 1e-9);
        }
        assert!(play_records(&conn, Some(7)).unwrap().is_empty());
        let latest = play_records(&conn, None).unwrap();
        assert_eq!(latest.iter().map(|p| p.play_id).collect::<Vec<_>>(), [101, 102, 103]);
    }

    #[test]
    fn exercise_list_shares_history_without_mixing_clip_and_manual_attempts() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO source_files(id, sha256, kind, original_path, stored_name, size, imported_at)
             VALUES (1, 'chart-a', 'quaver_chart', '', '', 0, 0),
                    (2, 'chart-b', 'quaver_chart', '', '', 0, 0),
                    (3, 'replay-a', 'quaver_replay', '', '', 0, 0),
                    (4, 'replay-b', 'quaver_replay', '', '', 0, 0),
                    (5, 'replay-c', 'quaver_replay', '', '', 0, 0),
                    (6, 'replay-d', 'quaver_replay', '', '', 0, 0);
             INSERT INTO charts(id, game, hash, title, artist, creator, difficulty_name, key_count,
                                note_count, ln_count, length_ms, dominant_bpm, avg_nps, peak_nps,
                                source_file_id, parser_version, is_practice)
             VALUES (1, 'quaver', 'source', 'Song', '', '', 'Hard', 4, 20, 0, 5000, 120, 4, 4, 1, 'v1', 0),
                    (2, 'quaver', 'clip', 'Clip', '', '', 'Hard', 4, 20, 0, 5000, 120, 4, 4, 2, 'v1', 1);
             INSERT INTO exercises(id, created_at, weakness_key, metric_key, title, purpose, instructions_json,
                                   source_chart_id, practice_chart_id, rate, target_reps, rest_seconds,
                                   target_text, baseline_json, status, completed_at)
             VALUES (1, 100, 'ln:co_hold_same_hand', 'ln:co_hold_same_hand', 'First', '', '[]', 1, 2, 1, 5, 0, 'old goal', '{\"median\":60.09615384615384}', 'completed', 200),
                    (2, 100, 'timing', 'spread', 'Second', '', '[]', 1, NULL, 1, 5, 0, '', '{}', 'active', NULL);
             INSERT INTO exercise_clips(exercise_id, chart_hash, pack_path, created_at)
             VALUES (1, 'clip', '', 100), (1, 'clip', '', 100);
             INSERT INTO plays(id, game, source_file_id, replay_hash, chart_hash, chart_id, player_name,
                               played_at, mods, mod_names, rate, recorded_json, status, parser_version, imported_at)
             VALUES (3, 'quaver', 3, 'replay-a', 'source', 1, 'Player', 90, 0, '', 1, '{\"accuracy\":98}', 'verified', 'v1', 90),
                    (4, 'quaver', 4, 'replay-b', 'clip', 2, 'Player', 100, 0, '', 1, '{\"accuracy\":98}', 'approximate', 'v1', 100),
                    (5, 'quaver', 5, 'replay-c', 'clip', 2, 'Player', 200, 0, '', 1, '{\"accuracy\":98}', 'verified', 'v1', 200),
                    (6, 'quaver', 6, 'replay-d', 'source', 1, 'Player', 201, 0, '', 1, '{\"accuracy\":98}', 'verified', 'v1', 201);
             WITH RECURSIVE seq(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM seq WHERE i < 52)
             INSERT INTO exercise_attempts(exercise_id, logged_at, clean) SELECT 1, i, i % 2 FROM seq;",
        )
        .unwrap();
        let mut analysis = rhythm_core::analysis::analyse(&[], 1.0, [10.0, 20.0, 30.0, 40.0, 50.0, 60.0]);
        analysis.heads.n = 20;
        analysis.heads.mad = 5.0;
        use rhythm_core::analysis::{CoHoldBucket, CoHoldStats};
        for (id, n, rate) in [(3, 8, 0.125), (4, 4, 0.25), (5, 4, 0.0), (6, 8, 0.25)] {
            analysis.co_hold = Some(CoHoldStats {
                baseline_tap_dwell_ms: 40.0,
                baseline_p90_dwell_ms: 50.0,
                baseline_n: 50,
                threshold_ms: 120.0,
                co_onset_same_hand: CoHoldBucket { n, co_hold_rate: rate, ..Default::default() },
                co_onset_opp_hand: CoHoldBucket::default(),
                mid_hold_same_hand: CoHoldBucket::default(),
                mid_hold_opp_hand: CoHoldBucket::default(),
            });
            conn.execute(
                "INSERT INTO play_derived(play_id, analysis_version, accuracy, ended_early, validation_json,
                                          events_json, analysis_json, computed_at)
                 VALUES (?1, 'v1', 98, 0, '{}', '[]', ?2, 0)",
                params![id, serde_json::to_string(&analysis).unwrap()],
            ).unwrap();
        }

        let exercises = list_exercises_inner(&conn).unwrap();
        let (second, first) = (&exercises[0], &exercises[1]);
        assert_eq!(first["id"], 1);
        assert_eq!(first["evaluation"]["baseline"]["n_plays"], 1);
        assert_eq!(first["evaluation"]["baseline"]["median"], 12.5);
        assert_eq!(first["coaching"]["baseline_median"], 60.09615384615384);
        assert_eq!(first["coaching"]["threshold"], 35.0);
        assert_eq!(first["evaluation"]["practice"]["median"], 25.0);
        assert_eq!(first["retest_goal_met_at"], 201);
        assert_eq!(first["target"], first["coaching"]["threshold_label"]);

        let metric_key = "ln:co_hold_same_hand";
        let plays = exercise_drill_plays(&conn, Some(1), Some(2), 100, Some(200), metric_key).unwrap();
        assert_eq!(plays.len(), 1, "a linked clip that is also the practice chart counts once");
        assert!(plays[0].is_clip);
        let shared_coaching = exercise_coaching(metric_key, 1.0, 5, &first["baseline"], &plays);
        assert_eq!(shared_coaching.auto_clean, 1);
        assert_eq!(shared_coaching.graded_reps[0].tier, "clean");
        assert_eq!(first["coaching"], serde_json::to_value(shared_coaching).unwrap());
        assert_eq!(first["evaluation"]["practice"]["n_plays"], 1);
        assert_eq!(first["imported_attempts"], 1);
        assert_eq!(first["manual_attempts"], 52);
        assert_eq!(first["clean_attempts"], 26);
        let latest_attempts = first["attempts"].as_array().unwrap();
        assert_eq!(latest_attempts.len(), 50);
        assert_eq!(latest_attempts[0]["logged_at"], 52);
        assert_eq!(latest_attempts[49]["logged_at"], 3);
        assert_eq!(second["evaluation"]["baseline"]["n_plays"], 1);
        assert_eq!(second["evaluation"]["practice"]["n_plays"], 0);
        assert_eq!(second["imported_attempts"], 0);
        assert_eq!(second["manual_attempts"], 0);
    }

    fn dummy_weakness(key: &str, evidence_times: &[(i64, bool)]) -> Weakness {
        Weakness {
            key: key.into(),
            title: key.into(),
            status: WeaknessStatus::Verified,
            plays_present: evidence_times.iter().filter(|x| x.1).count(),
            plays_eligible: evidence_times.len(),
            metric_key: "ln:co_hold_same_hand".into(),
            recent_median: 50.0,
            example: Insight {
                key: key.into(),
                category: InsightCategory::Measured,
                confidence: Confidence::High,
                title: key.into(),
                detail: String::new(),
                evidence: Vec::new(),
            },
            evidence: evidence_times
                .iter()
                .enumerate()
                .map(|(idx, &(ts, present))| WeaknessEvidence {
                    play_id: idx as i64 + 1,
                    chart_label: format!("Chart {}", idx + 1),
                    played_at_ms: ts,
                    present,
                    value: 50.0,
                    n: 20,
                })
                .collect(),
            template: None,
        }
    }

    #[test]
    fn suggestion_rotation_avoids_repeating_completed_chart_and_cycles_oldest_first() {
        let now = 10_000_000_000i64;
        let mut history = DrillHistory::default();
        // Chart 7 was just drilled for ln:co_hold_same_hand.
        history.drilled_by_weakness_chart.insert(("ln:co_hold_same_hand".into(), 7), now - 60_000);
        history.drilled_by_chart.insert(7, now - 60_000);

        // Chart 7 is newest in evidence, Chart 50 is older in evidence, Chart 12 is oldest.
        let cands = vec![
            (7, 132, now - 300_000, true),
            (50, 128, now - 600_000, true),
            (12, 125, now - 900_000, true),
        ];
        let ranked = rank_suggestion_candidates("ln:co_hold_same_hand", cands, &history, now);
        assert_eq!(ranked[0].0, 50, "must rotate away from just-drilled Chart 7 to undrilled Chart 50");
        assert_eq!(ranked[1].0, 12);
        assert_eq!(ranked[2].0, 7, "already-drilled Chart 7 must be last");

        // Once 50 and 12 are also drilled, oldest-drilled (7) rotates back first rather than repeating newest (12).
        history.drilled_by_weakness_chart.insert(("ln:co_hold_same_hand".into(), 50), now - 30_000);
        history.drilled_by_weakness_chart.insert(("ln:co_hold_same_hand".into(), 12), now - 10_000);
        let cands2 = vec![
            (7, 132, now - 300_000, true),
            (50, 128, now - 600_000, true),
            (12, 125, now - 900_000, true),
        ];
        let ranked2 = rank_suggestion_candidates("ln:co_hold_same_hand", cands2, &history, now);
        assert_eq!(ranked2[0].0, 7, "round-robin should pick oldest-drilled chart next");
        assert_eq!(ranked2[1].0, 50);
        assert_eq!(ranked2[2].0, 12);
    }

    #[test]
    fn completed_weakness_enters_retest_cooldown_until_new_plays_recur() {
        let now = 10_000_000_000i64;
        let completed_at = now - 3_600_000;
        let mut history = DrillHistory::default();
        history.completed_by_weakness.insert("ln:co_hold_same_hand".into(), completed_at);

        // All evidence predates completion -> needs_retest = true.
        let w1 = dummy_weakness("ln:co_hold_same_hand", &[(completed_at - 10_000, true), (completed_at - 20_000, true)]);
        assert_eq!(weakness_needs_retest(&w1, &history, now), (Some(completed_at), true));

        // 2 new post-completion plays still show the weakness -> needs_retest clears to false.
        let w2 = dummy_weakness("ln:co_hold_same_hand", &[(completed_at + 10_000, true), (completed_at + 20_000, true)]);
        assert_eq!(weakness_needs_retest(&w2, &history, now), (Some(completed_at), false));
    }
    #[test]
    fn clean_retest_supersedes_old_weakness_evidence_until_it_recurs() {
        let key = "ln:co_hold_same_hand";
        let completed_at = 100_000;
        let retest = completed_at + 1000;
        let now = retest + DRILL_COOLDOWN_MS + 1;
        let mut history = DrillHistory::default();
        history.completed_by_weakness.insert(key.into(), completed_at);
        history.clean_retest_by_weakness.insert(key.into(), retest);
        let stale = dummy_weakness(key, &[(completed_at + 1, true), (retest, true), (retest + 1, false)]);
        assert_eq!(weakness_needs_retest(&stale, &history, now), (Some(completed_at), true));
        let recurring = dummy_weakness(key, &[(retest + 1, true), (retest + 2, true)]);
        assert_eq!(weakness_needs_retest(&recurring, &history, now), (Some(completed_at), false));
    }

    #[test]
    fn old_baseline_snapshots_use_captured_values_or_the_default() {
        assert_eq!(stored_baseline_median(&json!({"values": [5.0,10.0,20.0]})), Some(10.0));
        assert_eq!(stored_baseline_median(&json!({"median":10.0,"values": [3.0]})), Some(10.0));
        assert_eq!(stored_baseline_median(&json!({})), None);
    }
}

