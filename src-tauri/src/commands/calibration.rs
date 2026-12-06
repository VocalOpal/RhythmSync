use super::*;

// ---------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------

#[derive(Deserialize, Serialize)]
pub struct Device {
    id: Option<i64>,
    name: String,
    audio_output: String,
    audio_connection: String,
    audio_settings: String,
    input_device: String,
    input_connection: String,
    polling_hz: Option<i64>,
    display: String,
    refresh_hz: Option<i64>,
    key_layout: String,
    notes: String,
    #[serde(default)]
    activated_at: Option<i64>,
    #[serde(default)]
    created_at: Option<i64>,
}

#[tauri::command]
pub async fn list_devices(state: State<'_, AppState>) -> R<Vec<Device>> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let mut st = s
            .conn
            .prepare("SELECT id, name, audio_output, audio_connection, audio_settings, input_device, input_connection, polling_hz, display, refresh_hz, key_layout, notes, activated_at, created_at FROM device_profiles ORDER BY activated_at DESC NULLS LAST, id")
            .map_err(e)?;
        let rows = st
            .query_map([], |r| {
                Ok(Device {
                    id: r.get(0)?, name: r.get(1)?, audio_output: r.get(2)?, audio_connection: r.get(3)?, audio_settings: r.get(4)?, input_device: r.get(5)?,
                    input_connection: r.get(6)?, polling_hz: r.get(7)?, display: r.get(8)?, refresh_hz: r.get(9)?, key_layout: r.get(10)?, notes: r.get(11)?,
                    activated_at: r.get(12)?, created_at: r.get(13)?,
                })
            })
            .map_err(e)?;
        Ok(rows.flatten().collect())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn save_device(state: State<'_, AppState>, device: Device) -> R<i64> {
    let d = &device;
    for (n, v) in [("name", &d.name), ("audio output", &d.audio_output), ("audio settings", &d.audio_settings), ("input device", &d.input_device), ("display", &d.display), ("key layout", &d.key_layout), ("notes", &d.notes)] {
        check_len(n, v, 2000)?;
    }
    if d.name.trim().is_empty() {
        return Err("Give the profile a name.".into());
    }
    if d.polling_hz.is_some_and(|x| !(1..=16000).contains(&x)) || d.refresh_hz.is_some_and(|x| !(1..=1000).contains(&x)) {
        return Err("Polling rate or refresh rate is out of range.".into());
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let d = &device;
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        match d.id {
            Some(id) => {
                s.conn
                    .execute(
                        "UPDATE device_profiles SET name=?2, audio_output=?3, audio_connection=?4, audio_settings=?5, input_device=?6, input_connection=?7, polling_hz=?8, display=?9, refresh_hz=?10, key_layout=?11, notes=?12 WHERE id=?1",
                        params![id, d.name.trim(), d.audio_output, d.audio_connection, d.audio_settings, d.input_device, d.input_connection, d.polling_hz, d.display, d.refresh_hz, d.key_layout, d.notes],
                    )
                    .map_err(e)?;
                Ok(id)
            }
            None => {
                let first: i64 = s.conn.query_row("SELECT COUNT(*) FROM device_profiles", [], |r| r.get(0)).map_err(e)?;
                s.conn
                    .execute(
                        "INSERT INTO device_profiles(name, audio_output, audio_connection, audio_settings, input_device, input_connection, polling_hz, display, refresh_hz, key_layout, notes, created_at, activated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                        params![d.name.trim(), d.audio_output, d.audio_connection, d.audio_settings, d.input_device, d.input_connection, d.polling_hz, d.display, d.refresh_hz, d.key_layout, d.notes, now_ms(), (first == 0).then(now_ms)],
                    )
                    .map_err(e)?;
                Ok(s.conn.last_insert_rowid())
            }
        }
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn activate_device(state: State<'_, AppState>, id: i64) -> R<()> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        wr.lock()
            .unwrap_or_else(|p| p.into_inner())
            .conn
            .execute("UPDATE device_profiles SET activated_at=?2 WHERE id=?1", params![id, now_ms()])
            .map(|_| ())
            .map_err(e)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn delete_device(state: State<'_, AppState>, id: i64) -> R<()> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        wr.lock()
            .unwrap_or_else(|p| p.into_inner())
            .conn
            .execute("DELETE FROM device_profiles WHERE id=?1", [id])
            .map(|_| ())
            .map_err(e)
    })
    .await
    .map_err(e)?
}

pub(super) fn active_device(s: &Store) -> Option<i64> {
    s.conn.query_row("SELECT id FROM device_profiles WHERE activated_at IS NOT NULL ORDER BY activated_at DESC LIMIT 1", [], |r| r.get(0)).optional().ok().flatten()
}

// ---------------------------------------------------------------------------
// Calibration
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct TapRunInput {
    kind: TestKind,
    interval_ms: f64,
    stimuli_ms: Vec<f64>,
    taps_ms: Vec<f64>,
    warmup: usize,
    reported_latency_ms: Option<f64>,
    note: String,
    environment: Value,
}

fn finite(v: &[f64]) -> bool {
    v.iter().all(|x| x.is_finite())
}

#[tauri::command]
pub async fn save_tap_run(state: State<'_, AppState>, run: TapRunInput) -> R<Value> {
    check_len("note", &run.note, 1000)?;
    let env_json = serde_json::to_string(&run.environment).map_err(e)?;
    check_len("environment", &env_json, 16_384)?;
    if run.stimuli_ms.len() > 2000 || run.taps_ms.len() > 4000 || !finite(&run.stimuli_ms) || !finite(&run.taps_ms) {
        return Err("Run data is invalid or too large.".into());
    }
    if run.kind == TestKind::Loopback {
        return Err("Use save_loopback_run for loopback measurements.".into());
    }
    if !(150.0..=3000.0).contains(&run.interval_ms) || run.warmup > 32 {
        return Err("Interval must be 150–3000 ms.".into());
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let tap = TapRun { kind: run.kind, interval_ms: run.interval_ms, stimuli_ms: run.stimuli_ms, taps_ms: run.taps_ms, warmup: run.warmup, reported_latency_ms: run.reported_latency_ms };
        let result = calibration::analyse_taps(&tap);
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        let kind = serde_json::to_value(run.kind).unwrap();
        s.conn
            .execute(
                "INSERT INTO calibration_runs(device_profile_id, kind, created_at, params_json, raw_json, result_json, analysis_version, note) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    active_device(&s), kind.as_str(), now_ms(),
                    json!({"interval_ms": tap.interval_ms, "warmup": tap.warmup, "reported_latency_ms": tap.reported_latency_ms, "environment": run.environment}).to_string(),
                    json!({"stimuli_ms": tap.stimuli_ms, "taps_ms": tap.taps_ms}).to_string(),
                    serde_json::to_string(&result).unwrap(), ANALYSIS_VERSION, run.note
                ],
            )
            .map_err(e)?;
        Ok(json!({"id": s.conn.last_insert_rowid(), "result": result}))
    })
    .await
    .map_err(e)?
}

#[derive(Deserialize)]
pub struct LoopbackInput {
    scheduled_ms: Vec<f64>,
    onsets_ms: Vec<f64>,
    interval_ms: f64,
    note: String,
    environment: Value,
}

#[tauri::command]
pub async fn save_loopback_run(state: State<'_, AppState>, run: LoopbackInput) -> R<Value> {
    check_len("note", &run.note, 1000)?;
    let env_json = serde_json::to_string(&run.environment).map_err(e)?;
    check_len("environment", &env_json, 16_384)?;
    if run.scheduled_ms.len() > 500 || run.onsets_ms.len() > 2000 || !finite(&run.scheduled_ms) || !finite(&run.onsets_ms) || !(100.0..=3000.0).contains(&run.interval_ms) {
        return Err("Run data is invalid or too large.".into());
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = calibration::analyse_loopback(&run.scheduled_ms, &run.onsets_ms, run.interval_ms);
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        s.conn
            .execute(
                "INSERT INTO calibration_runs(device_profile_id, kind, created_at, params_json, raw_json, result_json, analysis_version, note) VALUES (?1,'loopback',?2,?3,?4,?5,?6,?7)",
                params![
                    active_device(&s), now_ms(), json!({"interval_ms": run.interval_ms, "environment": run.environment}).to_string(),
                    json!({"scheduled_ms": run.scheduled_ms, "onsets_ms": run.onsets_ms}).to_string(), serde_json::to_string(&result).unwrap(), ANALYSIS_VERSION, run.note
                ],
            )
            .map_err(e)?;
        Ok(json!({"id": s.conn.last_insert_rowid(), "result": result}))
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn list_calibration_runs(state: State<'_, AppState>) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let mut st = s
            .conn
            .prepare("SELECT r.id, r.kind, r.created_at, r.result_json, r.note, r.device_profile_id, d.name, r.params_json FROM calibration_runs r LEFT JOIN device_profiles d ON d.id = r.device_profile_id ORDER BY r.created_at DESC")
            .map_err(e)?;
        let runs: Vec<Value> = st
            .query_map([], |r| {
                let mut res: Value = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or(Value::Null);
                if let Some(o) = res.as_object_mut() {
                    o.remove("offsets_ms"); // keep the list light
                }
                Ok(json!({
                    "id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "created_at": r.get::<_, i64>(2)?, "result": res, "note": r.get::<_, String>(4)?,
                    "device_profile_id": r.get::<_, Option<i64>>(5)?, "device_name": r.get::<_, Option<String>>(6)?,
                    "params": serde_json::from_str::<Value>(&r.get::<_, String>(7)?).unwrap_or(Value::Null),
                }))
            })
            .map_err(e)?
            .flatten()
            .collect();
        // Repeatability per (device, kind) from sufficient runs.
        let mut groups: HashMap<(Option<i64>, String), Vec<f64>> = HashMap::new();
        for r in &runs {
            if r["result"]["sufficient"].as_bool() == Some(true) {
                if let Some(m) = r["result"]["summary"]["median"].as_f64() {
                    groups.entry((r["device_profile_id"].as_i64(), r["kind"].as_str().unwrap_or("").into())).or_default().push(m);
                }
            }
        }
        let rep: Vec<Value> = groups
            .into_iter()
            .map(|((d, k), m)| json!({"device_profile_id": d, "kind": k, "runs": m.len(), "median_of_runs": rhythm_core::stats::median(&m), "sd_between_runs": calibration::repeatability(&m)}))
            .collect();
        Ok(json!({"runs": runs, "repeatability": rep}))
    })
    .await
    .map_err(e)?
}

fn run_offsets(s: &Store, id: i64) -> R<(String, Vec<f64>)> {
    let (kind, res, created): (String, String, i64) = s.conn.query_row("SELECT kind, result_json, created_at FROM calibration_runs WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(e)?;
    let v: Value = serde_json::from_str(&res).map_err(e)?;
    let offs = v["offsets_ms"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
    Ok((format!("{kind} #{id} ({created})"), offs))
}

#[tauri::command]
pub async fn compare_runs(state: State<'_, AppState>, a: i64, b: i64) -> R<calibration::Comparison> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let (la, oa) = run_offsets(&s, a)?;
        let (lb, ob) = run_offsets(&s, b)?;
        Ok(calibration::compare(&la, &oa, &lb, &ob))
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn delete_calibration_run(state: State<'_, AppState>, id: i64) -> R<()> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        wr.lock()
            .unwrap_or_else(|p| p.into_inner())
            .conn
            .execute("DELETE FROM calibration_runs WHERE id=?1", [id])
            .map(|_| ())
            .map_err(e)
    })
    .await
    .map_err(e)?
}

/// Compute Quaver's suggested per-map `LocalOffset` from real-ms hit errors `(err_ms, rate)`.
///
/// Quaver computes `CurrentAudioOffset = Timing.Time + GlobalAudioOffset * rate - LocalOffset - OnlineOffset`
/// (`HitObjectManagerKeys.cs`), so `LocalOffset` has the **opposite sign** to `GlobalAudioOffset` and is in
/// **song-time ms** (not scaled by rate). If a map's hits land late relative to your global baseline
/// (`rel_real_ms = err_ms - global_base > 0`), raising `LocalOffset` by `+rel_real_ms * rate` brings them back to 0.
pub fn compute_suggested_local_offset(cur_local: i64, errors_and_rates: &[(f64, f64)], global_base: f64) -> (f64, f64, i64) {
    let real_errs: Vec<f64> = errors_and_rates.iter().map(|(e, _)| *e).collect();
    let song_rel_errs: Vec<f64> = errors_and_rates
        .iter()
        .map(|(e, r)| {
            let safe_r = if r.is_finite() && *r > 0.0 { *r } else { 1.0 };
            (*e - global_base) * safe_r
        })
        .collect();
    let med = rhythm_core::stats::median(&real_errs);
    let rel_real = med - global_base;
    let rel_song = rhythm_core::stats::median(&song_rel_errs);
    let suggested_local = cur_local + rel_song.round() as i64;
    (med, rel_real, suggested_local)
}

#[tauri::command]
pub async fn offset_recommendation(state: State<'_, AppState>) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let game = active_game(&s.conn);
        let is_osu = game == "osu_mania";
        // osu! offsets are not recorded in replays, so osu! advice is relative to "whatever you use now" (0).
        let dir = if is_osu { None } else { quaver_dir(&s) };
        let qcfg = dir.as_deref().and_then(crate::system::read_quaver_config);
        let current = if is_osu { Some(0) } else { qcfg.as_ref().and_then(|c| c.global_audio_offset) };
        let current_visual = qcfg.as_ref().and_then(|c| c.visual_offset);
        let current_scroll_4k = qcfg.as_ref().and_then(|c| c.scroll_speed_4k);
        let mut st = s
            .conn
            .prepare(
                concat!("SELECT p.id, p.chart_id, c.title || ' [' || c.difficulty_name || ']',
                        CASE WHEN p.game = 'osu_mania' THEN COALESCE(p.game_offset_ms, 0) ELSE p.game_offset_ms END, p.game_offset_source,
                        COALESCE(p.chart_local_offset_ms, c.local_offset_ms, 0),
                        COALESCE(p.chart_online_offset_ms, c.online_offset_ms, 0),
                        p.rate, p.scroll_speed, d.head_median, d.head_mad,
                        json_extract(p.recorded_json, '$.accuracy'), p.played_at,
                        COALESCE(p.visual_offset_ms, 0)
                 FROM plays p JOIN charts c ON c.id = p.chart_id JOIN play_derived d ON d.play_id = p.id
                 WHERE p.status IN ('verified','approximate') AND c.is_practice = 0 AND p.game = ",
                 active_game_sql!(),
                 " ORDER BY p.played_at DESC"),
            )
            .map_err(e)?;
        struct OffRow {
            pid: i64,
            cid: i64,
            label: String,
            off: Option<i64>,
            off_src: Option<String>,
            local_off: i64,
            online_off: i64,
            rate: f64,
            scroll_speed: Option<i64>,
            head_median: Option<f64>,
            head_mad: Option<f64>,
            acc: f64,
            played_at: i64,
            visual_off: i64,
        }
        let rows: Vec<OffRow> = st
            .query_map([], |r| {
                Ok(OffRow {
                    pid: r.get(0)?,
                    cid: r.get(1)?,
                    label: r.get(2)?,
                    off: r.get(3)?,
                    off_src: r.get(4)?,
                    local_off: r.get(5)?,
                    online_off: r.get(6)?,
                    rate: r.get(7)?,
                    scroll_speed: r.get(8)?,
                    head_median: r.get(9)?,
                    head_mad: r.get(10)?,
                    acc: r.get::<_, Option<f64>>(11)?.unwrap_or(0.0),
                    played_at: r.get(12)?,
                    visual_off: r.get(13)?,
                })
            })
            .map_err(e)?
            .flatten()
            .collect();

        let (mut other_offset, mut excluded_unknown, mut excluded_local) = (0, 0, 0);
        let mut by_chart: HashMap<i64, ChartTiming> = HashMap::new();
        let mut all_charts_for_local: HashMap<i64, (String, i64, Vec<(f64, f64)>)> = HashMap::new();
        // Only true snapshot-tagged plays feed the offset-change response check (never `assumed_current` plays from months ago!).
        let mut by_snapshot_offset: HashMap<i64, Vec<f64>> = HashMap::new();
        let mut offset_plays: Vec<OffsetPlay> = Vec::new();
        // Scroll-speed buckets: (band_label, min_spd, max_spd)
        let bands: [(&str, i64, i64); 5] = [
            ("<= 22.5", 0, 225),
            ("22.6 – 25.0", 226, 250),
            ("25.1 – 27.5", 251, 275),
            ("27.6 – 30.5", 276, 305),
            ("> 30.5", 306, 9999),
        ];
        let mut band_biases: [Vec<f64>; 5] = Default::default();
        let mut band_mads: [Vec<f64>; 5] = Default::default();
        let mut band_accs: [Vec<f64>; 5] = Default::default();

        // Quaver's naive mean-based single-map estimate from the most recent play.
        let mut quaver_latest_mean: Option<(String, f64, usize)> = None;

        for row in &rows {
            // Only compare scroll-speed bands at the CURRENT offset (and zero local offset) so
            // offset changes cannot masquerade as a scroll-speed effect.
            let at_cur_off = current.is_none() || row.off == current;
            if at_cur_off && row.local_off == 0 && row.online_off == 0 {
                if let (Some(spd), Some(med)) = (row.scroll_speed, row.head_median) {
                    if med.is_finite() {
                        for (bi, &(_, lo, hi)) in bands.iter().enumerate() {
                            if spd >= lo && spd <= hi {
                                band_biases[bi].push(med);
                                if let Some(m) = row.head_mad.filter(|x| x.is_finite()) {
                                    band_mads[bi].push(m);
                                }
                                band_accs[bi].push(row.acc);
                                break;
                            }
                        }
                    }
                }
            }

            let Some(events) = play_events(&s, row.pid) else { continue };
            let errs: Vec<f64> = events
                .iter()
                .filter(|a| a.e.kind == rhythm_core::model::EventKind::Head && a.e.judgement != rhythm_core::model::Judgement::Miss)
                .filter_map(|a| a.e.hit_error_ms)
                .collect();

            if let (Some(o), Some(med)) = (row.off, row.head_median) {
                offset_plays.push(OffsetPlay {
                    play_id: row.pid,
                    chart_id: row.cid,
                    played_at_ms: row.played_at,
                    global_offset_ms: o as i32,
                    visual_offset_ms: row.visual_off as i32,
                    local_offset_ms: row.local_off as i32,
                    online_offset_ms: row.online_off as i32,
                    rate: row.rate,
                    scroll_speed: row.scroll_speed,
                    head_median: med,
                    head_mad: row.head_mad.unwrap_or(f64::NAN),
                    n_hits: errs.len(),
                    accuracy: row.acc,
                    is_snapshot: row.off_src.as_deref() == Some("snapshot"),
                });
            }

            if quaver_latest_mean.is_none() && errs.len() >= 50 {
                quaver_latest_mean = Some((row.label.clone(), rhythm_core::stats::mean(&errs), errs.len()));
            }

            if current.is_none() || row.off == current {
                all_charts_for_local
                    .entry(row.cid)
                    .or_insert_with(|| (row.label.clone(), row.local_off, Vec::new()))
                    .2
                    .extend(errs.iter().map(|&err| (err, row.rate)));
            }

            if row.local_off != 0 || row.online_off != 0 {
                excluded_local += 1;
                continue;
            }
            let Some(o) = row.off else {
                excluded_unknown += 1;
                continue;
            };
            if row.off_src.as_deref() == Some("snapshot") {
                by_snapshot_offset.entry(o).or_default().extend(errs.iter().copied());
            }
            if current.is_some_and(|c| c != o) {
                other_offset += 1;
                continue;
            }
            by_chart
                .entry(row.cid)
                .or_insert_with(|| ChartTiming { chart_id: row.cid, label: row.label.clone(), errors: Vec::new() })
                .errors
                .extend(errs);
        }

        const MIN_HITS: usize = 150;
        let response = current.and_then(|c| {
            let cur = by_snapshot_offset.get(&c).filter(|v| v.len() >= MIN_HITS)?;
            let (o, other) = by_snapshot_offset
                .iter()
                .filter(|(o, v)| **o != c && v.len() >= MIN_HITS)
                .max_by_key(|(_, v)| v.len())?;
            let expected = (c - o) as f64;
            let observed = rhythm_core::stats::median(cur) - rhythm_core::stats::median(other);
            let follows = expected.abs() >= 5.0 && observed / expected > 0.5;
            Some(json!({
                "from_offset": o, "to_offset": c, "expected_shift_ms": expected, "observed_shift_ms": observed,
                "follows": follows, "hits_from": other.len(), "hits_to": cur.len()
            }))
        });

        let charts: Vec<ChartTiming> = by_chart.into_values().collect();
        let rec = calibration::recommend_offset(&charts, current.map(|c| c as i32));
        let assumed: i64 = s.conn.query_row("SELECT COUNT(*) FROM plays WHERE game_offset_source='assumed_current'", [], |r| r.get(0)).unwrap_or(0);

        // Scroll-speed timing profile across bands.
        let scroll_speed_profile: Vec<Value> = bands
            .iter()
            .enumerate()
            .filter(|(i, _)| !band_biases[*i].is_empty())
            .map(|(i, &(label, lo, hi))| {
                let is_current = current_scroll_4k.is_some_and(|s| s >= lo && s <= hi);
                json!({
                    "band": label,
                    "n_plays": band_biases[i].len(),
                    "median_bias_ms": rhythm_core::stats::median(&band_biases[i]),
                    "median_mad_ms": (!band_mads[i].is_empty()).then(|| rhythm_core::stats::median(&band_mads[i])),
                    "avg_acc": rhythm_core::stats::mean(&band_accs[i]),
                    "is_current": is_current,
                })
            })
            .collect();

        // Detect if scroll speed itself shifts timing bias strongly (>= 10 ms between bands with >= 3 plays each).
        let scroll_confound = {
            let valid: Vec<(&str, f64)> = bands
                .iter()
                .enumerate()
                .filter(|(i, _)| band_biases[*i].len() >= 3)
                .map(|(i, &(lbl, _, _))| (lbl, rhythm_core::stats::median(&band_biases[i])))
                .collect();
            if valid.len() >= 2 {
                let (min_b, min_v) = valid.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                let (max_b, max_v) = valid.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                if max_v - min_v >= 10.0 {
                    Some(format!(
                        "At your current offset, scroll speed shifts your timing by {:.0} ms between {} ({:+.1} ms) and {} ({:+.1} ms). Pick your preferred scroll speed BEFORE chasing offset.",
                        max_v - min_v, min_b, min_v, max_b, max_v
                    ))
                } else {
                    None
                }
            } else {
                None
            }
        };

        // Reconstruct offset-change history directly from game_settings_snapshots (captures both
        // RhythmSync Apply actions and manual edits inside Quaver).
        let offset_changes: Vec<OffsetChangeEvent> = {
            let mut sst = s
                .conn
                .prepare("SELECT captured_at, audio_offset_ms, visual_offset_ms FROM game_settings_snapshots WHERE game='quaver' ORDER BY captured_at ASC")
                .map_err(e)?;
            let snaps: Vec<(i64, Option<i64>, Option<i64>)> = sst
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(e)?
                .flatten()
                .collect();
            let mut out = Vec::new();
            let mut prev_audio: Option<(i64, i32)> = None;
            let mut prev_visual: Option<(i64, i32)> = None;
            for (ts, a, v) in snaps {
                if let Some(a_val) = a.map(|x| x as i32) {
                    if let Some((prev_ts, prev_a)) = prev_audio {
                        if a_val != prev_a {
                            let between: Vec<&OffsetPlay> = offset_plays
                                .iter()
                                .filter(|p| p.played_at_ms >= prev_ts && p.played_at_ms <= ts)
                                .collect();
                            let hits: usize = between.iter().map(|p| p.n_hits).sum();
                            let charts: HashSet<i64> = between.iter().map(|p| p.chart_id).collect();
                            out.push(OffsetChangeEvent {
                                changed_at_ms: ts,
                                setting: "GlobalAudioOffset".into(),
                                from_value: prev_a,
                                to_value: a_val,
                                hits_since_prev: hits,
                                charts_since_prev: charts.len(),
                            });
                        }
                    }
                    prev_audio = Some((ts, a_val));
                }
                if let Some(v_val) = v.map(|x| x as i32) {
                    if let Some((prev_ts, prev_v)) = prev_visual {
                        if v_val != prev_v {
                            let between: Vec<&OffsetPlay> = offset_plays
                                .iter()
                                .filter(|p| p.played_at_ms >= prev_ts && p.played_at_ms <= ts)
                                .collect();
                            let hits: usize = between.iter().map(|p| p.n_hits).sum();
                            let charts: HashSet<i64> = between.iter().map(|p| p.chart_id).collect();
                            out.push(OffsetChangeEvent {
                                changed_at_ms: ts,
                                setting: "VisualOffset".into(),
                                from_value: prev_v,
                                to_value: v_val,
                                hits_since_prev: hits,
                                charts_since_prev: charts.len(),
                            });
                        }
                    }
                    prev_visual = Some((ts, v_val));
                }
            }
            out
        };

        let offset_profile = calibration::analyse_offset_profile(
            &offset_plays,
            &offset_changes,
            current.map(|c| c as i32),
            current_visual.map(|v| v as i32),
            now_ms(),
        );

        // Per-map Local Offset audit: charts whose median deviates >= 8 ms from your global baseline.
        let global_base = rec.estimate.map(|e| e.estimate).unwrap_or(0.0);
        let local_offset_audit: Vec<Value> = all_charts_for_local
            .into_iter()
            .filter(|(_, (_, _, errs))| errs.len() >= 60)
            .filter_map(|(cid, (label, cur_local, errs))| {
                let (med, rel, suggested_local) = compute_suggested_local_offset(cur_local, &errs, global_base);
                if rel.abs() >= 8.0 || cur_local != 0 {
                    Some((
                        rel.abs(),
                        json!({
                            "chart_id": cid,
                            "label": label,
                            "n_hits": errs.len(),
                            "median_ms": med,
                            "vs_global_ms": rel,
                            "current_local_offset_ms": cur_local,
                            "suggested_local_offset_ms": suggested_local,
                        }),
                    ))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .tap_sort_desc()
            .into_iter()
            .take(12)
            .map(|(_, v)| v)
            .collect();

        let quaver_auto_comparison = quaver_latest_mean.map(|(label, mean_err, n)| {
            let q_change = -(mean_err.round() as i32);
            json!({
                "latest_chart": label,
                "n_hits": n,
                "mean_error_ms": mean_err,
                "quaver_suggested_change_ms": q_change,
                "quaver_suggested_offset_ms": current.map(|c| c as i32 + q_change),
            })
        });

        Ok(json!({
            "recommendation": rec,
            "other_offset_plays": other_offset,
            "excluded_unknown_offset": excluded_unknown,
            "offset_response": response,
            "excluded_local_offset": excluded_local,
            "assumed_offset_plays": assumed,
            "game": game,
            "current_scroll_speed_4k": current_scroll_4k,
            "scroll_speed_profile": scroll_speed_profile,
            "scroll_confound": scroll_confound,
            "local_offset_audit": local_offset_audit,
            "quaver_auto_comparison": quaver_auto_comparison,
            "offset_profile": offset_profile,
        }))
    })
    .await
    .map_err(e)?
}

trait TapSortDesc<T> {
    fn tap_sort_desc(self) -> Self;
}
impl<T> TapSortDesc<T> for Vec<(f64, T)> {
    fn tap_sort_desc(mut self) -> Self {
        self.sort_by(|a, b| b.0.total_cmp(&a.0));
        self
    }
}

