import { useCallback, useEffect, useRef, useState } from "react";
import type { Update } from "@tauri-apps/plugin-updater";

export const RELEASES_URL = "https://github.com/VocalOpal/RhythmSync/releases";
export const RELEASES_LATEST_URL = "https://github.com/VocalOpal/RhythmSync/releases/latest";

export type UpdateStatus =
  | "idle"
  | "checking"
  | "available"
  | "downloading"
  | "installing"
  | "up_to_date"
  | "error";

export interface AvailableUpdateInfo {
  version: string;
  currentVersion: string;
  date: string | null;
  body: string | null;
  summary: string | null;
}

export interface AppUpdater {
  status: UpdateStatus;
  available: AvailableUpdateInfo | null;
  progressPct: number | null;
  error: string | null;
  dismissed: boolean;
  checkedAt: number | null;
  checkNow: (opts?: { silent?: boolean }) => Promise<void>;
  installNow: () => Promise<void>;
  dismiss: () => void;
}

export function shouldAutoCheckUpdates(settings: Record<string, string>): boolean {
  return settings.auto_check_updates !== "0";
}

export function summarizeReleaseNotes(body: string | null | undefined, maxLen = 140): string | null {
  if (!body) return null;
  for (const rawLine of body.split(/\r?\n/)) {
    const clean = rawLine
      .replace(/^#+\s*/, "")
      .replace(/^[-*]\s+/, "")
      .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
      .replace(/[*_`]/g, "")
      .trim();
    if (clean.length >= 6) {
      return clean.length > maxLen ? `${clean.slice(0, maxLen - 1).trimEnd()}…` : clean;
    }
  }
  return null;
}

export function formatUpdateError(err: unknown): string {
  const raw = String(err ?? "");
  const lower = raw.toLowerCase();
  if (lower.includes("404") || lower.includes("not found") || lower.includes("valid release json")) {
    return "No published GitHub update manifest is live yet. You can check GitHub Releases manually.";
  }
  if (lower.includes("network") || lower.includes("dns") || lower.includes("connect") || lower.includes("timed out") || lower.includes("offline")) {
    return "Could not reach GitHub right now. Check your internet connection or try again later.";
  }
  if (lower.includes("signature") || lower.includes("pubkey") || lower.includes("verify")) {
    return "The update signature could not be verified, so installation was blocked for safety.";
  }
  return raw || "Could not check for updates.";
}

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function useAppUpdater(
  settings: Record<string, string>,
  toast: (msg: string, kind?: "ok" | "err") => void,
): AppUpdater {
  const [status, setStatus] = useState<UpdateStatus>("idle");
  const [available, setAvailable] = useState<AvailableUpdateInfo | null>(null);
  const [progressPct, setProgressPct] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState(false);
  const [checkedAt, setCheckedAt] = useState<number | null>(null);

  const updateRef = useRef<Update | null>(null);
  const busyRef = useRef(false);
  const autoCheckedRef = useRef(false);
  const settingsLoadedRef = useRef(false);

  const releaseHandle = useCallback(() => {
    const prev = updateRef.current;
    updateRef.current = null;
    if (prev) {
      void prev.close().catch(() => {});
    }
  }, []);

  useEffect(() => () => releaseHandle(), [releaseHandle]);

  const checkNow = useCallback(async (opts?: { silent?: boolean }) => {
    const silent = opts?.silent ?? false;
    if (busyRef.current) return;
    if (!isTauriRuntime()) {
      if (!silent) {
        setStatus("up_to_date");
        setCheckedAt(Date.now());
      }
      return;
    }
    busyRef.current = true;
    setError(null);
    if (!silent) setStatus("checking");
    try {
      const { check } = await import("@tauri-apps/plugin-updater");
      const found = await check({ timeout: 15_000 });
      setCheckedAt(Date.now());
      if (found) {
        releaseHandle();
        updateRef.current = found;
        setAvailable({
          version: found.version,
          currentVersion: found.currentVersion,
          date: found.date ?? null,
          body: found.body ?? null,
          summary: summarizeReleaseNotes(found.body),
        });
        setDismissed(false);
        setStatus("available");
        if (!silent) {
          toast(`RhythmSync v${found.version} is available.`);
        }
      } else {
        releaseHandle();
        setAvailable(null);
        setStatus("up_to_date");
        if (!silent) {
          toast("You're on the latest version of RhythmSync.");
        }
      }
    } catch (e) {
      const msg = formatUpdateError(e);
      if (silent) {
        setStatus((prev) => (prev === "checking" ? "idle" : prev));
      } else {
        setError(msg);
        setStatus("error");
        toast(msg, "err");
      }
    } finally {
      busyRef.current = false;
    }
  }, [releaseHandle, toast]);

  const installNow = useCallback(async () => {
    const handle = updateRef.current;
    if (!handle || busyRef.current) return;
    busyRef.current = true;
    setError(null);
    setProgressPct(0);
    setStatus("downloading");
    let totalBytes = 0;
    let downloadedBytes = 0;
    try {
      await handle.downloadAndInstall((ev) => {
        if (ev.event === "Started") {
          totalBytes = ev.data.contentLength ?? 0;
          downloadedBytes = 0;
          setProgressPct(0);
        } else if (ev.event === "Progress") {
          downloadedBytes += ev.data.chunkLength;
          if (totalBytes > 0) {
            setProgressPct(Math.min(100, Math.round((downloadedBytes / totalBytes) * 100)));
          }
        } else if (ev.event === "Finished") {
          setProgressPct(100);
          setStatus("installing");
        }
      });
      setStatus("installing");
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } catch (e) {
      const msg = formatUpdateError(e);
      setError(msg);
      setStatus("available");
      setProgressPct(null);
      toast(msg, "err");
      busyRef.current = false;
    }
  }, [toast]);

  const dismiss = useCallback(() => setDismissed(true), []);

  // Silent background check once shortly after startup when enabled.
  useEffect(() => {
    if (!settingsLoadedRef.current) {
      settingsLoadedRef.current = true;
    }
    if (autoCheckedRef.current) return;
    if (!shouldAutoCheckUpdates(settings)) return;
    const timer = window.setTimeout(() => {
      if (!autoCheckedRef.current && shouldAutoCheckUpdates(settings)) {
        autoCheckedRef.current = true;
        void checkNow({ silent: true });
      }
    }, 4500);
    return () => window.clearTimeout(timer);
  }, [settings, checkNow]);

  return {
    status,
    available,
    progressPct,
    error,
    dismissed,
    checkedAt,
    checkNow,
    installNow,
    dismiss,
  };
}
