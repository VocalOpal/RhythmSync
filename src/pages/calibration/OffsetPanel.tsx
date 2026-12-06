import { useState } from "react";
import { ScrollSpeedProfileChart } from "../../charts/charts";
import { QuaverSettingPrompt, type PendingSettingConflict } from "../../components/QuaverSettingPrompt";
import { CiTrack, ErrorNote, KindTag, Loading, SignedTimingGauge, TelemetryStrip, useLoad, useNav } from "../../components/ui";
import { api } from "../../lib/api";
import { fmtDateTime, fmtMs, fmtNum, isOsu } from "../../lib/format";

export function OffsetPanel() {
  const nav = useNav();
  const { data, error } = useLoad(() => api.offsetRecommendation(), [nav.version]);
  const [applying, setApplying] = useState(false);
  const [conflict, setConflict] = useState<PendingSettingConflict | null>(null);
  const [pane, setPane] = useState<"coach" | "evidence">("coach");
  if (error) return <ErrorNote error={error} />;
  if (!data) return <Loading />;
  const r = data.recommendation;
  const bands = data.scroll_speed_profile ?? [];
  const localAudit = data.local_offset_audit ?? [];
  const qCmp = isOsu(data.game) ? null : data.quaver_auto_comparison ?? null;
  const prof = data.offset_profile ?? null;
  const bl = prof?.beat_lock ?? null;
  const chasing = prof?.chasing ?? null;
  // osu! replays don't record the offset, so osu! advice is a relative change with no Apply button.
  const osu = isOsu(data.game);

  const applySetting = async (setting: "GlobalAudioOffset" | "VisualOffset", val: number) => {
    setApplying(true);
    try {
      const res = await api.applyQuaverSetting(setting, val, "auto");
      if (res.status === "quaver_open") {
        setConflict({
          setting,
          label: `${setting} → ${val} ms`,
          value: val,
          inGamePath: res.in_game_path,
        });
      } else {
        setConflict(null);
        nav.toast(`Applied ${setting} = ${val} ms to quaver.cfg (backup saved).`);
        nav.bump();
      }
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setApplying(false);
    }
  };

  const lever = prof?.recommended_lever ?? (data.offset_response && !data.offset_response.follows ? "keep" : "global_offset");
  const beatLockColor = bl?.mode === "sound_locked" ? "var(--green)" : bl?.mode === "note_watching" ? "var(--amber)" : "var(--text-2)";
  const hasGlobalRec = r.recommended_offset_ms != null && r.current_offset_ms != null && r.recommended_change_ms != null;

  return (
    <div className="stack" style={{ gap: 16 }}>
      <div className="band">
        <TelemetryStrip
          items={[
            {
              label: osu ? "osu! offset" : "Current global offset",
              value: osu ? "Not in replays" : r.current_offset_ms != null ? `${r.current_offset_ms} ms` : "—",
              sub: osu ? "Advice is a change to make" : prof?.visual_offset_current_ms ? `Visual ${prof.visual_offset_current_ms} ms` : "From quaver.cfg",
            },
            {
              label: "Cross-chart timing",
              value: <SignedTimingGauge value={r.estimate?.estimate ?? null} ci={r.estimate} span={35} width={116} />,
              sub: `${r.n_charts} charts · ${r.n_hits.toLocaleString()} hits`,
            },
            {
              label: "Sign agreement",
              value: r.sign_agreement != null ? `${Math.round(r.sign_agreement * 100)}%` : "—",
              sub: "≥ 70% needed to suggest change",
            },
            {
              label: "Beat lock",
              value: bl && bl.mode !== "insufficient" ? bl.label : "Gathering",
              tone: bl?.mode === "sound_locked" ? "good" : bl?.mode === "note_watching" ? "warn" : "default",
              sub: prof?.sweet_spot_offset_ms != null ? `Sweet spot ${prof.sweet_spot_offset_ms} ms` : "Ear vs eye tracking",
            },
          ]}
        />
      </div>

      <div className="seg" role="tablist" aria-label="Offset analysis panes" style={{ alignSelf: "flex-start" }}>
        <button type="button" role="tab" aria-selected={pane === "coach"} className={pane === "coach" ? "on" : ""} onClick={() => setPane("coach")}>
          Recommendation &amp; tried offsets
        </button>
        <button type="button" role="tab" aria-selected={pane === "evidence"} className={pane === "evidence" ? "on" : ""} onClick={() => setPane("evidence")}>
          Evidence &amp; per-map audit ({r.n_charts})
        </button>
      </div>

      {pane === "coach" && (
        <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1.25fr) minmax(0, 1fr)" }}>
        {/* Left: Single calm, unified verdict card */}
        <div className="card">
          <div className="section-head">
            <h3>Offset coach</h3>
            <span className="grow" />
            {bl && bl.mode !== "insufficient" && (
              <span className={`chip ${bl.mode === "sound_locked" ? "on" : ""}`} style={{ color: beatLockColor }} title={bl.detail}>
                {bl.label}
              </span>
            )}
          </div>

          {/* Priority 1: Anti-chasing cooldown notice (never blocks manual Apply) */}
          {chasing?.active && (
            <div className="callout warn small" style={{ marginBottom: 14 }}>
              <div style={{ fontWeight: 600, marginBottom: 3 }}>Pause offset tweaks — let your ears settle</div>
              <div>{chasing.reasons[0]}</div>
              <div className="faint" style={{ marginTop: 4 }}>
                {chasing.hits_needed > 0 || chasing.charts_needed > 0
                  ? `Play ${chasing.hits_needed > 0 ? `${chasing.hits_needed} more hits` : "a few more runs"}${chasing.charts_needed > 0 ? ` across ${chasing.charts_needed} more chart(s)` : ""} at your current offset before adjusting again.`
                  : "Hold one offset for 24h to let the recommendation settle."}
              </div>
            </div>
          )}

          {/* Priority 2: Ear-vs-Eye Beat-Lock insight when note-watching */}
          {!chasing?.active && bl && bl.mode === "note_watching" && (
            <div className="callout warn small" style={{ marginBottom: 14 }}>
              <b style={{ fontWeight: 600 }}>Ear vs. Eye check:</b> {bl.detail}
            </div>
          )}
          {!chasing?.active && bl && bl.mode === "sound_locked" && (
            <div className="callout info small" style={{ marginBottom: 14 }}>
              <b style={{ fontWeight: 600 }}>Beat-lock confirmed:</b> {bl.detail}
            </div>
          )}

          {/* Primary Action Hero */}
          {osu ? (
            <div className="offset-hero">
              {r.recommended_change_ms != null && r.estimate ? (
                <>
                  <div className="faint small">Your average timing across {r.n_charts} osu!mania charts</div>
                  <div className="offset-target">
                    {Math.abs(r.estimate.estimate).toFixed(1)} ms {r.estimate.estimate > 0 ? "late" : "early"}
                  </div>
                  <div className="offset-from">
                    Move your osu! offset by about <span className="mono" style={{ color: "var(--pink)" }}>{Math.abs(r.recommended_change_ms)} ms</span> so
                    your average hit error moves towards 0.
                  </div>
                </>
              ) : (
                <div className="offset-target" style={{ fontSize: 30 }}>{r.estimate ? "Keep your current offset" : "Play a bit more first"}</div>
              )}
              <div className="faint xs" style={{ marginTop: 10 }}>
                osu!lazer: Settings → Audio → Offset adjustment ("Calibrate using last play" does this for you). osu!stable: Options → Audio →
                Universal offset. RhythmSync never edits osu!'s settings.
              </div>
            </div>
          ) : lever === "visual_offset" && prof?.visual_offset_suggested_ms != null ? (
            <div className="offset-hero">
              <div className="faint small">Suggested <b style={{ color: "var(--text)" }}>Visual Offset</b> (keeps music in place)</div>
              <div className="offset-target">{prof.visual_offset_suggested_ms} ms</div>
              <div className="offset-from">
                currently <span className="mono">{prof.visual_offset_current_ms ?? 0} ms</span> · change by{" "}
                <span className="mono" style={{ color: "var(--pink)" }}>
                  {prof.visual_offset_change_ms! > 0 ? "+" : ""}{prof.visual_offset_change_ms} ms
                </span>
              </div>
              {prof.visual_offset_reason && <div className="muted small" style={{ marginTop: 8 }}>{prof.visual_offset_reason}</div>}
              <div className="row wrap" style={{ justifyContent: "center", marginTop: 12, gap: 8 }}>
                <button className="btn primary small" disabled={applying} onClick={() => applySetting("VisualOffset", prof.visual_offset_suggested_ms!)}>
                  {applying ? "Applying…" : `Try VisualOffset = ${prof.visual_offset_suggested_ms} ms`}
                </button>
                {prof.sweet_spot_offset_ms != null && prof.sweet_spot_offset_ms !== r.current_offset_ms && (
                  <button className="btn small" disabled={applying} onClick={() => applySetting("GlobalAudioOffset", prof.sweet_spot_offset_ms!)}>
                    Restore best Global ({prof.sweet_spot_offset_ms} ms)
                  </button>
                )}
              </div>
            </div>
          ) : lever === "global_offset" && r.recommended_offset_ms != null && r.current_offset_ms != null ? (
            <div className="offset-hero">
              <div className="faint small">Recommended <b style={{ color: "var(--text)" }}>Global Audio Offset</b></div>
              <div className="offset-target">{r.recommended_offset_ms} ms</div>
              <div className="offset-from">
                currently <span className="mono">{r.current_offset_ms} ms</span> · change by{" "}
                <span className="mono" style={{ color: "var(--pink)" }}>
                  {r.recommended_change_ms! > 0 ? "+" : ""}{r.recommended_change_ms} ms
                </span>{" "}
                ({r.recommended_change_ms! > 0 ? "raise it" : "lower it"})
              </div>
              <div className="row" style={{ justifyContent: "center", marginTop: 12 }}>
                <button className="btn primary small" disabled={applying} onClick={() => applySetting("GlobalAudioOffset", r.recommended_offset_ms!)}>
                  {applying ? "Applying…" : `Apply ${r.recommended_offset_ms} ms to quaver.cfg (auto-backup)`}
                </button>
              </div>
            </div>
          ) : (
            <div className="offset-hero">
              <div className="offset-target" style={{ fontSize: 30 }}>
                {chasing?.active ? "Hold steady for now" : r.estimate ? "Keep your current offset" : "Play a bit more first"}
              </div>
              <div className="offset-from">
                {r.current_offset_ms != null ? (
                  <>Current Global Audio Offset: <span className="mono">{r.current_offset_ms} ms</span>{prof?.visual_offset_current_ms ? ` · Visual: ${prof.visual_offset_current_ms} ms` : ""}</>
                ) : (
                  "Quaver's settings weren't found."
                )}
              </div>
              {chasing?.active && hasGlobalRec && (
                <div className="faint xs" style={{ marginTop: 8 }}>
                  Current cross-chart data points to <span className="mono" style={{ color: "var(--text)" }}>{r.recommended_offset_ms} ms</span> ({r.recommended_change_ms! > 0 ? "+" : ""}{r.recommended_change_ms} ms).
                </div>
              )}
              <div className="row wrap" style={{ justifyContent: "center", marginTop: 12, gap: 8 }}>
                {prof?.sweet_spot_offset_ms != null && prof.sweet_spot_offset_ms !== r.current_offset_ms && (
                  <button className="btn primary small" disabled={applying} onClick={() => applySetting("GlobalAudioOffset", prof.sweet_spot_offset_ms!)}>
                    Restore cleanest tried offset ({prof.sweet_spot_offset_ms} ms)
                  </button>
                )}
                {chasing?.active && hasGlobalRec && (
                  <button className="btn small" disabled={applying} onClick={() => applySetting("GlobalAudioOffset", r.recommended_offset_ms!)}>
                    {applying ? "Applying…" : `Apply ${r.recommended_offset_ms} ms anyway`}
                  </button>
                )}
              </div>
            </div>
          )}

          {conflict && <QuaverSettingPrompt conflict={conflict} onDone={() => setConflict(null)} />}

          {r.estimate && (
            <p className="growth-sentence" style={{ marginTop: 16, marginBottom: 4 }}>
              At your current offset your hits average <b>{Math.abs(r.estimate.estimate).toFixed(0)} ms {r.estimate.estimate < 0 ? "early" : "late"}</b> across {r.n_charts} charts ({r.n_hits} hits).
            </p>
          )}
          {data.scroll_confound && (
            <div className="faint small" style={{ marginTop: 6 }}>
              <b>Scroll note:</b> {data.scroll_confound}
            </div>
          )}
          <div className="faint small" style={{ marginTop: 10 }}>
            Audio-locked timing is typically steadier than visual-only tapping (Repp &amp; Su 2013). Quaver and osu!lazer use different platform clocks and opposite per-map offset signs — never copy offsets between games.
          </div>
        </div>

        {/* Right: Empirical Offset Sweet-Spot History */}
        <div className="card">
          <div className="section-head">
            <h3>Offsets you’ve tried</h3>
            <span className="grow" />
            {prof?.sweet_spot_offset_ms != null && (
              <span className="chip on" style={{ color: "var(--green)" }}>
                Sweet spot: {prof.sweet_spot_offset_ms} ms
              </span>
            )}
          </div>
          {!prof || prof.buckets.length === 0 ? (
            <div className="muted small">Play at your current Quaver offset and RhythmSync will track bias and spread across every offset you test.</div>
          ) : (
            <>
              <table className="table">
                <thead>
                  <tr>
                    <th>Offset</th>
                    <th className="r">Plays</th>
                    <th className="r">Median</th>
                    <th className="r">Spread</th>
                    <th className="r" />
                  </tr>
                </thead>
                <tbody>
                  {prof.buckets.slice(0, 6).map((b) => (
                    <tr key={`${b.offset_ms}-${b.verified ? "v" : "a"}`}>
                      <td className="mono small">
                        <b>{b.offset_ms > 0 ? "+" : ""}{b.offset_ms} ms</b>{" "}
                        {b.is_sweet_spot && <span className="chip on" style={{ color: "var(--green)", padding: "1px 6px", fontSize: 10 }}>Best</span>}
                        {b.is_current && <span className="chip" style={{ padding: "1px 6px", fontSize: 10 }}>Now</span>}
                        {!b.verified && <span className="faint" style={{ fontSize: 11 }}> (older)</span>}
                      </td>
                      <td className="r mono small">{b.n_plays}</td>
                      <td className="r mono small">{fmtMs(b.median_bias_ms)}</td>
                      <td className="r mono small">{b.median_mad_ms != null ? `${b.median_mad_ms.toFixed(1)} ms` : "—"}</td>
                      <td className="r">
                        {b.verified && !b.is_current && (
                          <button
                            className="btn ghost small"
                            style={{ padding: "2px 7px", fontSize: 11 }}
                            disabled={applying}
                            onClick={() => applySetting("GlobalAudioOffset", b.offset_ms)}
                          >
                            Use
                          </button>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <div className="faint small" style={{ marginTop: 8 }}>
                Ranked on verified snapshot plays (≥ 3 plays, ≥ 150 hits) by closeness to 0 ms and timing spread (ties stay on your current offset to prevent chasing).
              </div>
            </>
          )}
        </div>
      </div>

      )}

      {pane === "evidence" && (
        <div className="stack" style={{ gap: 16 }}>
          {r.estimate && (
            <div className="card flat">
              <div className="section-head"><h3>Confidence interval &amp; validation</h3><span className="grow" /><KindTag k="measured" /></div>
              <CiTrack ci={r.estimate} span={Math.max(20, Math.abs(r.estimate.lo) * 1.25, Math.abs(r.estimate.hi) * 1.25)} badWhen="never" />
              <div className="faint small" style={{ marginBottom: 10 }}>Typical timing error across charts (− = early). Dot = median of chart medians, bar = 95% CI.</div>
              {r.reasons.map((x, i) => <p key={i} className="small" style={{ margin: "0 0 6px" }}>{x}</p>)}
              {r.caveats.length > 0 && <div className="callout small" style={{ marginTop: 8 }}>{r.caveats.map((x, i) => <div key={i}>{x}</div>)}</div>}
              {(r.off_mapped_charts?.length ?? 0) > 0 && (
                <div className="small" style={{ marginTop: 10 }}>
                  <strong>Probably mapped off, not you:</strong>{" "}
                  {r.off_mapped_charts!.map((c) => `${c.label} (${fmtMs(c.median)})`).join(" · ")}. These don't move the recommendation;
                  use the per-map local offsets below if they bother you.
                </div>
              )}
            </div>
          )}

          <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1fr)" }}>
            {bands.length > 0 && (
              <div className="card flat">
                <div className="section-head">
                  <h3>Scroll speed vs. timing bias (at current offset)</h3>
                  <span className="grow" />
                  {data.current_scroll_speed_4k != null && <span className="chip on">Now {(data.current_scroll_speed_4k / 10).toFixed(1)}</span>}
                </div>
                <ScrollSpeedProfileChart bands={bands} />
                <div className="faint small" style={{ marginTop: 6 }}>
                  Measured at your current offset only so offset changes don’t masquerade as a scroll effect.
                </div>
              </div>
            )}

            <div className="card flat">
              <div className="section-head"><h3>How Quaver’s auto-offset differs</h3><span className="grow" /><KindTag k="observation" /></div>
              <p className="small muted" style={{ margin: "0 0 10px" }}>
                Quaver’s built-in offset wizard takes the raw <b>mean</b> of one run. RhythmSync uses equal-weighted per-chart medians, leave-one-chart-out checks, and verified snapshot diffs.
              </p>
              {qCmp && (
                <div className="compare-tile">
                  <div className="faint small">On your latest run ({qCmp.latest_chart} · {qCmp.n_hits} hits)</div>
                  <div className="row" style={{ justifyContent: "space-between", marginTop: 6 }}>
                    <span className="small">Quaver single-run mean</span>
                    <span className="mono small">
                      {qCmp.quaver_suggested_offset_ms != null ? `${qCmp.quaver_suggested_offset_ms} ms` : `${qCmp.quaver_suggested_change_ms > 0 ? "+" : ""}${qCmp.quaver_suggested_change_ms} ms`}
                      <span className="faint"> (mean {fmtMs(qCmp.mean_error_ms)})</span>
                    </span>
                  </div>
                  <div className="row" style={{ justifyContent: "space-between", marginTop: 4 }}>
                    <span className="small">RhythmSync cross-chart</span>
                    <span className="mono small" style={{ color: "var(--j-great)", fontWeight: 600 }}>
                      {lever === "global_offset" && r.recommended_offset_ms != null
                        ? `${r.recommended_offset_ms} ms`
                        : lever === "visual_offset" && prof?.visual_offset_suggested_ms != null
                          ? `Visual ${prof.visual_offset_suggested_ms} ms`
                          : "Hold current"}
                      {r.estimate && <span className="faint" style={{ fontWeight: 400 }}> (median {fmtMs(r.estimate.estimate)})</span>}
                    </span>
                  </div>
                </div>
              )}
            </div>
          </div>

          <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1fr)" }}>
            <div className="card flat">
              <div className="section-head"><h3>Per-chart global evidence</h3><span className="grow" /><span className="faint small">{r.n_charts} charts · {r.n_hits} hits</span></div>
              <div className="stats-row">
                <div className="stat"><div className="v">{r.n_charts}</div><div className="l">charts</div></div>
                <div className="stat"><div className="v">{r.n_hits}</div><div className="l">note heads</div></div>
                <div className="stat"><div className="v">{r.sign_agreement != null ? `${Math.round(r.sign_agreement * 100)}%` : "—"}</div><div className="l">agreeing</div></div>
              </div>
              {r.held_out_before != null && (
                <p className="small muted" style={{ marginTop: 10 }}>
                  Leave-one-chart-out check: held-out median error {fmtNum(r.held_out_before)} ms → {fmtNum(r.held_out_after)} ms.
                </p>
              )}
              <table className="table" style={{ marginTop: 8 }}>
                <thead><tr><th>Chart</th><th className="r">Hits</th><th className="r">Median</th></tr></thead>
                <tbody>{r.per_chart.map((c) => <tr key={c.chart_id}><td className="small">{c.label}</td><td className="r mono">{c.n}</td><td className="r mono">{fmtMs(c.median)}</td></tr>)}</tbody>
              </table>
              <div className="faint small" style={{ marginTop: 10 }}>
                Excluded from global: {data.excluded_local_offset} plays with non-zero map Local/Online offset{data.other_offset_plays > 0 ? `, ${data.other_offset_plays} at other offsets` : ""}.
                {data.assumed_offset_plays > 0 && ` ${data.assumed_offset_plays} older plays pre-date settings snapshots.`}
              </div>
            </div>

            <div className="card flat">
              <div className="section-head"><h3>Per-map Local Offset audit</h3><span className="grow" /><span className="faint small">maps off ≥ 8 ms from baseline</span></div>
              {bl?.mode === "note_watching" ? (
                <div className="muted small">
                  Paused while hits are following visual notes — per-map Local Offset moves notes and judgements together in Quaver, so it won’t help until your hits track the audio.
                </div>
              ) : localAudit.length === 0 ? (
                <div className="muted small">All played maps agree closely with your global timing — no individual Local Offset tweaks needed.</div>
              ) : (
                <>
                  <div className="faint small" style={{ marginBottom: 8 }}>
                    In Quaver, press <span className="kbd">+</span> / <span className="kbd">-</span> on a song to adjust its individual Local Offset without disturbing your global offset.
                  </div>
                  <table className="table">
                    <thead><tr><th>Chart</th><th className="r">Median</th><th className="r">Current Local</th><th className="r">Suggested Local</th></tr></thead>
                    <tbody>
                      {localAudit.map((m) => (
                        <tr key={m.chart_id}>
                          <td className="small">{m.label}</td>
                          <td className="r mono">{fmtMs(m.median_ms)}</td>
                          <td className="r mono faint">{m.current_local_offset_ms > 0 ? "+" : ""}{m.current_local_offset_ms} ms</td>
                          <td className="r mono" style={{ color: "var(--pink)", fontWeight: 600 }}>{m.suggested_local_offset_ms > 0 ? "+" : ""}{m.suggested_local_offset_ms} ms</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </>
              )}
            </div>
          </div>

          {prof && prof.recent_changes.length > 0 && (
            <div className="card flat">
              <div className="section-head"><h3>Recent offset changes</h3><span className="grow" /><span className="faint small">captured automatically from quaver.cfg</span></div>
              <div className="stack" style={{ gap: 4 }}>
                {prof.recent_changes.map((c, i) => (
                  <div key={i} className="row small faint" style={{ justifyContent: "space-between" }}>
                    <span>
                      <b style={{ color: "var(--text)", fontWeight: 500 }}>{c.setting}</b>:{" "}
                      <span className="mono">{c.from_value} → {c.to_value} ms</span>
                      {c.hits_since_prev > 0 ? ` (after ${c.hits_since_prev} hits across ${c.charts_since_prev} chart${c.charts_since_prev === 1 ? "" : "s"})` : ""}
                    </span>
                    <span>{fmtDateTime(c.changed_at_ms)}</span>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

