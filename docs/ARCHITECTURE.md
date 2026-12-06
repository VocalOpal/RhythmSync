# RhythmSync Architecture & Engineering Reference

This document is the authoritative source of truth for RhythmSync's architecture, subsystem ownership, data schemas, analytical contracts, integration boundaries, and extension points for both human contributors and AI agents.

> **Before adding a new calculation, chart metric, coaching heuristic, or IPC command:** check the Subsystem Ownership Map below so you extend the existing owner rather than creating a competing implementation.

---

## 1. System Overview & Crate Boundaries

RhythmSync is a local-first Tauri 2 desktop application split into three strict layers:

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ src/ (React 19 + TypeScript 5.9 + Vite 8; zero UI/chart libraries)      │
│   App.tsx, pages/*, components/*, charts/*, lib/{api,coach,dsp,...}     │
└──────────────────────────────▲──────────────────────────────────────────┘
                               │ Tauri IPC (50 typed commands + 6 events)
┌──────────────────────────────▼──────────────────────────────────────────┐
│ src-tauri/ (Desktop Shell, SQLite WAL Storage, OS & Quaver Integration) │
│   db.rs (v8), import.rs, catalog.rs, practice.rs, quaver_playlists.rs,  │
│   system.rs, watcher.rs, commands/{mod,plays,training,calibration,      │
│   quaver,coach,settings}.rs                                             │
└──────────────────────────────▲──────────────────────────────────────────┘
                               │ Pure deterministic library calls
┌──────────────────────────────▼──────────────────────────────────────────┐
│ crates/core (rhythm-core — Pure Rust, deterministic, no I/O)            │
│   model.rs, error.rs, stats.rs, patterns.rs, chart_profile.rs,          │
│   analysis.rs, calibration.rs, training.rs, profile.rs, growth.rs,      │
│   skill_model.rs, diagnostics.rs, experiments.rs, planner.rs, quaver/*  │
└─────────────────────────────────────────────────────────────────────────┘
```

Cargo dependency flow is strictly one-way: `src-tauri` → `crates/core`. No circular crate dependencies exist.

---

## 2. Subsystem Ownership Map

| Subsystem | Authoritative Owner | Current Status | Primary Responsibility & Notes |
|---|---|---|---|
| **Canonical event & evidence model** | `crates/core/src/model.rs` | Implemented | `Chart`, `ChartNote`, `InputEvent`, `JudgedEvent`, `Judgement`, `Validation`, `EvidenceLevel`, `PARSER_VERSION` (`quaver-parser/1`), `ANALYSIS_VERSION` (`analysis/6`). |
| **Quaver parser, mods & simulator** | `crates/core/src/quaver/{qr,qua,mods,sim,clip,mod}.rs` | Implemented (4K/7K Standard) | `.qr` (vNone–0.0.3, LZMA capped at 64 MiB), `.qua` YAML + MD5, mod transforms (Mirror, NoLN, NoMines, rates), `VirtualReplayPlayer` port, practice clip `.qua` rebasing. |
| **Core statistics** | `crates/core/src/stats.rs` | Implemented | Median, MAD (`1.4826×`), Rousseeuw–Croux $S_n$, SplitMix64 deterministic stationary block bootstrap (Politis & Romano 1994), Newey–West HAC regression, Theil–Sen, lag-1 autocorrelation, Phipson–Smyth permutation tests, Benjamini–Hochberg FDR. |
| **Deterministic pattern tagging** | `crates/core/src/patterns.rs` | Implemented | Bitflag note tags (jacks, minijacks, longjacks, anchors, chordjacks, streams, jumpstreams, handstreams, trills, rolls, gallops, flams, LN overlaps) + standard split `hand_of(lane, key_count)`. |
| **Chart profiling** | `crates/core/src/chart_profile.rs` | Implemented | Installed chart skill exposure, 8-axis skillset profile, peak/sustained density, Skiba-inspired deficit proxy, 10 s song-time sections, per-skill accuracy extraction. |
| **Per-play session analysis** | `crates/core/src/analysis.rs` | Implemented | Per-lane, per-hand (authoritative `key_count`), per-pattern, density-band, thirds, 10 s sections, LN release separation, co-hold detection, centered counterfactual accuracy, Map DNA, BH-FDR evidence-gated insights. |
| **Calibration & offset inference** | `crates/core/src/calibration.rs`, `src/lib/dsp.ts`, `public/onset-worklet.js` | Implemented | Tap-test analysis, LFM chirp FFT matched-filter loopback DSP, run comparison, leave-one-chart-out global offset recommendation, visual/audio cue profile. |
| **Skill model & prequential audit** | `crates/core/src/skill_model.rs` | Implemented (4K/7K) | Online chronological latent frontiers (8 skillsets), logistic clear-probability head, raw & centered accuracy ensemble, MAD/miss/bias specialists, adaptive 80% forecast ranges, Winkler/CRPS/Brier walk-forward audit. |
| **Discrepancy & progression intelligence** | `crates/core/src/diagnostics.rs` | Implemented | Post-play forecast discrepancy diagnosis, CUSUM unfamiliar-clear sitting drift, transfer vs memorisation, per-skill trajectories, fatigue vs skill contrast, difficulty dosing. |
| **Controlled experiments** | `crates/core/src/experiments.rs` | Experimental / Observational | Mirror hand crossover (setting- and mod-controlled, contrast-aligned e/p evidence, confound-gated overrides), speed-rushing vs offset, rate-pattern isolation, matched unfamiliar recovery probe (currently `Proposed`-only). |
| **Adaptive playlist planner** | `crates/core/src/planner.rs` | Implemented | Candidate scoring across 10 core playlist slots plus optional `rate_push` and `experiments`, with unified interpolated difficulty lookup (`gd_at`). |
| **Legacy weakness & drill engine** | `crates/core/src/training.rs` | Implemented | Recurring weakness detection across recent validated plays, exercise templates, trouble-section finder, 3-tier replay rep grader, Challenge-Point rate stepping, baseline/practice/retest/retention/transfer phase evaluator. |
| **Long-term growth & profile** | `crates/core/src/growth.rs`, `profile.rs` | Implemented | Then-vs-now windows, same-chart/rate comparisons, sitting grouping (90-min gap), milestones, sitting fatigue nudge, Theil–Sen dimension trends. |
| **SQLite storage & migrations** | `src-tauri/src/db.rs` | Implemented (Schema v8) | Append-only transactional migrations, WAL mode, separate `writer` and `open_readonly` handles, future-schema rejection guard. |
| **Replay import & recomputation** | `src-tauri/src/import.rs` | Implemented | SHA-256 original archiving (`originals/`), dedupe, chart matching (`chart_index`), transactional `save_derived` savepoints, parallel batched `recompute_unlocked`. |
| **Installed chart catalog** | `src-tauri/src/catalog.rs` | Implemented | Read-only `quaver.db` map discovery (with canonical `Songs/` containment + `.qua` check) + loose `.qua` fallback, parallel chart profiling cached in `chart_catalog`. |
| **Practice clips & Quaver launch** | `src-tauri/src/practice.rs` | Implemented | `.qp` pack builder with WAV/MP3/Ogg-Vorbis audio slicing, zip-slip protection, Quaver IPC/process detection, drill cleanup. |
| **Native Quaver playlists** | `src-tauri/src/quaver_playlists.rs` | Implemented | SQLite online-backup (`rusqlite::backup::Backup`) + `PRAGMA quick_check` before offline `quaver.db` `Playlist`/`PlaylistMap` writes; live `.qpl` metadata export when Quaver is running. |
| **OS inspection & `quaver.cfg`** | `src-tauri/src/system.rs`, `watcher.rs` | Implemented (Windows-first) | Steam discovery, `quaver.cfg` backup + atomic-attempt writer, Windows latency-stack inspection, debounced replay/songs filesystem watcher. |
| **Tauri IPC command modules** | `src-tauri/src/commands/{mod,plays,training,calibration,quaver,coach,settings}.rs` | Implemented (50 commands) | Input length checks, settings whitelist, `read_only` coach snapshot support for passive views (skipping both catalog writes and prediction logging), WAL-safe restore staging with schema migration, `integrity_check`, and `foreign_key_check`. |
| **Frontend shell & presentation** | `src/App.tsx`, `src/pages/*`, `src/charts/*`, `src/components/*`, `src/lib/*` | Implemented | 8 workspaces, Replay Studio canvas + playfield, local interactive range stats (`coach.ts`), Web Audio calibration stage, command palette. |

---

## 3. Data Flow & Provenance

1. **Import (`import.rs`)**: Raw `.qr`/`.qua` bytes are SHA-256 hashed and stored verbatim under `<app_data>/originals/<sha256>.<ext>`. `plays.recorded_json` records the parsed game result projection; raw originals are never rewritten.
2. **Chart match (`import.rs`, `catalog.rs`)**: Charts match by MD5 via `chart_index` (and `chart_catalog` for unplayed songs). Missing charts leave plays in `chart_missing` until the chart arrives.
3. **Reconstruction (`quaver::reconstruct`)**: Inputs replay through `sim.rs`. Every `JudgedEvent` carries:
   - `target_ms`, `input_ms`: game song-time integer ms.
   - `game_hit_difference`: Quaver's `target - input` (song-time ms, positive = early).
   - `hit_error_ms`: RhythmSync's canonical `(input - target) / rate` (real wall-clock ms, negative = early).
4. **Validation (`quaver/sim.rs`)**: Compares reconstructed counts, max combo, accuracy (0.02 pp tolerance), and score against recorded values → `verified`, `approximate` (≤ 2 judgements or ≤ 0.5% count diff), `mismatch`, or `unsupported`.
5. **Analysis (`analysis.rs`)**: Attaches pattern bitflags and local density, then produces versioned `SessionAnalysis` stored in `play_derived` (`ANALYSIS_VERSION = "analysis/6"`). `save_derived` commits `play_derived` and `plays.status` atomically inside a SQLite `SAVEPOINT`.
6. **Modelling & Coaching (`commands/coach.rs`, `skill_model.rs`, `planner.rs`, `diagnostics.rs`, `experiments.rs`)**: Consumes only `verified` and `approximate` non-practice plays. Chronological prequential audit predicts each play strictly before updating model state. Prospective `plan_predictions` rows are guarded by SQLite `BEFORE UPDATE` immutability triggers; passive `Progress` views pass `read_only: true` and do not log predictions.

---

## 4. SQLite Schema (v8)

Migrations in `src-tauri/src/db.rs` are append-only transactional batches tracked by `PRAGMA user_version`. Opening a database whose `user_version` exceeds the binary's `MIGRATIONS.len()` fails fast with a clear upgrade message rather than silently skipping migrations.

| Table | Purpose | Key Indexes / Constraints |
|---|---|---|
| `source_files` | Content-addressed original file inventory (`originals/`). | `UNIQUE(sha256)`, `source_files_kind_path_size(kind, original_path, size)` (v8) |
| `charts` | Parsed played/referenced charts, game offsets, `is_practice` flag. | `UNIQUE(game, hash)`, `charts_hash(hash)`, `charts_is_practice(is_practice)` |
| `plays` | One row per replay: `recorded_json`, `status`, gameplay context (`scroll_speed`, `skin`, `fps_limit`, `frame_quant_ms`, offsets), device link, tags. | `UNIQUE(source_file_id)`, `plays_played_at`, `plays_chart`, `plays_replay`, `plays_status` |
| `play_derived` | Recomputable versioned derived results (`analysis_version`, `events_json`, `analysis_json`, `validation_json`). | `PK(play_id)` `ON DELETE CASCADE` |
| `device_profiles` | User hardware/setup descriptions; `activated_at` marks active profile. | `PK(id)` |
| `calibration_runs` | Tap and acoustic loopback runs with verbatim `raw_json` and `result_json`. | `PK(id)`, FK `device_profile_id` |
| `game_settings_snapshots` | `quaver.cfg` offset & gameplay snapshots captured at sync. | `PK(id)` |
| `exercises`, `exercise_attempts`, `exercise_clips` | Active/completed drills, manual/auto reps, linked practice clip hashes/packs. | `exercise_attempts_ex(exercise_id, logged_at)` (v8), `exercise_clips_ex`, `exercise_clips_hash` |
| `chart_catalog` | Installed chart index (played + unplayed) with cached `ChartProfile` & per-rate difficulties. | `PK(md5)`, `chart_catalog_key(key_count)`, `chart_catalog_md5_lower(LOWER(md5))` (v8) |
| `chart_preferences` | User `-1 / 0 / 1` chart feedback for playlist filtering. | `PK(md5)` |
| `managed_quaver_playlists` | RhythmSync-owned Quaver playlist slot state & synced MD5 lists. | `PK(slot_key)` |
| `plan_predictions` | Immutable prospective 5-metric forecasts, actual resolutions, Winkler/Brier scores, discrepancy JSON. | `plan_predictions_open`, `plan_predictions_play`, `BEFORE UPDATE` immutability triggers |
| `settings`, `chart_index` | Whitelisted UI/app settings; filesystem path → MD5 mtime/size cache. | `PK(key)`, `PK(path)`, `chart_index_hash(hash)` |

---

## 5. Evidence Hierarchy & Statistical Rules

Every analytical claim across Rust core, Tauri, and React follows four canonical levels (`model::EvidenceLevel`):

1. **Verified measurement (`verified_measurement`)** — Direct counts or timing summaries from validated replays, always accompanied by reconstruction status and denominator.
2. **Supported observation (`supported_observation`)** — Reproducible patterns passing sample-size, practical-effect, interval, and multiplicity/control gates (e.g. BH-FDR $q = 0.05$ for exploratory replay insights, balanced Mirror pairs).
3. **Testable hypothesis (`testable_hypothesis`)** — Plausible explanations requiring prospective verification (fatigue, memorisation, calibration drift, confounded observational comparisons, unverified coaching heuristics).
4. **Insufficient evidence (`insufficient_evidence`)** — Explicitly reported whenever sample size, design variation, or external reference data is absent.

**Non-negotiable invariants:**
- Never invent global player rankings, population percentiles, or comparative skill claims without representative external data.
- Never claim to isolate physical audio, display, or keyboard hardware latency from replay timestamps or software tap tests alone.
- Distinguish **MAE** (average forecast error) from **prediction intervals** (adaptive forecast ranges targeting 80% historical coverage; clamped $\alpha_t$ does not inherit an asymptotic ACI coverage proof).

---

## 6. Quaver Integration Safety & Unreconstructible Limits

### External Interactions
- **Local network**: Zero telemetry or cloud services. Launches check loopback `127.0.0.1:43596` (Quaver's local IPC port). Clicking curated technique guides opens allowlisted YouTube URLs in the user's OS browser only on explicit click.
- **`quaver.cfg`**: Only modified on explicit user action (or queued until Quaver closes), after writing a timestamped backup.
- **`quaver.db` native playlists**: Only written when Quaver is closed, inside an `IMMEDIATE` transaction scoped to RhythmSync-managed playlists, **after** taking a WAL-safe SQLite online backup (`rusqlite::backup::Backup`) verified with `PRAGMA quick_check`. When Quaver is running, RhythmSync exports `.qpl` metadata packs or queues offline sync.
- **Practice clips (`.qp`)**: Written under RhythmSync's data directory and imported into Quaver only on explicit click; cleanup verifies RhythmSync drill markers.
- **IPC Security**: CSP restricts WebView origins to `self` and Tauri IPC; capabilities grant only window controls and file dialogs; asset protocol starts empty and allows chart backgrounds individually; `quaver.db` chart paths are canonically confined to `Songs/` with `.qua` extension verification.

### Known Unreconstructible / Unmeasurable Boundaries
- **Physical key timing**: `.qr` files store integer song-time key masks sampled by Quaver; sub-ms actuation, intra-frame press ordering, USB polling, and input-to-engine latency cannot be recovered from replays.
- **Exact fail/quit cause**: Quaver does not record health traces or pause timelines in `.qr`; `ended_early` is inferred from recorded judgement-count truncation and cannot separate health fail from voluntary quit with certainty.
- **Window-edge boundary flips**: Replay frames are whole milliseconds; fractional rate-scaled windows can cause single-event bucket flips (flagged as `Approximate`).
- **Historical settings**: Replay clocks already bake in global, local, and online offsets; raw replays cannot decompose offset vs visual offset vs skin vs display latency.
- **Calibration hardware isolation**: Tap tests include human anticipation (NMA); acoustic loopback measures browser output + air + microphone round trip, not isolated audio or display latency.

---

## 7. Multi-Game Extension Boundaries (Future Readiness)

`Game` enumerates `Quaver`, `OsuMania`, `OsuStandard`, and `Fnf`. **Quaver and osu!mania are implemented.** The osu!mania adapter lives in `crates/core/src/osu/` (`.osr` + `.osu` parsing, stable/lazer judgement rules) and `src-tauri/src/osu_import.rs` (folder discovery, lazer file-store sniffing, catalogue). Coaching queries filter on the active game (`active_game_sql!` in `commands/mod.rs`) so games never mix. osu! plays have no recorded offset, so offset advice treats the current osu! offset as 0 and reports a relative change. Before adding further games:

1. **Composite chart identity**: Carry `(game, chart_hash)` through `chart_catalog`, `chart_preferences`, `plan_predictions`, and exercise clip links (today only `charts` has `UNIQUE(game, hash)`).
2. **Adapter-owned game semantics**: Keep frame decoding, native clock conversion, judgement tiers/weights, release/mine rules, mod bitmasks, and offset sign conventions inside each game adapter (`crates/core/src/<game>/`). Expose canonical real-ms `hit_error_ms`, event roles, and validation provenance to core analytics.
3. **Explicit layout descriptors**: Model lane roles and hand assignments via an explicit layout policy rather than assuming `4K`/`7K` symmetrical splits everywhere.
4. **Capability-gated desktop integration**: Keep offline import + replay review as the base adapter tier; gate live launchers, playlist writers, and config writers behind optional adapter capabilities.

---

## 8. Offset Sign Conventions (Quaver Reference)

Matching Quaver's `HitObjectManagerKeys.cs` (`Time + GlobalAudioOffset * rate - LocalOffset - OnlineOffset`):
- **GlobalAudioOffset (real ms)**: `new = current - median(hit_error_ms)` (since `hit_error_ms = (input - target) / rate`).
- **LocalOffset (song-time ms, opposite sign)**: `new = current + median((hit_error_ms - global_base) * rate)`.
- **NaN serialization**: Non-finite floats in derived structs serialize as JSON `null` and deserialize back via `stats::f64_or_nan`.

See [docs/AUDIT_2026_11.md](AUDIT_2026_11.md) for the comprehensive multidisciplinary audit, verification evidence, and multi-wave roadmap.
