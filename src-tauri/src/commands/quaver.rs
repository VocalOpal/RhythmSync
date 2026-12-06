use super::*;

fn validate_quaver_setting(setting: &str, value: i64) -> R<(Vec<(&'static str, String)>, &'static str)> {
    match setting {
        "GlobalAudioOffset" => {
            if !(-500..=500).contains(&value) {
                return Err("GlobalAudioOffset must be between -500 and +500 ms.".into());
            }
            Ok((vec![("GlobalAudioOffset", value.to_string())], "Settings → Audio → Global Audio Offset"))
        }
        "VisualOffset" => {
            if !(-500..=500).contains(&value) {
                return Err("VisualOffset must be between -500 and +500 ms.".into());
            }
            Ok((vec![("VisualOffset", value.to_string())], "Settings → Audio → Visual Offset"))
        }
        "CustomFpsLimit" => {
            if !(60..=2000).contains(&value) {
                return Err("CustomFpsLimit must be between 60 and 2000 FPS.".into());
            }
            Ok((
                vec![("FpsLimiterType", "Custom".into()), ("CustomFpsLimit", value.to_string())],
                "Settings → Graphics → Frame Limiter (Custom)",
            ))
        }
        "SmoothAudioTimingGameplay" => {
            if value != 0 && value != 1 {
                return Err("SmoothAudioTimingGameplay must be 0 (Off) or 1 (On).".into());
            }
            Ok((
                vec![("SmoothAudioTimingGameplay", if value == 1 { "True".into() } else { "False".into() })],
                "Settings → Advanced → Audio → Use Smooth Audio/Frame Timing During Gameplay",
            ))
        }
        "ScrollSpeed4K" => {
            if !(50..=500).contains(&value) {
                return Err("ScrollSpeed4K must be between 50 (5.0) and 500 (50.0).".into());
            }
            Ok((vec![("ScrollSpeed4K", value.to_string())], "Song Select / Settings → Gameplay → Scroll Speed (4K)"))
        }
        "VolumeEffect" => {
            if !(0..=100).contains(&value) {
                return Err("VolumeEffect must be 0–100.".into());
            }
            Ok((vec![("VolumeEffect", value.to_string())], "Settings → Audio → Effect Volume"))
        }
        "BackgroundBrightness" => {
            if !(0..=100).contains(&value) {
                return Err("BackgroundBrightness must be 0–100.".into());
            }
            Ok((vec![("BackgroundBrightness", value.to_string())], "Settings → Graphics → Background Brightness"))
        }
        _ => Err(format!("Unsupported Quaver setting: {setting}")),
    }
}

/// Checks whether Quaver is currently running (IPC port open OR `Quaver.exe` process still alive
/// while flushing `quaver.cfg` inside `QuaverGame.Dispose()`).
fn quaver_process_running() -> bool {
    if crate::practice::quaver_ipc_listening() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq Quaver.exe", "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if let Ok(o) = out {
            let txt = String::from_utf8_lossy(&o.stdout);
            if txt.to_ascii_lowercase().contains("\"quaver.exe\"") {
                return true;
            }
        }
    }
    false
}

/// Sends a graceful WM_CLOSE to Quaver so it finishes saving replays/DB and flushing `quaver.cfg`,
/// then waits up to `timeout_ms` for it to exit cleanly.
fn close_quaver_gracefully(timeout_ms: u64) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-Process -Name 'Quaver' -ErrorAction SilentlyContinue | ForEach-Object { $null = $_.CloseMainWindow() }",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    while std::time::Instant::now() < deadline {
        if !quaver_process_running() {
            // Give Quaver's Dispose() / WriteConfigFileAsync a brief buffer to finish flushing disk buffers.
            std::thread::sleep(std::time::Duration::from_millis(600));
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    false
}

const PENDING_SETTINGS_KEY: &str = "pending_quaver_settings";

pub(crate) fn save_pending_to_db(conn: &rusqlite::Connection, map: &HashMap<String, i64>) {
    if map.is_empty() {
        let _ = conn.execute("DELETE FROM settings WHERE key=?1", [PENDING_SETTINGS_KEY]);
    } else if let Ok(raw) = serde_json::to_string(map) {
        let _ = db::set_setting(conn, PENDING_SETTINGS_KEY, &raw);
    }
}

pub(crate) fn load_pending_from_db(conn: &rusqlite::Connection) -> HashMap<String, i64> {
    db::get_setting(conn, PENDING_SETTINGS_KEY)
        .and_then(|raw| serde_json::from_str::<HashMap<String, i64>>(&raw).ok())
        .unwrap_or_default()
}

/// Called once on app startup: allowlists chart background paths asynchronously, starts the native
/// OS replay watcher (`notify`), and resumes any queued Quaver settings without delaying window paint.
pub fn bootstrap_background_services(app: tauri::AppHandle, writer: Arc<Mutex<Store>>, reader: Arc<Mutex<Store>>) {
    std::thread::spawn(move || {
        let (dir, loaded, loaded_playlists) = {
            let s = reader.lock().unwrap_or_else(|p| p.into_inner());
            allow_backgrounds(&app, &s);
            let osu = crate::osu_import::osu_dirs(&s.conn);
            crate::watcher::watch_osu_dirs(&app, osu.lazer.as_deref(), osu.stable.as_deref());
            (
                quaver_dir(&s),
                load_pending_from_db(&s.conn),
                coach::load_pending_playlists_from_db(&s.conn),
            )
        };
        let Some(dir) = dir else { return };
        crate::watcher::watch_quaver_dir(&app, &dir);
        let mut need_watcher = false;
        if !loaded.is_empty() {
            let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
            {
                let mut g = map.lock().unwrap_or_else(|p| p.into_inner());
                for (k, v) in loaded {
                    g.insert(k, v);
                }
            }
            need_watcher = true;
        }
        if let Some(specs) = loaded_playlists {
            if !specs.is_empty() {
                let slot = PENDING_PLAYLIST_SYNC.get_or_init(|| Mutex::new(None));
                *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(specs);
                need_watcher = true;
            }
        }
        if need_watcher {
            ensure_pending_quaver_watcher(app, writer, dir);
        }
    });
}

pub(super) fn ensure_pending_quaver_watcher(app: tauri::AppHandle, st_arc: Arc<Mutex<Store>>, dir: PathBuf) {
    if PENDING_WATCHER_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(700));
            let has_settings = {
                let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
                !map.lock().unwrap_or_else(|p| p.into_inner()).is_empty()
            };
            let has_playlists = {
                let slot = PENDING_PLAYLIST_SYNC.get_or_init(|| Mutex::new(None));
                slot.lock().unwrap_or_else(|p| p.into_inner()).as_ref().is_some_and(|v| !v.is_empty())
            };
            if !has_settings && !has_playlists {
                PENDING_WATCHER_RUNNING.store(false, Ordering::SeqCst);
                return;
            }
            if quaver_process_running() {
                continue;
            }
            // Wait briefly after Quaver exits so QuaverGame.Dispose() finishes WriteConfigFileAsync() & SQLite close.
            std::thread::sleep(std::time::Duration::from_millis(800));
            if quaver_process_running() {
                continue;
            }
            let drained: Vec<(String, i64)> = {
                let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
                map.lock().unwrap_or_else(|p| p.into_inner()).drain().collect()
            };
            let pending_pl = {
                let slot = PENDING_PLAYLIST_SYNC.get_or_init(|| Mutex::new(None));
                slot.lock().unwrap_or_else(|p| p.into_inner()).take()
            };
            if !drained.is_empty() {
                let mut updates: Vec<(&str, String)> = Vec::new();
                let mut applied_labels: Vec<String> = Vec::new();
                for (k, v) in &drained {
                    if let Ok((pairs, _)) = validate_quaver_setting(k, *v) {
                        updates.extend(pairs);
                        applied_labels.push(format!("{k} → {v}"));
                    }
                }
                if !updates.is_empty() {
                    let s = st_arc.lock().unwrap_or_else(|p| p.into_inner());
                    if crate::system::write_quaver_cfg_keys(&dir, &s.data_dir.join("backups"), &updates).is_ok() {
                        import::snapshot_quaver_settings(&s.conn, &dir);
                        let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
                        save_pending_to_db(&s.conn, &map.lock().unwrap_or_else(|p| p.into_inner()));
                        let _ = app.emit("quaver-settings-applied", json!({ "applied": applied_labels }));
                    }
                }
            }
            if let Some(specs) = pending_pl {
                if !specs.is_empty() {
                    let (data_dir, mut owned_map) = {
                        let s = st_arc.lock().unwrap_or_else(|p| p.into_inner());
                        (s.data_dir.clone(), coach::load_owned_playlist_map(&s.conn))
                    };
                    if let Ok(res) = crate::quaver_playlists::sync_playlists_sqlite(&dir, &data_dir, &specs, &mut owned_map) {
                        let s = st_arc.lock().unwrap_or_else(|p| p.into_inner());
                        coach::persist_synced_playlist_rows(&s.conn, &specs, &res);
                        coach::save_pending_playlists_to_db(&s.conn, None);
                        let _ = app.emit("quaver-playlists-synced", &res);
                    }
                }
            }
            // Re-check before exiting in case new items arrived while applying.
            let more_s = !PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|p| p.into_inner()).is_empty();
            let more_p = PENDING_PLAYLIST_SYNC.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|p| p.into_inner()).as_ref().is_some_and(|v| !v.is_empty());
            if !more_s && !more_p {
                PENDING_WATCHER_RUNNING.store(false, Ordering::SeqCst);
                return;
            }
        }
    });
}

#[tauri::command]
pub fn list_pending_quaver_settings() -> Vec<Value> {
    let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
    let guard = map.lock().unwrap_or_else(|p| p.into_inner());
    guard
        .iter()
        .map(|(k, v)| json!({ "setting": k, "value": v }))
        .collect()
}

/// Apply a Quaver setting safely.
///
/// Upstream Quaver reads `quaver.cfg` only at startup (`ConfigManager.Initialize`) and overwrites
/// `quaver.cfg` on exit (`QuaverGame.Dispose` -> `WriteConfigFileAsync().Wait()`).
/// Therefore, when Quaver is running:
/// - `mode = None | "auto"`: does NOT write a doomed edit; returns `status = "quaver_open"` with
///   the exact in-game menu path so the UI can offer "Restart Quaver & apply" or "Queue until closed".
/// - `mode = "queue"`: queues the change and automatically writes it the moment Quaver exits.
/// - `mode = "restart"`: gracefully closes Quaver (`WM_CLOSE`), waits for flush, applies `quaver.cfg`,
///   and relaunches Quaver cleanly.
#[tauri::command]
pub async fn apply_quaver_setting(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    setting: String,
    value: i64,
    mode: Option<String>,
) -> R<Value> {
    let (updates, in_game_path) = validate_quaver_setting(&setting, value)?;
    let mode_str = mode.unwrap_or_else(|| "auto".into());
    if !["auto", "queue", "restart"].contains(&mode_str.as_str()) {
        return Err("Invalid apply mode.".into());
    }
    let st_arc = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = {
            let s = st_arc.lock().unwrap_or_else(|p| p.into_inner());
            quaver_dir(&s).ok_or("Quaver install not found. Choose its folder in Games & devices.")?
        };
        let running = quaver_process_running();

        if !running {
            let s = st_arc.lock().unwrap_or_else(|p| p.into_inner());
            let backup = crate::system::write_quaver_cfg_keys(&dir, &s.data_dir.join("backups"), &updates)?;
            import::snapshot_quaver_settings(&s.conn, &dir);
            // Clear any older queued value for this same setting and persist.
            let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
            let mut g = map.lock().unwrap_or_else(|p| p.into_inner());
            g.remove(&setting);
            save_pending_to_db(&s.conn, &g);
            return Ok(json!({
                "status": "applied",
                "setting": setting,
                "value": value,
                "backup_path": backup,
                "quaver_running": false,
                "in_game_path": in_game_path,
            }));
        }

        match mode_str.as_str() {
            "auto" => Ok(json!({
                "status": "quaver_open",
                "setting": setting,
                "value": value,
                "backup_path": null,
                "quaver_running": true,
                "in_game_path": in_game_path,
                "reason": "Quaver only reads quaver.cfg on launch and overwrites it when closing, so editing while open would be wiped on exit.",
            })),
            "queue" => {
                let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
                {
                    let mut g = map.lock().unwrap_or_else(|p| p.into_inner());
                    g.insert(setting.clone(), value);
                    let s = st_arc.lock().unwrap_or_else(|p| p.into_inner());
                    save_pending_to_db(&s.conn, &g);
                }
                ensure_pending_quaver_watcher(app, st_arc, dir);
                Ok(json!({
                    "status": "queued",
                    "setting": setting,
                    "value": value,
                    "backup_path": null,
                    "quaver_running": true,
                    "in_game_path": in_game_path,
                }))
            }
            "restart" => {
                if close_quaver_gracefully(12_000) {
                    let backup = {
                        let s = st_arc.lock().unwrap_or_else(|p| p.into_inner());
                        let b = crate::system::write_quaver_cfg_keys(&dir, &s.data_dir.join("backups"), &updates)?;
                        import::snapshot_quaver_settings(&s.conn, &dir);
                        let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
                        let mut g = map.lock().unwrap_or_else(|p| p.into_inner());
                        g.remove(&setting);
                        save_pending_to_db(&s.conn, &g);
                        b
                    };
                    let _ = crate::practice::launch_quaver(&dir, None);
                    Ok(json!({
                        "status": "restarted",
                        "setting": setting,
                        "value": value,
                        "backup_path": backup,
                        "quaver_running": true,
                        "in_game_path": in_game_path,
                    }))
                } else {
                    // Quaver stayed open (e.g. unsaved editor prompt) — fall back cleanly to persisted queue!
                    let map = PENDING_QUAVER_SETTINGS.get_or_init(|| Mutex::new(HashMap::new()));
                    {
                        let mut g = map.lock().unwrap_or_else(|p| p.into_inner());
                        g.insert(setting.clone(), value);
                        let s = st_arc.lock().unwrap_or_else(|p| p.into_inner());
                        save_pending_to_db(&s.conn, &g);
                    }
                    ensure_pending_quaver_watcher(app, st_arc, dir);
                    Ok(json!({
                        "status": "queued",
                        "setting": setting,
                        "value": value,
                        "backup_path": null,
                        "quaver_running": true,
                        "in_game_path": in_game_path,
                        "reason": "Quaver stayed open (check if an editor/dialog is open). Queued instead — it will apply automatically as soon as Quaver closes.",
                    }))
                }
            }
            _ => Err("Invalid apply mode.".into()),
        }
    })
    .await
    .map_err(e)?
}

/// Safely open an allowlisted external YouTube guide URL in the user's default browser.
#[tauri::command]
pub fn open_external_url(url: String) -> R<()> {
    let trimmed = url.trim();
    let allowed = trimmed.starts_with("https://www.youtube.com/watch?v=")
        || trimmed.starts_with("https://youtu.be/")
        || trimmed == "https://github.com/VocalOpal/RhythmSync/releases"
        || trimmed.starts_with("https://github.com/VocalOpal/RhythmSync/releases/");
    if !allowed
        || trimmed.len() > 200
        || trimmed.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '&' | '|' | ';' | '`' | '$' | '<' | '>'))
    {
        return Err("Only verified YouTube guides and official RhythmSync GitHub release links can be opened.".into());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .spawn()
            .map_err(|e| format!("Could not open browser: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Could not open browser: {e}"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Could not open browser: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub async fn launch_in_quaver(
    state: State<'_, AppState>,
    chart_id: Option<i64>,
    play_id: Option<i64>,
    map_id: Option<i64>,
    mapset_id: Option<i64>,
) -> R<Value> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, arg, mode, title): (PathBuf, Option<String>, &str, String) = {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s).ok_or("Quaver install not found. Choose its folder in Games & devices.")?;
            let cid = match (chart_id, play_id) {
                (Some(c), _) => Some(c),
                (None, Some(pid)) => s.conn.query_row("SELECT chart_id FROM plays WHERE id=?1", [pid], |r| r.get::<_, Option<i64>>(0)).ok().flatten(),
                (None, None) => None,
            };
            let (arg, mode, title) = if let Some(cid) = cid {
                let row: Option<(Option<i64>, Option<i64>, String)> = s
                    .conn
                    .query_row("SELECT map_id, mapset_id, title || ' [' || difficulty_name || ']' FROM charts WHERE id=?1", [cid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .optional()
                    .map_err(e)?;
                match row {
                    Some((Some(mid), _, t)) if mid > 0 => (Some(format!("quaver://map/{mid}")), "map_uri", t),
                    Some((_, Some(msid), t)) if msid > 0 => (Some(format!("quaver://mapset/{msid}")), "mapset_uri", t),
                    Some((_, _, t)) => (None, "app_only", t),
                    None => (None, "app_only", "Quaver".into()),
                }
            } else if let Some(mid) = map_id.filter(|&m| m > 0) {
                let t = s
                    .conn
                    .query_row("SELECT title || ' [' || difficulty_name || ']' FROM chart_catalog WHERE map_id=?1 LIMIT 1", [mid], |r| r.get::<_, String>(0))
                    .ok()
                    .unwrap_or_else(|| format!("Map {mid}"));
                (Some(format!("quaver://map/{mid}")), "map_uri", t)
            } else if let Some(msid) = mapset_id.filter(|&m| m > 0) {
                let t = s
                    .conn
                    .query_row("SELECT title FROM chart_catalog WHERE mapset_id=?1 LIMIT 1", [msid], |r| r.get::<_, String>(0))
                    .ok()
                    .unwrap_or_else(|| format!("Mapset {msid}"));
                (Some(format!("quaver://mapset/{msid}")), "mapset_uri", t)
            } else {
                (None, "app_only", "Quaver".into())
            };
            (dir, arg, mode, title)
        };
        let already_running = crate::practice::launch_quaver(&dir, arg.as_deref())?;
        Ok(json!({ "launched": true, "already_running": already_running, "mode": mode, "target": arg, "title": title }))
    })
    .await
    .map_err(e)?
}

#[derive(Deserialize)]
pub struct PracticeClipInput {
    pub chart_id: i64,
    pub start_ms: i32,
    pub end_ms: i32,
    pub lead_in_ms: Option<i32>,
    pub loops: Option<usize>,
    pub focus_label: Option<String>,
    pub launch: Option<bool>,
    pub exercise_id: Option<i64>,
}

#[tauri::command]
pub async fn create_practice_clip(state: State<'_, AppState>, input: PracticeClipInput) -> R<crate::practice::PracticePackResult> {
    if input.end_ms <= input.start_ms + 1000 {
        return Err("Section must be at least 1 second long.".into());
    }
    if let Some(ref fl) = input.focus_label {
        check_len("focus_label", fl, 120)?;
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, data_dir, path_str) = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s);
            let path_str: String = s
                .conn
                .query_row("SELECT path FROM charts WHERE id=?1", [input.chart_id], |r| r.get::<_, Option<String>>(0))
                .optional()
                .map_err(e)?
                .flatten()
                .ok_or("Original .qua file path for this chart was not found on disk.")?;
            (dir, s.data_dir.clone(), path_str)
        };
        let qua_path = PathBuf::from(&path_str);
        if !qua_path.is_file() {
            return Err(format!("Chart file not found at {}", qua_path.display()));
        }
        let lead = input.lead_in_ms.unwrap_or((input.start_ms - 1500).max(0));
        let loops = input.loops.unwrap_or(1).clamp(1, 3);
        let focus = input.focus_label.as_deref().unwrap_or("Practice");
        let built = crate::practice::build_practice_pack(&qua_path, &data_dir, input.start_ms, input.end_ms, lead, loops, focus)?;
        if let Some(ex_id) = input.exercise_id {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let _ = s.conn.execute(
                "INSERT INTO exercise_clips(exercise_id, chart_hash, pack_path, created_at) VALUES (?1,?2,?3,?4)",
                params![ex_id, built.drill_qua_md5, built.pack_path.to_string_lossy(), now_ms()],
            );
        }
        let mut launched = false;
        let mut note = built.audio_note;
        if input.launch.unwrap_or(true) {
            if let Some(qdir) = dir.as_deref() {
                let warm = crate::practice::launch_quaver(qdir, Some(&built.pack_path.to_string_lossy()))?;
                launched = true;
                if !warm {
                    note = format!("{note} Booting Quaver — once the menu loads, the clip will queue and import when you open Single Player.");
                } else {
                    note = format!("{note} Sent to Quaver — open Single Player (or stay in Song Select) to import, then search \"[Drill\".");
                }
            }
        }
        Ok(crate::practice::PracticePackResult {
            pack_path: built.pack_path.to_string_lossy().into(),
            title: built.title,
            difficulty_name: built.difficulty_name,
            note_count: built.note_count,
            audio_sliced: built.audio_sliced,
            audio_note: note,
            launched,
        })
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn list_quaver_clips(state: State<'_, AppState>) -> R<Vec<crate::practice::QuaverClipInfo>> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            quaver_dir(&s)
        };
        let Some(dir) = dir else { return Ok(Vec::new()) };
        Ok(crate::practice::list_quaver_clips(&dir))
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn cleanup_quaver_clips(state: State<'_, AppState>, title_prefix: Option<String>, sync_first: Option<bool>) -> R<Value> {
    if let Some(ref tp) = title_prefix {
        check_len("title_prefix", tp, 200)?;
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, data_dir) = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s).ok_or("Quaver install not found. Choose its folder in Games & devices.")?;
            (dir, s.data_dir.clone())
        };
        let mut synced_plays = 0usize;
        if sync_first.unwrap_or(true) {
            if let Ok(rep) = sync_quaver_unlocked(&wr, &dir, None) {
                synced_plays = rep.imported;
            }
        }
        let res = crate::practice::cleanup_quaver_clips(&dir, &data_dir, title_prefix.as_deref());
        Ok(json!({
            "synced_plays": synced_plays,
            "removed_folders": res.removed_folders,
            "removed_packs": res.removed_packs,
            "removed_db_rows": res.removed_db_rows,
            "skipped_in_use": res.skipped_in_use,
        }))
    })
    .await
    .map_err(e)?
}

