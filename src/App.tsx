import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Logo } from "./components/Art";
import { CommandPalette } from "./components/CommandPalette";
import {
  IAnalysis,
  IChevron,
  IClose,
  IGamepad,
  IHome,
  ILibrary,
  IMax,
  IMin,
  IProgress,
  ISettings,
  ISidebar,
  ITarget,
  ITraining,
} from "./components/Icons";
import { HelpDialog, TourCard } from "./components/Help";
import { StudioArcade } from "./components/StudioArcade";
import {
  DEFAULT_VIEW,
  INITIAL_LIBRARY_STATE,
  NavCtx,
  OverflowMenu,
  PAGE_LABELS,
  PAGE_SUBVIEWS,
  type AnyView,
  type LibraryViewState,
  type Nav,
  type Page,
  type PageViews,
  type SessionTab,
} from "./components/ui";
import { api, type GameId, type PlaySummary } from "./lib/api";
import { GAME_LABEL } from "./lib/format";
import { markTourDone, TOUR_STEPS, tourDone } from "./lib/help";
import { RELEASES_LATEST_URL, useAppUpdater } from "./lib/updater";
import { Calibration } from "./pages/Calibration";
import { Devices } from "./pages/Devices";
import { Home } from "./pages/Home";
import { Library } from "./pages/Library";
import { Progress } from "./pages/Progress";
import { Session } from "./pages/Session";
import { SettingsPage } from "./pages/Settings";
import { Training } from "./pages/Training";

interface NavGroup {
  label: string;
  items: { page: Page; label: string; icon: typeof IHome; shortcutIndex: number }[];
}

const NAV_GROUPS: NavGroup[] = [
  {
    label: "Review",
    items: [
      { page: "home", label: "Home", icon: IHome, shortcutIndex: 0 },
      { page: "library", label: "Library", icon: ILibrary, shortcutIndex: 1 },
      { page: "session", label: "Analysis", icon: IAnalysis, shortcutIndex: 2 },
    ],
  },
  {
    label: "Practice",
    items: [
      { page: "training", label: "Training", icon: ITraining, shortcutIndex: 3 },
      { page: "progress", label: "Progress", icon: IProgress, shortcutIndex: 4 },
    ],
  },
  {
    label: "Setup",
    items: [
      { page: "calibration", label: "Calibration", icon: ITarget, shortcutIndex: 5 },
      { page: "devices", label: "Games & Devices", icon: IGamepad, shortcutIndex: 6 },
      { page: "settings", label: "Settings", icon: ISettings, shortcutIndex: 7 },
    ],
  },
];

const FLAT_PAGES: Page[] = ["home", "library", "session", "training", "progress", "calibration", "devices", "settings"];

function TitleBar({
  collapsed,
  onToggleSidebar,
  page,
  views,
  activePlayTitle,
  syncProgress,
  onSelectSubView,
  onOpenPalette,
  onOpenHelp,
  games,
  activeGame,
  onSelectGame,
}: {
  collapsed: boolean;
  onToggleSidebar: () => void;
  page: Page;
  views: PageViews;
  activePlayTitle: string | null;
  syncProgress: string | null;
  onSelectSubView: (view: AnyView) => void;
  onOpenPalette: () => void;
  onOpenHelp: () => void;
  games: GameId[];
  activeGame: GameId | null;
  onSelectGame: (game: GameId) => void;
}) {
  const safeWin = () => {
    try {
      return getCurrentWindow();
    } catch {
      return null;
    }
  };
  const subs = PAGE_SUBVIEWS[page];
  const currentViewId = views[page];
  const currentSub = subs.find((s) => s.id === currentViewId);

  return (
    <div className="titlebar">
      <button
        type="button"
        className="tb-sidebar-btn"
        aria-label={collapsed ? "Expand sidebar (Ctrl+B)" : "Collapse sidebar (Ctrl+B)"}
        title={collapsed ? "Expand sidebar (Ctrl+B)" : "Collapse sidebar (Ctrl+B)"}
        onClick={onToggleSidebar}
      >
        <ISidebar />
      </button>

      <div className="tb-context">
        <span className="tb-area">{PAGE_LABELS[page]}</span>
        {page === "session" && activePlayTitle && (
          <>
            <span className="tb-sep" aria-hidden="true">/</span>
            <span className="tb-play ellipsis">{activePlayTitle}</span>
          </>
        )}
        {currentSub && (
          <>
            <span className="tb-sep" aria-hidden="true">/</span>
            {collapsed && subs.length > 1 ? (
              <OverflowMenu
                label={currentSub.shortLabel ?? currentSub.label}
                align="left"
                items={subs.map((s) => ({
                  id: s.id,
                  label: s.label,
                  checked: s.id === currentViewId,
                  onSelect: () => onSelectSubView(s.id as AnyView),
                }))}
              />
            ) : (
              <span className="tb-view">{currentSub.shortLabel ?? currentSub.label}</span>
            )}
          </>
        )}
      </div>

      <div className="drag" data-tauri-drag-region />

      <div className="tb-tools">
        {syncProgress && (
          <span className="tb-sync" role="status" aria-live="polite" title={syncProgress}>
            <span className="sync-pill-dot" aria-hidden="true" />
            <span>{syncProgress}</span>
          </span>
        )}
        {games.length > 1 && activeGame && (
          <div className="seg tb-game-switch" role="group" aria-label="Game the coach looks at">
            {games.map((g) => (
              <button
                key={g}
                type="button"
                className={g === activeGame ? "on" : ""}
                aria-pressed={g === activeGame}
                title={`Coach ${GAME_LABEL[g] ?? g} plays`}
                onClick={() => onSelectGame(g)}
              >
                {GAME_LABEL[g] ?? g}
              </button>
            ))}
          </div>
        )}
        <button
          type="button"
          className="tb-cmd-btn"
          onClick={onOpenPalette}
          title="Command palette (Ctrl+K)"
        >
          <span>Jump or search…</span>
          <span className="kbd">Ctrl+K</span>
        </button>
        <button type="button" className="tb-help-btn" onClick={onOpenHelp} aria-label="Help for this page (F1)" title="Help for this page (F1)">
          ?
        </button>
      </div>

      <button type="button" className="tb-win" aria-label="Minimise" onClick={() => safeWin()?.minimize()}><IMin /></button>
      <button type="button" className="tb-win" aria-label="Maximise" onClick={() => safeWin()?.toggleMaximize()}><IMax /></button>
      <button type="button" className="tb-win close" aria-label="Close" onClick={() => safeWin()?.close()}><IClose /></button>
    </div>
  );
}

export default function App() {
  const [page, setPage] = useState<Page>("home");
  const [playId, setPlayId] = useState<number | null>(null);
  const [views, setViews] = useState<PageViews>(DEFAULT_VIEW);
  const [expandedPages, setExpandedPages] = useState<Record<Page, boolean>>({
    home: false,
    library: false,
    session: true,
    training: false,
    progress: false,
    calibration: false,
    devices: false,
    settings: false,
  });
  const [collapsed, setCollapsed] = useState<boolean>(() => {
    try {
      return localStorage.getItem("rhythmsync.sidebar_collapsed") === "1";
    } catch {
      return false;
    }
  });
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [arcadeOpen, setArcadeOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  // First launch walks through the main areas once; the ? button reopens it.
  const [tourIndex, setTourIndex] = useState<number | null>(() => (tourDone() ? null : 0));
  const [libraryState, setLibraryState] = useState<LibraryViewState>(INITIAL_LIBRARY_STATE);
  const [version, setVersion] = useState(0);
  const [gameState, setGameState] = useState<{ games: GameId[]; active: GameId | null }>({ games: [], active: null });
  const [toastMsg, setToast] = useState<{ msg: string; kind: "ok" | "err"; ms?: number } | null>(null);
  const [toastHover, setToastHover] = useState(false);
  const [settings, setSettings] = useState<Record<string, string>>({});
  const [playsCache, setPlaysCache] = useState<PlaySummary[]>([]);
  const [syncProgress, setSyncProgress] = useState<string | null>(null);

  const syncingRef = useRef(false);
  const pendingPollRef = useRef(false);
  const logoTapRef = useRef<{ count: number; lastAt: number }>({ count: 0, lastAt: 0 });

  const last = playsCache[0] ?? null;
  const activePlay = useMemo(
    () => (playId != null ? playsCache.find((p) => p.id === playId) ?? null : null),
    [playsCache, playId],
  );

  const toggleSidebar = useCallback(() => {
    setCollapsed((prev) => {
      const next = !prev;
      try {
        localStorage.setItem("rhythmsync.sidebar_collapsed", next ? "1" : "0");
      } catch {
        // Ignore storage restrictions
      }
      return next;
    });
  }, []);

  const reloadSettings = useCallback(() => {
    api.getSettings().then(setSettings).catch(() => {});
  }, []);
  useEffect(reloadSettings, [reloadSettings]);

  // Subtle non-blocking progress indicator while background sync/recompute runs.
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<{ stage?: string; done?: number; total?: number }>("import-progress", (ev) => {
      const p = ev.payload;
      if (!p?.stage || p.stage === "done") {
        setSyncProgress(null);
      } else if (p.total && p.total > 0) {
        const verb = p.stage === "recomputing" ? "Analysing" : "Syncing";
        setSyncProgress(`${verb} ${p.done ?? 0}/${p.total}…`);
      } else {
        setSyncProgress("Syncing Quaver…");
      }
    }).then((fn) => { unlisten = fn; }).catch(() => {});
    return () => { if (unlisten) unlisten(); };
  }, []);

  // Live osu! replay watcher: one catch-up sync at launch, then only files osu! just wrote.
  useEffect(() => {
    if (settings.auto_sync_quaver === "0") return;
    let alive = true;
    let busy = false;
    let again = false;
    const poll = async (full: boolean) => {
      if (!alive) return;
      if (busy) {
        again = true;
        return;
      }
      busy = true;
      try {
        const r = await api.pollOsuChanges(full);
        if (alive && r.imported > 0) {
          setToast({ msg: `Live-synced ${r.imported} new osu!mania ${r.imported === 1 ? "play" : "plays"}`, kind: "ok", ms: 7000 });
          setVersion((v) => v + 1);
        }
      } catch {
        // Silent when osu! isn't installed.
      } finally {
        busy = false;
        if (again && alive) {
          again = false;
          window.setTimeout(() => void poll(false), 250);
        }
      }
    };
    const initTimer = window.setTimeout(() => void poll(true), 3200);
    let unlisten: (() => void) | null = null;
    listen("osu-files-changed", () => void poll(false))
      .then((fn) => {
        if (alive) unlisten = fn;
        else fn();
      })
      .catch(() => {});
    return () => {
      alive = false;
      window.clearTimeout(initTimer);
      if (unlisten) unlisten();
    };
  }, [settings.auto_sync_quaver]);

  // Live Quaver replay watcher
  useEffect(() => {
    if (settings.auto_sync_quaver === "0") return;
    let alive = true;
    const poll = async () => {
      if (!alive) return;
      if (syncingRef.current) {
        pendingPollRef.current = true;
        return;
      }
      syncingRef.current = true;
      pendingPollRef.current = false;
      try {
        const res = await api.pollQuaverChanges();
        if (!alive) return;
        if (res.imported > 0) {
          if (res.latest_rep) {
            const lr = res.latest_rep;
            const tag = lr.tier === "clean" || lr.clean ? "Clean rep!" : lr.tier === "progress" ? "Progress!" : "Rep logged";
            const winNote = lr.win ? ` (${lr.win})` : "";
            setToast({
              msg: `${tag}${winNote} · ${lr.exercise_title} (${lr.auto_reps}/${lr.target_reps}) — ${lr.headline}`,
              kind: "ok",
              ms: 10_000,
            });
            window.dispatchEvent(new CustomEvent("rhythmsync:new-rep", { detail: lr }));
          } else {
            setToast({ msg: `Live-synced ${res.imported} new Quaver ${res.imported === 1 ? "play" : "plays"}`, kind: "ok", ms: 7000 });
          }
          setVersion((v) => v + 1);
        }
      } catch {
        // Silent if Quaver isn't configured yet
      } finally {
        syncingRef.current = false;
        if (pendingPollRef.current && alive) {
          pendingPollRef.current = false;
          window.setTimeout(() => { void poll(); }, 250);
        }
      }
    };
    const initTimer = window.setTimeout(poll, 2400);
    const interval = window.setInterval(poll, 20_000);
    const onFocus = () => { void poll(); };
    window.addEventListener("focus", onFocus);
    let unlistenReplay: (() => void) | null = null;
    listen("quaver-replay-detected", () => { void poll(); })
      .then((fn) => { unlistenReplay = fn; })
      .catch(() => {});
    return () => {
      alive = false;
      window.clearTimeout(initTimer);
      window.clearInterval(interval);
      window.removeEventListener("focus", onFocus);
      if (unlistenReplay) unlistenReplay();
    };
  }, [settings.auto_sync_quaver]);

  // Listen for queued Quaver settings, playlist syncs, and song catalog updates
  useEffect(() => {
    let unlistenSettings: (() => void) | null = null;
    let unlistenPlaylists: (() => void) | null = null;
    let unlistenSongs: (() => void) | null = null;
    let unlistenCatalog: (() => void) | null = null;

    listen<{ applied: string[] }>("quaver-settings-applied", (ev) => {
      const items = ev.payload?.applied ?? [];
      if (items.length > 0) {
        setToast({ msg: `Quaver closed — automatically applied ${items.join(", ")} to quaver.cfg.`, kind: "ok", ms: 10_000 });
        setVersion((v) => v + 1);
      }
    }).then((fn) => { unlistenSettings = fn; }).catch(() => {});

    listen<{ synced?: number; removed?: number }>("quaver-playlists-synced", (ev) => {
      const s = ev.payload?.synced ?? 0;
      const r = ev.payload?.removed ?? 0;
      if (s > 0 || r > 0) {
        setToast({
          msg: `Quaver closed — synced ${s} RhythmSync playlist${s === 1 ? "" : "s"} to quaver.db${r > 0 ? ` (removed ${r})` : ""}.`,
          kind: "ok",
          ms: 9000,
        });
        setVersion((v) => v + 1);
      }
    }).then((fn) => { unlistenPlaylists = fn; }).catch(() => {});

    listen("quaver-songs-changed", () => {
      api.syncChartCatalog().then((rep) => {
        if (rep.newly_indexed > 0 || rep.updated > 0 || rep.removed > 0) {
          setToast({
            msg: `Catalog updated: +${rep.newly_indexed} new chart${rep.newly_indexed === 1 ? "" : "s"} indexed.`,
            kind: "ok",
            ms: 6000,
          });
          setVersion((v) => v + 1);
        }
      }).catch(() => {});
    }).then((fn) => { unlistenSongs = fn; }).catch(() => {});

    listen<{ done?: number; total?: number; stage?: string }>("catalog-progress", (ev) => {
      const p = ev.payload;
      if (p?.stage === "done" || !p?.total || (p.done ?? 0) >= p.total) {
        setSyncProgress(null);
      } else {
        setSyncProgress(`Indexing songs ${p.done ?? 0}/${p.total}…`);
      }
    }).then((fn) => { unlistenCatalog = fn; }).catch(() => {});

    return () => {
      if (unlistenSettings) unlistenSettings();
      if (unlistenPlaylists) unlistenPlaylists();
      if (unlistenSongs) unlistenSongs();
      if (unlistenCatalog) unlistenCatalog();
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    api.listPlays().then((p) => {
      if (cancelled) return;
      setPlaysCache(p);
      setPlayId((cur) => {
        if (cur != null && p.some((x) => x.id === cur)) return cur;
        return p.find((x) => x.status === "verified" || x.status === "approximate")?.id ?? p[0]?.id ?? null;
      });
    }).catch(() => {});
    return () => { cancelled = true; };
  }, [version]);

  useEffect(() => {
    if (!toastMsg || toastHover) return;
    const t = setTimeout(() => setToast(null), toastMsg.ms ?? 5200);
    return () => clearTimeout(t);
  }, [toastMsg, toastHover]);

  const setView = useCallback(<P extends Page>(p: P, view: PageViews[P]) => {
    setViews((prev) => (prev[p] === view ? prev : { ...prev, [p]: view }));
    document.querySelector(".page")?.scrollTo({ top: 0 });
  }, []);

  const setSessionTab = useCallback((tab: SessionTab) => {
    setViews((prev) => ({ ...prev, session: tab }));
    document.querySelector(".page")?.scrollTo({ top: 0 });
  }, []);

  const go = useCallback((p: Page, id?: number, view?: AnyView) => {
    if (id != null) setPlayId(id);
    if (view != null) {
      setViews((prev) => ({ ...prev, [p]: view }));
    } else if (p === "session" && id != null && id !== playId) {
      setViews((prev) => ({ ...prev, session: "review" }));
    }
    if (PAGE_SUBVIEWS[p].length > 0) {
      setExpandedPages({
        home: false,
        library: false,
        session: p === "session",
        training: p === "training",
        progress: p === "progress",
        calibration: p === "calibration",
        devices: p === "devices",
        settings: p === "settings",
      });
    }
    setPage(p);
    document.querySelector(".page")?.scrollTo({ top: 0 });
  }, [playId]);

  const toast = useCallback((msg: string, kind: "ok" | "err" = "ok") => {
    setToast({ msg, kind });
  }, []);
  const bump = useCallback(() => setVersion((v) => v + 1), []);
  useEffect(() => {
    let live = true;
    api
      .appInfo()
      .then((i) => live && setGameState({ games: i.games ?? [], active: i.active_game ?? null }))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [version]);
  const selectGame = useCallback(
    (g: GameId) => {
      api
        .setSetting("active_game", g)
        .then(() => {
          toast(`Coaching ${GAME_LABEL[g] ?? g} plays`);
          bump();
        })
        .catch((err) => toast(String(err), "err"));
    },
    [bump, toast],
  );
  const openCommandPalette = useCallback(() => setPaletteOpen(true), []);
  const updater = useAppUpdater(settings, toast);

  const nav: Nav = useMemo(
    () => ({
      page,
      playId,
      views,
      sessionTab: views.session,
      setSessionTab,
      setView,
      go,
      openCommandPalette,
      libraryState,
      setLibraryState,
      toast,
      version,
      bump,
      settings,
      reloadSettings,
      updater,
    }),
    [page, playId, views, setSessionTab, setView, go, openCommandPalette, libraryState, toast, version, bump, settings, reloadSettings, updater],
  );

  // Global keyboard shortcuts: Ctrl+K palette, Ctrl+B sidebar, Alt+1..8 areas, Alt+Shift+1..5 sub-views.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (document.body.dataset.calibrating === "1") return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((prev) => !prev);
        return;
      }
      if (paletteOpen || arcadeOpen || helpOpen) return;
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "b") {
        e.preventDefault();
        toggleSidebar();
        return;
      }
      if (e.altKey && e.shiftKey && !e.ctrlKey && !e.metaKey) {
        const codeMatch = /^Digit([1-5])$/.exec(e.code);
        const subIdx = codeMatch ? Number(codeMatch[1]) - 1 : -1;
        const subs = PAGE_SUBVIEWS[page];
        if (subIdx >= 0 && subIdx < subs.length) {
          e.preventDefault();
          setView(page, subs[subIdx].id as never);
        }
        return;
      }
      if (!e.altKey || e.ctrlKey || e.metaKey) return;
      const idx = Number(e.key) - 1;
      if (idx >= 0 && idx < FLAT_PAGES.length) {
        e.preventDefault();
        go(FLAT_PAGES[idx]);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [page, paletteOpen, arcadeOpen, helpOpen, toggleSidebar, go, setView]);

  const endTour = useCallback(() => {
    setTourIndex(null);
    markTourDone();
  }, []);

  // Each tour step shows its area behind the card.
  useEffect(() => {
    if (tourIndex == null) return;
    const step = TOUR_STEPS[tourIndex];
    go(step.page, undefined, step.view);
  }, [tourIndex]); // only when the step changes, not on every navigation

  useEffect(() => {
    const onF1 = (e: KeyboardEvent) => {
      if (e.key !== "F1" || document.body.dataset.calibrating === "1") return;
      e.preventDefault();
      setHelpOpen((v) => !v);
    };
    window.addEventListener("keydown", onF1);
    return () => window.removeEventListener("keydown", onF1);
  }, []);

  const handleBrandClick = () => {
    const now = Date.now();
    const cur = logoTapRef.current;
    const count = now - cur.lastAt < 900 ? cur.count + 1 : 1;
    logoTapRef.current = { count, lastAt: now };
    if (count >= 7) {
      logoTapRef.current = { count: 0, lastAt: 0 };
      setArcadeOpen(true);
    }
  };

  const reduce = settings.reduce_motion === "1";

  return (
    <NavCtx.Provider value={nav}>
      <div className={`shell ${collapsed ? "sidebar-collapsed" : ""} ${reduce ? "reduce-motion" : ""}`}>
        <aside className="sidebar" aria-label="Application navigation">
          <div className="brand" title="RhythmSync" onClick={handleBrandClick}>
            <Logo size={collapsed ? 30 : 32} />
            {!collapsed && (
              <div className="brand-name">
                Rhythm<b>Sync</b>
              </div>
            )}
          </div>

          <nav className="nav" aria-label="Main navigation">
            {NAV_GROUPS.map((group, gi) => (
              <div key={group.label} className="nav-group">
                {!collapsed ? (
                  <div className="nav-group-label">{group.label}</div>
                ) : (
                  gi > 0 && <div className="nav-sep" />
                )}
                {group.items.map(({ page: p, label, icon: Icon, shortcutIndex }) => {
                  const isActive = page === p;
                  const tourFocus = tourIndex != null && TOUR_STEPS[tourIndex].page === p;
                  const subs = PAGE_SUBVIEWS[p];
                  const hasSubs = subs.length > 0;
                  const isExpanded = !collapsed && hasSubs && (expandedPages[p] || isActive);
                  return (
                    <div key={p} className="nav-branch">
                      <div className={`nav-row ${isActive ? "active" : ""} ${tourFocus ? "tour-focus" : ""}`}>
                        <button
                          type="button"
                          className={`nav-btn ${isActive ? "active" : ""}`}
                          aria-current={isActive ? "page" : undefined}
                          title={collapsed ? `${label} (Alt+${shortcutIndex + 1})` : `${label} (Alt+${shortcutIndex + 1})`}
                          onClick={() => go(p)}
                        >
                          <Icon />
                          {!collapsed && <span className="nav-label">{label}</span>}
                        </button>
                        {!collapsed && hasSubs && (
                          <button
                            type="button"
                            className={`nav-expand ${isExpanded ? "open" : ""}`}
                            aria-label={isExpanded ? `Collapse ${label} views` : `Expand ${label} views`}
                            aria-expanded={isExpanded}
                            onClick={(e) => {
                              e.stopPropagation();
                              setExpandedPages((prev) => ({ ...prev, [p]: !isExpanded }));
                            }}
                          >
                            <IChevron width={13} height={13} />
                          </button>
                        )}
                      </div>
                      {isExpanded && (
                        <div className="nav-sub" role="group" aria-label={`${label} views`}>
                          {subs.map((sub) => {
                            const subActive = isActive && views[p] === sub.id;
                            return (
                              <button
                                key={sub.id}
                                type="button"
                                className={subActive ? "active" : ""}
                                aria-current={subActive ? "true" : undefined}
                                onClick={() => go(p, undefined, sub.id as AnyView)}
                              >
                                <span>{sub.shortLabel ?? sub.label}</span>
                              </button>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            ))}
          </nav>

          <div className="sidebar-footer">
            {last && (
              <button
                type="button"
                className="last-play"
                onClick={() => go("session", last.id, "review")}
                title={`Latest play: ${last.title} (${last.accuracy.toFixed(2)}%)`}
              >
                {collapsed ? (
                  <span className={`grade ${last.grade}`}>{last.grade}</span>
                ) : (
                  <>
                    <div className="meta">
                      <div className="t">{last.title}</div>
                      <div className="s">
                        <span className="mono">{last.accuracy.toFixed(1)}%</span>
                        {last.bias != null ? ` · ${last.bias >= 0 ? "+" : "−"}${Math.abs(last.bias).toFixed(0)} ms` : ""}
                      </div>
                    </div>
                    <span className={`grade ${last.grade}`}>{last.grade}</span>
                  </>
                )}
              </button>
            )}
          </div>
        </aside>

        <main className="main">
          <TitleBar
            collapsed={collapsed}
            onToggleSidebar={toggleSidebar}
            page={page}
            views={views}
            activePlayTitle={activePlay?.title ?? null}
            syncProgress={syncProgress}
            onSelectSubView={(v) => setView(page, v as never)}
            onOpenPalette={() => setPaletteOpen(true)}
            onOpenHelp={() => setHelpOpen(true)}
            games={gameState.games}
            activeGame={gameState.active}
            onSelectGame={selectGame}
          />
          {updater.available && !updater.dismissed && (
            <div className="update-banner" role="region" aria-label="App update available">
              <div className="update-banner-copy">
                <strong>RhythmSync v{updater.available.version} is available</strong>
                <span className="muted small">
                  {updater.status === "downloading"
                    ? `Downloading update${updater.progressPct != null ? ` (${updater.progressPct}%)` : ""}…`
                    : updater.status === "installing"
                      ? "Installing update and restarting…"
                      : updater.available.summary ?? "A new signed release is ready to install."}
                </span>
              </div>
              <div className="update-banner-actions">
                <button
                  type="button"
                  className="btn primary small"
                  disabled={updater.status === "downloading" || updater.status === "installing"}
                  onClick={() => void updater.installNow()}
                >
                  {updater.status === "downloading"
                    ? `Downloading${updater.progressPct != null ? ` ${updater.progressPct}%` : "…"}`
                    : updater.status === "installing"
                      ? "Restarting…"
                      : "Update & restart"}
                </button>
                <button
                  type="button"
                  className="btn ghost small"
                  disabled={updater.status === "downloading" || updater.status === "installing"}
                  onClick={() => void api.openExternalUrl(RELEASES_LATEST_URL).catch((e) => toast(String(e), "err"))}
                >
                  Release notes
                </button>
                <button
                  type="button"
                  className="btn ghost small"
                  disabled={updater.status === "downloading" || updater.status === "installing"}
                  onClick={updater.dismiss}
                >
                  Later
                </button>
              </div>
            </div>
          )}
          <div className={`page ${page === "session" && views.session === "replay" ? "page-studio" : ""}`}>
            <div key={page === "session" ? `session-${playId}` : page} className="page-enter">
              {page === "home" && <Home />}
              {page === "library" && <Library />}
              {page === "session" && <Session id={playId} />}
              {page === "training" && <Training />}
              {page === "progress" && <Progress />}
              {page === "calibration" && <Calibration />}
              {page === "devices" && <Devices />}
              {page === "settings" && <SettingsPage />}
            </div>
          </div>
        </main>
      </div>

      <CommandPalette
        open={paletteOpen}
        onClose={() => setPaletteOpen(false)}
        onToggleSidebar={toggleSidebar}
      />

      <StudioArcade open={arcadeOpen} onClose={() => setArcadeOpen(false)} />

      {helpOpen && (
        <HelpDialog
          page={page}
          onClose={() => setHelpOpen(false)}
          onStartTour={() => {
            setHelpOpen(false);
            setTourIndex(0);
          }}
        />
      )}
      {tourIndex != null && (
        <TourCard
          index={tourIndex}
          onBack={() => setTourIndex((i) => Math.max(0, (i ?? 0) - 1))}
          onNext={() => setTourIndex((i) => Math.min(TOUR_STEPS.length - 1, (i ?? 0) + 1))}
          onClose={endTour}
        />
      )}

      {toastMsg && (
        <div
          className={`toast card tight ${toastMsg.kind === "err" ? "toast-err" : "toast-ok"}`}
          role={toastMsg.kind === "err" ? "alert" : "status"}
          aria-live="polite"
          onMouseEnter={() => setToastHover(true)}
          onMouseLeave={() => setToastHover(false)}
        >
          <span className="toast-dot" aria-hidden="true" />
          <span>{toastMsg.msg}</span>
          <button
            type="button"
            className="btn ghost small"
            aria-label="Dismiss notification"
            style={{ padding: "2px 6px", marginLeft: 4 }}
            onClick={() => setToast(null)}
          >
            ✕
          </button>
        </div>
      )}
    </NavCtx.Provider>
  );
}
