# RhythmSync

**Understand how you play, figure out where you're struggling, and actually learn how to improve.**

RhythmSync is a free, open-source desktop application I've been developing for rhythm-game players who want to better understand their own performance, currently supporting Quaver 4K and 7K.

I've always found it interesting how much information is hidden within rhythm-game replays. You might finish a song knowing you played badly, but understanding *why* you played badly is an entirely different problem.

Are you struggling with a particular pattern? Is one hand consistently weaker? Are you rushing notes when things get faster? Is your offset completely scuffed? Are you even improving?

That's essentially why RhythmSync exists.

It reads your actual replays and maps, reconstructs your performance, identifies recurring weaknesses, and builds personalised training plans that adapt as you improve. It can even create playlists within Quaver based on what you should be practising!

Everything runs locally on your computer.

- No accounts
- No subscriptions
- No telemetry
- No uploading your replays
- No unnecessarily complicated setup
- No pulling performance statistics out of thin air

Your data belongs to you, and I'd quite like to keep it that way :D

---

## Getting started

### Downloading RhythmSync

RhythmSync currently supports Windows 10 and 11.

You don't need to install Rust, open a terminal, summon a software engineer or sacrifice your firstborn to get it working.

1. Head over to the **Latest Release** page.
2. Download `RhythmSync_x.y.z_x64-setup.exe`.
3. Run the installer.
4. Open RhythmSync from your desktop or Start Menu.

Windows might complain that the installer is unsigned because RhythmSync doesn't currently have a paid Windows code-signing certificate.

If you've downloaded it from the official RhythmSync GitHub repository and trust the installer, you can select **More info → Run anyway**.

### Setting everything up

This should realistically take around 30 seconds.

RhythmSync will automatically look for Quaver across your Steam libraries, including those on secondary drives. If you've installed Quaver somewhere particularly questionable, you can manually select its folder from the Home screen.

Click **Sync Quaver** and let RhythmSync import and verify your existing plays.

That's pretty much it!

RhythmSync will automatically pick up new replays while you're playing, so you don't need to repeatedly import everything yourself.

I'd recommend doing a calibration test first, but you're also more than welcome to immediately investigate your questionable rhythm-game decisions in the Replay Studio.

### Updating RhythmSync

Whenever I publish a new version, RhythmSync will let you know directly within the application.

Click **Update & restart** and it'll handle everything for you. Updates are cryptographically signed and verified before installation.

You can also manually check for updates or disable automatic update checks entirely under **Settings → General → App updates**.

---

## What can RhythmSync actually do?

### Replay Library

Every play tells you something about how you're performing, including the absolutely disastrous ones.

RhythmSync keeps track of your plays, grades, timing consistency, median timing errors and replay verification status.

Failed and unfinished plays are included wherever they can be reliably reconstructed, because understanding why you failed a map can be considerably more useful than looking at another successful play.

### Replay Studio

This is where things get considerably more interesting.

RhythmSync reconstructs your replay against the actual chart and lets you investigate your performance in much greater detail.

You can explore:

- Individual notes and mistakes
- Early and late hits
- Left-hand and right-hand performance
- Individual lanes
- Different note patterns
- Note density and speed
- Long-note releases
- Overlapping holds
- Timing drift and consistency
- Specific sections of a song

There's an interactive note timeline, a mistake-by-mistake navigator, an expected-versus-actual receptor highway, and the ability to isolate sections of a chart using keyboard markers.

The idea is that you can investigate *where* everything went wrong and potentially understand *why*.

### Adaptive Training & Coaching

This is probably the part of RhythmSync I'm most excited about.

RhythmSync builds a personalised model across eight different skillsets, using your actual performance and the structure of the maps you're playing.

As you continue playing, it can identify recurring weaknesses, recommend exercises, generate practice playlists within Quaver and adapt its recommendations based on your results.

It also supports controlled experiments to investigate things like:

- Whether a particular hand is genuinely weaker
- Whether certain patterns are causing your mistakes
- Whether you're rushing notes at higher speeds
- Whether an apparent timing problem might be related to your offset
- Whether reducing a map's rate helps isolate a weakness
- Whether your performance recovers after resting

For example, RhythmSync can compare your performance on normal and mirrored versions of the same chart to investigate whether you're struggling with a particular hand or the layout of the pattern itself.

It can also generate practice clips from specific sections of songs, meaning you can repeatedly practise the bit you're struggling with without having to replay the entire bloody song.

Your training is tracked across baseline attempts, practice, retesting, retention and transfer to other maps.

The long-term goal is for RhythmSync to continuously learn alongside you, so your training remains relevant as your abilities change.

### Progress Tracking

Getting better at rhythm games can be surprisingly difficult to quantify, especially when you're constantly moving towards harder maps.

RhythmSync gives you:

- Then-versus-now comparisons
- Performance histories for the same chart and rate
- Session-by-session progress
- Difficulty-aware comparisons
- Individual skill frontiers
- Access to the evidence behind its own predictive model

There are no made-up global percentiles or arbitrary composite skill scores pretending to summarise your entire ability as a player.

### Calibration Lab

Ah yes, offsets. The collective enemy of rhythm-game players everywhere.

RhythmSync includes a dedicated calibration system designed to help you investigate timing discrepancies without blindly changing your offset every five minutes.

It supports audio, moving-visual and combined audiovisual tap tests, acoustic loopback measurements, hardware profiles, repeatability checks and replay-derived global offset suggestions.

Calibration tests are blind by default to reduce the influence of knowing your current results.

You can also explicitly apply recommended offset changes to your Quaver configuration, with timestamp-backed updates.

There are limitations to what software can measure, particularly when it comes to separating human anticipation, input latency, audio latency and display latency. RhythmSync tries to make those limitations clear rather than giving you a suspiciously precise answer it can't actually justify.

---

## How does RhythmSync know what it's telling me is true?

This is something I care quite a lot about.

I don't want RhythmSync to confidently tell someone they have a particular weakness because they happened to miss three notes in a song.

The application uses four levels of evidence:

| Evidence | Meaning |
|---|---|
| **Verified measurement** | Something that can be directly measured and validated |
| **Supported observation** | A recurring finding with sufficient supporting evidence |
| **Testable hypothesis** | A potential explanation that needs further investigation |
| **Insufficient evidence** | RhythmSync doesn't currently know enough to reach a conclusion |

Its coaching system uses an experimental learning loop:

**Observe → Hypothesise → Experiment → Validate → Adapt**

Predictions are recorded prospectively and evaluated against future plays using walk-forward validation. This allows the system's predictive performance to be investigated without retrospectively changing what it originally predicted.

If RhythmSync doesn't have enough information to reach a reliable conclusion, it should be perfectly comfortable telling you that.

### For the statistics enjoyers

RhythmSync's analytical systems currently include:

- Politis–Romano stationary block bootstrapping
- Median absolute deviation (MAD)
- Rousseeuw–Croux Sₙ robust dispersion estimation
- Vorberg–Wing lag-1 autocorrelation
- Newey–West HAC drift estimation
- CUSUM change detection
- Leave-one-chart-out calibration analysis
- Adaptive Challenge-Point rate guidance
- Prequential walk-forward predictive validation

Exploratory lane and pattern findings require at least 30 observations, a 95% confidence interval excluding zero, a minimum practical effect size and Benjamini–Hochberg false discovery rate control at q = 0.05.

Yes, there is quite a lot going on underneath the UI.

---

## Supported games

Quaver is the primary focus of RhythmSync, and osu!mania is now supported too.

| Game | Status |
|---|---|
| Quaver 4K | Supported |
| Quaver 7K | Supported |
| osu!mania 4K / 7K (lazer and stable) | Supported |
| osu!standard | Planned |
| Etterna | Planned |
| StepMania | Planned |
| Friday Night Funkin' | Planned |

Additional games will only be enabled once their replay reconstruction can be reliably validated against their own recorded results.

**osu!mania notes:** replays from osu!lazer (read from its file store and `exports/`) and osu!stable (`Data/r`, `Replays`) are imported on native mania beatmaps at any key count; coaching covers 4K and 7K. Stable and lazer judgement rules are reconstructed separately (including Score V2), with Mirror, Hard Rock, Easy and rate mods. Converted osu!standard beatmaps, Random and Autoplay are rejected. osu! replays don't record your offset, so offset advice for osu! is a relative change and RhythmSync never edits osu!'s settings. If you play both games, the title-bar switch picks which one the coach looks at.

### Quaver compatibility

Currently supported:

- `.qr` replay versions: None, 0.0.1, 0.0.2 and 0.0.3
- `.qua` chart files
- Standard judgement windows
- Rate modifications
- Mirror
- No LN
- No Mines

The following modifiers can be imported but are currently excluded from coaching due to unsupported changes in layout or judging:

- Randomize with an active seed (seed -1 is a no-op)
- Inverse
- Full LN
- Strict
- Chill
- Co-op
- No Miss

Charts are identified using their MD5 hashes. Quaver's database is read in read-only mode for map offsets and difficulty information.

RhythmSync can optionally synchronise its managed playlists directly into Quaver's database while Quaver is closed, using verified backups and scoped SQLite transactions with WAL-safe handling. Live playlist export is also supported through `.qpl` files.

---

## Replay verification

RhythmSync compares its reconstructed results against Quaver's original recorded results.

Here's how it performed against my own Quaver installation on 26 November 2026:

| Result | Replays |
|---|---:|
| Total replays tested | 68 |
| Verified | 61 |
| Approximate | 7 |
| Mismatches | 0 |
| Errors | 0 |

### What do these results mean?

**Verified:** Judgement counts, maximum combo, score and accuracy match Quaver's recorded results, with an accuracy tolerance of 0.02 percentage points.

**Approximate:** A maximum of two judgements or 0.5% of total judgements differ, or there are minor discrepancies in combo, score or accuracy despite matching judgement counts.

Quaver stores replay frames in whole milliseconds, which means inputs sitting directly on rate-scaled judgement boundaries can occasionally be classified differently. These replays remain eligible for analysis, with their approximate status clearly indicated.

**Mismatch:** The reconstructed results couldn't be sufficiently validated. These plays are excluded from coaching, training and progress analysis.

Failed or voluntarily abandoned plays are reconstructed up to the point where Quaver stopped judging notes.

---

## Privacy & your data

I have absolutely no interest in collecting your rhythm-game data.

Your replays, charts, calibration results and backups are stored locally in:

`%APPDATA%\com.rhythmsync.app\`

Optional update checks retrieve the public release manifest from the VocalOpal/RhythmSync GitHub repository.

Launching Quaver checks the local loopback address `127.0.0.1:43596`, and opening a curated technique guide takes you to an explicitly allowlisted YouTube URL in your browser.

There are no accounts, analytics systems or replay uploads.

### Backups

RhythmSync includes one-click database backups using SQLite's `VACUUM INTO`.

Restoring a backup includes integrity checks, foreign-key validation, schema compatibility checks, path containment checks and a safety backup of your existing database before anything is replaced.

### Uninstalling

If you decide RhythmSync isn't for you, that's completely fine!

You can uninstall it normally through **Windows Settings → Apps → Installed apps**.

---

## For developers

RhythmSync is built using Tauri 2, with a pure Rust analytical core and a React/TypeScript frontend.

The intention is to keep the application maintainable, modular, independently testable and reasonably straightforward for other developers to contribute to over time.

The Rust core handles chart parsing, replay reconstruction, statistics, skill modelling, diagnostics, experiments and training recommendations.

The frontend handles presentation and interaction without depending on external UI component or chart frameworks.

### Automated testing

The current test suite includes:

**119 Rust core unit tests**

Covering chart parsing, resource limits for LZMA/YAML/notes/frames, modifier handling, reconstruction edge cases, practice clip rebasing, statistical methods, permutation guards, pattern analysis, session analysis, hand grouping, calibration, skill modelling, partial-fail analysis, overlap-weighted section diagnostics, CUSUM, controlled experiments, recovery-probe evaluation, rolling clean NPS, planning, training, profiles and growth.

**9 Rust core integration tests**

Including seven synthetic golden replay fixture tests and two predictive-validation and playlist regression tests.

**33 application tests**

Covering SQLite v8 migrations, future-schema protection, import deduplication and recomputation, database generation race protection, WAV/MP3/Ogg-Vorbis slicing, zip-slip protection, practice clip cleanup isolation, WAL-safe Quaver database backups, native playlist synchronisation, configuration and FPS settings, queued settings changes, prediction immutability, batched exercise evaluation, player-name collection and backup restoration.

**Additional frontend, DSP and UI tests**

Covering acoustic loopback processing, formatting, rate guidance, coaching synthesis, hand-performance comparisons, 7K analysis, timing drift interpretation, persistent Library filters, pagination, updater safeguards and SSR smoke checks.

### Building from source

You'll need:

- Rust (stable)
- Node.js 22.18 or newer for the full development and testing environment
- WebView2

Node 20.19+ or 22.12+ can also be used for building with Vite 8.

Install dependencies:

`npm install`

Run the development application with hot reload:

`npm run app`

Build the Windows NSIS release installer:

`npm run tauri build`

The resulting installer can be found under `target/release/bundle/nsis/`.

### Running tests

`cargo test --locked --workspace`

`npx tsc --noEmit`

`npm test`

`npm run build`

You can also validate replay reconstruction against your own Quaver installation without modifying it:

`cargo run -p rhythm-core --example validate_quaver -- "<path to Quaver>"`

### Publishing a release

Maintainers will need to configure `TAURI_SIGNING_PRIVATE_KEY` in GitHub Actions secrets, alongside `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if the signing key is password-protected.

To publish a new release:

1. Update the version in `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`.
2. Commit the changes.
3. Create a matching version tag.
4. Push the commit and tags.

For example:

`git tag v0.2.0`

`git push origin master --tags`

GitHub Actions will handle testing, building the Windows installer, signing the update, generating `latest.json` and publishing the release.

---

## Current limitations

RhythmSync is still actively being developed, and there are things it currently can't do.

I'd rather be transparent about those limitations than pretend everything is magically solved.

- Only Quaver is currently implemented, with Windows-focused game discovery, launching and system inspection.
- Quaver's health system and exact failure timing aren't simulated. Early endings are inferred from recorded judgements, so voluntary quits and health failures cannot always be distinguished.
- Tap tests are influenced by human anticipation and software input timing.
- Acoustic loopback measures the combined browser output, air and microphone round trip.
- Display latency cannot be independently isolated through software alone.
- Quaver replays don't contain their original audio offset. RhythmSync associates plays with settings snapshots captured during synchronisation.
- Database backups currently contain `rhythmsync.db` but do not include the `originals/` directory required to recompute derived data on a completely new machine.

### Further documentation

- `docs/ARCHITECTURE.md` — System architecture, schema v8 and analytical methodology
- `docs/AUDIT_2026_11.md` — Multi-agent codebase audit and development roadmap
- `CONTRIBUTING.md` — Contribution guidelines
- `LICENSE` — MPL-2.0 licensing
- `THIRD_PARTY_NOTICES.md` — Third-party licensing information

---

## A little note from me

I want RhythmSync to become something that genuinely helps people enjoy learning rhythm games.

There's something incredibly satisfying about understanding a weakness you've been struggling with, practising it, and eventually returning to a map that previously felt impossible.

I want to make that process a little easier to understand, a little less frustrating and considerably more personalised.

There's still A LOT I'd like to do with this project, particularly around adaptive learning, additional game support and understanding the complexities of individual players.

If you have suggestions, find something questionable, discover a bug or think there's a better way of approaching something, please feel free to open an issue or contribute.

And most importantly, enjoy playing your silly little rhythm games :D
