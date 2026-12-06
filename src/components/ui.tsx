import { convertFileSrc } from "@tauri-apps/api/core";
import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { JUDGEMENTS, type EvidenceLevel, type GameId, type Insight, type InsightCategory, type Interval, type PlaySummary, type Verdict } from "../lib/api";
import { fmtCi, fmtMs, hueOf, judgementLabel, STATUS_HELP, STATUS_LABEL } from "../lib/format";
import {
  DEFAULT_VIEW,
  PAGE_LABELS,
  PAGE_SUBVIEWS,
  type AnyView,
  type CalibrationView,
  type DevicesView,
  type Page,
  type PageViews,
  type ProgressView,
  type ResearchView,
  type SessionTab,
  type SettingsView,
  type SubViewDef,
  type TrainingView,
} from "../lib/navigation";
import { CuteEmptyArt } from "./Art";
import type { AppUpdater } from "../lib/updater";

export {
  DEFAULT_VIEW,
  PAGE_LABELS,
  PAGE_SUBVIEWS,
  type AnyView,
  type CalibrationView,
  type DevicesView,
  type Page,
  type PageViews,
  type ProgressView,
  type ResearchView,
  type SessionTab,
  type SettingsView,
  type SubViewDef,
  type TrainingView,
};

export interface LibraryViewState {
  q: string;
  status: string;
  grade: string;
  device: string;
  from: string;
  to: string;
  minAcc: string;
  sortKey: "played_at" | "accuracy" | "spread" | "bias" | "title";
  sortDir: 1 | -1;
}

export const INITIAL_LIBRARY_STATE: LibraryViewState = {
  q: "",
  status: "all",
  grade: "all",
  device: "all",
  from: "",
  to: "",
  minAcc: "",
  sortKey: "played_at",
  sortDir: -1,
};

export interface Nav {
  page: Page;
  playId: number | null;
  views: PageViews;
  devicesView: DevicesView;
  setDevicesView: (v: DevicesView) => void;
  sessionTab: SessionTab;
  setSessionTab: (tab: SessionTab) => void;
  setView: <P extends Page>(p: P, view: PageViews[P]) => void;
  go: (p: Page, playId?: number, view?: AnyView) => void;
  goGames: (sub?: DevicesView) => void;
  openCommandPalette: () => void;
  libraryState: LibraryViewState;
  setLibraryState: (updater: LibraryViewState | ((prev: LibraryViewState) => LibraryViewState)) => void;
  toast: (msg: string, kind?: "ok" | "err") => void;
  version: number; // bump to refetch after imports
  bump: () => void;
  settings: Record<string, string>;
  reloadSettings: () => void;
  updater?: AppUpdater;
}
export const NavCtx = createContext<Nav>(null as unknown as Nav);
export const useNav = () => useContext(NavCtx);

/** Async loader with request-ID race protection and stale-while-revalidate updates. */
export function useLoad<T>(fn: () => Promise<T>, deps: unknown[]): { data: T | null; error: string | null; loading: boolean; reload: () => void } {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [tick, setTick] = useState(0);
  const reqIdRef = useRef(0);
  const reload = useCallback(() => setTick((t) => t + 1), []);
  useEffect(() => {
    const reqId = ++reqIdRef.current;
    setLoading(true);
    setError(null);
    fn()
      .then((d) => {
        if (reqId === reqIdRef.current) {
          setData(d);
          setError(null);
        }
      })
      .catch((e) => {
        if (reqId === reqIdRef.current) setError(String(e));
      })
      .finally(() => {
        if (reqId === reqIdRef.current) setLoading(false);
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, tick]);
  return { data, error, loading, reload };
}

export function Cover({ play, size = 46 }: { play: Pick<PlaySummary, "background_path" | "title" | "key_count">; size?: number }) {
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
  }, [play.background_path]);
  if (play.background_path && !failed) {
    return <img className="cover" style={{ width: size, height: size }} src={convertFileSrc(play.background_path)} onError={() => setFailed(true)} alt="" />;
  }
  const h = hueOf(play.title);
  return (
    <span
      className="cover"
      aria-hidden="true"
      style={{
        width: size,
        height: size,
        display: "grid",
        placeItems: "center",
        background: `linear-gradient(135deg, hsl(${h} 36% 30%), hsl(${h + 24} 40% 20%))`,
        fontSize: Math.max(10, Math.round(size * 0.28)),
        fontWeight: 600,
        color: "rgba(238,234,243,.86)",
      }}
    >
      {play.key_count ? `${play.key_count}K` : "RS"}
    </span>
  );
}

export const Grade = ({ g, lg }: { g: string; lg?: boolean }) => <span className={`grade ${lg ? "lg " : ""}${g}`}>{g}</span>;

export const Status = ({ s }: { s: string }) => (
  <span className={`status ${s}`} title={STATUS_HELP[s] ?? ""}>
    {STATUS_LABEL[s] ?? s}
  </span>
);

const KIND_LABEL: Record<EvidenceLevel | InsightCategory | "suggestion", string> = {
  measured: "Verified measurement",
  verified_measurement: "Verified measurement",
  observation: "Supported observation",
  supported_observation: "Supported observation",
  hypothesis: "Testable hypothesis",
  testable_hypothesis: "Testable hypothesis",
  insufficient_evidence: "Insufficient evidence",
  suggestion: "Suggestion",
};

export const KindTag = ({ k }: { k: keyof typeof KIND_LABEL }) => (
  <span className={`kind-tag ${k}`}>{KIND_LABEL[k]}</span>
);

export function InsightView({ i }: { i: Insight }) {
  return (
    <div className={`insight ${i.category}`}>
      <div className="row">
        <KindTag k={i.category} />
        <span className="conf">
          Confidence <b>{i.confidence}</b>
          {i.evidence[0] ? ` · n = ${i.evidence[0].n}` : ""}
        </span>
      </div>
      <h4>{i.title}</h4>
      <p>{i.detail}</p>
    </div>
  );
}

/** High-glanceability 4-reading (or N-reading) horizontal telemetry strip. */
export interface TelemetryItem {
  label: string;
  value: ReactNode;
  sub?: ReactNode;
  tone?: "default" | "accent" | "good" | "warn" | "bad";
  title?: string;
}

export function TelemetryStrip({ items, compact = false }: { items: TelemetryItem[]; compact?: boolean }) {
  return (
    <dl className={`telemetry-strip ${compact ? "compact" : ""}`}>
      {items.map((item) => (
        <div key={item.label} className="telemetry-cell" title={item.title}>
          <dt>{item.label}</dt>
          <dd className={item.tone ? `tone-${item.tone}` : undefined}>{item.value}</dd>
          {item.sub && <div className="telemetry-sub">{item.sub}</div>}
        </div>
      ))}
    </dl>
  );
}

/** Zero-centred signed timing gauge with explicit early/late direction and scale clamping. */
export function SignedTimingGauge({
  value,
  ci,
  span = 40,
  showReadout = true,
  width = 148,
}: {
  value: number | null;
  ci?: Interval | null;
  span?: number;
  showReadout?: boolean;
  width?: number;
}) {
  if (value == null || !Number.isFinite(value)) {
    return <span className="faint xs mono">—</span>;
  }
  const safeSpan = Math.max(10, span);
  const clamp = (v: number) => Math.max(-safeSpan, Math.min(safeSpan, v));
  const pct = (v: number) => 50 + (clamp(v) / safeSpan) * 46;
  const offLeft = value < -safeSpan;
  const offRight = value > safeSpan;
  const abs = Math.abs(value);
  const tone = abs <= 6 ? "good" : abs <= 14 ? "accent" : "warn";
  const dirLabel = abs < 0.5 ? "centred" : value < 0 ? "early" : "late";
  const dotPos = pct(value);
  const ciLo = ci && Number.isFinite(ci.lo) ? pct(ci.lo) : null;
  const ciHi = ci && Number.isFinite(ci.hi) ? pct(ci.hi) : null;

  return (
    <span className="signed-gauge-wrap" title={ci ? fmtCi(ci) : `${fmtMs(value)} (${dirLabel})`}>
      <span className="signed-gauge" style={{ width }} aria-hidden="true">
        <span className="sg-axis" />
        <span className="sg-zero" />
        {ciLo != null && ciHi != null && (
          <span className={`sg-ci ${tone}`} style={{ left: `${ciLo}%`, width: `${Math.max(2, ciHi - ciLo)}%` }} />
        )}
        <span className={`sg-dot ${tone}`} style={{ left: `${dotPos}%` }} />
        {offLeft && <span className="sg-clamp left">‹</span>}
        {offRight && <span className="sg-clamp right">›</span>}
      </span>
      {showReadout && (
        <span className={`signed-gauge-val mono tone-${tone}`}>
          {fmtMs(value)} <span className="faint xs">{dirLabel}</span>
        </span>
      )}
    </span>
  );
}

const J_VAR = ["var(--j-marv)", "var(--j-perf)", "var(--j-great)", "var(--j-good)", "var(--j-okay)", "var(--j-miss)"];

/** Proportional judgement ratio bar with full labelled counts underneath. */
export function JudgementBar({ counts, compact = false, game }: { counts: number[]; compact?: boolean; game?: GameId | null }) {
  const total = counts.reduce((acc, n) => acc + (Number.isFinite(n) ? n : 0), 0);
  if (total === 0) {
    return <div className="faint xs">No judgements recorded</div>;
  }
  return (
    <div className={`jbar-block ${compact ? "compact" : ""}`}>
      <div className="jbar" role="img" aria-label={JUDGEMENTS.map((j, i) => `${judgementLabel(j, game)} ${counts[i] ?? 0}`).join(", ")}>
        {JUDGEMENTS.map((j, i) => {
          const n = counts[i] ?? 0;
          if (n <= 0) return null;
          return (
            <i
              key={j}
              style={{ width: `${(n / total) * 100}%`, background: J_VAR[i] }}
              title={`${judgementLabel(j, game)}: ${n.toLocaleString()} (${((n / total) * 100).toFixed(1)}%)`}
            />
          );
        })}
      </div>
      <div className="jbar-counts">
        {JUDGEMENTS.map((j, i) => {
          const n = counts[i] ?? 0;
          return (
            <span key={j} className="jbar-item" title={`${judgementLabel(j, game)}: ${n.toLocaleString()}`}>
              <i style={{ background: J_VAR[i] }} aria-hidden="true" />
              <span className="jbar-name">{compact ? judgementLabel(j, game).slice(0, 4) : judgementLabel(j, game)}</span>
              <b className="mono">{n.toLocaleString()}</b>
            </span>
          );
        })}
      </div>
    </div>
  );
}

const VERDICT_META: Record<Verdict, { mark: string; label: string; cls: string }> = {
  better: { mark: "▲", label: "Improved", cls: "good" },
  worse: { mark: "▼", label: "Worsened", cls: "bad" },
  unclear: { mark: "•", label: "No clear change", cls: "neutral" },
  not_enough: { mark: "○", label: "Too few plays", cls: "neutral" },
};

export function VerdictBadge({ verdict }: { verdict: Verdict }) {
  const m = VERDICT_META[verdict];
  return (
    <span className={`verdict-cell ${m.cls}`}>
      <span className="verdict-mark" aria-hidden="true">{m.mark}</span>
      <span>{m.label}</span>
    </span>
  );
}

/** Shared in-page sub-area navigation bar synced with sidebar sub-items. */
export function SubNav<V extends string>({
  items,
  active,
  onSelect,
  label,
  right,
}: {
  items: { id: V; label: string; count?: number | string | null }[];
  active: V;
  onSelect: (id: V) => void;
  label: string;
  right?: ReactNode;
}) {
  return (
    <div className="subnav-bar">
      <div
        className="subnav-tabs"
        role="tablist"
        aria-label={label}
        onKeyDown={(e) => {
          const tabs = e.currentTarget.querySelectorAll<HTMLButtonElement>('button[role="tab"]');
          const idx = Array.from(tabs).findIndex((tab) => tab === e.target);
          if (idx < 0) return;
          const next =
            e.key === "ArrowRight" ? (idx + 1) % tabs.length :
            e.key === "ArrowLeft" ? (idx + tabs.length - 1) % tabs.length :
            e.key === "Home" ? 0 :
            e.key === "End" ? tabs.length - 1 :
            null;
          if (next == null) return;
          e.preventDefault();
          onSelect(items[next].id);
          tabs[next].focus();
        }}
      >
        {items.map((item) => {
          const isOn = item.id === active;
          return (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={isOn}
              tabIndex={isOn ? 0 : -1}
              className={isOn ? "on" : ""}
              onClick={() => onSelect(item.id)}
            >
              <span>{item.label}</span>
              {item.count != null && <span className="subnav-count mono">{item.count}</span>}
            </button>
          );
        })}
      </div>
      {right && <div className="subnav-right">{right}</div>}
    </div>
  );
}

/** Clean click-outside + Escape overflow menu for secondary/maintenance actions. */
export interface MenuAction {
  id: string;
  label: string;
  hint?: string;
  danger?: boolean;
  disabled?: boolean;
  checked?: boolean;
  onSelect: () => void;
}

export function OverflowMenu({
  label = "More",
  items,
  align = "right",
}: {
  label?: string;
  items: MenuAction[];
  align?: "left" | "right";
}) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  if (items.length === 0) return null;
  return (
    <div ref={wrapRef} className="menu-wrap">
      <button
        type="button"
        className="btn ghost small"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        {label} <span aria-hidden="true" style={{ fontSize: 10, opacity: 0.7 }}>▾</span>
      </button>
      {open && (
        <div className={`menu-pop ${align}`} role="menu">
          {items.map((item) => (
            <button
              key={item.id}
              type="button"
              role="menuitem"
              className={`menu-item ${item.danger ? "danger" : ""}`}
              disabled={item.disabled}
              onClick={() => {
                setOpen(false);
                item.onSelect();
              }}
            >
              <span className="menu-check" aria-hidden="true">{item.checked ? "✓" : ""}</span>
              <span className="menu-label">{item.label}</span>
              {item.hint && <span className="menu-hint mono">{item.hint}</span>}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** A point estimate with its interval on a symmetric axis around zero. */
export function CiTrack({ ci, span, badWhen = "positive" }: { ci: Interval | null; span: number; badWhen?: "positive" | "negative" | "never" }) {
  if (!ci) return <span className="faint small">too few hits</span>;
  const clamp = (v: number) => Math.max(-span, Math.min(span, v));
  const pos = (v: number) => `${50 + (clamp(v) / span) * 46}%`;
  const significant = ci.lo > 0 || ci.hi < 0;
  const bad = significant && ((badWhen === "positive" && ci.estimate > 0) || (badWhen === "negative" && ci.estimate < 0));
  return (
    <div className="ci-track" title={fmtCi(ci)}>
      <div className="zero" style={{ left: "50%" }} />
      <div className={`range ${bad ? "bad" : ""}`} style={{ left: pos(ci.lo), width: `calc(${pos(ci.hi)} - ${pos(ci.lo)})` }} />
      <div className={`dot ${bad ? "bad" : ""}`} style={{ left: pos(ci.estimate) }} />
    </div>
  );
}

export function Empty({ title, children, icon, compact = false }: { title: string; children?: ReactNode; icon?: ReactNode; compact?: boolean }) {
  if (compact) {
    return (
      <div className="empty compact">
        <h3>{title}</h3>
        <div>{children}</div>
      </div>
    );
  }
  return (
    <div className="empty">
      {icon ?? <CuteEmptyArt />}
      <h3>{title}</h3>
      <div>{children}</div>
    </div>
  );
}

export function Loading() {
  return (
    <div className="loading-state" role="status" aria-live="polite">
      <span className="loading-dot" />
      <span className="loading-dot" />
      <span className="loading-dot" />
      <span className="faint small" style={{ marginLeft: 8 }}>Loading…</span>
    </div>
  );
}

export function ErrorNote({ error }: { error: string }) {
  return <div className="callout warn" role="alert">{error}</div>;
}

/** Level 3 ("Investigate") progressive-disclosure drawer for analytical depth on demand. */
export function DisclosureLayer({
  title,
  meta,
  defaultOpen = false,
  children,
}: {
  title: string;
  meta?: ReactNode;
  defaultOpen?: boolean;
  children: ReactNode;
}) {
  return (
    <details className="investigate-layer" open={defaultOpen}>
      <summary className="investigate-trigger">
        <span className="investigate-chevron" aria-hidden="true">▸</span>
        <span className="investigate-title">{title}</span>
        {meta && <span className="investigate-meta">{meta}</span>}
      </summary>
      <div className="investigate-body">{children}</div>
    </details>
  );
}

/**
 * Data-derived rhythm-game visual motif: plots actual timing bias from recent measurable plays
 * along a zero-centred timing lane (negative = early, positive = late). Renders nothing without data.
 */
export function TimingCadenceStrip({
  plays,
  spanMs = 45,
  onSelectPlay,
}: {
  plays: readonly Pick<PlaySummary, "id" | "title" | "bias" | "accuracy">[];
  spanMs?: number;
  onSelectPlay?: (id: number) => void;
}) {
  const measurable = plays.filter((p) => p.bias != null && Number.isFinite(p.bias)).slice(0, 12);
  if (measurable.length === 0) return null;
  const safeSpan = Math.max(15, spanMs);
  const clampPct = (ms: number) => 50 + (Math.max(-safeSpan, Math.min(safeSpan, ms)) / safeSpan) * 44;

  return (
    <div className="cadence-strip" role="group" aria-label={`Recent timing bias across ${measurable.length} plays`}>
      <div className="cadence-axis-labels">
        <span className="mono">−{safeSpan} ms early</span>
        <span className="mono">0 ms</span>
        <span className="mono">+{safeSpan} ms late</span>
      </div>
      <div className="cadence-track">
        <span className="cadence-zero" aria-hidden="true" />
        {[...measurable].reverse().map((p, idx, arr) => {
          const isLatest = idx === arr.length - 1;
          const bias = p.bias!;
          const abs = Math.abs(bias);
          const tone = abs <= 6 ? "good" : abs <= 15 ? "accent" : "warn";
          const pos = clampPct(bias);
          return (
            <button
              key={p.id}
              type="button"
              className={`cadence-note ${tone} ${isLatest ? "latest" : ""}`}
              style={{
                left: `${pos}%`,
                opacity: isLatest ? 1 : 0.36 + (idx / Math.max(1, arr.length - 1)) * 0.52,
              }}
              title={`${p.title}: ${fmtMs(bias)} · ${p.accuracy.toFixed(1)}%`}
              aria-label={`${p.title}, timing ${fmtMs(bias)}`}
              onClick={() => onSelectPlay?.(p.id)}
            />
          );
        })}
      </div>
    </div>
  );
}

/**
 * Data-derived 4K/7K receptor column motif: shows per-lane timing spread and accuracy as
 * geometric vertical lanes with a receptor line. Click any lane to inspect in Replay Studio.
 */
export function LaneRhythmColumns({
  lanes,
  onSelectLane,
}: {
  lanes: readonly { lane: number; label: string; accuracy: number; mad: number; median: number; nMiss: number }[];
  onSelectLane?: (lane: number) => void;
}) {
  if (lanes.length === 0) return null;
  const maxMad = Math.max(20, ...lanes.map((l) => (Number.isFinite(l.mad) ? l.mad : 0)));

  return (
    <div className="lane-motif-grid" style={{ gridTemplateColumns: `repeat(${lanes.length}, minmax(0, 1fr))` }}>
      {lanes.map((l) => {
        const acc = Number.isFinite(l.accuracy) ? l.accuracy : 0;
        const mad = Number.isFinite(l.mad) ? l.mad : 0;
        const heightPct = Math.max(16, Math.min(100, (mad / maxMad) * 100));
        const tight = mad <= 15;
        const loose = mad >= 26 || l.nMiss >= 5;
        const keyOnly = /\(([^)]+)\)/.exec(l.label)?.[1] ?? `L${l.lane}`;
        return (
          <button
            key={l.lane}
            type="button"
            className={`lane-motif-col ${loose ? "warn" : tight ? "good" : ""}`}
            title={`${l.label}: ${acc.toFixed(1)}% acc · ${mad.toFixed(1)} ms MAD · ${fmtMs(l.median)} · ${l.nMiss} miss — inspect in Replay Studio`}
            onClick={() => onSelectLane?.(l.lane)}
          >
            <span className="lane-motif-acc mono">{acc.toFixed(1)}%</span>
            <span className="lane-motif-shaft" aria-hidden="true">
              <span className="lane-motif-bar" style={{ height: `${heightPct}%` }} />
            </span>
            <span className="lane-motif-receptor mono">{keyOnly}</span>
            <span className="lane-motif-mad mono">{Number.isFinite(l.mad) ? `${l.mad.toFixed(0)}ms` : "—"}</span>
          </button>
        );
      })}
    </div>
  );
}
