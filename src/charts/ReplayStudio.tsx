// DAW-style Replay Studio workspace + Compact Replay Overview strip.
// All panels stay synchronised to the same playhead, brushed section range, and pattern filters.
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ErrorHistogram } from "./charts";
import type { TimelineFilter } from "./Timeline";
import { ILoop, IPause, IPlay, ISkipBack, ISkipFwd, IZoomIn, IZoomOut } from "../components/Icons";
import { type AnalysedEvent, type GameId, type SectionStats } from "../lib/api";
import { computeRangeStats } from "../lib/coach";
import { fmtMs, fmtNum, fmtTime, judgementLabel } from "../lib/format";

const J_COL: Record<string, string> = {
  marv: "#f1ecfb",
  perf: "#eccb83",
  great: "#8fd1a6",
  good: "#82b5e6",
  okay: "#be9ae8",
  miss: "#e68692",
};

const PATTERN_COLORS = ["#b8a1dd", "#8fd1a6", "#eccb83", "#dea6bd", "#8bc7d6", "#be9ae8"];

export function fmtPreciseTime(songMs: number, rate = 1): string {
  const sec = Math.max(0, songMs / Math.max(0.1, rate) / 1000);
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  const ms = Math.floor((sec - Math.floor(sec)) * 1000);
  return `${m}:${String(s).padStart(2, "0")}.${String(ms).padStart(3, "0")}`;
}

export interface StudioSelection {
  startMs: number;
  endMs: number;
}

export interface ReplayStudioProps {
  game?: GameId | null;
  events: AnalysedEvent[];
  sections: SectionStats[];
  patternRules: { bit: number; key: string; label: string; rule: string; tier?: "core" | "advanced"; category?: string }[];
  rate: number;
  windows: number[];
  keyCount: number;
  laneKeys: string[];
  playheadMs: number;
  onPlayheadChange: (ms: number) => void;
  selection: StudioSelection | null;
  onSelectionChange: (sel: StudioSelection | null) => void;
  selectedIdx: number | null;
  onSelectEvent: (idx: number | null) => void;
  filter: TimelineFilter;
  onFilterChange: (f: TimelineFilter) => void;
  onClipSection?: (startMs: number, endMs: number, label: string) => void;
  clipping?: boolean;
  hardestSection?: { start_ms: number; end_ms: number } | null;
}

export function ReplayStudio({
  game,
  events,
  sections,
  patternRules,
  rate,
  windows,
  keyCount,
  laneKeys,
  playheadMs,
  onPlayheadChange,
  selection,
  onSelectionChange,
  selectedIdx,
  onSelectEvent,
  filter,
  onFilterChange,
  onClipSection,
  clipping,
  hardestSection,
}: ReplayStudioProps) {
  const { songStart, songEnd } = useMemo(() => {
    if (events.length === 0) return { songStart: 0, songEnd: 1000 };
    let mn = Infinity;
    let mx = -Infinity;
    for (let i = 0; i < events.length; i++) {
      const t = events[i].target_ms;
      if (t < mn) mn = t;
      if (t > mx) mx = t;
    }
    return { songStart: Math.max(0, mn - 500), songEnd: Math.max(mn + 1000, mx + 800) };
  }, [events]);

  const songLen = Math.max(1000, songEnd - songStart);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState<number>(0.5);
  const [loopOn, setLoopOn] = useState<boolean>(true);
  const [zoom, setZoom] = useState<number>(1);
  const [viewStart, setViewStart] = useState<number>(songStart);
  const [laneMode, setLaneMode] = useState<"overlay" | "actual" | "expected">("overlay");
  const [stripLane, setStripLane] = useState<number | null>(null);
  const [onlyInSection, setOnlyInSection] = useState<boolean>(true);
  const [inspectorTab, setInspectorTab] = useState<"section" | "note">("section");

  // Keep viewStart clamped whenever zoom changes.
  const viewSpan = songLen / Math.max(1, zoom);
  const clampViewStart = useCallback(
    (vs: number, z = zoom) => {
      const span = songLen / Math.max(1, z);
      return Math.max(songStart, Math.min(songEnd - span, vs));
    },
    [songStart, songEnd, songLen, zoom],
  );
  const clampedViewStart = clampViewStart(viewStart);
  const viewEnd = clampedViewStart + viewSpan;

  // Auto-switch inspector to Note when an individual note is picked.
  useEffect(() => {
    if (selectedIdx != null) setInspectorTab("note");
  }, [selectedIdx]);

  // Smooth rAF playback loop synced to playheadMs.
  const playheadRef = useRef(playheadMs);
  playheadRef.current = playheadMs;
  useEffect(() => {
    if (!playing) return;
    let raf = 0;
    let last = performance.now();
    const tick = (now: number) => {
      const dt = Math.min(80, now - last);
      last = now;
      const advanceSongMs = dt * speed * rate;
      let next = playheadRef.current + advanceSongMs;
      if (loopOn && selection && selection.endMs > selection.startMs + 250) {
        if (next > selection.endMs || next < selection.startMs) next = selection.startMs;
      } else if (next >= songEnd) {
        next = songStart;
        setPlaying(false);
      }
      playheadRef.current = next;
      onPlayheadChange(next);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [playing, speed, rate, loopOn, selection, songStart, songEnd, onPlayheadChange]);

  // Keep playhead in view during zoomed playback.
  useEffect(() => {
    if (!playing || zoom <= 1.05) return;
    if (playheadMs < clampedViewStart || playheadMs > viewEnd - viewSpan * 0.08) {
      setViewStart(clampViewStart(playheadMs - viewSpan * 0.15));
    }
  }, [playing, playheadMs, zoom, clampedViewStart, viewEnd, viewSpan, clampViewStart]);

  const mistakes = useMemo(
    () =>
      events
        .map((e, i) => ({ e, i }))
        .filter(({ e }) => e.judgement === "miss" || (e.hit_error_ms != null && Math.abs(e.hit_error_ms) > windows[2] / rate)),
    [events, windows, rate],
  );

  const jumpMistake = useCallback(
    (dir: 1 | -1) => {
      if (mistakes.length === 0) return;
      const cur = selectedIdx == null ? -1 : mistakes.findIndex((m) => m.i === selectedIdx);
      const nextIdx =
        cur === -1
          ? dir === 1
            ? 0
            : mistakes.length - 1
          : (cur + dir + mistakes.length) % mistakes.length;
      const next = mistakes[nextIdx];
      onSelectEvent(next.i);
      onPlayheadChange(next.e.target_ms);
      if (zoom > 1.05) {
        setViewStart(clampViewStart(next.e.target_ms - viewSpan / 2));
      }
    },
    [mistakes, selectedIdx, onSelectEvent, onPlayheadChange, zoom, clampViewStart, viewSpan],
  );

  // Spacebar toggles play/pause inside Replay Studio (suspended when dialogs are open).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (document.querySelector('[role="dialog"]')) return;
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || tag === "BUTTON") return;
      if (e.code === "Space") {
        e.preventDefault();
        setPlaying((p) => !p);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        jumpMistake(1);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        jumpMistake(-1);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [jumpMistake]);

  const zoomToRange = (startMs: number, endMs: number, selectIt = false) => {
    const lo = Math.max(songStart, startMs);
    const hi = Math.min(songEnd, Math.max(lo + 1500, endMs));
    const pad = Math.max(1000, (hi - lo) * 0.18);
    const z = Math.min(16, Math.max(1, songLen / (hi - lo + pad * 2)));
    setZoom(z);
    setViewStart(clampViewStart(lo - pad, z));
    onPlayheadChange(lo);
    if (selectIt) onSelectionChange({ startMs: lo, endMs: hi });
  };

  const activeRange: StudioSelection = selection ?? { startMs: clampedViewStart, endMs: viewEnd };
  const clipSpanValid = Math.round(activeRange.endMs) - Math.round(activeRange.startMs) > 1000;
  const setRangeStartAtPlayhead = useCallback(() => {
    const start = Math.max(songStart, Math.min(songEnd, playheadMs));
    const curEnd = selection ? Math.max(songStart, Math.min(songEnd, selection.endMs)) : Math.min(songEnd, viewEnd);
    const end = curEnd > start ? curEnd : Math.min(songEnd, Math.max(start, Math.min(songEnd, start + 4000)));
    onSelectionChange({ startMs: start, endMs: end });
  }, [songStart, songEnd, playheadMs, selection, viewEnd, onSelectionChange]);
  const setRangeEndAtPlayhead = useCallback(() => {
    const end = Math.max(songStart, Math.min(songEnd, playheadMs));
    const curStart = selection ? Math.max(songStart, Math.min(songEnd, selection.startMs)) : Math.max(songStart, clampedViewStart);
    const start = curStart < end ? curStart : Math.max(songStart, Math.min(end, Math.max(songStart, end - 4000)));
    onSelectionChange({ startMs: start, endMs: end });
  }, [songStart, songEnd, playheadMs, selection, clampedViewStart, onSelectionChange]);
  const rangeStats = useMemo(
    () => computeRangeStats(events, activeRange.startMs, activeRange.endMs),
    [events, activeRange.startMs, activeRange.endMs],
  );

  // Pattern counts for filter checklist.
  const coreRules = useMemo(() => patternRules.filter((r) => r.tier !== "advanced"), [patternRules]);
  const patternCounts = useMemo(() => {
    const map = new Map<number, number>();
    for (const r of coreRules) map.set(r.bit, 0);
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      if (e.kind === "mine") continue;
      if (onlyInSection && (e.target_ms < activeRange.startMs || e.target_ms > activeRange.endMs)) continue;
      for (const r of coreRules) {
        if ((e.tags & r.bit) !== 0) map.set(r.bit, (map.get(r.bit) ?? 0) + 1);
      }
    }
    return map;
  }, [events, coreRules, onlyInSection, activeRange.startMs, activeRange.endMs]);

  const selectedEvent = selectedIdx != null ? events[selectedIdx] ?? null : null;

  return (
    <div className="studio-layout">
      <div className="studio-main">
        {/* DAW Transport Bar */}
        <div className="studio-transport" role="region" aria-label="Replay playback controls">
          <button
            type="button"
            className="btn ghost small"
            title="Previous mistake (←)"
            aria-label="Previous mistake"
            onClick={() => jumpMistake(-1)}
          >
            <ISkipBack />
          </button>
          <button
            type="button"
            className="studio-play-btn"
            aria-label={playing ? "Pause replay (Space)" : "Play replay (Space)"}
            title={playing ? "Pause (Space)" : "Play (Space)"}
            onClick={() => setPlaying((p) => !p)}
          >
            {playing ? <IPause width={16} height={16} /> : <IPlay width={16} height={16} />}
          </button>
          <button
            type="button"
            className="btn ghost small"
            title="Next mistake (→)"
            aria-label="Next mistake"
            onClick={() => jumpMistake(1)}
          >
            <ISkipFwd />
          </button>

          <span className="mono small" style={{ minWidth: 142 }}>
            {fmtPreciseTime(playheadMs, rate)} <span className="faint">/ {fmtPreciseTime(songEnd, rate)}</span>
          </span>

          <input
            type="range"
            className="studio-scrubber"
            aria-label="Replay playhead position"
            min={songStart}
            max={songEnd}
            step={10}
            value={Math.max(songStart, Math.min(songEnd, playheadMs))}
            onChange={(e) => onPlayheadChange(Number(e.target.value))}
          />

          <select
            className="input"
            aria-label="Playback speed"
            style={{ width: 78, minHeight: 30, padding: "4px 6px" }}
            value={speed}
            onChange={(e) => setSpeed(Number(e.target.value))}
          >
            <option value={0.25}>0.25×</option>
            <option value={0.5}>0.5×</option>
            <option value={0.75}>0.75×</option>
            <option value={1}>1.0×</option>
          </select>

          <button
            type="button"
            className={`btn small ${loopOn && selection ? "primary" : ""}`}
            aria-pressed={loopOn}
            title="Loop selected section during playback"
            onClick={() => setLoopOn((l) => !l)}
          >
            <ILoop />
            {selection ? `${fmtTime(selection.startMs, rate)}–${fmtTime(selection.endMs, rate)}` : "Loop"}
          </button>

          <button
            type="button"
            className="btn ghost small"
            title="Set practice section start at playhead"
            onClick={setRangeStartAtPlayhead}
          >
            [ Start
          </button>
          <button
            type="button"
            className="btn ghost small"
            title="Set practice section end at playhead"
            onClick={setRangeEndAtPlayhead}
          >
            End ]
          </button>
          {selection && (
            <button
              type="button"
              className="btn ghost small"
              title="Clear selected section"
              onClick={() => onSelectionChange(null)}
            >
              Clear
            </button>
          )}

          {onClipSection && (
            <button
              type="button"
              className="btn accent small"
              disabled={clipping || !clipSpanValid}
              title={
                clipSpanValid
                  ? `Create practice clip for ${fmtTime(activeRange.startMs, rate)}–${fmtTime(activeRange.endMs, rate)}`
                  : "Select more than 1.0 s of chart time to create a practice clip"
              }
              onClick={() =>
                onClipSection(
                  activeRange.startMs,
                  activeRange.endMs,
                  `Studio ${fmtTime(activeRange.startMs, rate)}–${fmtTime(activeRange.endMs, rate)}`,
                )
              }
            >
              {clipping ? "Clipping…" : "Practise section"}
            </button>
          )}
        </div>

        {/* Multi-Track Zoomable Timeline */}
        <div className="studio-timeline-panel">
          <div className="row wrap" style={{ marginBottom: 10, gap: 8 }}>
            <span className="eyebrow">Multi-track timeline</span>
            <span className="faint xs">Drag on the top ruler (or Shift+drag) to select a loop region · Scroll to zoom</span>
            <span className="spacer" />
            <div className="row" style={{ gap: 5 }}>
              <button
                type="button"
                className="btn ghost small"
                aria-label="Zoom out"
                onClick={() => {
                  const z = Math.max(1, zoom / 1.5);
                  setZoom(z);
                  setViewStart(clampViewStart(playheadMs - songLen / z / 2, z));
                }}
              >
                <IZoomOut />
              </button>
              <input
                type="range"
                aria-label="Timeline zoom"
                min={1}
                max={16}
                step={0.25}
                value={zoom}
                style={{ width: 92, accentColor: "var(--violet)" }}
                onChange={(e) => {
                  const z = Number(e.target.value);
                  setZoom(z);
                  setViewStart(clampViewStart(playheadMs - songLen / z / 2, z));
                }}
              />
              <button
                type="button"
                className="btn ghost small"
                aria-label="Zoom in"
                onClick={() => {
                  const z = Math.min(16, zoom * 1.5);
                  setZoom(z);
                  setViewStart(clampViewStart(playheadMs - songLen / z / 2, z));
                }}
              >
                <IZoomIn />
              </button>
              <button
                type="button"
                className={`chip ${zoom <= 1.05 ? "on" : ""}`}
                onClick={() => {
                  setZoom(1);
                  setViewStart(songStart);
                }}
              >
                Full
              </button>
              {hardestSection && (
                <button
                  type="button"
                  className="chip"
                  onClick={() => zoomToRange(Math.max(songStart, hardestSection.start_ms - 2000), hardestSection.end_ms + 4000, true)}
                >
                  Hardest
                </button>
              )}
              {selection && (
                <button
                  type="button"
                  className="chip on"
                  onClick={() => zoomToRange(selection.startMs, selection.endMs, false)}
                >
                  Fit loop
                </button>
              )}
              {selection && (
                <button type="button" className="btn ghost small" onClick={() => onSelectionChange(null)}>
                  Clear loop
                </button>
              )}
            </div>
          </div>

          <MultiTrackCanvas
            game={game}
            events={events}
            sections={sections}
            coreRules={coreRules}
            rate={rate}
            okayWindow={windows[4] ?? 127}
            viewStart={clampedViewStart}
            viewEnd={viewEnd}
            playheadMs={playheadMs}
            selection={selection}
            selectedIdx={selectedIdx}
            filter={filter}
            onPlayheadChange={onPlayheadChange}
            onSelectionChange={onSelectionChange}
            onSelectEvent={(idx) => {
              onSelectEvent(idx);
              if (idx != null && events[idx]) onPlayheadChange(events[idx].target_ms);
            }}
            onWheelZoom={(factor, anchorMs) => {
              const nextZ = Math.min(16, Math.max(1, zoom * factor));
              const nextSpan = songLen / nextZ;
              const frac = (anchorMs - clampedViewStart) / Math.max(1, viewSpan);
              setZoom(nextZ);
              setViewStart(clampViewStart(anchorMs - frac * nextSpan, nextZ));
            }}
          />

          <div className="legend" style={{ marginTop: 8 }}>
            <span><i style={{ background: "var(--violet)" }} />Density</span>
            <span><i style={{ background: "var(--j-marv)" }} />Marv</span>
            <span><i style={{ background: "var(--j-perf)" }} />Perf</span>
            <span><i style={{ background: "var(--j-great)" }} />Great</span>
            <span><i style={{ background: "var(--pink)" }} />Rolling median</span>
            <span><i style={{ background: "var(--red)" }} />Miss</span>
            <span className="spacer" />
            <span className="faint">
              <span className="kbd">Space</span> play/pause · <span className="kbd">←</span> <span className="kbd">→</span> mistakes
            </span>
          </div>
        </div>

        {/* Bottom 3-Panel Studio Deck */}
        <div className="studio-deck">
          {/* 1. Live 4K/7K Lane Highway */}
          <div className="card tight">
            <div className="row" style={{ marginBottom: 8, gap: 6 }}>
              <b style={{ fontSize: 13.5, fontWeight: 550 }}>Lane view ({keyCount}K)</b>
              <span className="spacer" />
              <div className="seg" style={{ padding: 2 }}>
                {(["overlay", "actual", "expected"] as const).map((m) => (
                  <button
                    key={m}
                    type="button"
                    style={{ padding: "2px 7px", minHeight: 22, fontSize: 11 }}
                    className={laneMode === m ? "on" : ""}
                    onClick={() => setLaneMode(m)}
                  >
                    {m === "overlay" ? "Both" : m === "actual" ? "Replay" : "Chart"}
                  </button>
                ))}
              </div>
            </div>
            <LaneHighway
              events={events}
              playheadMs={playheadMs}
              keyCount={keyCount}
              rate={rate}
              laneKeys={laneKeys}
              mode={laneMode}
              selectedIdx={selectedIdx}
            />
          </div>

          {/* 2. Expected vs Actual Input Strip */}
          <div className="card tight" style={{ display: "flex", flexDirection: "column" }}>
            <div className="row wrap" style={{ marginBottom: 8, gap: 6 }}>
              <b style={{ fontSize: 13.5, fontWeight: 550 }}>Expected vs. actual input</b>
              <span className="spacer" />
              <div className="row" style={{ gap: 4 }}>
                <button
                  type="button"
                  className={`chip ${stripLane == null ? "on" : ""}`}
                  style={{ fontSize: 11, padding: "1px 7px" }}
                  onClick={() => setStripLane(null)}
                >
                  All
                </button>
                {Array.from({ length: keyCount }, (_, i) => i + 1).map((lane) => (
                  <button
                    key={lane}
                    type="button"
                    className={`chip ${stripLane === lane ? "on" : ""}`}
                    style={{ fontSize: 11, padding: "1px 7px" }}
                    onClick={() => setStripLane(stripLane === lane ? null : lane)}
                  >
                    {laneKeys[lane - 1] ?? `L${lane}`}
                  </button>
                ))}
              </div>
            </div>

            <ExpectedActualStrip
              events={events}
              playheadMs={playheadMs}
              rate={rate}
              laneFilter={stripLane}
              onJumpTo={(ms) => onPlayheadChange(ms)}
            />

            <div className="stats-row" style={{ marginTop: "auto", paddingTop: 12, borderTop: "1px solid var(--line)" }}>
              <div className="stat">
                <div className="v" style={{ fontSize: 17 }}>{rangeStats.nEvents}</div>
                <div className="l">Section events</div>
              </div>
              <div className="stat">
                <div className="v" style={{ fontSize: 17, color: rangeStats.nMisses > 0 ? "var(--red)" : "var(--green)" }}>{rangeStats.nMisses}</div>
                <div className="l">Misses</div>
              </div>
              <div className="stat">
                <div className="v" style={{ fontSize: 17 }}>{rangeStats.medianMs != null ? fmtMs(rangeStats.medianMs) : "—"}</div>
                <div className="l">Section median</div>
              </div>
              <div className="stat">
                <div className="v" style={{ fontSize: 17 }}>{rangeStats.madMs != null ? `${fmtNum(rangeStats.madMs)} ms` : "—"}</div>
                <div className="l">Section spread</div>
              </div>
            </div>
          </div>

          {/* 3. Pattern & Event Filters */}
          <div className="card tight">
            <div className="row" style={{ marginBottom: 8 }}>
              <b style={{ fontSize: 13.5, fontWeight: 550 }}>Filters</b>
              <span className="spacer" />
              <label className="row xs faint" style={{ gap: 5, cursor: "pointer" }}>
                <input type="checkbox" checked={onlyInSection} onChange={(e) => setOnlyInSection(e.target.checked)} />
                In section
              </label>
            </div>
            <div className="row wrap" style={{ gap: 5, marginBottom: 10 }}>
              <button
                type="button"
                className={`chip ${filter.heads ? "on" : ""}`}
                onClick={() => onFilterChange({ ...filter, heads: !filter.heads })}
              >
                Heads
              </button>
              <button
                type="button"
                className={`chip ${filter.releases ? "on" : ""}`}
                onClick={() => onFilterChange({ ...filter, releases: !filter.releases })}
              >
                LN releases
              </button>
              <button
                type="button"
                className={`chip ${filter.onlyMisses ? "on" : ""}`}
                onClick={() => onFilterChange({ ...filter, onlyMisses: !filter.onlyMisses })}
              >
                Misses
              </button>
            </div>
            <div style={{ maxHeight: 172, overflowY: "auto" }}>
              {coreRules.map((r, idx) => {
                const count = patternCounts.get(r.bit) ?? 0;
                const active = filter.tagBit === r.bit;
                return (
                  <label key={r.bit} className="pattern-filter-row">
                    <input
                      type="checkbox"
                      checked={active}
                      onChange={() => onFilterChange({ ...filter, heads: true, tagBit: active ? null : r.bit })}
                    />
                    <span
                      style={{
                        width: 7,
                        height: 7,
                        borderRadius: "50%",
                        background: PATTERN_COLORS[idx % PATTERN_COLORS.length],
                        flex: "none",
                      }}
                    />
                    <span className="ellipsis" style={{ flex: 1 }}>{r.label}</span>
                    <span className="mono faint xs">{count}</span>
                  </label>
                );
              })}
            </div>
          </div>
        </div>
      </div>

      {/* Docked Right Inspector */}
      <aside className="studio-inspector" aria-label="Section and note inspector">
        <div className="seg" style={{ width: "100%", marginBottom: 12 }}>
          <button
            type="button"
            style={{ flex: 1, justifyContent: "center" }}
            className={inspectorTab === "section" ? "on" : ""}
            onClick={() => setInspectorTab("section")}
          >
            Section
          </button>
          <button
            type="button"
            style={{ flex: 1, justifyContent: "center" }}
            className={inspectorTab === "note" ? "on" : ""}
            onClick={() => setInspectorTab("note")}
          >
            Note {selectedEvent ? `#${selectedEvent.note_index}` : ""}
          </button>
        </div>

        {inspectorTab === "section" ? (
          <div className="stack" style={{ gap: 12 }}>
            <div>
              <div className="eyebrow">{selection ? "Selected loop" : "Visible window"}</div>
              <div className="mono" style={{ fontSize: 15, fontWeight: 600, marginTop: 3 }}>
                {fmtPreciseTime(activeRange.startMs, rate)} – {fmtPreciseTime(activeRange.endMs, rate)}
              </div>
              <div className="faint xs">
                {((activeRange.endMs - activeRange.startMs) / Math.max(0.1, rate) / 1000).toFixed(1)} s duration
              </div>
            </div>

            <div className="grid" style={{ gridTemplateColumns: "1fr 1fr", gap: 10 }}>
              <div className="card flat tight">
                <div className="faint xs">Section accuracy</div>
                <div className="mono" style={{ fontSize: 18, fontWeight: 600 }}>
                  {rangeStats.nEvents > 0 ? `${rangeStats.accuracy.toFixed(1)}%` : "—"}
                </div>
                {rangeStats.nEvents === 0 && <div className="faint xs">No judged events</div>}
              </div>
              <div className="card flat tight">
                <div className="faint xs">Early / late</div>
                <div className="mono" style={{ fontSize: 18, fontWeight: 600 }}>
                  {rangeStats.nHits > 0 ? `${Math.round(rangeStats.earlyPct)}% / ${Math.round(rangeStats.latePct)}%` : "—"}
                </div>
              </div>
              <div className="card flat tight">
                <div className="faint xs">Median error</div>
                <div className="mono" style={{ fontSize: 16, fontWeight: 600 }}>
                  {rangeStats.medianMs != null ? fmtMs(rangeStats.medianMs) : "—"}
                </div>
              </div>
              <div className="card flat tight">
                <div className="faint xs">Spread (MAD)</div>
                <div className="mono" style={{ fontSize: 16, fontWeight: 600 }}>
                  {rangeStats.madMs != null ? `${fmtNum(rangeStats.madMs)} ms` : "—"}
                </div>
              </div>
            </div>

            <div>
              <div className="faint xs" style={{ marginBottom: 4 }}>Section timing distribution ({rangeStats.nHits} heads)</div>
              <ErrorHistogram
                h={rangeStats.histogram}
                windows={windows}
                median={rangeStats.medianMs ?? undefined}
                height={118}
                rate={rate}
              />
            </div>

            <div>
              <div className="faint xs" style={{ marginBottom: 6 }}>Top patterns in section</div>
              <div className="stack" style={{ gap: 6 }}>
                {coreRules
                  .map((r, idx) => ({ r, idx, n: patternCounts.get(r.bit) ?? 0 }))
                  .filter((x) => x.n > 0)
                  .sort((a, b) => b.n - a.n)
                  .slice(0, 4)
                  .map(({ r, idx, n }) => {
                    const pct = Math.min(100, (n / Math.max(1, rangeStats.nEvents)) * 100);
                    return (
                      <div key={r.bit}>
                        <div className="row xs" style={{ justifyContent: "space-between", marginBottom: 3 }}>
                          <span>{r.label}</span>
                          <span className="mono faint">{n} ({pct.toFixed(0)}%)</span>
                        </div>
                        <div className="attr-track">
                          <i style={{ width: `${pct}%`, background: PATTERN_COLORS[idx % PATTERN_COLORS.length] }} />
                        </div>
                      </div>
                    );
                  })}
              </div>
            </div>

            {onClipSection && (
              <button
                type="button"
                className="btn primary"
                disabled={clipping}
                style={{ width: "100%" }}
                onClick={() =>
                  onClipSection(
                    activeRange.startMs,
                    activeRange.endMs,
                    `Section ${fmtTime(activeRange.startMs, rate)}–${fmtTime(activeRange.endMs, rate)}`,
                  )
                }
              >
                {clipping ? "Building clip…" : "Clip & practise section in Quaver"}
              </button>
            )}
          </div>
        ) : selectedEvent ? (
          <div className="stack" style={{ gap: 10 }}>
            <div className="row" style={{ justifyContent: "space-between" }}>
              <span className="eyebrow">Selected note</span>
              <div className="row" style={{ gap: 4 }}>
                <button type="button" className="btn ghost small" onClick={() => jumpMistake(-1)} title="Prev mistake">‹</button>
                <span className="faint xs">{mistakes.length} mistakes</span>
                <button type="button" className="btn ghost small" onClick={() => jumpMistake(1)} title="Next mistake">›</button>
              </div>
            </div>
            <div className="kv-list">
              <div className="kv-row"><span className="kv-label">Time</span><span className="kv-val">{fmtPreciseTime(selectedEvent.target_ms, rate)}</span></div>
              <div className="kv-row">
                <span className="kv-label">Lane</span>
                <span className="kv-val">
                  Lane {selectedEvent.lane}{laneKeys[selectedEvent.lane - 1] ? ` (${laneKeys[selectedEvent.lane - 1]})` : ""}
                </span>
              </div>
              <div className="kv-row"><span className="kv-label">Type</span><span className="kv-val">{selectedEvent.kind === "release" ? "LN release" : "Note head"}</span></div>
              <div className="kv-row">
                <span className="kv-label">Judgement</span>
                <span className="kv-val" style={{ color: J_COL[selectedEvent.judgement] }}>{judgementLabel(selectedEvent.judgement, game)}</span>
              </div>
              <div className="kv-row">
                <span className="kv-label">Hit error</span>
                <span className="kv-val">{selectedEvent.hit_error_ms != null ? fmtMs(selectedEvent.hit_error_ms) : "—"}</span>
              </div>
              <div className="kv-row"><span className="kv-label">Local density</span><span className="kv-val">{fmtNum(selectedEvent.local_nps)} nps</span></div>
            </div>

            {selectedEvent.miss_kind && (
              <div className="callout warn xs">
                {{
                  no_input: "No key press arrived inside the judgement window.",
                  early_press: "Pressed too early: inside the miss window before Okay.",
                  early_release: "Long note released before its release window opened.",
                  held_too_long: "Held past the release window (LN-miss judgement).",
                }[selectedEvent.miss_kind]}
              </div>
            )}

            <div className="row wrap" style={{ gap: 5 }}>
              {patternRules
                .filter((r) => (selectedEvent.tags & r.bit) !== 0)
                .map((r) => (
                  <button
                    key={r.bit}
                    type="button"
                    className={`chip ${filter.tagBit === r.bit ? "on" : ""}`}
                    onClick={() => onFilterChange({ ...filter, heads: true, tagBit: filter.tagBit === r.bit ? null : r.bit })}
                  >
                    {r.label}
                  </button>
                ))}
            </div>

            {onClipSection && (
              <button
                type="button"
                className="btn small"
                disabled={clipping}
                style={{ width: "100%" }}
                onClick={() =>
                  onClipSection(
                    Math.max(0, selectedEvent.target_ms - 8000),
                    selectedEvent.target_ms + 12000,
                    `Around ${fmtTime(selectedEvent.target_ms, rate)}`,
                  )
                }
              >
                {clipping ? "Clipping…" : "Clip 20s around this note → Quaver"}
              </button>
            )}
          </div>
        ) : (
          <div className="muted small" style={{ padding: "12px 0" }}>
            Click any note dot on the timeline, or press <span className="kbd">←</span> / <span className="kbd">→</span> to step through mistakes.
          </div>
        )}
      </aside>
    </div>
  );
}

/* ==========================================================================
   Multi-Track Zoomable Timeline Canvas
   Tracks: Ruler + Density + Hit Error (with drift line) + Misses + Patterns
   ========================================================================== */
const MultiTrackCanvas = memo(function MultiTrackCanvas({
  game,
  events,
  sections,
  coreRules,
  rate,
  okayWindow,
  viewStart,
  viewEnd,
  playheadMs,
  selection,
  selectedIdx,
  filter,
  onPlayheadChange,
  onSelectionChange,
  onSelectEvent,
  onWheelZoom,
}: {
  game?: GameId | null;
  events: AnalysedEvent[];
  sections: SectionStats[];
  coreRules: { bit: number; key: string; label: string }[];
  rate: number;
  okayWindow: number;
  viewStart: number;
  viewEnd: number;
  playheadMs: number;
  selection: StudioSelection | null;
  selectedIdx: number | null;
  filter: TimelineFilter;
  onPlayheadChange: (ms: number) => void;
  onSelectionChange: (sel: StudioSelection | null) => void;
  onSelectEvent: (idx: number | null) => void;
  onWheelZoom: (factor: number, anchorMs: number) => void;
}) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [w, setW] = useState(900);
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);
  const dragRef = useRef<{ active: boolean; anchorMs: number; mode: "select" | "scrub" }>({
    active: false,
    anchorMs: 0,
    mode: "scrub",
  });

  const height = 278;
  const padL = 78;
  const padR = 14;
  const rulerH = 22;
  const densityTop = rulerH + 4;
  const densityH = 38;
  const errTop = densityTop + densityH + 8;
  const errH = 134;
  const missTop = errTop + errH + 6;
  const missH = 22;
  const patTop = missTop + missH + 6;
  const patH = 22;

  const span = Math.ceil((okayWindow * 1.4) / rate / 10) * 10 + 10;
  const plotW = Math.max(80, w - padL - padR);
  const viewSpan = Math.max(1, viewEnd - viewStart);

  const sx = useCallback((ms: number) => padL + ((ms - viewStart) / viewSpan) * plotW, [padL, viewStart, viewSpan, plotW]);
  const xToMs = useCallback((x: number) => viewStart + ((x - padL) / plotW) * viewSpan, [viewStart, padL, plotW, viewSpan]);
  const sy = useCallback(
    (err: number) => errTop + (0.5 - Math.max(-span, Math.min(span, err)) / (2 * span)) * errH,
    [errTop, errH, span],
  );

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => {
      const next = Math.max(320, Math.round(entry.contentRect.width));
      setW((prev) => (prev === next ? prev : next));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const visibleIdx = useMemo(() => {
    const out: number[] = [];
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      if (e.kind === "mine") continue;
      if (e.target_ms < viewStart - 200 || e.target_ms > viewEnd + 200) continue;
      if (e.kind === "head" && !filter.heads) continue;
      if (e.kind === "release" && !filter.releases) continue;
      if (filter.lane != null && e.lane !== filter.lane) continue;
      if (filter.tagBit != null && (e.tags & filter.tagBit) === 0) continue;
      if (filter.onlyMisses && e.judgement !== "miss") continue;
      out.push(i);
    }
    return out;
  }, [events, viewStart, viewEnd, filter]);

  // Draw full multi-track timeline.
  useEffect(() => {
    const c = canvasRef.current;
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    c.width = Math.round(w * dpr);
    c.height = Math.round(height * dpr);
    const g = c.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, height);

    // Track lane backgrounds
    g.fillStyle = "rgba(18, 17, 22, 0.72)";
    g.fillRect(padL, densityTop, plotW, height - densityTop - 4);

    // Track separators & left labels
    const tracks: [string, number, number][] = [
      ["Density", densityTop, densityH],
      ["Error (ms)", errTop, errH],
      ["Misses", missTop, missH],
      ["Patterns", patTop, patH],
    ];
    g.font = '11px "Geist Variable", "Geist", system-ui, sans-serif';
    g.textAlign = "right";
    for (const [label, top, h] of tracks) {
      g.fillStyle = "#9289a1";
      g.fillText(label, padL - 10, top + h / 2 + 4);
      g.strokeStyle = "rgba(238,234,243,0.06)";
      g.beginPath();
      g.moveTo(padL, top + h + 3);
      g.lineTo(w - padR, top + h + 3);
      g.stroke();
    }

    // Time ruler ticks
    g.fillStyle = "#9289a1";
    g.font = '10.5px "Geist Mono Variable", "Geist Mono", ui-monospace, monospace';
    g.textAlign = "center";
    const tickCount = Math.max(4, Math.min(12, Math.floor(plotW / 90)));
    for (let i = 0; i <= tickCount; i++) {
      const ms = viewStart + (viewSpan * i) / tickCount;
      const x = sx(ms);
      g.strokeStyle = "rgba(238,234,243,0.06)";
      g.beginPath();
      g.moveTo(x, rulerH);
      g.lineTo(x, height - 4);
      g.stroke();
      g.fillText(fmtTime(ms, rate), x, 14);
    }

    // Clip drawing to plot horizontal bounds
    g.save();
    g.beginPath();
    g.rect(padL, rulerH, plotW, height - rulerH);
    g.clip();

    // Brushed loop selection region
    if (selection) {
      const x0 = sx(selection.startMs);
      const x1 = sx(selection.endMs);
      g.fillStyle = "rgba(222, 166, 189, 0.11)";
      g.fillRect(x0, rulerH, Math.max(2, x1 - x0), height - rulerH - 4);
      g.strokeStyle = "rgba(222, 166, 189, 0.72)";
      g.lineWidth = 1.4;
      g.beginPath();
      g.moveTo(x0, rulerH);
      g.lineTo(x0, height - 4);
      g.moveTo(x1, rulerH);
      g.lineTo(x1, height - 4);
      g.stroke();
    }

    // Track 1: Density bars (binned from visible events for high resolution when zoomed)
    const nBins = Math.max(24, Math.min(140, Math.floor(plotW / 7)));
    const binW = plotW / nBins;
    const dens = new Array<number>(nBins).fill(0);
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      if (e.kind !== "head") continue;
      if (e.target_ms < viewStart || e.target_ms > viewEnd) continue;
      const b = Math.min(nBins - 1, Math.floor(((e.target_ms - viewStart) / viewSpan) * nBins));
      if (b >= 0) dens[b]++;
    }
    let maxD = 1;
    for (let i = 0; i < nBins; i++) if (dens[i] > maxD) maxD = dens[i];
    g.fillStyle = "rgba(184, 161, 221, 0.52)";
    for (let i = 0; i < nBins; i++) {
      if (dens[i] === 0) continue;
      const bh = (dens[i] / maxD) * (densityH - 4);
      g.fillRect(padL + i * binW + 1, densityTop + densityH - bh, Math.max(1.5, binW - 2), bh);
    }

    // Track 2: Zero line + ±half grid + notes + rolling median trend
    g.lineWidth = 1;
    for (const v of [-span / 2, 0, span / 2]) {
      const y = sy(v);
      g.strokeStyle = v === 0 ? "rgba(238,234,243,0.22)" : "rgba(238,234,243,0.06)";
      g.beginPath();
      g.moveTo(padL, y);
      g.lineTo(w - padR, y);
      g.stroke();
    }

    // Rolling median line
    const rollBins = 48;
    const rollVals: number[][] = Array.from({ length: rollBins }, () => []);
    for (let k = 0; k < visibleIdx.length; k++) {
      const e = events[visibleIdx[k]];
      if (e.kind !== "head" || e.judgement === "miss" || e.hit_error_ms == null) continue;
      const b = Math.min(rollBins - 1, Math.max(0, Math.floor(((e.target_ms - viewStart) / viewSpan) * rollBins)));
      rollVals[b].push(e.hit_error_ms);
    }
    g.strokeStyle = "rgba(222, 166, 189, 0.78)";
    g.lineWidth = 1.6;
    g.beginPath();
    let started = false;
    for (let b = 0; b < rollBins; b++) {
      const arr = rollVals[b];
      if (arr.length < 2) continue;
      arr.sort((a, c) => a - c);
      const med = arr[Math.floor(arr.length / 2)];
      const rx = padL + ((b + 0.5) / rollBins) * plotW;
      const ry = sy(med);
      if (!started) { g.moveTo(rx, ry); started = true; }
      else g.lineTo(rx, ry);
    }
    g.stroke();

    // Notes scatter + Track 3 misses
    for (let k = 0; k < visibleIdx.length; k++) {
      const idx = visibleIdx[k];
      const e = events[idx];
      const x = sx(e.target_ms);
      if (e.judgement === "miss") {
        const my = missTop + missH / 2;
        g.strokeStyle = J_COL.miss;
        g.lineWidth = 1.6;
        g.beginPath();
        g.moveTo(x - 3, my - 3);
        g.lineTo(x + 3, my + 3);
        g.moveTo(x + 3, my - 3);
        g.lineTo(x - 3, my + 3);
        g.stroke();
      } else if (e.hit_error_ms != null) {
        const y = sy(e.hit_error_ms);
        const col = J_COL[e.judgement];
        if (e.kind === "release") {
          g.strokeStyle = col;
          g.lineWidth = 1.1;
          g.beginPath();
          g.arc(x, y, 2.4, 0, Math.PI * 2);
          g.stroke();
        } else {
          g.fillStyle = col;
          g.globalAlpha = 0.88;
          g.beginPath();
          g.arc(x, y, 2.1, 0, Math.PI * 2);
          g.fill();
          g.globalAlpha = 1;
        }
      }
    }

    // Track 4: Pattern cluster bars (dominant core pattern per slice)
    const patSlices = Math.max(24, Math.min(80, Math.floor(plotW / 12)));
    const sliceW = plotW / patSlices;
    const sliceCounts: Map<number, number>[] = Array.from({ length: patSlices }, () => new Map());
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      if (e.kind === "mine" || e.tags === 0) continue;
      if (e.target_ms < viewStart || e.target_ms > viewEnd) continue;
      const b = Math.min(patSlices - 1, Math.floor(((e.target_ms - viewStart) / viewSpan) * patSlices));
      if (b < 0) continue;
      for (let rIdx = 0; rIdx < coreRules.length; rIdx++) {
        if ((e.tags & coreRules[rIdx].bit) !== 0) {
          sliceCounts[b].set(rIdx, (sliceCounts[b].get(rIdx) ?? 0) + 1);
        }
      }
    }
    for (let b = 0; b < patSlices; b++) {
      let bestIdx = -1;
      let bestN = 0;
      for (const [rIdx, n] of sliceCounts[b].entries()) {
        if (n > bestN) { bestN = n; bestIdx = rIdx; }
      }
      if (bestIdx >= 0) {
        g.fillStyle = PATTERN_COLORS[bestIdx % PATTERN_COLORS.length];
        g.globalAlpha = 0.78;
        g.fillRect(padL + b * sliceW + 1, patTop + 6, Math.max(2, sliceW - 2), 9);
        g.globalAlpha = 1;
      }
    }

    // Highlight hovered / selected event
    for (const idx of [hoverIdx, selectedIdx]) {
      if (idx == null || !events[idx]) continue;
      const e = events[idx];
      if (e.target_ms < viewStart || e.target_ms > viewEnd) continue;
      const x = sx(e.target_ms);
      const y = e.judgement === "miss" ? missTop + missH / 2 : sy(e.hit_error_ms ?? 0);
      g.strokeStyle = idx === selectedIdx ? "#dea6bd" : "rgba(255,255,255,0.8)";
      g.lineWidth = 2;
      g.beginPath();
      g.arc(x, y, 6.5, 0, Math.PI * 2);
      g.stroke();
    }

    // Playhead line
    if (playheadMs >= viewStart && playheadMs <= viewEnd) {
      const px = sx(playheadMs);
      g.strokeStyle = "#eeeaf3";
      g.lineWidth = 1.6;
      g.beginPath();
      g.moveTo(px, rulerH);
      g.lineTo(px, height - 4);
      g.stroke();
      g.fillStyle = "#dea6bd";
      g.beginPath();
      g.moveTo(px - 5, rulerH - 7);
      g.lineTo(px + 5, rulerH - 7);
      g.lineTo(px, rulerH);
      g.closePath();
      g.fill();
    }
    g.restore();

    // Right-side axis scale hints inside error track
    g.fillStyle = "#9289a1";
    g.font = '10px "Geist Mono Variable", "Geist Mono", ui-monospace, monospace';
    g.textAlign = "left";
    g.fillText(`+${Math.round(span)}`, padL + 4, errTop + 10);
    g.fillText("0", padL + 4, sy(0) - 3);
    g.fillText(`-${Math.round(span)}`, padL + 4, errTop + errH - 4);
  }, [
    events,
    sections,
    coreRules,
    visibleIdx,
    w,
    height,
    viewStart,
    viewEnd,
    viewSpan,
    playheadMs,
    selection,
    hoverIdx,
    selectedIdx,
    rate,
    span,
    sx,
    sy,
    plotW,
    padL,
    padR,
    rulerH,
    densityTop,
    densityH,
    errTop,
    errH,
    missTop,
    missH,
    patTop,
    patH,
  ]);

  const pickNote = useCallback(
    (mx: number, my: number) => {
      if (mx < padL || mx > w - padR) return null;
      let best = -1;
      let bestD = 13 * 13;
      for (let k = 0; k < visibleIdx.length; k++) {
        const idx = visibleIdx[k];
        const e = events[idx];
        const x = sx(e.target_ms);
        if (Math.abs(x - mx) > 13) continue;
        const y = e.judgement === "miss" ? missTop + missH / 2 : sy(e.hit_error_ms ?? 0);
        const d = (x - mx) * (x - mx) + (y - my) * (y - my);
        if (d < bestD) { bestD = d; best = idx; }
      }
      return best < 0 ? null : best;
    },
    [visibleIdx, events, padL, padR, w, sx, sy, missTop, missH],
  );

  const hv = hoverIdx != null ? events[hoverIdx] : null;

  return (
    <div ref={wrapRef} style={{ position: "relative" }}>
      <canvas
        ref={canvasRef}
        style={{ width: w, height, display: "block", cursor: hoverIdx != null ? "pointer" : "crosshair" }}
        onWheel={(ev) => {
          if (ev.deltaY === 0) return;
          ev.preventDefault();
          const anchor = xToMs(ev.nativeEvent.offsetX);
          onWheelZoom(ev.deltaY < 0 ? 1.25 : 0.8, anchor);
        }}
        onMouseDown={(ev) => {
          const x = ev.nativeEvent.offsetX;
          const y = ev.nativeEvent.offsetY;
          if (x < padL) return;
          const ms = xToMs(x);
          const isSelectGesture = y <= rulerH + 6 || ev.shiftKey;
          if (isSelectGesture) {
            dragRef.current = { active: true, anchorMs: ms, mode: "select" };
            onSelectionChange({ startMs: ms, endMs: ms + 100 });
          } else {
            const hit = pickNote(x, y);
            if (hit != null) {
              onSelectEvent(hit);
            } else {
              dragRef.current = { active: true, anchorMs: ms, mode: "scrub" };
              onPlayheadChange(ms);
            }
          }
        }}
        onMouseMove={(ev) => {
          const x = ev.nativeEvent.offsetX;
          const y = ev.nativeEvent.offsetY;
          if (dragRef.current.active) {
            const ms = Math.max(viewStart, Math.min(viewEnd, xToMs(x)));
            if (dragRef.current.mode === "select") {
              const a = dragRef.current.anchorMs;
              onSelectionChange({ startMs: Math.min(a, ms), endMs: Math.max(a, ms) });
            } else {
              onPlayheadChange(ms);
            }
            return;
          }
          const hit = pickNote(x, y);
          setHoverIdx((prev) => (prev === hit ? prev : hit));
        }}
        onMouseUp={() => {
          if (dragRef.current.active && dragRef.current.mode === "select" && selection) {
            if (selection.endMs - selection.startMs < 350) onSelectionChange(null);
          }
          dragRef.current.active = false;
        }}
        onMouseLeave={() => {
          dragRef.current.active = false;
          setHoverIdx(null);
        }}
      />
      {hv && (
        <div
          className="tooltip"
          style={{
            left: Math.min(w - 220, Math.max(padL, sx(hv.target_ms) + 12)),
            top: Math.max(6, (hv.judgement === "miss" ? missTop : sy(hv.hit_error_ms ?? 0)) - 48),
          }}
        >
          <div>
            {hv.kind === "release" ? "LN Release" : "Note"} · Lane {hv.lane} · {fmtPreciseTime(hv.target_ms, rate)}
          </div>
          <div className="mono" style={{ color: J_COL[hv.judgement] }}>
            {judgementLabel(hv.judgement, game)}{" "}
            {hv.hit_error_ms != null && hv.judgement !== "miss" ? fmtMs(hv.hit_error_ms) : (hv.miss_kind ?? "").replace(/_/g, " ")}
          </div>
        </div>
      )}
    </div>
  );
});

/* ==========================================================================
   Live 4K/7K Vertical Scrolling Note Highway synced to playheadMs
   ========================================================================== */
const LaneHighway = memo(function LaneHighway({
  events,
  playheadMs,
  keyCount,
  rate,
  laneKeys,
  mode,
  selectedIdx,
}: {
  events: AnalysedEvent[];
  playheadMs: number;
  keyCount: number;
  rate: number;
  laneKeys: string[];
  mode: "overlay" | "actual" | "expected";
  selectedIdx: number | null;
}) {
  const h = 224;
  const w = 212;
  const padX = 12;
  const receptorY = h - 34;
  const laneW = (w - padX * 2) / Math.max(1, keyCount);
  const lookAheadMs = 680 * rate;
  const lookBehindMs = 130 * rate;

  const sy = (ms: number) => receptorY - ((ms - playheadMs) / lookAheadMs) * (receptorY - 10);

  const nearby = useMemo(() => {
    const out: { e: AnalysedEvent; idx: number }[] = [];
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      if (e.kind === "mine") continue;
      const dt = e.target_ms - playheadMs;
      if (dt >= -lookBehindMs && dt <= lookAheadMs) out.push({ e, idx: i });
    }
    return out;
  }, [events, playheadMs, lookAheadMs, lookBehindMs]);

  // Detect active receptor glow when a keypress occurred within ±45 ms of playhead.
  // In actual/overlay mode, require a recorded input_ms so missed notes with no input never glow.
  const activeLanes = useMemo(() => {
    const set = new Set<number>();
    for (const { e } of nearby) {
      const t = mode === "expected" ? e.target_ms : e.input_ms;
      if (t != null && Math.abs(t - playheadMs) <= 45 * rate) set.add(e.lane);
    }
    return set;
  }, [nearby, mode, playheadMs, rate]);

  return (
    <div className="lane-highway-wrap">
      <svg width="100%" height={h} viewBox={`0 0 ${w} ${h}`} style={{ display: "block" }}>
        {Array.from({ length: keyCount }, (_, i) => {
          const x = padX + i * laneW;
          const lit = activeLanes.has(i + 1);
          return (
            <g key={i}>
              <rect
                x={x + 1}
                y={0}
                width={laneW - 2}
                height={h}
                fill={lit ? "rgba(222,166,189,0.09)" : i % 2 === 0 ? "rgba(255,255,255,0.025)" : "rgba(255,255,255,0.012)"}
              />
              <rect
                x={x + 3}
                y={receptorY - 4}
                width={laneW - 6}
                height={8}
                rx={3}
                fill={lit ? "rgba(222,166,189,0.35)" : "rgba(184,161,221,0.08)"}
                stroke={lit ? "#dea6bd" : "rgba(238,234,243,0.3)"}
                strokeWidth={1.3}
              />
              <text
                x={x + laneW / 2}
                y={h - 9}
                textAnchor="middle"
                fill={lit ? "#eeeaf3" : "#9289a1"}
                fontSize={keyCount > 5 ? "9" : "10.5"}
                fontFamily="var(--mono)"
              >
                {laneKeys[i] ?? `L${i + 1}`}
              </text>
            </g>
          );
        })}

        <line x1={padX} x2={w - padX} y1={receptorY} y2={receptorY} stroke="rgba(222,166,189,0.55)" strokeDasharray="3 3" />

        {nearby.map(({ e, idx }) => {
          const x = padX + (e.lane - 1) * laneW;
          const isSel = idx === selectedIdx;
          const col = J_COL[e.judgement];
          const yExp = sy(e.target_ms);
          const yAct = e.input_ms != null ? sy(e.input_ms) : null;
          return (
            <g key={idx}>
              {(mode === "expected" || mode === "overlay") && (
                <rect
                  x={x + 4}
                  y={yExp - 4}
                  width={laneW - 8}
                  height={8}
                  rx={3}
                  fill={e.kind === "release" ? "none" : mode === "overlay" ? "rgba(184,161,221,0.78)" : col}
                  stroke={mode === "overlay" ? "#b8a1dd" : col}
                  strokeWidth={e.kind === "release" ? 1.5 : 0}
                />
              )}
              {(mode === "actual" || mode === "overlay") && yAct != null && (
                <rect
                  x={x + 6}
                  y={yAct - 2.2}
                  width={laneW - 12}
                  height={4.4}
                  rx={2}
                  fill={mode === "actual" ? col : "#dea6bd"}
                />
              )}
              {isSel && (
                <rect x={x + 1} y={yExp - 8} width={laneW - 2} height={16} rx={4} fill="none" stroke="#eeeaf3" strokeWidth={1.6} />
              )}
            </g>
          );
        })}
      </svg>
    </div>
  );
});

/* ==========================================================================
   Expected vs Actual Input Micro-Timeline Strip (around playhead)
   ========================================================================== */
const ExpectedActualStrip = memo(function ExpectedActualStrip({
  events,
  playheadMs,
  rate,
  laneFilter,
  onJumpTo,
}: {
  events: AnalysedEvent[];
  playheadMs: number;
  rate: number;
  laneFilter: number | null;
  onJumpTo: (ms: number) => void;
}) {
  const halfWindow = 1600 * rate;
  const lo = playheadMs - halfWindow;
  const hi = playheadMs + halfWindow;
  const w = 520;
  const h = 104;
  const padL = 62;
  const padR = 12;
  const plotW = w - padL - padR;

  const sx = (ms: number) => padL + ((ms - lo) / Math.max(1, hi - lo)) * plotW;

  const slice = useMemo(() => {
    const out: AnalysedEvent[] = [];
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      if (e.kind !== "head") continue;
      if (laneFilter != null && e.lane !== laneFilter) continue;
      if (e.target_ms >= lo && e.target_ms <= hi) out.push(e);
    }
    return out;
  }, [events, lo, hi, laneFilter]);

  return (
    <div style={{ marginBottom: 10 }}>
      <svg
        width="100%"
        height={h}
        viewBox={`0 0 ${w} ${h}`}
        style={{ display: "block", background: "var(--ink-1)", borderRadius: 7, border: "1px solid var(--line)", cursor: "pointer" }}
        onClick={(ev) => {
          const rect = ev.currentTarget.getBoundingClientRect();
          const relX = ((ev.clientX - rect.left) / Math.max(1, rect.width)) * w;
          if (relX >= padL && relX <= w - padR) {
            onJumpTo(lo + ((relX - padL) / plotW) * (hi - lo));
          }
        }}
      >
        <text x={8} y={32} fill="#9289a1" fontSize="10.5">Expected</text>
        <text x={8} y={69} fill="#9289a1" fontSize="10.5">Actual</text>
        <line x1={padL} x2={w - padR} y1={48} y2={48} stroke="rgba(238,234,243,0.08)" />

        {/* Centre playhead */}
        <line x1={sx(playheadMs)} x2={sx(playheadMs)} y1={8} y2={h - 18} stroke="rgba(238,234,243,0.45)" strokeDasharray="3 3" />

        {slice.map((e, i) => {
          const xe = sx(e.target_ms);
          const xa = e.input_ms != null ? sx(e.input_ms) : null;
          return (
            <g key={i}>
              <rect x={xe - 1.5} y={16} width={3} height={24} rx={1.2} fill="#b8a1dd" opacity={0.9} />
              {xa != null && e.judgement !== "miss" ? (
                <>
                  <line x1={xe} y1={40} x2={xa} y2={56} stroke="rgba(222,166,189,0.32)" strokeWidth={1} />
                  <rect x={xa - 1.5} y={56} width={3} height={24} rx={1.2} fill="#dea6bd" opacity={0.92} />
                </>
              ) : (
                <line x1={xe - 3} y1={65} x2={xe + 3} y2={71} stroke="#e68692" strokeWidth={1.6} />
              )}
            </g>
          );
        })}

        {[-1, -0.5, 0, 0.5, 1].map((f) => {
          const t = playheadMs + f * halfWindow;
          return (
            <text key={f} x={sx(t)} y={h - 5} textAnchor="middle" fill="#9289a1" fontSize="9.5" fontFamily="var(--mono)">
              {fmtTime(Math.max(0, t), rate)}
            </text>
          );
        })}
      </svg>
    </div>
  );
});

/* ==========================================================================
   Compact Replay Strip (used on Performance Review tab, synced to Studio)
   ========================================================================== */
export function CompactReplayStrip({
  events,
  rate,
  playheadMs,
  selection,
  onPlayheadChange,
  onOpenStudio,
  onPractiseSection,
  clipping,
}: {
  events: AnalysedEvent[];
  rate: number;
  playheadMs: number;
  selection: StudioSelection | null;
  onPlayheadChange: (ms: number) => void;
  onOpenStudio: () => void;
  onPractiseSection?: () => void;
  clipping?: boolean;
}) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [w, setW] = useState(800);

  const { t0, t1 } = useMemo(() => {
    if (events.length === 0) return { t0: 0, t1: 1000 };
    return { t0: events[0].target_ms, t1: Math.max(events[0].target_ms + 1000, events[events.length - 1].target_ms) };
  }, [events]);
  const span = Math.max(1, t1 - t0);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => setW(Math.max(260, Math.round(e.contentRect.width))));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const height = 56;
  useEffect(() => {
    const c = canvasRef.current;
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    c.width = Math.round(w * dpr);
    c.height = Math.round(height * dpr);
    const g = c.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, height);

    g.fillStyle = "rgba(18, 17, 22, 0.85)";
    g.fillRect(0, 8, w, 30);

    // Note ticks coloured by judgement
    const bins = Math.max(60, Math.min(260, Math.floor(w / 4)));
    const bw = w / bins;
    const binCounts = new Array<number>(bins).fill(0);
    const binMiss = new Array<boolean>(bins).fill(false);
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      if (e.kind === "mine") continue;
      const b = Math.min(bins - 1, Math.max(0, Math.floor(((e.target_ms - t0) / span) * bins)));
      binCounts[b]++;
      if (e.judgement === "miss") binMiss[b] = true;
    }
    let maxB = 1;
    for (let i = 0; i < bins; i++) if (binCounts[i] > maxB) maxB = binCounts[i];

    for (let i = 0; i < bins; i++) {
      if (binCounts[i] === 0) continue;
      const bh = Math.max(4, (binCounts[i] / maxB) * 24);
      g.fillStyle = binMiss[i] ? "#e68692" : "rgba(184, 161, 221, 0.7)";
      g.fillRect(i * bw + 0.5, 23 - bh / 2, Math.max(1.5, bw - 1.2), bh);
      if (binMiss[i]) {
        g.fillStyle = "#e68692";
        g.beginPath();
        g.arc(i * bw + bw / 2, 4, 2.3, 0, Math.PI * 2);
        g.fill();
      }
    }

    if (selection) {
      const x0 = ((selection.startMs - t0) / span) * w;
      const x1 = ((selection.endMs - t0) / span) * w;
      g.fillStyle = "rgba(222, 166, 189, 0.14)";
      g.fillRect(x0, 6, Math.max(2, x1 - x0), 34);
      g.strokeStyle = "#dea6bd";
      g.lineWidth = 1.4;
      g.strokeRect(x0, 6, Math.max(2, x1 - x0), 34);
    }

    const px = ((playheadMs - t0) / span) * w;
    g.strokeStyle = "#eeeaf3";
    g.lineWidth = 1.6;
    g.beginPath();
    g.moveTo(px, 5);
    g.lineTo(px, 40);
    g.stroke();

    // Time ticks
    g.fillStyle = "#9289a1";
    g.font = '10px "Geist Mono Variable", "Geist Mono", ui-monospace, monospace';
    g.textAlign = "center";
    for (let i = 0; i <= 5; i++) {
      const ms = t0 + (span * i) / 5;
      const tx = i === 0 ? 16 : i === 5 ? w - 18 : (i / 5) * w;
      g.fillText(fmtTime(ms, rate), tx, height - 2);
    }
  }, [events, w, height, t0, span, selection, playheadMs, rate]);

  return (
    <div className="open-section">
      <div className="row wrap" style={{ marginBottom: 8, gap: 10 }}>
        <span className="eyebrow">Replay timeline</span>
        <span className="faint xs">
          Red dots mark misses · click anywhere to scrub
          {selection ? ` · active section ${fmtTime(selection.startMs, rate)}–${fmtTime(selection.endMs, rate)}` : ""}
        </span>
        <span className="spacer" />
        <span className="mono xs faint">{fmtTime(playheadMs, rate)} / {fmtTime(t1, rate)}</span>
        <button type="button" className="btn small" onClick={onOpenStudio}>
          <IPlay /> Open in Replay Studio
        </button>
        {onPractiseSection && (
          <button type="button" className="btn accent small" disabled={clipping} onClick={onPractiseSection}>
            {clipping ? "Clipping…" : "Practise section"}
          </button>
        )}
      </div>
      <div ref={wrapRef}>
        <canvas
          ref={canvasRef}
          style={{ width: w, height, display: "block", cursor: "pointer", borderRadius: 6 }}
          onClick={(ev) => {
            const frac = ev.nativeEvent.offsetX / Math.max(1, w);
            onPlayheadChange(t0 + frac * span);
          }}
        />
      </div>
    </div>
  );
}
