import { open } from "@tauri-apps/plugin-dialog";
import { api, type ImportReport } from "./api";

export function describeReport(r: ImportReport): string {
  const parts = [`${r.imported} imported`];
  if (r.duplicates) parts.push(`${r.duplicates} already in library`);
  if (r.verified || r.approximate) parts.push(`${r.verified} verified, ${r.approximate} approximate`);
  if (r.mismatch) parts.push(`${r.mismatch} mismatched`);
  if (r.chart_missing) parts.push(`${r.chart_missing} waiting for their chart`);
  if (r.errors.length) parts.push(`${r.errors.length} error(s)`);
  return parts.join(" · ");
}

/** Sync every connected game (Quaver and/or osu!). Fails only when no game folder is found. */
export async function syncAllGames(): Promise<ImportReport> {
  const [quaver, osu] = await Promise.allSettled([api.scanQuaver(), api.scanOsu()]);
  const ok = [quaver, osu].filter((r): r is PromiseFulfilledResult<ImportReport> => r.status === "fulfilled").map((r) => r.value);
  if (ok.length === 0) {
    throw new Error("No Quaver or osu! install found. Choose a game folder in Games & devices.");
  }
  return ok.reduce((a, b) => ({
    scanned: a.scanned + b.scanned,
    imported: a.imported + b.imported,
    duplicates: a.duplicates + b.duplicates,
    verified: a.verified + b.verified,
    approximate: a.approximate + b.approximate,
    mismatch: a.mismatch + b.mismatch,
    unsupported: a.unsupported + b.unsupported,
    chart_missing: a.chart_missing + b.chart_missing,
    errors: [...a.errors, ...b.errors],
  }));
}

export async function pickAndImport(): Promise<ImportReport | null> {
  const picked = await open({ multiple: true, title: "Import replays and charts", filters: [{ name: "Replays & charts (Quaver, osu!mania)", extensions: ["qr", "qua", "osr", "osu"] }] });
  if (!picked) return null;
  const paths = Array.isArray(picked) ? picked : [picked];
  return api.importFiles(paths);
}
