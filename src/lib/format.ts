import { JUDGEMENT_LABEL, type GameId, type Judgement } from "./api.ts";

const dateFmt = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", year: "numeric" });
const dateTimeFmt = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

export const fmtDate = (ms: number) => dateFmt.format(new Date(ms));
export const fmtDateTime = (ms: number) => dateTimeFmt.format(new Date(ms));

/** Signed milliseconds, e.g. "+4.2 ms". Normalizes "-0.0 ms" to "0.0 ms". */
export function fmtMs(v: number | null | undefined, digits = 1, sign = true): string {
  if (v == null || !Number.isFinite(v)) return "—";
  const rounded = Number(v.toFixed(digits));
  const clean = Object.is(rounded, -0) || rounded === 0 ? 0 : rounded;
  return `${sign && clean > 0 ? "+" : ""}${clean.toFixed(digits)} ms`;
}

/** Parse a YYYY-MM-DD `<input type="date">` string as local midnight (never UTC). */
export function parseLocalDateStart(ymd: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd.trim());
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 0, 0, 0, 0);
  return Number.isFinite(d.getTime()) ? d.getTime() : null;
}

/** Parse a YYYY-MM-DD `<input type="date">` string as inclusive local end-of-day. */
export function parseLocalDateEnd(ymd: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd.trim());
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 23, 59, 59, 999);
  return Number.isFinite(d.getTime()) ? d.getTime() : null;
}

/**
 * Adaptive Challenge-Point rate guidance (~85% optimal error-rate scaling):
 * - 2+ consecutive clean reps -> +0.05x
 * - 2+ consecutive rough reps -> -0.05x
 * - otherwise hold current rate.
 * `attempts` is newest-first (as returned by `list_exercises`).
 */
export function suggestNextRate(
  baseRate: number,
  attempts: { clean: boolean }[],
): { nextRate: number; delta: number; reason: string } {
  const safeBase = Number.isFinite(baseRate) && baseRate >= 0.5 && baseRate <= 2.0 ? baseRate : 1.0;
  let cleanStreak = 0;
  let roughStreak = 0;
  for (const a of attempts) {
    if (a.clean) {
      if (roughStreak > 0) break;
      cleanStreak++;
    } else {
      if (cleanStreak > 0) break;
      roughStreak++;
    }
  }
  const roundStep = (r: number) => Math.round(Math.min(2.0, Math.max(0.5, r)) * 20) / 20;
  if (cleanStreak >= 2) {
    const next = roundStep(safeBase + 0.05);
    const delta = Math.round((next - safeBase) * 100) / 100;
    return {
      nextRate: next,
      delta,
      reason: delta > 0 ? `${cleanStreak} clean in a row — try ${next.toFixed(2)}x (+0.05x)` : "Already at 2.00x max rate",
    };
  }
  if (roughStreak >= 2) {
    const next = roundStep(safeBase - 0.05);
    const delta = Math.round((next - safeBase) * 100) / 100;
    return {
      nextRate: next,
      delta,
      reason: delta < 0 ? `${roughStreak} rough in a row — ease back to ${next.toFixed(2)}x (−0.05x)` : "Already at 0.50x min rate",
    };
  }
  return {
    nextRate: safeBase,
    delta: 0,
    reason: cleanStreak === 1 ? `1 clean rep — one more clean at ${safeBase.toFixed(2)}x to step up` : `Hold ${safeBase.toFixed(2)}x until 2 clean reps in a row`,
  };
}

export const fmtNum = (v: number | null | undefined, digits = 1) => (v == null || !Number.isFinite(v) ? "—" : v.toFixed(digits));
export const fmtPct = (v: number | null | undefined, digits = 2) => (v == null || !Number.isFinite(v) ? "—" : `${v.toFixed(digits)}%`);

export function fmtTime(songMs: number, rate = 1): string {
  const s = Math.max(0, songMs / rate / 1000);
  return `${Math.floor(s / 60)}:${Math.floor(s % 60).toString().padStart(2, "0")}`;
}

export const fmtCi = (ci: { lo: number; hi: number } | null | undefined, unit = "ms") =>
  ci ? `95% CI ${ci.lo > 0 ? "+" : ""}${ci.lo.toFixed(1)} to ${ci.hi > 0 ? "+" : ""}${ci.hi.toFixed(1)} ${unit}` : "";

export const GAME_LABEL: Record<string, string> = { quaver: "Quaver", osu_mania: "osu!mania" };
export const isOsu = (game: string | null | undefined) => game === "osu_mania";

const OSU_JUDGEMENT_LABEL: Record<Judgement, string> = {
  marv: "MAX", perf: "300", great: "200", good: "100", okay: "50", miss: "Miss",
};

export function judgementLabel(j: Judgement, game?: GameId | null): string {
  return (isOsu(game) ? OSU_JUDGEMENT_LABEL : JUDGEMENT_LABEL)[j];
}

export const STATUS_LABEL: Record<string, string> = {
  verified: "Verified",
  approximate: "Approximate",
  mismatch: "Mismatch",
  unsupported: "Unsupported",
  chart_missing: "Chart missing",
  error: "Error",
};

export const STATUS_HELP: Record<string, string> = {
  verified: "Reconstruction reproduces Quaver's recorded judgements and combo exactly.",
  approximate: "One or two judgements differ from Quaver's record (inputs on a window edge; replays store whole milliseconds). Still used for analysis, flagged.",
  mismatch: "Reconstruction disagrees with the game's record. Excluded from coaching.",
  unsupported: "Uses a mod RhythmSync can't reconstruct yet. Excluded from coaching.",
  chart_missing: "The matching chart wasn't found. Import its .qua/.osu file, or point RhythmSync at your Quaver or osu! folder.",
  error: "The file couldn't be read.",
};

/** Deterministic hue from a string, for generated cover tiles. */
export function hueOf(s: string): number {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0;
  return 250 + (h % 90); // violet -> pink range
}
