use super::*;

// ---------------------------------------------------------------------------
// Settings & backups
// ---------------------------------------------------------------------------

const SETTING_KEYS: &[&str] = &["display_name", "hero_image", "progress_dimension", "reduce_motion", "show_petals", "auto_sync_quaver", "auto_clean_clips", "auto_sync_playlists", "auto_check_updates", "active_game"];

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> R<HashMap<String, String>> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        Ok(SETTING_KEYS.iter().filter_map(|k| db::get_setting(&s.conn, k).map(|v| (k.to_string(), v))).collect())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn set_setting(state: State<'_, AppState>, key: String, value: String) -> R<()> {
    if !SETTING_KEYS.contains(&key.as_str()) {
        return Err("Unknown setting".into());
    }
    let max = if key == "hero_image" { 12_000_000 } else { 200 };
    check_len(&key, &value, max)?;
    if key == "hero_image" && !value.is_empty() && !value.starts_with("data:image/") {
        return Err("Banner must be an image.".into());
    }
    if key == "active_game" && !value.is_empty() && !GAMES.contains(&value.as_str()) {
        return Err("Unknown game".into());
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        if value.is_empty() {
            s.conn.execute("DELETE FROM settings WHERE key=?1", [&key]).map_err(e)?;
            return Ok(());
        }
        db::set_setting(&s.conn, &key, &value).map_err(e)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn backup_now(state: State<'_, AppState>) -> R<String> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        let dir = s.data_dir.join("backups");
        std::fs::create_dir_all(&dir).map_err(e)?;
        let path = dir.join(format!("rhythmsync-{}.db", now_ms()));
        s.conn.execute("VACUUM INTO ?1", [path.to_string_lossy()]).map_err(e)?;
        Ok(path.to_string_lossy().into())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn list_backups(state: State<'_, AppState>) -> R<Vec<Value>> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let data_dir = rd.lock().unwrap_or_else(|p| p.into_inner()).data_dir.clone();
        let mut v: Vec<Value> = std::fs::read_dir(data_dir.join("backups"))
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x == "db"))
                    .map(|e| json!({"path": e.path(), "size": e.metadata().map(|m| m.len()).unwrap_or(0), "name": e.file_name().to_string_lossy()}))
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by(|a, b| b["name"].as_str().cmp(&a["name"].as_str()));
        Ok(v)
    })
    .await
    .map_err(e)?
}

/// Safely restore a validated backup into `s.data_dir/rhythmsync.db`, guaranteeing that
/// `s.conn` is never left pointing at an empty in-memory placeholder even if copy/open fails.
pub fn restore_backup_into(s: &mut Store, path: &Path) -> R<()> {
    let backups_dir = s.data_dir.join("backups").canonicalize().map_err(|_| "No backups folder exists yet.".to_string())?;
    let src = path.canonicalize().map_err(|_| "Backup file not found.".to_string())?;
    if !src.starts_with(&backups_dir) || src.extension().and_then(|x| x.to_str()) != Some("db") {
        return Err("Backup must be a .db file inside RhythmSync's backups folder.".into());
    }
    // Stage a self-contained SQLite snapshot via the online backup API (bounded deadline),
    // verify schema version, migrate the staged copy, and verify integrity, foreign keys, and
    // core tables BEFORE closing or touching the live database.
    let ts = now_ms();
    let live = s.data_dir.join("rhythmsync.db");
    let staged = s.data_dir.join(format!("rhythmsync-restore-{ts}.tmp"));
    let stage_res: R<()> = (|| {
        let src_conn = rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(e)?;
        let mut dst_conn = rusqlite::Connection::open(&staged).map_err(e)?;
        {
            let bk = rusqlite::backup::Backup::new(&src_conn, &mut dst_conn).map_err(e)?;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                match bk.step(128) {
                    Ok(rusqlite::backup::StepResult::Done) => break,
                    Ok(rusqlite::backup::StepResult::More) => {}
                    Ok(_) => {
                        if std::time::Instant::now() >= deadline {
                            return Err("Timed out waiting for backup file lock.".into());
                        }
                        std::thread::sleep(std::time::Duration::from_millis(15));
                    }
                    Err(err) => return Err(e(err)),
                }
            }
        }
        let backup_ver = db::schema_version(&dst_conn);
        let current_ver = db::schema_version(&s.conn);
        if backup_ver > current_ver {
            return Err(format!("Backup schema v{backup_ver} is newer than this version of RhythmSync (v{current_ver})."));
        }
        // Run migrations on the staged copy first so any migration failure aborts before touching live DB.
        db::migrate(&dst_conn).map_err(|err| format!("Backup could not be migrated cleanly: {err}"))?;
        let ok: String = dst_conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).map_err(e)?;
        let fk_violation = dst_conn
            .prepare("PRAGMA foreign_key_check")
            .and_then(|mut st| st.query_row([], |_| Ok(())).optional())
            .map_err(e)?;
        if ok != "ok" {
            return Err("That file is not a valid RhythmSync backup.".into());
        }
        for tbl in ["plays", "charts", "source_files", "play_derived", "settings", "device_profiles"] {
            let exists: i64 = dst_conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [tbl],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if exists == 0 {
                return Err(format!("Backup is missing required RhythmSync table `{tbl}`."));
            }
        }
        if fk_violation.is_some() {
            return Err("Backup failed foreign-key consistency check.".into());
        }
        Ok(())
    })();
    if let Err(err) = stage_res {
        let _ = std::fs::remove_file(&staged);
        return Err(err);
    }

    // Save a pre-restore safety snapshot before touching the live database.
    let safety = s.data_dir.join("backups").join(format!("pre-restore-{ts}.db"));
    std::fs::create_dir_all(s.data_dir.join("backups")).map_err(e)?;
    if let Err(err) = s.conn.execute("VACUUM INTO ?1", [safety.to_string_lossy()]) {
        let _ = std::fs::remove_file(&staged);
        return Err(e(err));
    }

    // Release live connection, preserve original via rename while installing staged DB, and recover cleanly.
    let placeholder = rusqlite::Connection::open_in_memory().map_err(e)?;
    // Invalidate jobs before the live swap, including attempts that need recovery.
    s.generation += 1;
    let old = std::mem::replace(&mut s.conn, placeholder);
    drop(old);
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", live.display()));
    }
    let prev_live = s.data_dir.join(format!("rhythmsync-prev-{ts}.tmp"));
    let moved_prev = live.exists() && std::fs::rename(&live, &prev_live).is_ok();

    let swap_res: R<()> = (|| {
        std::fs::rename(&staged, &live)
            .or_else(|_| std::fs::copy(&staged, &live).map(|_| ()))
            .map_err(e)?;
        let _ = std::fs::remove_file(&staged);
        let reopened = db::open(&live).map_err(e)?;
        s.conn = reopened;
        if moved_prev {
            let _ = std::fs::remove_file(&prev_live);
        }
        Ok(())
    })();

    if let Err(err) = swap_res {
        let _ = std::fs::remove_file(&staged);
        for ext in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", live.display()));
        }
        let _ = std::fs::remove_file(&live);
        let restored_orig = (moved_prev && std::fs::rename(&prev_live, &live).is_ok())
            || std::fs::copy(&safety, &live).is_ok();
        let recovered = restored_orig
            && match db::open(&live) {
                Ok(re) => {
                    s.conn = re;
                    true
                }
                Err(_) => false,
            };
        return Err(if recovered {
            format!("Restore failed (previous database preserved): {err}")
        } else {
            format!("Restore failed and automatic recovery could not reopen the live database (safety snapshot saved at {}): {err}", safety.display())
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn restore_backup(app: tauri::AppHandle, state: State<'_, AppState>, path: String) -> R<()> {
    check_len("path", &path, 2048)?;
    let wr = state.writer.clone();
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut sw = wr.lock().unwrap_or_else(|p| p.into_inner());
        let mut sr = rd.lock().unwrap_or_else(|p| p.into_inner());
        // Release the read-only handle before swapping the DB file on Windows, then reopen it cleanly.
        let placeholder = rusqlite::Connection::open_in_memory().map_err(e)?;
        let old_r = std::mem::replace(&mut sr.conn, placeholder);
        drop(old_r);
        let res = restore_backup_into(&mut sw, Path::new(&path));
        let live = sw.data_dir.join("rhythmsync.db");
        let reopen_r = db::open_readonly(&live);
        match reopen_r {
            Ok(reopened_r) => sr.conn = reopened_r,
            Err(rerr) => {
                res?;
                return Err(format!("Database restored, but reopening the read-only handle failed: {rerr}"));
            }
        }
        res?;
        allow_backgrounds(&app, &sw);
        Ok(())
    })
    .await
    .map_err(e)?
}

