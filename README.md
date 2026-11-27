# RhythmSync

A local-first Windows desktop app for analysing, calibrating, and training rhythm-game play (Quaver 4K & 7K). It reads your replays and charts, rebuilds every judgement against Quaver's own record, helps dial in your offset, and suggests targeted practice — with no accounts, no telemetry, and no cloud uploads.

## Download & Install (Windows 10 / 11)

No coding tools or setup commands required:

1. Open the [**Latest Release**](https://github.com/VocalOpal/RhythmSync/releases/latest) page and download **`RhythmSync_x.y.z_x64-setup.exe`**.
2. **Double-click the `.exe` file** to install RhythmSync for your user account (no admin password needed).
   > **Windows SmartScreen note:** Because RhythmSync is free, open-source software without a paid Microsoft signing certificate, Windows may show *"Windows protected your PC"*. Click **More info** → **Run anyway** to continue.
3. **Launch RhythmSync** from your Start Menu or Desktop shortcut.

### 30-second first-time setup
1. **Automatic Quaver detection:** RhythmSync automatically finds Quaver across your Steam libraries (including secondary drives). If you keep Quaver in a custom folder, click **Choose Quaver folder** on the Home screen.
2. **Click _Sync Quaver_ once:** Imports and verifies your existing replays. After that, RhythmSync watches your Quaver folder and syncs new plays automatically while you play.
3. **Follow the Home checklist:** Run a quick tap calibration test or open **Training** to see your personalised practice plan.

### Automatic updates
When a new version is published on GitHub Releases, RhythmSync shows a banner at the top of the window with a one-click **Update & restart** button (all updates are cryptographically signed and verified before installing). You can also check manually or turn off automatic update checks anytime under **Settings → General → App updates**.

### Privacy & uninstalling
- Your plays, charts, calibration runs, and backups stay strictly on your PC in `%APPDATA%\com.rhythmsync.app\`.
- No accounts, no analytics, and no replay uploads. Optional update checks read only the public release manifest from `VocalOpal/RhythmSync` on GitHub. (Launching Quaver checks local loopback `127.0.0.1:43596`, and clicking a curated technique guide explicitly opens an allowlisted YouTube URL in your browser.)
- To uninstall, remove **RhythmSync** normally from Windows **Settings → Apps → Installed apps**.

---

## Supported formats

| Game | Status | Details |
|---|---|---|
| Quaver | Supported | `.qr` replays (versions None, 0.0.1, 0.0.2, 0.0.3) and `.qua` charts; 4K and 7K (coach/UI); Standard judgement windows; rate mods, Mirror, No LN and No Mines. Charts are found by MD5 in the Songs folder; `quaver.db` is read read-only for map offsets/difficulty, and optionally updated (only when Quaver is closed, inside a scoped transaction after a verified SQLite online backup) when you sync RhythmSync-managed playlists. |
| osu! (mania/standard) | Planned | Not implemented. Will be enabled only once reconstruction is validated against osu!'s recorded results. |
| Etterna / StepMania / FNF | Planned | Not implemented. |

Quaver mods that change note layout or judging are imported but marked **Unsupported** and excluded from coaching: Randomize (with an active seed; seed `-1` is a no-op in Quaver), Inverse, Full LN, Strict, Chill, Co-op and No Miss.

## What it does

- **Library**: every play, including fails, with validation status, grade, robust spread and median error.
- **Session analysis & Replay Studio**:
  - recorded vs rebuilt judgements, timing summary (Politis–Romano stationary block bootstrap, MAD + Rousseeuw–Croux $S_n$, Vorberg–Wing lag-1 autocorrelation, Newey–West HAC drift);
  - interactive note timeline, mistake stepper, keyboard section markers (`[ Start` / `End ]`), expected-vs-actual receptor highway, and section statistics;
  - per-lane, per-hand, per-pattern, density-band, LN release, co-hold, and 10-second section breakdowns;
  - exploratory lane & pattern insights require $n \ge 30$, 95% CI excluding zero, minimum practical effect size, and Benjamini–Hochberg FDR control ($q = 0.05$).
- **Training & Adaptive Coach**:
  - personal 8-skillset model, prequential walk-forward forecast audit, immutable prospective `plan_predictions`, and dynamic Quaver playlist generation (offline WAL-backed SQLite sync or live `.qpl` export);
  - controlled diagnostic experiments (Mirror hand crossover, speed-rushing vs offset, rate isolation, matched recovery probe) using the 4-tier evidence hierarchy (`Verified measurement`, `Supported observation`, `Testable hypothesis`, `Insufficient evidence`);
  - recurring weakness drills with `.qp` practice clip generation, rest timer, adaptive Challenge-Point rate guidance, and baseline/practice/retest/retention/transfer tracking.
- **Progress**:
  - "Then vs now" comparisons with difficulty context, same-chart/rate histories, sitting-by-sitting charts, skill frontiers, and read-only model validation proof;
  - no invented composite skill score or global player percentiles.
- **Calibration Lab & Devices**:
  - leave-one-chart-out global offset suggestions, audio/moving-visual/AV tap tests (blind default), LFM chirp acoustic loopback, run repeatability, hardware profiles, and explicit timestamp-backed `quaver.cfg` updates.
- **Backups**: one-click SQLite `VACUUM INTO` snapshots; restore stages via SQLite online backup, validates `integrity_check` and `foreign_key_check`, checks path containment and schema version, and saves a pre-restore safety copy.

## Validation & test suite

On the developer's Quaver install (26 Nov 2026): **68 replays, 61 verified, 7 approximate, 0 mismatches, 0 errors**.

- **Verified**: reconstructed judgement counts, max combo, score, and accuracy (within 0.02 pp) match Quaver's recorded values.
- **Approximate**: at most 2 judgements (or 0.5% of total judgements) differ, or judgement counts match while combo, score, or accuracy diverge slightly. Replay frames are stored in whole milliseconds, so presses on rate-scaled window boundaries can flip. These plays remain eligible with an approximate badge.
- **Mismatch**: excluded from all coaching, training and progress.
- Failed or quit plays are reconstructed up to the point the game stopped judging.

Automated test suite:
- **119 `rhythm-core` unit tests** covering pure-Rust YAML `.qua` parsing & resource limits (LZMA/YAML/notes/frames), mods, reconstruction edge cases, clip rebasing, statistics & permutation guards, patterns, session analysis & authoritative key-count hand grouping, calibration, skill modelling, partial-fail & overlap-weighted section diagnostics, CUSUM, controlled experiments (including completed recovery-probe evaluation), rolling clean NPS, planner, training, profile, and growth.
- **9 `rhythm-core` integration tests**: 7 synthetic golden replay fixture tests + 2 predictive validation / playlist regression tests.
- **33 `rhythmsync_lib` app tests**: SQLite v8 migrations & future-schema guard, import dedupe/recompute & DB generation race guard, WAV/MP3/Ogg-Vorbis slicing & zip-slip protection, clip cleanup isolation, WAL-safe `quaver.db` online backup & native playlist sync, Quaver config/FPS/settings queue, live prediction immutability, batched exercise evaluation, player-name collection, and backup restore validation.
- **Frontend/DSP/UI tests** (`npm test`): LFM chirp loopback DSP, formatting/rate guidance, coaching synthesis, hand miss-rate/7K comparison, drift honesty, Library filter persistence & pagination, updater helper guards, and SSR smoke checks.

---

## Building from source (Developers)

Built with Tauri 2: a pure Rust core (`crates/core`) handles parsing, reconstruction, statistics, skill modelling, diagnostics, experiments, and planning, with a React/TypeScript UI (`src/`). Zero UI or chart framework dependencies.

Prerequisites: Rust (stable), Node `22.18+` (for Vite 8 and unflagged TypeScript `npm test`; Node `20.19+` / `22.12+` works for building), and WebView2 (preinstalled on Windows 11).

```sh
npm install
npm run app          # development build with hot reload (tauri dev)
npm run tauri build  # release installer (NSIS) in target/release/bundle/nsis/
```

Tests and checks:

```sh
cargo test --locked --workspace        # core unit + integration/fixture tests, app DB/import/playlist tests
npx tsc --noEmit                       # UI type-check
npm test                               # frontend DSP, formatting, coaching, updater & UI smoke tests
npm run build                          # UI production build
# Validate the parser against a real Quaver install (read only):
cargo run -p rhythm-core --example validate_quaver -- "<path to Quaver>"
```

### Publishing a new release (Maintainers)

One-time GitHub repository setup: add your Tauri signing private key under **Settings → Secrets and variables → Actions** as `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if your key has a password).

To ship a new version that existing installs will auto-update to:
1. Bump `"version"` in `package.json`, `src-tauri/tauri.conf.json`, and `src-tauri/Cargo.toml`.
2. Commit and push a matching tag:
   ```sh
   git tag v0.2.0
   git push origin master --tags
   ```
3. GitHub Actions (`.github/workflows/release.yml`) runs all tests, builds the signed Windows NSIS installer, generates `latest.json`, and publishes the GitHub Release automatically.

## Known limitations

- Only Quaver is implemented (Windows-focused discovery, launcher, and system inspection).
- Quaver health and fail timing are not simulated; early endings are inferred from recorded judgement counts and cannot definitively distinguish health failure from voluntary quits.
- Tap tests include human anticipation (NMA) and software input timing; acoustic loopback measures browser output + air + microphone round trip. Display latency cannot be isolated in software alone.
- Quaver replays do not embed audio offset; plays are tagged from settings snapshots captured at sync time.
- SQLite backups (`backup_now`) snapshot `rhythmsync.db` only and do not bundle `originals/` (required to recompute derived data on a brand-new machine).

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the authoritative system map, schema v8 reference, and method notes, [docs/AUDIT_2026_11.md](docs/AUDIT_2026_11.md) for the comprehensive multi-agent audit and roadmap, [CONTRIBUTING.md](CONTRIBUTING.md) for contribution guidelines, and [LICENSE](LICENSE) / [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for licensing (MPL-2.0).
