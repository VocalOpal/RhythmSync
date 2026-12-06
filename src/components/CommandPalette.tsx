import { useEffect, useMemo, useRef, useState } from "react";
import { api, type PlaySummary } from "../lib/api";
import { fmtDate } from "../lib/format";
import { describeReport, pickAndImport, syncAllGames } from "../lib/importing";
import {
  DEFAULT_VIEW,
  Grade,
  PAGE_LABELS,
  PAGE_SUBVIEWS,
  useNav,
  type AnyView,
  type Page,
} from "./ui";

interface PaletteItem {
  id: string;
  group: "Destinations" | "Actions" | "Plays";
  title: string;
  subtitle?: string;
  shortcut?: string;
  badge?: string;
  searchText: string;
  run: () => void;
}

const PAGE_ORDER: Page[] = ["home", "training", "library", "progress", "calibration", "research", "settings", "session"];

export function CommandPalette({
  open,
  onClose,
  onToggleSidebar,
}: {
  open: boolean;
  onClose: () => void;
  onToggleSidebar: () => void;
}) {
  const nav = useNav();
  const [query, setQuery] = useState("");
  const [plays, setPlays] = useState<PlaySummary[]>([]);
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const prevFocusRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    prevFocusRef.current = document.activeElement as HTMLElement | null;
    setQuery("");
    setActiveIdx(0);
    window.setTimeout(() => inputRef.current?.focus(), 0);
    return () => {
      prevFocusRef.current?.focus?.();
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    api.listPlays().then(setPlays).catch(() => {});
  }, [open, nav.version]);

  const items = useMemo<PaletteItem[]>(() => {
    const dests: PaletteItem[] = [];
    PAGE_ORDER.forEach((p, idx) => {
      const subs = PAGE_SUBVIEWS[p];
      dests.push({
        id: `page:${p}`,
        group: "Destinations",
        title: PAGE_LABELS[p],
        subtitle:
          subs.length > 0
            ? subs.map((s) => s.label).join(" · ")
            : p === "home"
              ? "Personal coaching overview & recent activity"
              : "All imported replays & contextual inspector",
        shortcut: idx < 7 ? `Alt+${idx + 1}` : undefined,
        searchText: `${PAGE_LABELS[p]} ${p === "home" ? "home today coach" : ""} ${p === "library" ? "library plays replays" : ""} ${p === "settings" ? "quaver osu devices profiles hardware" : ""} ${subs.map((s) => `${s.label} ${s.description ?? ""}`).join(" ")}`.toLowerCase(),
        run: () => nav.go(p),
      });
      subs.forEach((s, si) => {
        dests.push({
          id: `sub:${p}:${s.id}`,
          group: "Destinations",
          title: `${PAGE_LABELS[p]} › ${s.label}`,
          subtitle: s.description,
          shortcut: nav.page === p ? `Alt+Shift+${si + 1}` : undefined,
          searchText: `${PAGE_LABELS[p]} ${s.label} ${s.shortLabel ?? ""} ${s.description ?? ""}`.toLowerCase(),
          run: () => nav.go(p, undefined, s.id as AnyView),
        });
      });
    });

    dests.push(
      {
        id: "games:quaver",
        group: "Destinations",
        title: "Settings › Games & Devices › Quaver",
        subtitle: "Quaver folder, replay sync, FPS settings, and drill clips",
        searchText: "quaver folder sync fps settings clips devices games",
        run: () => nav.goGames("quaver"),
      },
      {
        id: "games:osu",
        group: "Destinations",
        title: "Settings › Games & Devices › osu!mania",
        subtitle: "osu!lazer / osu!stable folders and replay sync",
        searchText: "osu mania lazer stable folder sync devices games",
        run: () => nav.goGames("osu"),
      },
      {
        id: "games:profiles",
        group: "Destinations",
        title: "Settings › Games & Devices › Hardware profiles",
        subtitle: "Keyboard, audio, and display setups tagged on plays",
        searchText: "hardware profiles devices keyboard audio monitor setup",
        run: () => nav.goGames("profiles"),
      },
    );

    const actions: PaletteItem[] = [
      {
        id: "act:sync",
        group: "Actions",
        title: "Sync replays",
        subtitle: "Scan Quaver and osu! folders and import new replays",
        searchText: "sync quaver osu mania replays scan import refresh",
        run: () => {
          syncAllGames()
            .then((r) => {
              nav.toast(describeReport(r));
              nav.bump();
            })
            .catch((e) => nav.toast(String(e), "err"));
        },
      },
      {
        id: "act:import",
        group: "Actions",
        title: "Import replay or chart files…",
        subtitle: "Pick local .qr/.qua or .osr/.osu files",
        searchText: "import file qr qua osr osu browse",
        run: () => {
          pickAndImport()
            .then((r) => {
              if (r) {
                nav.toast(describeReport(r));
                nav.bump();
              }
            })
            .catch((e) => nav.toast(String(e), "err"));
        },
      },
      {
        id: "act:backup",
        group: "Actions",
        title: "Back up library now",
        subtitle: "Save a local SQLite snapshot",
        searchText: "backup database save local",
        run: () => {
          api.backupNow()
            .then((p) => {
              nav.toast(`Backup saved: ${p}`);
              nav.bump();
            })
            .catch((e) => nav.toast(String(e), "err"));
        },
      },
      {
        id: "act:sidebar",
        group: "Actions",
        title: "Toggle navigation sidebar",
        shortcut: "Ctrl+B",
        searchText: "toggle sidebar collapse expand navigation",
        run: onToggleSidebar,
      },
    ];

    const playItems: PaletteItem[] = plays.slice(0, 60).map((p) => ({
      id: `play:${p.id}`,
      group: "Plays",
      title: p.title,
      subtitle: `${p.artist} · ${p.key_count ?? "?"}K ${p.difficulty_name} · ${p.accuracy.toFixed(2)}% · ${fmtDate(p.played_at)}`,
      badge: p.grade,
      searchText: `${p.title} ${p.artist} ${p.difficulty_name} ${p.tags} ${p.mod_names}`.toLowerCase(),
      run: () => nav.go("session", p.id, DEFAULT_VIEW.session),
    }));

    return [...actions, ...dests, ...playItems];
  }, [nav, onToggleSidebar, plays]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) {
      const topActions = items.filter((i) => i.group === "Actions");
      const topDests = items.filter((i) => i.id.startsWith("sub:training:") || i.id.startsWith("sub:progress:") || i.id.startsWith("sub:calibration:")).slice(0, 6);
      const recentPlays = items.filter((i) => i.group === "Plays").slice(0, 5);
      return [...topActions, ...topDests, ...recentPlays];
    }
    const tokens = q.split(/\s+/).filter(Boolean);
    return items
      .filter((item) => tokens.every((t) => item.searchText.includes(t)))
      .slice(0, 24);
  }, [items, query]);

  useEffect(() => {
    setActiveIdx(0);
  }, [query]);

  const safeActiveIdx = filtered.length > 0 ? Math.min(activeIdx, filtered.length - 1) : -1;

  useEffect(() => {
    if (!open || safeActiveIdx < 0) return;
    document.getElementById(`palette-opt-${safeActiveIdx}`)?.scrollIntoView({ block: "nearest" });
  }, [open, safeActiveIdx]);

  if (!open) return null;

  const execute = (item: PaletteItem | undefined) => {
    if (!item) return;
    onClose();
    item.run();
  };

  let lastGroup = "";

  return (
    <div
      className="palette-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="Command palette"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className="palette-box"
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onClose();
          } else if (e.key === "Tab") {
            const box = e.currentTarget;
            const focusables = Array.from(
              box.querySelectorAll<HTMLElement>('input, button:not([disabled]), [tabindex]:not([tabindex="-1"])'),
            );
            if (focusables.length > 0) {
              const first = focusables[0];
              const last = focusables[focusables.length - 1];
              if (e.shiftKey && document.activeElement === first) {
                e.preventDefault();
                last.focus();
              } else if (!e.shiftKey && document.activeElement === last) {
                e.preventDefault();
                first.focus();
              }
            }
          } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            if (!filtered.length) return;
            const delta = e.key === "ArrowDown" ? 1 : -1;
            const cur = safeActiveIdx < 0 ? 0 : safeActiveIdx;
            const next = (cur + delta + filtered.length) % filtered.length;
            setActiveIdx(next);
            const fromOption = Boolean((e.target as HTMLElement | null)?.closest("button.palette-item"));
            if (fromOption) {
              window.requestAnimationFrame(() => {
                document.getElementById(`palette-opt-${next}`)?.focus();
              });
            }
          } else if (e.key === "Enter") {
            const focusedBtn = (e.target as HTMLElement | null)?.closest<HTMLButtonElement>("button.palette-item");
            if (focusedBtn) return;
            e.preventDefault();
            if (safeActiveIdx >= 0) execute(filtered[safeActiveIdx]);
          }
        }}
      >
        <div className="palette-input-row">
          <input
            ref={inputRef}
            className="palette-input"
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-listbox"
            aria-activedescendant={safeActiveIdx >= 0 ? `palette-opt-${safeActiveIdx}` : undefined}
            placeholder="Jump to view, play, or action…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            aria-label="Search views, plays, and actions"
          />
          <span className="kbd">Esc</span>
        </div>

        <div id="palette-listbox" className="palette-list" role="listbox">
          {filtered.length === 0 ? (
            <div className="palette-empty">No matching views, plays, or actions.</div>
          ) : (
            filtered.map((item, idx) => {
              const showHead = item.group !== lastGroup;
              lastGroup = item.group;
              return (
                <div key={item.id}>
                  {showHead && <div className="palette-group">{item.group}</div>}
                  <button
                    id={`palette-opt-${idx}`}
                    type="button"
                    role="option"
                    aria-selected={idx === safeActiveIdx}
                    className={`palette-item ${idx === safeActiveIdx ? "active" : ""}`}
                    onMouseEnter={() => setActiveIdx(idx)}
                    onFocus={() => setActiveIdx(idx)}
                    onClick={() => execute(item)}
                  >
                    <div className="palette-item-copy">
                      <span className="palette-item-title">{item.title}</span>
                      {item.subtitle && <span className="palette-item-sub">{item.subtitle}</span>}
                    </div>
                    {item.badge && <Grade g={item.badge} />}
                    {item.shortcut && <span className="kbd">{item.shortcut}</span>}
                  </button>
                </div>
              );
            })
          )}
        </div>

        <div className="palette-foot">
          <span><span className="kbd">↑</span> <span className="kbd">↓</span> navigate</span>
          <span><span className="kbd">Enter</span> open</span>
          <span><span className="kbd">Alt+1–7</span> areas · <span className="kbd">Alt+Shift+1–5</span> sub-views</span>
        </div>
      </div>
    </div>
  );
}
