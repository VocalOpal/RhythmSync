import { useId, useState } from "react";
import { SESSION_METRICS } from "../charts/charts";
import {
  ErrorNote,
  Loading,
  OverflowMenu,
  SubNav,
  TelemetryStrip,
  useLoad,
  useNav,
  type SettingsView,
} from "../components/ui";
import { api } from "../lib/api";
import { fmtDateTime } from "../lib/format";
import { describeReport } from "../lib/importing";
import { RELEASES_URL, shouldAutoCheckUpdates } from "../lib/updater";
import { Devices } from "./Devices";

const MAX_BANNER = 8 * 1024 * 1024;
const BACKUP_PREVIEW_COUNT = 12;

export function SettingsPage() {
  const nav = useNav();
  const view = nav.views.settings;
  const setView = (v: SettingsView) => nav.setView("settings", v);

  const { data, error, reload } = useLoad(() => Promise.all([api.appInfo(), api.getHome(), api.listBackups()]), [nav.version]);
  const [name, setName] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [showAllBackups, setShowAllBackups] = useState(false);
  const backupTableId = useId();

  if (error) return <div className="page-inner"><ErrorNote error={error} /></div>;
  if (!data) return <Loading />;
  const [info, home, backups] = data;
  const s = nav.settings;

  const save = async (key: string, value: string, msg = "Saved") => {
    try {
      await api.setSetting(key, value);
      nav.reloadSettings();
      nav.toast(msg);
      reload();
    } catch (e) {
      nav.toast(String(e), "err");
    }
  };

  const act = async (fn: () => Promise<unknown>, done: (r: unknown) => string) => {
    setBusy(true);
    try {
      const r = await fn();
      nav.toast(done(r));
      nav.bump();
      nav.reloadSettings();
      reload();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(false);
    }
  };

  const pickBanner = (file: File | undefined) => {
    if (!file) return;
    if (!file.type.startsWith("image/")) return nav.toast("Choose an image file.", "err");
    if (file.size > MAX_BANNER) return nav.toast("That image is over 8 MB.", "err");
    const r = new FileReader();
    r.onload = () => void save("hero_image", String(r.result), "Banner updated");
    r.onerror = () => nav.toast("Could not read that image file.", "err");
    r.readAsDataURL(file);
  };

  const copyDataPath = async () => {
    try {
      await navigator.clipboard.writeText(info.data_dir);
      nav.toast("Data folder path copied");
    } catch {
      nav.toast("Could not copy the path. Select and copy it from the data folder field.", "err");
    }
  };

  const toggle = (key: string, on: boolean) => void save(key, on ? "1" : "0");

  return (
    <div className="page-inner">
      <div className="page-header">
        <div className="page-header-copy">
          <h1 className="page-title">Settings</h1>
          <p className="page-sub">Your replays, calibration data, and library stay local on this computer. Optional GitHub update checks upload nothing.</p>
        </div>
        <div className="page-header-actions">
          {view === "data" && (
            <>
              <button
                type="button"
                className="btn primary"
                disabled={busy}
                onClick={() => void act(api.backupNow, (p) => `Backup saved: ${p}`)}
              >
                Back up now
              </button>
              <OverflowMenu
                label="Maintenance"
                items={[
                  {
                    id: "recompute",
                    label: "Recompute all analyses",
                    disabled: busy,
                    onSelect: () => void act(api.recomputeAll, (r) => `Recomputed: ${describeReport(r as never)}`),
                  },
                ]}
              />
            </>
          )}
        </div>
      </div>

      <SubNav
        items={[
          { id: "general", label: "General" },
          { id: "games", label: "Games & Devices" },
          { id: "automation", label: "Automation" },
          { id: "data", label: "Data & backups", count: backups.length || null },
          { id: "methods", label: "Privacy & methods" },
        ]}
        active={view}
        onSelect={setView}
        label="Settings sections"
      />

      {view === "games" && <Devices embedded />}

      {view === "general" && (
        <div className="stack" style={{ gap: 18, maxWidth: 680 }}>
          <section className="band">
            <div className="section-head">
              <h3>App updates</h3>
              <span className="grow" />
              <span className="mono xs faint">v{info.app_version ?? "0.1.0"}</span>
            </div>
            <div className="stack" style={{ gap: 12 }}>
              <p className="small muted" style={{ margin: 0 }}>
                {nav.updater?.status === "available" && nav.updater.available
                  ? `RhythmSync v${nav.updater.available.version} is ready to install.${nav.updater.available.summary ? ` ${nav.updater.available.summary}` : ""}`
                  : nav.updater?.status === "downloading"
                    ? `Downloading RhythmSync v${nav.updater.available?.version ?? ""} (${nav.updater.progressPct ?? 0}%)…`
                    : nav.updater?.status === "installing"
                      ? "Installing update and restarting RhythmSync…"
                      : nav.updater?.status === "checking"
                        ? "Checking GitHub Releases for updates…"
                        : nav.updater?.status === "up_to_date"
                          ? "You're up to date with the latest GitHub release."
                          : nav.updater?.status === "error" && nav.updater.error
                            ? nav.updater.error
                            : "Pulls signed updates directly from GitHub Releases (VocalOpal/RhythmSync)."}
              </p>
              <div className="row wrap" style={{ gap: 8 }}>
                {nav.updater?.available ? (
                  <button
                    type="button"
                    className="btn primary"
                    disabled={nav.updater.status === "downloading" || nav.updater.status === "installing"}
                    onClick={() => void nav.updater?.installNow()}
                  >
                    {nav.updater.status === "downloading"
                      ? `Downloading ${nav.updater.progressPct ?? 0}%…`
                      : nav.updater.status === "installing"
                        ? "Restarting…"
                        : `Update to v${nav.updater.available.version} & restart`}
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn"
                    disabled={!nav.updater || nav.updater.status === "checking"}
                    onClick={() => void nav.updater?.checkNow({ silent: false })}
                  >
                    {nav.updater?.status === "checking" ? "Checking…" : "Check for updates"}
                  </button>
                )}
                <button
                  type="button"
                  className="btn ghost"
                  onClick={() => void api.openExternalUrl(RELEASES_URL).catch((e) => nav.toast(String(e), "err"))}
                >
                  Open GitHub Releases
                </button>
              </div>
              <label className="setting-toggle">
                <input
                  type="checkbox"
                  checked={shouldAutoCheckUpdates(s)}
                  onChange={(e) => toggle("auto_check_updates", e.target.checked)}
                />
                <span>
                  <strong>Automatically check GitHub for updates</strong>
                  <small>Checks only the public release manifest on startup; never sends replays, player names, or telemetry.</small>
                </span>
              </label>
            </div>
          </section>

          <section className="band">
            <div className="section-head"><h3>Display &amp; defaults</h3></div>
            <div className="stack" style={{ gap: 16 }}>
              <label className="small muted stack" style={{ gap: 5 }}>
                Display name
                <div className="row">
                  <input
                    className="input"
                    style={{ flex: 1 }}
                    value={name ?? s.display_name ?? ""}
                    placeholder={info.player_name ?? "Your name"}
                    maxLength={60}
                    onChange={(e) => setName(e.target.value)}
                  />
                  <button type="button" className="btn" onClick={() => void save("display_name", (name ?? s.display_name ?? "").trim())}>
                    Save
                  </button>
                </div>
              </label>

              <div>
                <div className="small muted" style={{ marginBottom: 6 }}>Optional Home header image</div>
                <div className="row wrap">
                  {home.hero_image && <img src={home.hero_image} alt="" style={{ height: 48, borderRadius: 6 }} />}
                  <label className="btn">
                    Choose image…
                    <input type="file" accept="image/*" style={{ display: "none" }} onChange={(e) => pickBanner(e.target.files?.[0])} />
                  </label>
                  {home.hero_image && (
                    <button type="button" className="btn ghost" onClick={() => void save("hero_image", "", "Header image cleared")}>
                      Remove image
                    </button>
                  )}
                </div>
                <div className="faint xs" style={{ marginTop: 6 }}>Stored locally inside your SQLite library (max 8 MB).</div>
              </div>

              <label className="small muted stack" style={{ gap: 5 }}>
                Default Progress metric
                <select
                  className="input"
                  value={SESSION_METRICS.some((m) => m.k === s.progress_dimension) ? s.progress_dimension : "accuracy"}
                  onChange={(e) => void save("progress_dimension", e.target.value)}
                >
                  {SESSION_METRICS.map((m) => <option key={m.k} value={m.k}>{m.label}</option>)}
                </select>
              </label>

              <label className="setting-toggle">
                <input type="checkbox" checked={s.reduce_motion === "1"} onChange={(e) => toggle("reduce_motion", e.target.checked)} />
                <span>
                  <strong>Reduce motion</strong>
                  <small>Disables page transitions and non-essential animations across the app.</small>
                </span>
              </label>
            </div>
          </section>
        </div>
      )}

      {view === "automation" && (
        <section className="band" style={{ maxWidth: 680 }}>
          <div className="section-head"><h3>Automation</h3></div>
          <div className="stack" style={{ gap: 14 }}>
            <label className="setting-toggle">
              <input type="checkbox" checked={s.auto_sync_quaver !== "0"} onChange={(e) => toggle("auto_sync_quaver", e.target.checked)} />
              <span>
                <strong>Auto-sync replays</strong>
                <small>Watches your Quaver and osu! replay folders and imports new replays on launch and as soon as a play is saved.</small>
              </span>
            </label>
            <label className="setting-toggle">
              <input type="checkbox" checked={s.auto_sync_playlists === "1"} onChange={(e) => toggle("auto_sync_playlists", e.target.checked)} />
              <span>
                <strong>Auto-update RhythmSync playlists on Quaver exit (opt-in)</strong>
                <small>Updates managed playlists (Creator = 'RhythmSync') in quaver.db after new plays once Quaver closes, always saving a backup first.</small>
              </span>
            </label>
            <label className="setting-toggle">
              <input type="checkbox" checked={s.auto_clean_clips === "1"} onChange={(e) => toggle("auto_clean_clips", e.target.checked)} />
              <span>
                <strong>Auto-clean drill clips on drill finish or drop (opt-in)</strong>
                <small>Removes only verified RhythmSync temporary clip folders from Quaver/Songs when you finish or drop an active drill.</small>
              </span>
            </label>
          </div>
        </section>
      )}

      {view === "data" && (
        <div className="stack" style={{ gap: 18 }}>
          <section className="band">
            <TelemetryStrip
              compact
              items={[
                { label: "Plays / charts", value: `${info.play_count} / ${info.chart_count}`, sub: "Local SQLite library" },
                { label: "Schema version", value: String(info.schema_version), sub: `Parser ${info.parser_version}` },
                { label: "Analysis engine", value: info.analysis_version, sub: "Reproducible from originals" },
                { label: "Saved backups", value: String(backups.length), sub: backups[0] ? `Latest ${(backups[0].size / 1048576).toFixed(1)} MB` : "None yet" },
              ]}
            />
            <div className="row wrap" style={{ marginTop: 12, gap: 8 }}>
              <span className="faint xs mono" style={{ overflowWrap: "anywhere", userSelect: "text" }}>
                Data folder: {info.data_dir}
              </span>
              <button type="button" className="btn ghost small" onClick={() => void copyDataPath()}>Copy path</button>
            </div>
          </section>

          <section className="band">
            <div className="section-head">
              <h3>Backups</h3>
              <span className="grow" />
              <span className="faint xs">Restore checks integrity and keeps a safety copy first</span>
            </div>
            <p className="muted small">
              SQLite backups snapshot <code>rhythmsync.db</code> only. The data folder stores <code>originals/</code> separately for recomputing analyses.
            </p>
            {backups.length === 0 ? (
              <div className="faint small">No backups saved yet. Click <b>Back up now</b> above to create a verified snapshot.</div>
            ) : (
              <table id={backupTableId} className="table">
                <thead>
                  <tr><th>Snapshot</th><th className="r">Size</th><th className="r">Action</th></tr>
                </thead>
                <tbody>
                  {(showAllBackups ? backups : backups.slice(0, BACKUP_PREVIEW_COUNT)).map((b) => {
                    const ts = Number(b.name.match(/(\d{12,})/)?.[1]);
                    return (
                      <tr key={b.path}>
                        <td className="small">
                          {b.name.startsWith("pre-restore") ? "Safety copy · " : ""}
                          {Number.isFinite(ts) ? fmtDateTime(ts) : b.name}
                        </td>
                        <td className="r mono small faint">{(b.size / 1048576).toFixed(1)} MB</td>
                        <td className="r">
                          <button
                            type="button"
                            className="btn ghost small"
                            disabled={busy}
                            onClick={() => {
                              if (confirm("Restore this backup? Your current library is saved as a safety copy first.")) {
                                void act(() => api.restoreBackup(b.path), () => "Backup restored");
                              }
                            }}
                          >
                            Restore
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
            {backups.length > BACKUP_PREVIEW_COUNT && (
              <button
                type="button"
                className="btn ghost small"
                style={{ marginTop: 8 }}
                aria-controls={backupTableId}
                aria-expanded={showAllBackups}
                onClick={() => setShowAllBackups((show) => !show)}
              >
                {showAllBackups ? "Show fewer backups" : "Show all backups"}
              </button>
            )}
          </section>
        </div>
      )}

      {view === "methods" && (
        <div className="stack" style={{ gap: 18 }}>
          <section className="band">
            <div className="section-head"><h3>Privacy &amp; data honesty</h3></div>
            <ul className="small muted" style={{ margin: 0, paddingLeft: 18, lineHeight: 1.7 }}>
              <li>Local-first desktop app: no accounts, no telemetry, and no analytics. All analysis runs offline on your PC. When enabled in Settings, the signed updater reads only the public GitHub Releases manifest (<code>VocalOpal/RhythmSync</code>) to check for new versions — nothing about you or your plays is ever uploaded. (When launching Quaver, RhythmSync checks local loopback TCP port <code>127.0.0.1:43596</code> for Quaver's local IPC server.)</li>
              <li><code>quaver.db</code> is read-only for stats and catalog indexing. RhythmSync only writes managed playlists (<code>Creator = 'RhythmSync'</code>) when requested, always backing up to <code>quaver_db_backups/</code> first. <code>quaver.cfg</code> is only edited when you explicitly click Apply.</li>
              <li>Microphone access is used solely during acoustic loopback tests in RAM for chirp cross-correlation and is never written to disk.</li>
              <li>Coaching uses only validated non-practice plays matching Quaver's recorded judgements (verified, or approximate within ≤ 2 judgements or ≤ 0.5%). Drill-clip plays stay isolated in Practice.</li>
            </ul>
          </section>

          <section className="band">
            <div className="section-head"><h3>Scientific methods &amp; references</h3></div>
            <ul className="small muted" style={{ margin: 0, paddingLeft: 18, lineHeight: 1.75 }}>
              <li><b>Stationary Block Bootstrap:</b> Politis &amp; Romano (1994), <i>JASA</i> 89(428) — preserves serial autocorrelation when computing 95% intervals for consecutive timing errors and tap runs.</li>
              <li><b>Autocorrelation-Consistent Drift Tests:</b> Newey &amp; West (1987, 1994) — Bartlett-kernel HAC standard errors so serially correlated hits do not inflate drift |t|.</li>
              <li><b>Multiple-Testing Control:</b> Benjamini &amp; Hochberg (1995), <i>JRSS-B</i> 57(1) — False Discovery Rate control (q = 0.05) across exploratory lane and pattern families, paired with Phipson &amp; Smyth (2010) conservative permutation p-values.</li>
              <li><b>Robust Scale Estimation:</b> Rousseeuw &amp; Croux (1993), <i>JASA</i> 88(424) — Sₙ scale estimator alongside MAD.</li>
              <li><b>Sensorimotor Synchronization &amp; Calibration:</b> Repp (2005); Repp &amp; Su (2013); Hove et al. (2010, 2013); Aschersleben (2002); Vorberg &amp; Wing (1996).</li>
              <li><b>Motor Skill Acquisition &amp; Training:</b> Shea &amp; Morgan (1979); Guadagnoli &amp; Lee (2004); Wilson et al. (2019, <i>Nature Communications</i>); Walker et al. (2002, <i>Neuron</i>); Cepeda et al. (2006).</li>
            </ul>
          </section>
        </div>
      )}
    </div>
  );
}
