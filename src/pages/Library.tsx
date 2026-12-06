// Plays — Searchable, keyboard-driven replay table with an optional contextual inspector.
import { useEffect, useMemo, useRef, useState } from "react";
import { IAnalysis, IFolder, IInspector, IPlay, ISliders, ISync } from "../components/Icons";
import {
  Cover,
  Empty,
  ErrorNote,
  Grade,
  INITIAL_LIBRARY_STATE,
  JudgementBar,
  Loading,
  SignedTimingGauge,
  Status,
  useLoad,
  useNav,
  type LibraryViewState,
} from "../components/ui";
import { api, type PlaySummary } from "../lib/api";
import { fmtDateTime, fmtMs, fmtNum, isOsu, parseLocalDateEnd, parseLocalDateStart, STATUS_LABEL } from "../lib/format";
import { describeReport, pickAndImport, syncAllGames } from "../lib/importing";

type SortKey = LibraryViewState["sortKey"];

const FILTER_STORAGE_KEY = "rhythmsync.library_filters";
const INSPECTOR_STORAGE_KEY = "rhythmsync.plays_inspector";
const PAGE_SIZE = 100;
const GRADES = ["X", "SS", "S", "A", "B", "C", "D", "F"];
const SORT_KEYS = ["played_at", "accuracy", "spread", "bias", "title"];

export function parseLibraryFilters(raw: string | null): LibraryViewState {
  const defaults = INITIAL_LIBRARY_STATE;
  try {
    const saved = JSON.parse(raw ?? "null");
    if (!saved || typeof saved !== "object") return defaults;
    const { query, status, grade, minAcc, sortKey, sortDir } = saved;
    return {
      ...defaults,
      q: typeof query === "string" ? query : defaults.q,
      status: (status === "usable" || (typeof status === "string" && Object.hasOwn(STATUS_LABEL, status))) ? status : defaults.status,
      grade: GRADES.includes(grade) ? grade : defaults.grade,
      minAcc: typeof minAcc === "string" && Number.isFinite(Number(minAcc)) ? minAcc : defaults.minAcc,
      sortKey: SORT_KEYS.includes(sortKey) ? sortKey : defaults.sortKey,
      sortDir: sortDir === 1 || sortDir === -1 ? sortDir : defaults.sortDir,
    };
  } catch {
    return defaults;
  }
}

function readLibraryFilters(): LibraryViewState {
  try {
    return parseLibraryFilters(window.localStorage.getItem(FILTER_STORAGE_KEY));
  } catch {
    return INITIAL_LIBRARY_STATE;
  }
}

export function getLibraryPage<T>(rows: readonly T[], requestedPage: number) {
  const lastPage = Math.max(0, Math.ceil(rows.length / PAGE_SIZE) - 1);
  const page = Math.max(0, Math.min(requestedPage, lastPage));
  const start = page * PAGE_SIZE;
  return { page, lastPage, start, visible: rows.slice(start, start + PAGE_SIZE) };
}

function medianOf(nums: number[]): number | null {
  if (nums.length === 0) return null;
  const sorted = [...nums].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

export function Library() {
  const nav = useNav();
  const { data, error } = useLoad(() => Promise.all([api.listPlays(), api.listDevices()]), [nav.version]);
  const [storedFilters] = useState(readLibraryFilters);
  const st = nav.libraryState === INITIAL_LIBRARY_STATE ? storedFilters : nav.libraryState;
  const [requestedPage, setPage] = useState(0);
  const [keyMode, setKeyMode] = useState<number | null>(null);
  const [showFilters, setShowFilters] = useState(false);
  const [inspectorOpen, setInspectorOpen] = useState<boolean>(() => {
    try {
      const v = window.localStorage.getItem(INSPECTOR_STORAGE_KEY);
      return v == null ? true : v === "1";
    } catch {
      return true;
    }
  });
  const [focusedId, setFocusedId] = useState<number | null>(nav.playId);
  const [busy, setBusy] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);

  const toggleInspector = () => {
    setInspectorOpen((prev) => {
      const next = !prev;
      try {
        window.localStorage.setItem(INSPECTOR_STORAGE_KEY, next ? "1" : "0");
      } catch {
        // Ignore storage restrictions
      }
      return next;
    });
  };

  const setSt = (patch: Partial<LibraryViewState>) => {
    nav.setLibraryState((prev) => ({ ...(prev === INITIAL_LIBRARY_STATE ? storedFilters : prev), ...patch }));
    setPage(0);
  };
  const { q: query, status, grade, minAcc, sortKey, sortDir } = st;
  useEffect(() => {
    try {
      window.localStorage.setItem(FILTER_STORAGE_KEY, JSON.stringify({ query, status, grade, minAcc, sortKey, sortDir }));
    } catch {
      // Filters still work in memory when storage is unavailable.
    }
  }, [query, status, grade, minAcc, sortKey, sortDir]);

  const extraFilterCount = [st.device !== "all", Boolean(st.from), Boolean(st.to), Boolean(st.minAcc.trim())].filter(Boolean).length;
  const keyModes = [...new Set(data?.[0].flatMap((p) => p.key_count && p.key_count > 0 ? [p.key_count] : []))].sort((a, b) => a - b);
  const activeKeyMode = keyMode !== null && keyModes.includes(keyMode) ? keyMode : null;
  const anyFilterActive = activeKeyMode !== null || Boolean(st.q.trim()) || st.status !== "all" || st.grade !== "all" || extraFilterCount > 0;

  const rows = useMemo(() => {
    if (!data) return [];
    const needle = st.q.trim().toLowerCase();
    const fromMs = st.from ? parseLocalDateStart(st.from) : null;
    const toMs = st.to ? parseLocalDateEnd(st.to) : null;
    const minAccNum = st.minAcc.trim() !== "" ? Number(st.minAcc) : NaN;
    const f = data[0].filter((p) => {
      if (activeKeyMode !== null && p.key_count !== activeKeyMode) return false;
      if (needle && !`${p.title} ${p.artist} ${p.difficulty_name} ${p.creator} ${p.tags} ${p.mod_names}`.toLowerCase().includes(needle)) return false;
      if (st.status === "usable" && !(p.status === "verified" || p.status === "approximate")) return false;
      if (st.status !== "all" && st.status !== "usable" && p.status !== st.status) return false;
      if (st.grade !== "all" && p.grade !== st.grade) return false;
      if (st.device === "none" && p.device_profile_id != null) return false;
      if (st.device !== "all" && st.device !== "none" && String(p.device_profile_id) !== st.device) return false;
      if (fromMs != null && p.played_at < fromMs) return false;
      if (toMs != null && p.played_at > toMs) return false;
      if (Number.isFinite(minAccNum) && p.accuracy < minAccNum) return false;
      return true;
    });
    const val = (p: PlaySummary) => (st.sortKey === "title" ? p.title.toLowerCase() : (p[st.sortKey] ?? -Infinity));
    return f.sort((a, b) => {
      const left = val(a);
      const right = val(b);
      return (left > right ? 1 : left < right ? -1 : 0) * st.sortDir;
    });
  }, [data, st, activeKeyMode]);
  const { page, lastPage, start, visible } = getLibraryPage(rows, requestedPage);

  const inspectedPlay = useMemo(() => {
    if (visible.length === 0) return null;
    if (focusedId != null) {
      const match = visible.find((p) => p.id === focusedId);
      if (match) return match;
    }
    return visible[0];
  }, [visible, focusedId]);

  const inspectedMode = inspectedPlay?.key_count;
  const inspectedGame = inspectedPlay?.game;
  const baseline = useMemo(() => {
    const usable = inspectedMode && data ? data[0].filter((p) =>
      p.key_count === inspectedMode && p.game === inspectedGame &&
      (p.status === "verified" || p.status === "approximate")
    ) : [];
    return {
      acc: medianOf(usable.map((p) => p.accuracy).filter(Number.isFinite)),
      spread: medianOf(usable.map((p) => p.spread).filter((x): x is number => x != null && Number.isFinite(x))),
      n: usable.length,
    };
  }, [data, inspectedMode, inspectedGame]);

  // Keyboard navigation: ↑/↓ or j/k step rows, Enter opens Review, r opens Replay Studio, i toggles inspector, / searches.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") {
        if (e.key === "Escape") (e.target as HTMLElement).blur();
        return;
      }
      if (e.key === "/") {
        e.preventDefault();
        searchRef.current?.focus();
        return;
      }
      if (e.key.toLowerCase() === "i") {
        e.preventDefault();
        toggleInspector();
        return;
      }
      if (visible.length === 0) return;
      const curIdx = inspectedPlay ? visible.findIndex((p) => p.id === inspectedPlay.id) : 0;
      if (e.key === "ArrowDown" || e.key.toLowerCase() === "j") {
        e.preventDefault();
        const next = visible[Math.min(visible.length - 1, Math.max(0, curIdx) + 1)];
        if (next) setFocusedId(next.id);
      } else if (e.key === "ArrowUp" || e.key.toLowerCase() === "k") {
        e.preventDefault();
        const prev = visible[Math.max(0, (curIdx < 0 ? 0 : curIdx) - 1)];
        if (prev) setFocusedId(prev.id);
      } else if (e.key === "Enter" && inspectedPlay) {
        if (tag === "BUTTON") return;
        e.preventDefault();
        nav.go("session", inspectedPlay.id, "review");
      } else if (e.key.toLowerCase() === "r" && inspectedPlay) {
        e.preventDefault();
        nav.go("session", inspectedPlay.id, "replay");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [visible, inspectedPlay, nav]);

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      const r = await fn();
      if (r && typeof r === "object" && "imported" in r) nav.toast(describeReport(r as never));
      nav.bump();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(false);
    }
  };

  if (error) return <div className="page-table"><ErrorNote error={error} /></div>;
  if (!data) return <Loading />;

  const th = (k: SortKey, label: string, cls = "") => (
    <th scope="col" className={cls} aria-sort={st.sortKey === k ? (st.sortDir === 1 ? "ascending" : "descending") : "none"}>
      <button
        type="button"
        className="btn ghost small"
        style={{ font: "inherit", letterSpacing: "inherit", textTransform: "inherit", minHeight: 24 }}
        onClick={() => setSt({ sortKey: k, sortDir: st.sortKey === k && st.sortDir === -1 ? 1 : -1 })}
      >
        {label}{st.sortKey === k && <span aria-hidden="true">{st.sortDir === 1 ? "↑" : "↓"}</span>}
      </button>
    </th>
  );

  const showInspectorPane = inspectorOpen && inspectedPlay != null && data[0].length > 0;

  return (
    <div className="page-table">
      {/* Compact single-row header — Plays table gets immediate visual focus */}
      <div className="row wrap" style={{ justifyContent: "space-between", gap: 12, marginBottom: 12 }}>
        <div className="row wrap" style={{ gap: 10 }}>
          <h1 className="page-title" style={{ fontSize: 22, margin: 0 }}>Plays</h1>
          <span className="faint xs mono">
            {rows.length.toLocaleString()} / {data[0].length.toLocaleString()}
          </span>
        </div>
        <div className="row wrap" style={{ gap: 6 }}>
          <button
            type="button"
            className={`btn small ${inspectorOpen ? "on-outline" : ""}`}
            aria-pressed={inspectorOpen}
            title="Toggle quick inspector (I)"
            onClick={toggleInspector}
          >
            <IInspector /> Inspector
          </button>
          <button type="button" className="btn small" disabled={busy} onClick={() => void run(pickAndImport)}>
            <IFolder /> Import
          </button>
          <button type="button" className={`btn small ${data[0].length === 0 ? "primary" : ""}`} disabled={busy} onClick={() => void run(syncAllGames)}>
            <ISync /> {busy ? "Syncing…" : "Sync"}
          </button>
        </div>
      </div>

      {/* Compact single-row filter bar with progressive disclosure for secondary filters */}
      <div className="toolbar-strip">
        <input
          ref={searchRef}
          className="input"
          style={{ flex: "1 1 240px" }}
          placeholder="Search title, artist, difficulty, tags… (press /)"
          aria-label="Search plays"
          value={st.q}
          onChange={(e) => setSt({ q: e.target.value })}
        />
        <select className="input" value={st.status} onChange={(e) => setSt({ status: e.target.value })} aria-label="Filter by status">
          <option value="all">All statuses</option>
          <option value="usable">Used for coaching</option>
          <option value="verified">Verified</option>
          <option value="approximate">Approximate</option>
          <option value="mismatch">Mismatch</option>
          <option value="chart_missing">Chart missing</option>
          <option value="unsupported">Unsupported</option>
          <option value="error">Error</option>
        </select>
        <select className="input" value={activeKeyMode ?? ""} aria-label="Filter by key mode" onChange={(e) => {
          setKeyMode(e.target.value ? Number(e.target.value) : null);
          setPage(0);
        }}>
          <option value="">All modes</option>
          {keyModes.map((keys) => <option key={keys} value={keys}>{keys}K</option>)}
        </select>
        <select className="input" value={st.grade} onChange={(e) => setSt({ grade: e.target.value })} aria-label="Filter by grade">
          <option value="all">All grades</option>
          {GRADES.map((g) => <option key={g}>{g}</option>)}
        </select>
        <button
          type="button"
          className={`btn small ${showFilters || extraFilterCount > 0 ? "on-outline" : ""}`}
          aria-expanded={showFilters}
          onClick={() => setShowFilters((v) => !v)}
        >
          <ISliders /> Filters{extraFilterCount > 0 ? ` (${extraFilterCount})` : ""}
        </button>
        {anyFilterActive && (
          <button type="button" className="btn ghost small" onClick={() => { setKeyMode(null); setSt(INITIAL_LIBRARY_STATE); }}>
            Reset
          </button>
        )}
      </div>

      {showFilters && (
        <div className="filter-drawer row wrap">
          <label className="field-inline">
            <span>Device</span>
            <select className="input" value={st.device} onChange={(e) => setSt({ device: e.target.value })}>
              <option value="all">All devices</option>
              <option value="none">No profile</option>
              {data[1].map((d) => <option key={d.id} value={String(d.id)}>{d.name}</option>)}
            </select>
          </label>
          <label className="field-inline">
            <span>From</span>
            <input className="input" type="date" value={st.from} onChange={(e) => setSt({ from: e.target.value })} />
          </label>
          <label className="field-inline">
            <span>To</span>
            <input className="input" type="date" value={st.to} onChange={(e) => setSt({ to: e.target.value })} />
          </label>
          <label className="field-inline">
            <span>Min acc %</span>
            <input className="input mono" style={{ width: 92 }} type="number" placeholder="90" value={st.minAcc} onChange={(e) => setSt({ minAcc: e.target.value })} />
          </label>
        </div>
      )}

      {data[0].length === 0 ? (
        <div className="card">
          <Empty title="No plays imported yet">Sync your Quaver or osu! folder, or import .qr/.osr replays and their .qua/.osu charts directly.</Empty>
        </div>
      ) : (
        <div className={`plays-workspace ${showInspectorPane ? "with-inspector" : ""}`}>
          <div className="table-frame">
            <div className="table-foot faint xs" style={{ alignItems: "center", borderTop: 0, borderBottom: "1px solid var(--line)" }}>
              <span role="status">
                Showing {start > 0 && `${(start + 1).toLocaleString()}–`}{(start + visible.length).toLocaleString()} of {rows.length.toLocaleString()} plays
              </span>
              <span className="faint xs">
                <span className="kbd">↑</span> <span className="kbd">↓</span> select · <span className="kbd">Enter</span> review · <span className="kbd">R</span> studio · <span className="kbd">I</span> inspector
              </span>
              {lastPage > 0 && (
                <div className="row wrap" style={{ gap: 6 }}>
                  <button type="button" className="btn ghost small" aria-disabled={page === 0} style={{ opacity: page === 0 ? 0.42 : undefined }} onClick={() => page > 0 && setPage(page - 1)}>
                    Previous 100
                  </button>
                  <button type="button" className="btn ghost small" aria-disabled={page === lastPage} style={{ opacity: page === lastPage ? 0.42 : undefined }} onClick={() => page < lastPage && setPage(page + 1)}>
                    Load 100 more
                  </button>
                </div>
              )}
            </div>
            <div className="table-scroll">
              <table className="table">
                <thead>
                  <tr>
                    <th style={{ width: 44 }} />
                    {th("title", "Chart")}
                    {th("played_at", "Played")}
                    {th("accuracy", "Accuracy", "r")}
                    <th>Grade</th>
                    {th("spread", "Spread", "r")}
                    {th("bias", "Bias", "r")}
                    <th>Status</th>
                    <th className="r">Open</th>
                  </tr>
                </thead>
                <tbody>
                  {visible.map((p) => {
                    const isFocused = inspectedPlay?.id === p.id;
                    const isCurrent = nav.playId === p.id;
                    return (
                      <tr
                        key={p.id}
                        className={`${isFocused ? "row-focused" : ""} ${isCurrent ? "row-selected" : ""}`}
                        onClick={() => setFocusedId(p.id)}
                        onDoubleClick={() => nav.go("session", p.id, "review")}
                      >
                        <td><Cover play={p} size={32} /></td>
                        <td>
                          <button
                            type="button"
                            className="btn ghost small"
                            style={{ color: "inherit", fontWeight: 500, textAlign: "left", whiteSpace: "normal", minHeight: 24, paddingInline: 2 }}
                            onClick={(e) => {
                              e.stopPropagation();
                              nav.go("session", p.id, "review");
                            }}
                          >
                            {p.title}
                          </button>
                          <div className="faint xs">
                            {p.key_count ? <span className="kind-tag mono">{p.key_count}K</span> : null}{" "}
                            {isOsu(p.game) ? "osu!mania · " : ""}{p.artist} · {p.difficulty_name}
                            {p.rate !== 1 ? ` · ${p.rate}×` : ""}
                            {p.mod_names ? ` · ${p.mod_names}` : ""}
                            {p.tags ? ` · ${p.tags}` : ""}
                          </div>
                        </td>
                        <td className="muted xs">{fmtDateTime(p.played_at)}</td>
                        <td className="r mono">{p.accuracy.toFixed(2)}%</td>
                        <td><Grade g={p.grade} /></td>
                        <td className="r mono" title="Timing spread (MAD)">{p.spread != null ? `${fmtNum(p.spread)} ms` : "—"}</td>
                        <td className="r mono" title="Median hit error (negative = early)">{fmtMs(p.bias)}</td>
                        <td><Status s={p.status} /></td>
                        <td className="r">
                          <button
                            type="button"
                            className="btn ghost small"
                            title="Open in Replay Studio"
                            onClick={(e) => {
                              e.stopPropagation();
                              nav.go("session", p.id, "replay");
                            }}
                          >
                            <IPlay width={13} height={13} /> Studio
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            {rows.length === 0 && <div className="faint small" style={{ padding: 20 }}>No plays match these filters.</div>}
            <div className="table-foot faint xs">
              <span>Spread = MAD (lower is tighter) · Bias = median hit error (− early / + late)</span>
            </div>
          </div>

          {showInspectorPane && inspectedPlay && (
            <aside className="plays-inspector" aria-label="Selected play inspector">
              <div className="plays-inspector-head">
                <Cover play={inspectedPlay} size={48} />
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div className="row" style={{ gap: 6, marginBottom: 4 }}>
                    <Grade g={inspectedPlay.grade} />
                    <Status s={inspectedPlay.status} />
                    {inspectedPlay.key_count ? <span className="kind-tag mono">{inspectedPlay.key_count}K</span> : null}
                  </div>
                  <h2 className="plays-inspector-title">{inspectedPlay.title}</h2>
                  <div className="faint xs ellipsis">
                    {inspectedPlay.artist} · {inspectedPlay.difficulty_name}
                    {inspectedPlay.rate !== 1 ? ` · ${inspectedPlay.rate}×` : ""}
                  </div>
                </div>
              </div>

              {/* Contextual comparison against player's own verified median */}
              {baseline.n >= 3 && baseline.acc != null && (
                <div className="editorial-context-pill" style={{ marginBottom: 0 }}>
                  {Math.abs(inspectedPlay.accuracy - baseline.acc) < 0.6
                    ? `Typical accuracy vs your ${baseline.acc.toFixed(1)}% median`
                    : inspectedPlay.accuracy > baseline.acc
                      ? `+${(inspectedPlay.accuracy - baseline.acc).toFixed(1)} pp above your ${baseline.acc.toFixed(1)}% median`
                      : `−${(baseline.acc - inspectedPlay.accuracy).toFixed(1)} pp below your ${baseline.acc.toFixed(1)}% median`}
                </div>
              )}

              <dl className="plays-inspector-grid">
                <div className="plays-inspector-stat">
                  <dt>Accuracy</dt>
                  <dd>{inspectedPlay.accuracy.toFixed(2)}%</dd>
                </div>
                <div className="plays-inspector-stat">
                  <dt>Spread (MAD)</dt>
                  <dd>{inspectedPlay.spread != null ? `${fmtNum(inspectedPlay.spread)} ms` : "—"}</dd>
                </div>
                <div className="plays-inspector-stat">
                  <dt>Misses</dt>
                  <dd>{inspectedPlay.counts[5] ?? 0}</dd>
                </div>
                <div className="plays-inspector-stat">
                  <dt>Max combo</dt>
                  <dd>{inspectedPlay.max_combo.toLocaleString()}×</dd>
                </div>
              </dl>

              <div>
                <div className="faint xs" style={{ marginBottom: 6 }}>Timing bias</div>
                <SignedTimingGauge value={inspectedPlay.bias} span={40} width={140} />
              </div>

              <JudgementBar counts={inspectedPlay.counts} game={inspectedPlay.game} compact />

              <div className="stack" style={{ gap: 6 }}>
                <button
                  type="button"
                  className="btn primary"
                  style={{ width: "100%" }}
                  onClick={() => nav.go("session", inspectedPlay.id, "review")}
                >
                  <IAnalysis /> Open Play Review
                </button>
                <div className="row" style={{ gap: 6 }}>
                  <button
                    type="button"
                    className="btn small"
                    style={{ flex: 1 }}
                    onClick={() => nav.go("session", inspectedPlay.id, "replay")}
                  >
                    <IPlay /> Replay Studio
                  </button>
                  <button
                    type="button"
                    className="btn small"
                    style={{ flex: 1 }}
                    onClick={() => nav.go("session", inspectedPlay.id, "hands")}
                  >
                    Hands
                  </button>
                </div>
                {!isOsu(inspectedPlay.game) && (
                  <button
                    type="button"
                    className="btn ghost small"
                    style={{ width: "100%" }}
                    onClick={async () => {
                      try {
                        const r = await api.launchInQuaver({ chartId: inspectedPlay.chart_id ?? undefined, playId: inspectedPlay.id });
                        nav.toast(r.mode === "app_only" ? `Opened Quaver — search for "${r.title}"` : `Opening ${r.title} in Quaver…`);
                      } catch (err) {
                        nav.toast(String(err), "err");
                      }
                    }}
                  >
                    Launch in Quaver
                  </button>
                )}
              </div>
            </aside>
          )}
        </div>
      )}
    </div>
  );
}
