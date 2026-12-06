import { useEffect, useMemo, useState } from "react";
import { IFolder, IPlay, ISliders, ISync } from "../components/Icons";
import {
  Cover,
  Empty,
  ErrorNote,
  Grade,
  INITIAL_LIBRARY_STATE,
  Loading,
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

export function Library() {
  const nav = useNav();
  const { data, error } = useLoad(() => Promise.all([api.listPlays(), api.listDevices()]), [nav.version]);
  const [storedFilters] = useState(readLibraryFilters);
  // The initial navigation state is shared with App. Keep subsequent edits in navigation state.
  const st = nav.libraryState === INITIAL_LIBRARY_STATE ? storedFilters : nav.libraryState;
  const [requestedPage, setPage] = useState(0);
  const [showFilters, setShowFilters] = useState(false);
  const [busy, setBusy] = useState(false);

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
  const anyFilterActive = Boolean(st.q.trim()) || st.status !== "all" || st.grade !== "all" || extraFilterCount > 0;

  const rows = useMemo(() => {
    if (!data) return [];
    const needle = st.q.trim().toLowerCase();
    const fromMs = st.from ? parseLocalDateStart(st.from) : null;
    const toMs = st.to ? parseLocalDateEnd(st.to) : null;
    const minAccNum = st.minAcc.trim() !== "" ? Number(st.minAcc) : NaN;
    const f = data[0].filter((p) => {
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
  }, [data, st]);
  const { page, lastPage, start, visible } = getLibraryPage(rows, requestedPage);

  const run = async (fn: () => Promise<any>) => {
    setBusy(true);
    try {
      const r = await fn();
      if (r) nav.toast(describeReport(r));
      nav.bump();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(false);
    }
  };

  if (error) return <div className="page-inner"><ErrorNote error={error} /></div>;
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

  return (
    <div className="page-inner">
      <div className="page-header">
        <div className="page-header-copy">
          <h1 className="page-title">Library</h1>
          <p className="page-sub">
            {rows.length.toLocaleString()} of {data[0].length.toLocaleString()} imported plays. Open a chart title to review its timing.
          </p>
        </div>
        <div className="page-header-actions">
          <button type="button" className="btn" disabled={busy} onClick={() => void run(pickAndImport)}>
            <IFolder /> Import files
          </button>
          <button type="button" className={`btn ${data[0].length === 0 ? "primary" : ""}`} disabled={busy} onClick={() => void run(syncAllGames)}>
            <ISync /> {busy ? "Syncing…" : "Sync replays"}
          </button>
        </div>
      </div>

      {/* Compact single-row filter bar with progressive disclosure for secondary filters */}
      <div className="toolbar-strip">
        <input
          className="input"
          style={{ flex: "1 1 240px" }}
          placeholder="Search title, artist, difficulty, tags…"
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
          <button type="button" className="btn ghost small" onClick={() => setSt(INITIAL_LIBRARY_STATE)}>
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
        <div className="table-frame">
          <div className="table-foot faint xs" style={{ alignItems: "center", borderTop: 0, borderBottom: "1px solid var(--line)" }}>
            <span role="status">
              Showing {start > 0 && `${(start + 1).toLocaleString()}–`}{(start + visible.length).toLocaleString()} of {rows.length.toLocaleString()} plays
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
                  <th style={{ width: 48 }} />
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
                  const isCurrent = nav.playId === p.id;
                  return (
                    <tr key={p.id} className={isCurrent ? "row-selected" : undefined}>
                      <td><Cover play={p} size={34} /></td>
                      <td>
                        <button
                          type="button"
                          className="btn ghost small"
                          style={{ color: "inherit", fontWeight: 500, textAlign: "left", whiteSpace: "normal", minHeight: 24 }}
                          onClick={() => nav.go("session", p.id, "review")}
                        >
                          {p.title}
                        </button>
                        <div className="faint xs">
                          {isOsu(p.game) ? "osu!mania · " : ""}{p.artist} · {p.key_count ?? "?"}K {p.difficulty_name}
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
                        <div className="row" style={{ justifyContent: "flex-end", gap: 4 }}>
                          <button
                            type="button"
                            className="btn ghost small"
                            title="Open in Replay Studio"
                            onClick={() => nav.go("session", p.id, "replay")}
                          >
                            <IPlay width={13} height={13} /> Studio
                          </button>
                          <button
                            type="button"
                            className="btn ghost small"
                            title="Launch chart in Quaver"
                            onClick={async () => {
                              try {
                                const r = await api.launchInQuaver({ chartId: p.chart_id ?? undefined, playId: p.id });
                                nav.toast(r.mode === "app_only" ? `Opened Quaver — search for "${r.title}"` : `Opening ${r.title} in Quaver…`);
                              } catch (err) {
                                nav.toast(String(err), "err");
                              }
                            }}
                          >
                            Quaver
                          </button>
                        </div>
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
      )}
    </div>
  );
}
