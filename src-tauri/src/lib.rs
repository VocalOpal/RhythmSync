mod catalog;
mod commands;
mod db;
mod import;
mod osu_import;
mod practice;
mod quaver_playlists;
mod system;
mod watcher;

use commands::*;
use std::sync::{Arc, Mutex};
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let db_path = data_dir.join("rhythmsync.db");
            let conn = db::open(&db_path)?;
            let rconn = db::open_readonly(&db_path)?;
            let writer = Arc::new(Mutex::new(import::Store::new(conn, data_dir.clone())));
            let reader = Arc::new(Mutex::new(import::Store::new(rconn, data_dir)));
            app.manage(AppState { writer: writer.clone(), reader: reader.clone() });
            commands::bootstrap_background_services(app.handle().clone(), writer, reader);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            inspect_system,
            set_quaver_dir,
            scan_quaver,
            osu_info,
            set_osu_dir,
            scan_osu,
            poll_osu_changes,
            poll_quaver_changes,
            import_files,
            recompute_all,
            list_plays,
            get_session,
            update_play,
            get_profile,
            get_growth,
            get_weaknesses,
            create_exercise,
            list_exercises,
            log_attempt,
            update_exercise_rate,
            set_exercise_status,
            delete_exercise,
            list_devices,
            save_device,
            activate_device,
            delete_device,
            save_tap_run,
            save_loopback_run,
            list_calibration_runs,
            compare_runs,
            delete_calibration_run,
            offset_recommendation,
            apply_quaver_setting,
            list_pending_quaver_settings,
            open_external_url,
            launch_in_quaver,
            create_practice_clip,
            list_quaver_clips,
            cleanup_quaver_clips,
            sync_chart_catalog,
            get_training_coach,
            predict_chart_preview,
            set_chart_preference,
            set_playlist_slot_enabled,
            sync_quaver_playlists,
            list_quaver_playlists,
            remove_quaver_playlists,
            get_home,
            get_settings,
            set_setting,
            backup_now,
            list_backups,
            restore_backup,
        ])
        .run(tauri::generate_context!())
        .expect("error while running RhythmSync");
}
