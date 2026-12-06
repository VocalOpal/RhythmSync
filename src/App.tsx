import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Logo } from "./components/Art";
import { CommandPalette } from "./components/CommandPalette";
import { HelpDialog, TourCard } from "./components/Help";
import {
  IAnalysis,
  IClose,
  IHome,
  ILab,
  ILibrary,
  IMax,
  IMin,
  IProgress,
  ISettings,
  ISidebar,
  ITarget,
  ITraining,
} from "./components/Icons";
import { StudioArcade } from "./components/StudioArcade";
import {
  DEFAULT_VIEW,
  INITIAL_LIBRARY_STATE,
  NavCtx,
  PAGE_LABELS,
  PAGE_SUBVIEWS,
  type AnyView,
  type DevicesView,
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
import { Home } from "./pages/Home";
import { Library } from "./pages/Library";
import { Progress } from "./pages/Progress";
import { ResearchLab } from "./pages/ResearchLab";
import { Session } from "./pages/Session";
import { SettingsPage } from "./pages/Settings";
import { Training } from "./pages/Training";

interface NavItem {
  page: Page;
  label: string;
  icon: typeof IHome;
  shortcutIndex: number;
}

const PRIMARY_NAV: NavItem[] = [
  { page: "home", label: "Today", icon: IHome, shortcutIndex: 0 },
  { page: "training", label: "Practice", icon: ITraining, shortcutIndex: 1 },
  { page: "library", label: "Plays", icon: ILibrary, shortcutIndex: 2 },
  { page: "progress", label: "Progress", icon: IProgress, shortcutIndex: 3 },
];

const TOOLS_NAV: NavItem[] = [
  { page: "calibration", label: "Calibration Lab", icon: ITarget, shortcutIndex: 4 },
  { page: "research", label: "Research Lab", icon: ILab, shortcutIndex: 5 },
  { page: "settings", label: "Settings", icon: ISettings, shortcutIndex: 6 },
];

const FLAT_PAGES: Page[] = ["home", "training", "library", "progress", "calibration", "research", "settings"];

function TitleBar({
  collapsed,
  onToggleSidebar,
  page,
  activePlayTitle,
  syncProgress,
  onBackToPlays,
  onOpenPalette,
  onOpenHelp,
  games,
  activeGame,
  onSelectGame,
}: {
  collapsed: boolean;
  onToggleSidebar: () => void;
  page: Page;
  activePlayTitle: string | null;
  syncProgress: string | null;
  onBackToPlays: () => void;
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
        {page === "session" && activePlayTitle ? (
          <>
            <button type="button" className="btn ghost small" style={{ padding: "0 4px", minHeight: 22 }} onClick={onBackToPlays}>
              Plays
            </button>
            <span className="tb-sep" aria-hidden="true">/</span>
            <span className="tb-play ellipsis">{activePlayTitle}</span>
          </>
        ) : (
          <span className="tb-area">{PAGE_LABELS[page]}</span>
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
  const [devicesView, setDevicesView] = useState<DevicesView>("quaver");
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
  const [gameState, setGameState] = useState<{ games: GameId[]; active: GameId | null; quaverConnected: boolean }>({
    games: [],
    active: null,
    quaverConnected: false,
  });
  const [toastMsg, setToast] = useState<{ msg: string; kind: "ok" | "err"; ms?: number } | null>(null);
  const [toastHover, setToastHover] = useState(false);
  const [settings, setSettings] = useState<Record<string, string>>({});
  const [playsCache, setPlaysCache] = useState<PlaySummary[]>([]);
  const [syncProgress, setSyncProgress] = useState<string | null>(null);

  const syncingRef = useRef(false);
  const pendingPollRef = useRef(false);
  const logoTapRef = useRef<{ count: number; lastAt: number }>({ count: 0, lastAt: 0 });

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
    setPage(p);
    document.querySelector(".page")?.scrollTo({ top: 0 });
  }, [playId]);

  const goGames = useCallback((sub: DevicesView = "quaver") => {
    setDevicesView(sub);
    setViews((prev) => ({ ...prev, settings: "games" }));
    setPage("settings");
    document.querySelector(".page")?.scrollTo({ top: 0 });
  }, []);

  const toast = useCallback((msg: string, kind: "ok" | "err" = "ok") => {
    setToast({ msg, kind });
  }, []);
  const bump = useCallback(() => setVersion((v) => v + 1), []);
  useEffect(() => {
    let live = true;
    api
      .appInfo()
      .then((i) =>
        live &&
        setGameState({
          games: i.games ?? [],
          active: i.active_game ?? null,
          quaverConnected: Boolean(i.quaver_dir),
        }),
      )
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
      devicesView,
      setDevicesView,
      sessionTab: views.session,
      setSessionTab,
      setView,
      go,
      goGames,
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
    [
      page,
      playId,
      views,
      devicesView,
      setSessionTab,
      setView,
      go,
      goGames,
      openCommandPalette,
      libraryState,
      toast,
      version,
      bump,
      settings,
      reloadSettings,
      updater,
    ],
  );

  // Global keyboard shortcuts: Ctrl+K palette, Ctrl+B sidebar, Alt+1..7 destinations, Alt+Shift+1..5 sub-views.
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
  const hasOsu = gameState.games.includes("osu_mania");
  const isConnected = gameState.quaverConnected || hasOsu;
  const connectionLabel =
    gameState.quaverConnected && hasOsu
      ? "Quaver & osu! connected"
      : gameState.quaverConnected
        ? "Quaver connected"
        : hasOsu
          ? "osu!mania connected"
          : "Connect a game";

  const renderNavItem = ({ page: p, label, icon: Icon, shortcutIndex }: NavItem) => {
    const isActive = page === p;
    const tourFocus = tourIndex != null && TOUR_STEPS[tourIndex].page === p;
    return (
      <div key={p} className={`nav-row ${isActive ? "active" : ""} ${tourFocus ? "tour-focus" : ""}`}>
        <button
          type="button"
          className={`nav-btn ${isActive ? "active" : ""}`}
          aria-current={isActive ? "page" : undefined}
          title={`${label} (Alt+${shortcutIndex + 1})`}
          onClick={() => go(p)}
        >
          <Icon />
          {!collapsed && <span className="nav-label">{label}</span>}
        </button>
      </div>
    );
  };

  return (
    <NavCtx.Provider value={nav}>
      <div className={`shell ${collapsed ? "sidebar-collapsed" : ""} ${reduce ? "reduce-motion" : ""}`}>
        <aside className="sidebar" aria-label="Application navigation">
          <div className="brand" title="RhythmSync" onClick={handleBrandClick}>
            <Logo size={collapsed ? 28 : 30} />
            {!collapsed && (
              <div className="brand-name">
                Rhythm<b>Sync</b>
              </div>
            )}
          </div>

          <nav className="nav" aria-label="Main navigation">
            <div className="nav-group">
              {PRIMARY_NAV.map(renderNavItem)}
            </div>

            {(activePlay || page === "session") && (
              <div className="nav-group">
                {collapsed ? (
                  <div className={`nav-row ${page === "session" ? "active" : ""}`}>
                    <button
                      type="button"
                      className={`nav-btn ${page === "session" ? "active" : ""}`}
                      aria-current={page === "session" ? "page" : undefined}
                      title={activePlay ? `Analysis: ${activePlay.title}` : "Analysis"}
                      onClick={() => go("session")}
                    >
                      <IAnalysis />
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    className={`nav-context-slot ${page === "session" ? "active" : ""}`}
                    aria-current={page === "session" ? "page" : undefined}
                    onClick={() => go("session")}
                    title={activePlay ? `Open analysis for ${activePlay.title}` : "Open play analysis"}
                  >
                    <span className="nav-context-eyebrow">
                      <span>Analysis</span>
                      {activePlay && <span className={`grade ${activePlay.grade}`}>{activePlay.grade}</span>}
                    </span>
                    <span className="nav-context-title">{activePlay ? activePlay.title : "Selected play"}</span>
                    {activePlay && (
                      <span className="nav-context-sub">
                        {activePlay.accuracy.toFixed(1)}%
                        {activePlay.bias != null ? ` · ${activePlay.bias >= 0 ? "+" : "−"}${Math.abs(activePlay.bias).toFixed(0)} ms` : ""}
                      </span>
                    )}
                  </button>
                )}
              </div>
            )}

            <div className="nav-section-divider" />

            <div className="nav-group">
              {!collapsed && <div className="nav-group-label">Tools</div>}
              {TOOLS_NAV.map(renderNavItem)}
            </div>
          </nav>

          <div className="sidebar-footer">
            <button
              type="button"
              className={`sidebar-connection ${isConnected ? "connected" : ""}`}
              title={`${connectionLabel} — open Games & Devices`}
              onClick={() => goGames(hasOsu && !gameState.quaverConnected ? "osu" : "quaver")}
            >
              <span className="conn-dot" aria-hidden="true" />
              {!collapsed && <span className="ellipsis">{connectionLabel}</span>}
            </button>
          </div>
        </aside>

        <main className="main">
          <TitleBar
            collapsed={collapsed}
            onToggleSidebar={toggleSidebar}
            page={page}
            activePlayTitle={activePlay?.title ?? null}
            syncProgress={syncProgress}
            onBackToPlays={() => go("library")}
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
              {page === "training" && <Training />}
              {page === "library" && <Library />}
              {page === "progress" && <Progress />}
              {page === "session" && <Session id={playId} />}
              {page === "calibration" && <Calibration />}
              {page === "research" && <ResearchLab />}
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
