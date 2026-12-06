import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { IFolder, ISync } from "../components/Icons";
import { QuaverSettingPrompt, type PendingSettingConflict } from "../components/QuaverSettingPrompt";
import {
  Empty,
  ErrorNote,
  KindTag,
  Loading,
  SubNav,
  TelemetryStrip,
  useLoad,
  useNav,
  type DevicesView,
} from "../components/ui";
import { api, type Device, type SystemSnapshot } from "../lib/api";
import { fmtDate } from "../lib/format";
import { describeReport } from "../lib/importing";

const BLANK: Device = {
  id: null, name: "", audio_output: "", audio_connection: "wired", audio_settings: "", input_device: "", input_connection: "usb",
  polling_hz: null, display: "", refresh_hz: null, key_layout: "", notes: "",
};

function profileFromSnapshot(sys: SystemSnapshot): Device {
  const isUsbAudio = sys.default_audio_output.toLowerCase().includes("usb");
  const keys4 = sys.quaver?.keys_4k?.length === 4 ? `4K: ${sys.quaver.keys_4k.join(" ")}` : "";
  const keys7 = sys.quaver?.keys_7k?.length === 7 ? `7K: ${sys.quaver.keys_7k.join(" ")}` : "";
  const key_layout = [keys4, keys7].filter(Boolean).join(" | ");
  const audioSettings = [
    sys.audio_sample_rate_hz ? `${sys.audio_sample_rate_hz / 1000} kHz` : "",
    sys.audio_bits ? `${sys.audio_bits}-bit` : "",
    sys.quaver?.device_period_ms && sys.quaver?.device_buffer_mult
      ? `Quaver ${sys.quaver.device_period_ms * sys.quaver.device_buffer_mult} ms buffer`
      : "",
  ].filter(Boolean).join(", ");
  return {
    ...BLANK,
    name: `${sys.monitor_name || "Main PC"} (${sys.refresh_hz ?? "?"} Hz)`,
    audio_output: sys.default_audio_output,
    audio_connection: isUsbAudio ? "usb" : "wired",
    audio_settings: audioSettings,
    input_device: sys.keyboard_name,
    input_connection: "usb",
    polling_hz: sys.keyboard_polling_hint_hz,
    display: [sys.monitor_name, sys.resolution, sys.display_connection].filter(Boolean).join(" · "),
    refresh_hz: sys.refresh_hz,
    key_layout,
    notes: `${sys.gpu} · ${sys.power_plan}`,
  };
}

export function Devices({ embedded = false }: { embedded?: boolean }) {
  const nav = useNav();
  const view = nav.devicesView;
  const setView = (v: DevicesView) => nav.setDevicesView(v);

  const { data, error } = useLoad(() => Promise.all([api.appInfo(), api.listDevices(), api.listQuaverClips(), api.osuInfo()]), [nav.version]);
  const sysLoad = useLoad(
    () => (view === "system" || view === "profiles" ? api.inspectSystem() : Promise.resolve(null)),
    [nav.version, view === "system" || view === "profiles"],
  );
  const [edit, setEdit] = useState<{ d: Device; seq: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [fpsConflict, setFpsConflict] = useState<PendingSettingConflict | null>(null);

  if (error) return embedded ? <ErrorNote error={error} /> : <div className="page-inner"><ErrorNote error={error} /></div>;
  if (!data) return <Loading />;
  const [info, devices, clips, osu] = data;
  const sys = sysLoad.data;
  const activeId = devices.find((d) => d.activated_at != null)?.id ?? null;

  const openEdit = (d: Device) => setEdit((prev) => ({ d, seq: (prev?.seq ?? 0) + 1 }));

  const act = async (fn: () => Promise<unknown>, msg?: string) => {
    setBusy(true);
    try {
      const r = await fn();
      if (msg) nav.toast(msg);
      else if (r && typeof r === "object" && "imported" in r) nav.toast(describeReport(r as never));
      nav.bump();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(false);
    }
  };

  const pickQuaver = async () => {
    try {
      const dir = await open({ directory: true, title: "Select your Quaver folder" });
      if (typeof dir === "string") await act(() => api.setQuaverDir(dir), "Quaver folder saved");
    } catch (e) {
      nav.toast(String(e), "err");
    }
  };

  const pickOsu = async () => {
    try {
      const dir = await open({ directory: true, title: "Select your osu!lazer data folder or osu!stable folder" });
      if (typeof dir === "string") {
        const kind = await api.setOsuDir(dir);
        nav.toast(`osu!${kind} folder saved`);
        nav.bump();
      }
    } catch (e) {
      nav.toast(String(e), "err");
    }
  };
  const osuFound = Boolean(osu.lazer_dir || osu.stable_dir);

  const fpsCapLabel =
    info.quaver_fps_limiter_type === "Unlimited" ? "Unlimited" :
    info.quaver_fps_limiter_type === "Limited" ? "Limited (240)" :
    info.quaver_fps_limiter_type === "Vsync" || info.quaver_fps_limiter_type === "WaylandVsync" ? "V-Sync" :
    info.quaver_fps_limit != null ? `${info.quaver_fps_limit} FPS` : "—";
  const fpsNeedsFix =
    info.quaver_fps_limiter_type === "Limited" ||
    info.quaver_fps_limiter_type === "Vsync" ||
    info.quaver_fps_limiter_type === "WaylandVsync" ||
    (info.quaver_fps_limiter_type !== "Unlimited" && info.quaver_fps_limit != null && info.quaver_fps_limit < 480);
  const smoothTimingOn = info.quaver_smooth_audio_timing === true;
  const smoothTimingNeedsFix = Boolean(info.quaver_dir) && !fpsNeedsFix && !smoothTimingOn;

  const warnCount = sys ? sys.checks.filter((c) => c.status === "warn").length : null;
  const sortedChecks = sys
    ? [...sys.checks].sort((a, b) => (a.status === "warn" ? -1 : 1) - (b.status === "warn" ? -1 : 1))
    : [];

  const actions = (
    <>
      {view === "quaver" && (
        <>
          <button type="button" className="btn small" disabled={busy} onClick={() => void pickQuaver()}>
            <IFolder /> Choose folder
          </button>
          {info.quaver_dir && (
            <button type="button" className="btn primary small" disabled={busy} onClick={() => void act(api.scanQuaver)}>
              <ISync /> {busy ? "Syncing…" : "Sync replays"}
            </button>
          )}
        </>
      )}
      {view === "osu" && (
        <>
          <button type="button" className="btn small" disabled={busy} onClick={() => void pickOsu()}>
            <IFolder /> Choose folder
          </button>
          {osuFound && (
            <button type="button" className="btn primary small" disabled={busy} onClick={() => void act(api.scanOsu)}>
              <ISync /> {busy ? "Sync replays" : "Sync replays"}
            </button>
          )}
        </>
      )}
      {view === "system" && (
        <button type="button" className="btn small" onClick={sysLoad.reload} disabled={sysLoad.loading}>
          <ISync /> {sysLoad.loading ? "Inspecting…" : "Refresh audit"}
        </button>
      )}
      {view === "profiles" && (
        <>
          {sys && (
            <button type="button" className="btn small" onClick={() => openEdit(profileFromSnapshot(sys))}>
              Fill from this PC
            </button>
          )}
          <button type="button" className="btn primary small" onClick={() => openEdit({ ...BLANK })}>
            New profile
          </button>
        </>
      )}
    </>
  );

  const subTabs: { id: DevicesView; label: string; count?: string | number | null }[] = [
    { id: "quaver", label: "Quaver", count: clips.length > 0 ? `${clips.length} clips` : null },
    { id: "osu", label: "osu!mania", count: osu.play_count ? `${osu.play_count} plays` : null },
    { id: "system", label: "System checks", count: warnCount ? `${warnCount} warn` : null },
    { id: "profiles", label: "Profiles", count: devices.length || null },
  ];

  return (
    <div className={embedded ? "stack" : "page-inner"} style={embedded ? { gap: 16 } : undefined}>
      {embedded ? (
        <div className="row wrap" style={{ justifyContent: "space-between", gap: 10 }}>
          <div className="seg" role="tablist" aria-label="Games and devices categories">
            {subTabs.map((t) => (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={view === t.id}
                className={view === t.id ? "on" : ""}
                onClick={() => setView(t.id)}
              >
                <span>{t.label}</span>
                {t.count != null && <span className="faint xs mono" style={{ marginLeft: 4 }}>{t.count}</span>}
              </button>
            ))}
          </div>
          <div className="row wrap" style={{ gap: 8 }}>{actions}</div>
        </div>
      ) : (
        <>
          <div className="page-header">
            <div className="page-header-copy">
              <h1 className="page-title">Games &amp; Devices</h1>
              <p className="page-sub">
                Replays are copied into RhythmSync's local library. <code>quaver.cfg</code> is only edited when you explicitly click Apply (always backed up first). osu! files are only read.
              </p>
            </div>
            <div className="page-header-actions">{actions}</div>
          </div>

          <SubNav items={subTabs} active={view} onSelect={setView} label="Games and devices views" />
        </>
      )}

      {view === "quaver" && (
        <div className="stack" style={{ gap: 18 }}>
          <section className="band">
            <div className="section-head">
              <h3>Quaver installation</h3>
              <span className="grow" />
              <span className={`state-tag ${info.quaver_dir ? "good" : ""}`}>{info.quaver_dir ? "Connected" : "Not found"}</span>
            </div>
            <div className="mono small muted" style={{ marginBottom: 14, wordBreak: "break-all" }}>
              {info.quaver_dir ?? "Quaver wasn't found in your Steam libraries. Choose its folder manually."}
            </div>

            {info.quaver_dir && (
              <TelemetryStrip
                compact
                items={[
                  { label: "Global audio offset", value: info.quaver_audio_offset != null ? `${info.quaver_audio_offset} ms` : "—", sub: `Visual ${info.quaver_visual_offset ?? "—"} ms` },
                  { label: "4K scroll speed", value: info.quaver_scroll_speed_4k != null ? (info.quaver_scroll_speed_4k / 10).toFixed(1) : "—", sub: `Hitsounds ${info.quaver_volume_effect ?? "—"}%` },
                  { label: "FPS limiter", value: fpsCapLabel, tone: fpsNeedsFix ? "warn" : "good", sub: fpsNeedsFix ? "Consider 1000 FPS" : "Low frame step" },
                  {
                    label: "Smooth timing",
                    value: smoothTimingOn ? "On" : "Off",
                    tone: smoothTimingOn ? "good" : "warn",
                    sub: smoothTimingOn
                      ? "Per-frame clock"
                      : info.quaver_device_buffer_ms != null
                        ? `BASS ~${info.quaver_device_buffer_ms} ms step`
                        : "BASS audio clock",
                  },
                  // Only worth a tile when there is something to clean up (the row below handles it).
                  ...(clips.length > 0 ? [{ label: "Drill clips in Quaver", value: String(clips.length), sub: "Temporary practice folders" }] : []),
                ]}
              />
            )}

            {fpsNeedsFix && (
              <div className="callout warn small row wrap" style={{ marginTop: 14, gap: 10 }}>
                <span style={{ flex: 1 }}>
                  {info.quaver_fps_limiter_type === "Vsync" || info.quaver_fps_limiter_type === "WaylandVsync"
                    ? "V-Sync adds display-buffered input latency."
                    : info.quaver_fps_limiter_type === "Limited"
                    ? "Limited mode caps Quaver at 240 FPS (~±2.1 ms grid jitter)."
                    : `FPS cap ${info.quaver_fps_limit} adds ±${(500 / (info.quaver_fps_limit || 240)).toFixed(1)} ms input jitter.`}
                </span>
                <button
                  type="button"
                  className="btn small"
                  disabled={busy}
                  onClick={() =>
                    void act(async () => {
                      const res = await api.applyQuaverSetting("CustomFpsLimit", 1000, "auto");
                      if (res.status === "quaver_open") {
                        setFpsConflict({
                          setting: "CustomFpsLimit",
                          label: "CustomFpsLimit → 1000 FPS",
                          value: 1000,
                          inGamePath: res.in_game_path,
                        });
                      } else {
                        setFpsConflict(null);
                        nav.toast("Quaver FPS cap set to 1000 (backup saved)");
                      }
                    })
                  }
                >
                  Set FPS → 1000
                </button>
              </div>
            )}
            {smoothTimingNeedsFix && (
              <div className="callout info small row wrap" style={{ marginTop: 14, gap: 10 }}>
                <span style={{ flex: 1 }}>
                  <b>Smooth Audio/Frame Timing is Off:</b> Even at {fpsCapLabel}, Quaver's default <code>SmoothAudioTimingGameplay = False</code> reads BASS's stepped audio position ({info.quaver_device_buffer_ms != null ? `~${info.quaver_device_buffer_ms} ms` : "5–10 ms"} chunks) instead of your frame clock.
                </span>
                <button
                  type="button"
                  className="btn small"
                  disabled={busy}
                  onClick={() =>
                    void act(async () => {
                      const res = await api.applyQuaverSetting("SmoothAudioTimingGameplay", 1, "auto");
                      if (res.status === "quaver_open") {
                        setFpsConflict({
                          setting: "SmoothAudioTimingGameplay",
                          label: "SmoothAudioTimingGameplay → On",
                          value: 1,
                          inGamePath: res.in_game_path,
                        });
                      } else {
                        setFpsConflict(null);
                        nav.toast("Enabled Quaver Smooth Audio/Frame Timing (backup saved)");
                      }
                    })
                  }
                >
                  Enable Smooth Timing
                </button>
              </div>
            )}
            {fpsConflict && (
              <div style={{ marginTop: 10 }}>
                <QuaverSettingPrompt conflict={fpsConflict} onDone={() => setFpsConflict(null)} />
              </div>
            )}

            {clips.length > 0 && (
              <div className="row wrap" style={{ marginTop: 14, paddingTop: 12, borderTop: "1px solid var(--line)", justifyContent: "space-between" }}>
                <span className="small muted">{clips.length} temporary RhythmSync practice clip folder{clips.length === 1 ? "" : "s"} currently in Quaver/Songs.</span>
                <button
                  type="button"
                  className="btn small"
                  disabled={busy}
                  onClick={() =>
                    void act(async () => {
                      const r = await api.cleanupQuaverClips({ syncFirst: true });
                      nav.toast(`Removed ${r.removed_folders} drill ${r.removed_folders === 1 ? "clip" : "clips"} from Quaver${r.synced_plays ? ` (synced ${r.synced_plays} plays first)` : ""}`);
                    })
                  }
                >
                  Sync &amp; clean {clips.length} clip{clips.length === 1 ? "" : "s"}
                </button>
              </div>
            )}

            <div className="faint xs" style={{ marginTop: 12 }}>
              Supported: .qr replays (all versions) with .qua charts, Standard judgements, rate mods, Mirror, No LN, and No Mines. Quaver config exposes 4K and 7K settings. RhythmSync analyses and coaches supported modes across both games, up to 18K.
            </div>
          </section>

          <section className="open-section">
            <div className="section-head"><h3>Planned game adapters</h3></div>
            <div className="grid progress-summary-grid">
              <div className="band">
                <div className="row"><strong style={{ fontSize: 14 }}>osu!standard</strong><span className="grow" /><span className="faint xs">Planned</span></div>
                <p className="small muted" style={{ margin: "6px 0 0" }}>
                  osu!mania is supported (see the osu!mania tab). osu!standard needs its own aim and timing analysis, so it isn't coached yet.
                </p>
              </div>
              <div className="band">
                <div className="row"><strong style={{ fontSize: 14 }}>Friday Night Funkin'</strong><span className="grow" /><span className="faint xs">Planned</span></div>
                <p className="small muted" style={{ margin: "6px 0 0" }}>
                  FNF engines lack a shared replay format; each supported engine requires its own validated parser and judgement engine.
                </p>
              </div>
            </div>
          </section>
        </div>
      )}

      {view === "osu" && (
        <div className="stack" style={{ gap: 18 }}>
          <section className="band">
            <div className="section-head">
              <h3>osu! installation</h3>
              <span className="grow" />
              <span className={`state-tag ${osuFound ? "good" : ""}`}>{osuFound ? "Connected" : "Not found"}</span>
            </div>
            <div className="stack" style={{ gap: 6, marginBottom: 14 }}>
              <div className="small">
                <span className="faint">osu!lazer: </span>
                <span className="mono muted" style={{ wordBreak: "break-all" }}>{osu.lazer_dir ?? "not found"}</span>
              </div>
              <div className="small">
                <span className="faint">osu!stable: </span>
                <span className="mono muted" style={{ wordBreak: "break-all" }}>{osu.stable_dir ?? "not found"}</span>
              </div>
            </div>
            {!osuFound && (
              <p className="small muted" style={{ margin: "0 0 12px" }}>
                RhythmSync looks in <code>%APPDATA%\osu</code> (lazer) and <code>%LOCALAPPDATA%\osu!</code> (stable). If you moved osu!, choose its folder.
              </p>
            )}
            <div className="callout info small">
              osu! doesn't save your offset in replays, so offset advice for osu! is a change to make (for example "move it 6 ms"), not an exact value.
              RhythmSync never edits osu!'s settings.
            </div>
            <div className="faint xs" style={{ marginTop: 12 }}>
              Supported: osu!mania replays from osu!lazer and osu!stable on native mania beatmaps, with analysis and coaching for 1K–18K,
              Mirror, Hard Rock, Easy, Double Time, Half Time and other rate changes, Score V2 / lazer judgement rules. Not supported: converted
              osu!standard beatmaps, Random, Autoplay. New plays are imported automatically as soon as osu! saves them (Settings → Automation).
            </div>
          </section>
        </div>
      )}

      {view === "system" && (
        <div className="stack" style={{ gap: 18 }}>
          {!sys ? (
            <div className="band">
              <div className="faint small">{sysLoad.loading ? "Inspecting local Windows audio, display, input, and power settings…" : "Hardware inspection unavailable."}</div>
            </div>
          ) : (
            <>
              <section className="band">
                <div className="section-head">
                  <h3>Hardware &amp; OS latency stack</h3>
                  <span className="grow" />
                  <KindTag k="measured" />
                </div>
                <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fit, minmax(220px, 1fr))", gap: 12 }}>
                  <div className="compare-tile">
                    <div className="faint xs">Display</div>
                    <div style={{ fontWeight: 550, marginTop: 4 }}>{sys.monitor_name || "Unknown monitor"}</div>
                    <div className="mono xs muted" style={{ marginTop: 2 }}>{sys.resolution} · {sys.refresh_hz ?? "?"} Hz ({sys.display_connection})</div>
                    <div className="faint xs" style={{ marginTop: 4 }}>{sys.gpu}</div>
                  </div>
                  <div className="compare-tile">
                    <div className="faint xs">Audio output</div>
                    <div style={{ fontWeight: 550, marginTop: 4 }}>{sys.default_audio_output || "Unknown"}</div>
                    <div className="mono xs muted" style={{ marginTop: 2 }}>
                      {sys.audio_sample_rate_hz ? `${sys.audio_sample_rate_hz / 1000} kHz` : "?"} · {sys.audio_bits ?? "?"}-bit · FX {sys.audio_enhancements_off === true ? "Off" : sys.audio_enhancements_off === false ? "Enabled" : "Unknown"}
                    </div>
                    <div className="faint xs" style={{ marginTop: 4 }}>Mic: {sys.default_audio_input || "—"}</div>
                  </div>
                  <div className="compare-tile">
                    <div className="faint xs">Keyboard &amp; keys</div>
                    <div style={{ fontWeight: 550, marginTop: 4 }}>{sys.keyboard_name}</div>
                    <div className="mono xs muted" style={{ marginTop: 2 }}>
                      {sys.keyboard_polling_hint_hz ? `${sys.keyboard_polling_hint_hz} Hz USB` : "USB HID"} · Filter Keys {sys.filter_keys_on ? "ON" : "Off"}
                    </div>
                    {sys.quaver && sys.quaver.keys_4k.length > 0 && (
                      <div className="faint xs mono" style={{ marginTop: 4 }}>4K: {sys.quaver.keys_4k.join(" · ")}</div>
                    )}
                  </div>
                  <div className="compare-tile">
                    <div className="faint xs">Windows &amp; power</div>
                    <div style={{ fontWeight: 550, marginTop: 4 }}>{sys.power_plan || "Unknown plan"}</div>
                    <div className="xs muted" style={{ marginTop: 2 }}>
                      Game Mode {sys.game_mode === true ? "ON" : sys.game_mode === false ? "Off" : "Default"} · HAGS {sys.hags_enabled === true ? "ON" : sys.hags_enabled === false ? "Off" : "Unknown"}
                    </div>
                    <div className="faint xs" style={{ marginTop: 4 }}>
                      GameDVR {sys.game_dvr_enabled === true ? "ON" : sys.game_dvr_enabled === false ? "Off" : "Default"} · USB suspend {sys.usb_selective_suspend === true ? "Enabled" : sys.usb_selective_suspend === false ? "Off" : "Unknown"}
                    </div>
                  </div>
                </div>
              </section>

              {sortedChecks.length > 0 && (
                <section className="band">
                  <div className="section-head">
                    <h3>Latency checks ({warnCount ?? 0} warnings)</h3>
                    <span className="grow" />
                    <span className="faint xs">Sorted warnings first</span>
                  </div>
                  <div className="table-scroll">
                    <table className="table">
                      <thead>
                        <tr>
                          <th>Status</th>
                          <th>Area</th>
                          <th>Check</th>
                          <th>Detail</th>
                        </tr>
                      </thead>
                      <tbody>
                        {sortedChecks.map((c, idx) => (
                          <tr key={idx}>
                            <td>
                              <span className={`state-tag ${c.status === "good" ? "good" : c.status === "warn" ? "warn" : ""}`}>
                                {c.status === "good" ? "OK" : c.status === "warn" ? "Check" : "Info"}
                              </span>
                            </td>
                            <td className="xs faint">{c.category}</td>
                            <td style={{ fontWeight: 550 }}>{c.title}</td>
                            <td className="small muted">{c.detail}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </section>
              )}
            </>
          )}
        </div>
      )}

      {view === "profiles" && (
        <div className="stack" style={{ gap: 16 }}>
          <p className="muted small" style={{ margin: 0 }}>
            New plays and calibration runs are tagged with your active profile so you can compare headphones, keyboards, or monitors fairly.
          </p>
          {edit && (
            <DeviceForm
              key={`${edit.d.id ?? "new"}-${edit.seq}`}
              d={edit.d}
              onCancel={() => setEdit(null)}
              onSave={(d) => void act(() => api.saveDevice(d).then(() => setEdit(null)), "Profile saved")}
            />
          )}
          {devices.length === 0 && !edit ? (
            <div className="band">
              <Empty title="No device profiles yet" compact>Create a profile for your primary setup or fill one from this PC's hardware snapshot.</Empty>
            </div>
          ) : (
            <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(330px, 1fr))" }}>
              {devices.map((d) => (
                <div key={d.id} className="band" style={d.id === activeId ? { borderColor: "var(--line-accent)" } : undefined}>
                  <div className="row"><h3 style={{ margin: 0, fontWeight: 550 }}>{d.name}</h3><span className="grow" />{d.id === activeId && <span className="state-tag good">Active</span>}</div>
                  <div className="small" style={{ marginTop: 10, display: "grid", gridTemplateColumns: "100px 1fr", rowGap: 4 }}>
                    <span className="faint">Audio</span><span>{d.audio_output || "—"} {d.audio_connection && `(${d.audio_connection})`}</span>
                    {d.audio_settings && <><span className="faint">Audio mode</span><span>{d.audio_settings}</span></>}
                    <span className="faint">Input</span><span>{d.input_device || "—"} {d.input_connection && `(${d.input_connection})`}{d.polling_hz ? ` · ${d.polling_hz} Hz` : ""}</span>
                    <span className="faint">Display</span><span>{d.display || "—"}{d.refresh_hz ? ` · ${d.refresh_hz} Hz` : ""}</span>
                    {d.key_layout && <><span className="faint">Keys</span><span className="mono">{d.key_layout}</span></>}
                    {d.notes && <><span className="faint">Notes</span><span>{d.notes}</span></>}
                  </div>
                  <div className="row" style={{ marginTop: 12 }}>
                    {d.id !== activeId && (
                      <button type="button" className="btn small" disabled={busy} onClick={() => void act(() => api.activateDevice(d.id!), `${d.name} is now active`)}>
                        Make active
                      </button>
                    )}
                    <button type="button" className="btn ghost small" onClick={() => openEdit(d)}>Edit</button>
                    <span className="spacer" />
                    {d.activated_at && <span className="faint xs">active since {fmtDate(d.activated_at)}</span>}
                    <button
                      type="button"
                      className="btn ghost danger small"
                      onClick={() => {
                        if (confirm(`Delete "${d.name}"? Plays and runs keep their data but lose the profile link.`)) {
                          void act(() => api.deleteDevice(d.id!), "Profile deleted");
                        }
                      }}
                    >
                      Delete
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function DeviceForm({ d, onSave, onCancel }: { d: Device; onSave: (d: Device) => void; onCancel: () => void }) {
  const [v, setV] = useState<Device>(d);
  const f = (k: keyof Device) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) => setV({ ...v, [k]: e.target.value });
  const n = (k: "polling_hz" | "refresh_hz") => (e: React.ChangeEvent<HTMLInputElement>) => setV({ ...v, [k]: e.target.value ? Number(e.target.value) : null });
  const field = (label: string, el: React.ReactNode) => <label className="small muted stack" style={{ gap: 4 }}>{label}{el}</label>;
  return (
    <div className="band">
      <div className="grid" style={{ gridTemplateColumns: "repeat(3, minmax(0, 1fr))", gap: 14 }}>
        {field("Profile name", <input className="input" value={v.name} onChange={f("name")} placeholder="Desk: wired headphones" />)}
        {field("Audio output", <input className="input" value={v.audio_output} onChange={f("audio_output")} placeholder="e.g. HD 560S via USB DAC" />)}
        {field("Audio connection", <select className="input" value={v.audio_connection} onChange={f("audio_connection")}><option value="wired">Wired</option><option value="usb">USB</option><option value="bluetooth">Bluetooth</option><option value="speakers">Speakers</option><option value="other">Other</option></select>)}
        {field("Audio mode / settings", <input className="input" value={v.audio_settings} onChange={f("audio_settings")} placeholder="e.g. WASAPI exclusive, 3 ms buffer" />)}
        {field("Input device", <input className="input" value={v.input_device} onChange={f("input_device")} placeholder="e.g. Wooting 60HE" />)}
        {field("Input connection", <select className="input" value={v.input_connection} onChange={f("input_connection")}><option value="usb">USB</option><option value="wireless">Wireless dongle</option><option value="bluetooth">Bluetooth</option><option value="other">Other</option></select>)}
        {field("Polling rate (Hz)", <input className="input" type="number" value={v.polling_hz ?? ""} onChange={n("polling_hz")} placeholder="1000" />)}
        {field("Display", <input className="input" value={v.display} onChange={f("display")} placeholder="e.g. 27in IPS" />)}
        {field("Refresh rate (Hz)", <input className="input" type="number" value={v.refresh_hz ?? ""} onChange={n("refresh_hz")} placeholder="144" />)}
        {field("Key layout", <input className="input" value={v.key_layout} onChange={f("key_layout")} placeholder="4K: D F J K | 6K: S D F J K L" />)}
        <div style={{ gridColumn: "span 2" }}>{field("Notes", <input className="input" value={v.notes} onChange={f("notes")} />)}</div>
      </div>
      <div className="row" style={{ marginTop: 14 }}>
        <span className="faint xs">Profiles only save what you confirm here.</span>
        <span className="spacer" />
        <button type="button" className="btn ghost" onClick={onCancel}>Cancel</button>
        <button type="button" className="btn primary" disabled={!v.name.trim()} onClick={() => v.name.trim() && onSave(v)}>Save profile</button>
      </div>
    </div>
  );
}
