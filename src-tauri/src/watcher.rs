//! Native OS filesystem watcher (`notify`) for Quaver's replay folders (`Data/r`, `Replays`)
//! and installed song library (`Songs`).
//!
//! - Emits `"quaver-replay-detected"` (debounced ~450 ms) when new `.qr` replays land.
//! - Emits `"quaver-songs-changed"` (debounced ~1.5 s) when new `.qua` charts are installed
//!   so RhythmSync incrementally indexes newly downloaded songs into its recommendation catalog.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::Emitter;

static ACTIVE_WATCHER: OnceLock<Mutex<Option<(PathBuf, RecommendedWatcher)>>> = OnceLock::new();

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn trigger_debounced(app: &tauri::AppHandle, pending: &Arc<AtomicU64>, event_name: &'static str, delay_ms: u64) {
    let stamp = now_ms();
    let prev = pending.swap(stamp, Ordering::SeqCst);
    if prev == 0 {
        let app_emit = app.clone();
        let pending_wait = pending.clone();
        std::thread::spawn(move || {
            let settle = delay_ms.saturating_sub(50).max(150);
            loop {
                std::thread::sleep(Duration::from_millis(delay_ms.min(500)));
                let latest = pending_wait.load(Ordering::SeqCst);
                if now_ms().saturating_sub(latest) >= settle {
                    pending_wait.store(0, Ordering::SeqCst);
                    let _ = app_emit.emit(event_name, ());
                    return;
                }
            }
        });
    }
}

/// Start (or re-target) the native OS watcher on `<quaver_dir>/Data/r`, `Replays`, and `Songs`.
pub fn watch_quaver_dir(app: &tauri::AppHandle, quaver_dir: &Path) {
    let slot = ACTIVE_WATCHER.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|p| p.into_inner());
    if guard.as_ref().is_some_and(|(p, _)| p == quaver_dir) {
        return;
    }

    let app_handle = app.clone();
    let pending_qr = Arc::new(AtomicU64::new(0));
    let pending_qua = Arc::new(AtomicU64::new(0));
    let pending_qr_cb = pending_qr.clone();
    let pending_qua_cb = pending_qua.clone();

    let Ok(mut watcher) = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
        let Ok(ev) = res else { return };
        match ev.kind {
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any => {}
            _ => return,
        }
        let has_qr = ev
            .paths
            .iter()
            .any(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("qr")));
        let has_qua = ev
            .paths
            .iter()
            .any(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("qua")));
        if has_qr {
            trigger_debounced(&app_handle, &pending_qr_cb, "quaver-replay-detected", 450);
        }
        if has_qua {
            trigger_debounced(&app_handle, &pending_qua_cb, "quaver-songs-changed", 1500);
        }
    }) else {
        return;
    };

    let mut watched_any = false;
    for sub in [quaver_dir.join("Data").join("r"), quaver_dir.join("Replays")] {
        if sub.is_dir() && watcher.watch(&sub, RecursiveMode::NonRecursive).is_ok() {
            watched_any = true;
        }
    }
    let songs_dir = quaver_dir.join("Songs");
    if songs_dir.is_dir() && watcher.watch(&songs_dir, RecursiveMode::Recursive).is_ok() {
        watched_any = true;
    }
    if watched_any {
        *guard = Some((quaver_dir.to_path_buf(), watcher));
    }
}
