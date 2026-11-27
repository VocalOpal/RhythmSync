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

export async function pickAndImport(): Promise<ImportReport | null> {
  const picked = await open({ multiple: true, title: "Import replays and charts", filters: [{ name: "Quaver replays & charts", extensions: ["qr", "qua"] }] });
  if (!picked) return null;
  const paths = Array.isArray(picked) ? picked : [picked];
  return api.importFiles(paths);
}
