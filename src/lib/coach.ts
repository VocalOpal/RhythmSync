// Pure coaching & plain-English translation helpers for RhythmSync.
// Keeps statistical methodology honest while making findings immediately readable.
import type { AnalysedEvent, GroupStats, Histogram, PlaySummary, QuaverTimingConfig, SessionAnalysis, TimingBaseline } from "./api.ts";
import { fmtMs, fmtNum, fmtTime } from "./format.ts";

export interface ReplayGridDiagnosis {
  kind: "fps_cap" | "audio_clock" | "historical";
  stepMs: number;
  title: string;
  detail: string;
  plainStatus: string;
  tooltip: string;
  showBanner: boolean;
  actionSetting: "CustomFpsLimit" | "SmoothAudioTimingGameplay" | null;
  actionValue: number | null;
  actionLabel: string | null;
}

/**
 * Diagnose why a Quaver replay's timestamps land on a coarse grid (>= 3.0 ms).
 *
 * In upstream Quaver (`Quaver.Shared/Screens/Gameplay/GameplayAudioTiming.cs`),
 * `SmoothAudioTimingGameplay` defaults to `False`. When False, gameplay timing reads
 * `AudioEngine.Track.Time` (`Bass.ChannelGetPosition`) directly on every frame, snapping
 * inputs to BASS's audio buffer quantum (~5–10 ms) even when FPS is 1000 or Unlimited.
 * Only when FPS itself is capped low (< 500 / Limited / V-Sync) is an FPS change the fix.
 */
export function diagnoseReplayGrid(
  play: Pick<PlaySummary, "frame_quant_ms" | "fps_limit" | "rate">,
  quaverTiming?: QuaverTimingConfig | null,
): ReplayGridDiagnosis | null {
  if (play.frame_quant_ms == null || !Number.isFinite(play.frame_quant_ms) || play.frame_quant_ms < 3.0) {
    return null;
  }
  const stepMs = play.frame_quant_ms;
  const jitter = (stepMs / 2).toFixed(1);

  const cfgHighFps =
    quaverTiming != null &&
    (quaverTiming.fps_limiter_type === "Unlimited" ||
      (quaverTiming.fps_limiter_type === "Custom" && (quaverTiming.custom_fps_limit ?? 0) >= 500));
  const playHighFps = play.fps_limit === 0 || (play.fps_limit != null && play.fps_limit >= 500);
  const highFps = cfgHighFps || playHighFps;
  const smoothOn = quaverTiming?.smooth_audio_timing === true;
  const fpsLabel =
    quaverTiming?.fps_limiter_type === "Unlimited" || play.fps_limit === 0
      ? "Unlimited FPS"
      : `${quaverTiming?.custom_fps_limit ?? play.fps_limit ?? 1000} FPS`;
  const bufNote =
    quaverTiming?.device_buffer_ms != null
      ? `${quaverTiming.device_buffer_ms} ms BASS buffer`
      : "BASS audio buffer";

  if (highFps && smoothOn) {
    return {
      kind: "historical",
      stepMs,
      title: `Recorded on a ${stepMs.toFixed(1)} ms clock grid`,
      detail: `This replay's timestamps landed on ${stepMs.toFixed(1)} ms steps (±${jitter} ms), likely recorded before Smooth Audio/Frame Timing was enabled.`,
      plainStatus: "Prior replay clock step",
      tooltip: "Detected spacing between recorded replay timestamps. Current Quaver settings already have high FPS and Smooth Audio/Frame Timing enabled.",
      showBanner: false,
      actionSetting: null,
      actionValue: null,
      actionLabel: null,
    };
  }

  if (highFps) {
    return {
      kind: "audio_clock",
      stepMs,
      title: `Quaver audio-clock step · ${stepMs.toFixed(1)} ms replay grid (Smooth Timing OFF)`,
      detail: `Quaver is already at ${fpsLabel}, but with SmoothAudioTimingGameplay = False (Quaver's default), GameplayAudioTiming reads the stepped ${bufNote} instead of your frame clock (±${jitter} ms jitter). Enable Smooth Audio/Frame Timing to timestamp hits every frame.`,
      plainStatus: `BASS audio clock (${fpsLabel})`,
      tooltip: "Quaver's GameplayAudioTiming reads Bass.ChannelGetPosition directly when SmoothAudioTimingGameplay is Off, stepping in discrete audio buffer chunks regardless of FPS.",
      showBanner: stepMs >= 4.5,
      actionSetting: "SmoothAudioTimingGameplay",
      actionValue: 1,
      actionLabel: "Enable Smooth Timing",
    };
  }

  const estFps = Math.round(1000 / stepMs);
  return {
    kind: "fps_cap",
    stepMs,
    title: `Timing precision limited · ${stepMs.toFixed(1)} ms replay grid (~${estFps} FPS)`,
    detail: `Recorded keypresses land on ${stepMs.toFixed(1)} ms steps, adding up to ±${jitter} ms rounding jitter.`,
    plainStatus: `~${estFps} FPS step`,
    tooltip: "Detected minimum spacing between recorded replay timestamps. Low FPS caps quantise input timestamps.",
    showBanner: stepMs >= 4.5,
    actionSetting: "CustomFpsLimit",
    actionValue: 1000,
    actionLabel: "Set Quaver FPS → 1000",
  };
}

export interface HandLaneRow {
  lane: number;
  label: string;
  keyLabel: string | null;
  hand: "left" | "right" | "center";
  nHits: number;
  nMiss: number;
  accuracy: number;
  mad: number;
  median: number;
  missRate: number;
  spreadVsRest: GroupStats["spread_vs_rest"];
}

export interface HandDetail {
  id: "left" | "right" | "center";
  label: string;
  laneNumbers: number[];
  laneLabels: string[];
  nEvents: number;
  nHits: number;
  nMiss: number;
  accuracy: number;
  mad: number;
  ur: number | null;
  median: number;
  earlyPct: number;
  latePct: number;
  missRate: number;
  counts: number[];
  spreadVsRest: GroupStats["spread_vs_rest"];
  biasVsRest: GroupStats["bias_vs_rest"];
  lanes: HandLaneRow[];
}

export interface HandPatternRow {
  key: string;
  tagBit: number;
  label: string;
  leftN: number;
  rightN: number;
  leftAcc: number;
  rightAcc: number;
  leftMad: number;
  rightMad: number;
  leftMiss: number;
  rightMiss: number;
  better: "left" | "right" | "even";
}

export interface HandComparison {
  betterHand: "left" | "right" | "even";
  headline: string;
  summary: string;
  statisticallyClear: boolean;
  spreadDiffMs: number | null; // left.mad - right.mad (positive => right is tighter)
  accDiffPp: number | null; // left.accuracy - right.accuracy (positive => left is higher)
  biasDiffMs: number | null; // left.median - right.median
  missDiff: number | null; // left.nMiss - right.nMiss
  left: HandDetail;
  right: HandDetail;
  center: HandDetail | null;
  patterns: HandPatternRow[];
}

function handOfLane(lane1: number, keyCount: number): "left" | "right" | "center" {
  const half = Math.floor(keyCount / 2);
  if (keyCount % 2 === 1 && lane1 === half + 1) return "center";
  return lane1 <= half ? "left" : "right";
}

const J_INDEX: Record<string, number> = { marv: 0, perf: 1, great: 2, good: 3, okay: 4, miss: 5 };

function medianOf(values: number[]): number {
  if (values.length === 0) return NaN;
  const s = [...values].sort((a, b) => a - b);
  const mid = Math.floor(s.length / 2);
  return s.length % 2 ? s[mid] : (s[mid - 1] + s[mid]) / 2;
}

function madOf(values: number[]): number {
  if (values.length === 0) return NaN;
  const med = medianOf(values);
  const devs = values.map((v) => Math.abs(v - med));
  return medianOf(devs) * 1.4826;
}

export function buildHandComparison(
  a: SessionAnalysis,
  events: AnalysedEvent[],
  keyCount: number | null | undefined,
  laneKeys: string[],
  patternRules: { bit: number; key: string; label: string; tier?: string }[],
): HandComparison | null {
  if (keyCount == null || !Number.isInteger(keyCount) || keyCount < 2) return null;
  const k = keyCount;
  const handMap = new Map<string, GroupStats>();
  for (const h of a.hands ?? []) handMap.set(h.key, h);

  const heads = events.filter((e) => e.kind === "head");

  const makeHand = (id: "left" | "right" | "center", label: string): HandDetail | null => {
    const laneNumbers: number[] = [];
    for (let l = 1; l <= k; l++) {
      if (handOfLane(l, k) === id) laneNumbers.push(l);
    }
    if (laneNumbers.length === 0) return null;

    const handEvents = heads.filter((e) => handOfLane(e.lane, k) === id);
    const g = handMap.get(`hand:${id}`);
    if (!g && handEvents.length === 0) return null;

    const counts = [0, 0, 0, 0, 0, 0];
    const errs: number[] = [];
    let early = 0;
    let late = 0;
    let weightSum = 0;
    for (const e of handEvents) {
      const ji = J_INDEX[e.judgement];
      if (ji != null) counts[ji]++;
      weightSum += J_WEIGHT[e.judgement] ?? 0;
      if (e.judgement !== "miss" && e.hit_error_ms != null && Number.isFinite(e.hit_error_ms)) {
        errs.push(e.hit_error_ms);
        if (e.hit_error_ms < 0) early++;
        else if (e.hit_error_ms > 0) late++;
      }
    }

    const nEvents = g ? g.n_events : handEvents.length;
    const nHits = g ? g.n_hits : errs.length;
    const nMiss = g ? g.n_miss : counts[5];
    const accuracy =
      g && Number.isFinite(g.accuracy)
        ? g.accuracy
        : handEvents.length > 0
          ? Math.max(0, Math.min(100, weightSum / handEvents.length))
          : NaN;
    const mad = g && Number.isFinite(g.summary.mad) ? g.summary.mad : madOf(errs);
    const median = g && Number.isFinite(g.summary.median) ? g.summary.median : medianOf(errs);
    const ur = g && Number.isFinite(g.summary.sd) ? g.summary.sd * 10 : null;
    const earlyPct = g ? g.summary.early_frac * 100 : errs.length > 0 ? (early / errs.length) * 100 : 0;
    const latePct = g ? g.summary.late_frac * 100 : errs.length > 0 ? (late / errs.length) * 100 : 0;
    const missRate = g ? g.miss_rate : nEvents > 0 ? nMiss / nEvents : 0;

    const lanes: HandLaneRow[] = laneNumbers.map((l) => {
      const lg = a.lanes.find((x) => x.key === `lane:${l}`);
      const keyLabel = laneKeys[l - 1] ?? null;
      return {
        lane: l,
        label: keyLabel ? `Lane ${l} (${keyLabel})` : `Lane ${l}`,
        keyLabel,
        hand: id,
        nHits: lg?.n_hits ?? 0,
        nMiss: lg?.n_miss ?? 0,
        accuracy: lg?.accuracy ?? NaN,
        mad: lg?.summary.mad ?? NaN,
        median: lg?.summary.median ?? NaN,
        missRate: lg?.miss_rate ?? 0,
        spreadVsRest: lg?.spread_vs_rest ?? null,
      };
    });

    return {
      id,
      label,
      laneNumbers,
      laneLabels: lanes.map((l) => (l.keyLabel ? `${l.lane} (${l.keyLabel})` : `Lane ${l.lane}`)),
      nEvents,
      nHits,
      nMiss,
      accuracy,
      mad,
      ur,
      median,
      earlyPct,
      latePct,
      missRate,
      counts,
      spreadVsRest: g?.spread_vs_rest ?? null,
      biasVsRest: g?.bias_vs_rest ?? null,
      lanes,
    };
  };

  const left = makeHand("left", "Left hand");
  const right = makeHand("right", "Right hand");
  if (!left || !right) return null;
  const center = makeHand("center", "Center (thumb)");

  const spreadDiffMs =
    Number.isFinite(left.mad) && Number.isFinite(right.mad) ? left.mad - right.mad : null;
  const accDiffPp =
    Number.isFinite(left.accuracy) && Number.isFinite(right.accuracy) ? left.accuracy - right.accuracy : null;
  const biasDiffMs =
    Number.isFinite(left.median) && Number.isFinite(right.median) ? left.median - right.median : null;
  const missDiff = left.nMiss - right.nMiss;

  // Determine statistical clarity from the left-vs-rest bootstrap CI only on even key counts
  // (on odd key counts like 7K, "rest" can include the center lane or an older layout split).
  const spreadCi = k % 2 === 0 && !center ? left.spreadVsRest : null;
  const statisticallyClear = Boolean(spreadCi && (spreadCi.lo > 0 || spreadCi.hi < 0));

  // Score which hand performed better across spread (primary), accuracy, and miss rate.
  let leftScore = 0;
  let rightScore = 0;
  if (spreadDiffMs != null && Math.abs(spreadDiffMs) >= 1.2) {
    const pts = Math.abs(spreadDiffMs) >= 2.5 ? 2 : 1;
    if (spreadDiffMs < 0) leftScore += pts;
    else rightScore += pts;
  }
  if (accDiffPp != null && Math.abs(accDiffPp) >= 0.8) {
    const pts = Math.abs(accDiffPp) >= 2.0 ? 2 : 1;
    if (accDiffPp > 0) leftScore += pts;
    else rightScore += pts;
  }
  if (left.nEvents >= 10 && right.nEvents >= 10 && Math.abs(left.missRate - right.missRate) >= 0.01) {
    if (left.missRate < right.missRate) leftScore += 1;
    else rightScore += 1;
  }

  let betterHand: "left" | "right" | "even" = "even";
  if (leftScore >= rightScore + 2 || (leftScore > rightScore && statisticallyClear)) {
    betterHand = "left";
  } else if (rightScore >= leftScore + 2 || (rightScore > leftScore && statisticallyClear)) {
    betterHand = "right";
  } else if (leftScore > rightScore && (Math.abs(spreadDiffMs ?? 0) >= 1.5 || Math.abs(left.missRate - right.missRate) >= 0.02)) {
    betterHand = "left";
  } else if (rightScore > leftScore && (Math.abs(spreadDiffMs ?? 0) >= 1.5 || Math.abs(left.missRate - right.missRate) >= 0.02)) {
    betterHand = "right";
  }

  const reasons: string[] = [];
  if (betterHand !== "even") {
    const win = betterHand === "left" ? left : right;
    const lose = betterHand === "left" ? right : left;
    if (Number.isFinite(win.mad) && Number.isFinite(lose.mad) && lose.mad - win.mad >= 0.8) {
      reasons.push(`${(lose.mad - win.mad).toFixed(1)} ms tighter spread (${win.mad.toFixed(1)} vs ${lose.mad.toFixed(1)} ms MAD)`);
    }
    if (Number.isFinite(win.accuracy) && Number.isFinite(lose.accuracy) && win.accuracy - lose.accuracy >= 0.5) {
      reasons.push(`+${(win.accuracy - lose.accuracy).toFixed(1)} pp higher accuracy (${win.accuracy.toFixed(1)}% vs ${lose.accuracy.toFixed(1)}%)`);
    }
    if (lose.missRate - win.missRate >= 0.01) {
      reasons.push(
        `lower miss rate (${(win.missRate * 100).toFixed(1)}% [${win.nMiss}/${win.nEvents}] vs ${(lose.missRate * 100).toFixed(1)}% [${lose.nMiss}/${lose.nEvents}])`,
      );
    }
  }

  const headline =
    betterHand === "left"
      ? "Left hand performed better"
      : betterHand === "right"
        ? "Right hand performed better"
        : "Both hands performed evenly";

  const summary =
    betterHand === "even"
      ? `Left (${fmtNum(left.mad)} ms MAD · ${Number.isFinite(left.accuracy) ? `${left.accuracy.toFixed(1)}%` : "—"}) and right (${fmtNum(right.mad)} ms MAD · ${Number.isFinite(right.accuracy) ? `${right.accuracy.toFixed(1)}%` : "—"}) tracked closely across this play.`
      : reasons.length > 0
        ? `${betterHand === "left" ? "Left" : "Right"} hand led with ${reasons.join(", ")}.${statisticallyClear ? " Spread gap is statistically supported (95% CI excludes 0)." : " Single-play gap — check Mirror experiments in Training to confirm whether this is chart asymmetry or hand dominance."}`
        : `${betterHand === "left" ? "Left" : "Right"} hand edged ahead slightly overall.`;

  // Pattern-by-pattern Left vs Right comparison (for patterns appearing >= 10 times on both hands).
  const coreRules = patternRules.filter((r) => r.tier !== "advanced");
  const patterns: HandPatternRow[] = [];
  for (const r of coreRules) {
    const lEvs = heads.filter((e) => (e.tags & r.bit) !== 0 && handOfLane(e.lane, k) === "left");
    const rEvs = heads.filter((e) => (e.tags & r.bit) !== 0 && handOfLane(e.lane, k) === "right");
    if (lEvs.length < 10 || rEvs.length < 10) continue;
    const calc = (list: AnalysedEvent[]) => {
      let w = 0;
      let miss = 0;
      const errs: number[] = [];
      for (const e of list) {
        w += J_WEIGHT[e.judgement] ?? 0;
        if (e.judgement === "miss") miss++;
        else if (e.hit_error_ms != null && Number.isFinite(e.hit_error_ms)) errs.push(e.hit_error_ms);
      }
      return {
        acc: Math.max(0, Math.min(100, w / list.length)),
        mad: madOf(errs),
        miss,
      };
    };
    const ls = calc(lEvs);
    const rs = calc(rEvs);
    let better: "left" | "right" | "even" = "even";
    if (ls.acc - rs.acc >= 1.5 || (Number.isFinite(ls.mad) && Number.isFinite(rs.mad) && rs.mad - ls.mad >= 2.0)) {
      better = "left";
    } else if (rs.acc - ls.acc >= 1.5 || (Number.isFinite(ls.mad) && Number.isFinite(rs.mad) && ls.mad - rs.mad >= 2.0)) {
      better = "right";
    }
    patterns.push({
      key: r.key,
      tagBit: r.bit,
      label: r.label,
      leftN: lEvs.length,
      rightN: rEvs.length,
      leftAcc: ls.acc,
      rightAcc: rs.acc,
      leftMad: ls.mad,
      rightMad: rs.mad,
      leftMiss: ls.miss,
      rightMiss: rs.miss,
      better,
    });
  }
  patterns.sort((x, y) => Math.abs(y.leftAcc - y.rightAcc) - Math.abs(x.leftAcc - x.rightAcc));

  return {
    betterHand,
    headline,
    summary,
    statisticallyClear,
    spreadDiffMs,
    accDiffPp,
    biasDiffMs,
    missDiff,
    left,
    right,
    center,
    patterns,
  };
}

export interface MainFinding {
  eyebrow: string;
  headlinePrefix: string;
  headlineEmphasis: string;
  headlineSuffix: string;
  badge: string;
  body: string;
  causeNote: string | null;
  primaryAction: "calibration" | "replay" | "clip";
  primaryLabel: string;
}

export interface PlainMetric {
  key: string;
  label: string;
  plainStatus: string;
  value: string;
  technicalTooltip: string;
  tone?: "neutral" | "good" | "warn" | "accent";
}

export interface NextStep {
  id: string;
  title: string;
  detail: string;
  action: "calibration" | "clip_hardest" | "replay_pattern" | "training" | "launch_quaver";
  primary?: boolean;
  tagBit?: number;
  startMs?: number;
  endMs?: number;
  focusLabel?: string;
}

export interface PopulationSummary {
  noteHeads: number;
  lnReleases: number;
  misses: number;
  recordedTotal: number;
  hasLn: boolean;
}

export interface RangeStats {
  startMs: number;
  endMs: number;
  nEvents: number;
  nHits: number;
  nMisses: number;
  earlyPct: number;
  latePct: number;
  medianMs: number | null;
  madMs: number | null;
  accuracy: number;
  histogram: Histogram;
}

export function describeMedian(medianMs: number): { label: string; tone: "good" | "warn" | "accent" } {
  if (!Number.isFinite(medianMs)) return { label: "Not enough hits", tone: "accent" };
  const abs = Math.abs(medianMs);
  if (abs < 6) return { label: "Well centred on the beat", tone: "good" };
  const dir = medianMs < 0 ? "early" : "late";
  if (abs < 14) return { label: `Slightly ${dir} (${abs.toFixed(0)} ms)`, tone: "accent" };
  return { label: `Hitting ${abs.toFixed(0)} ms too ${dir}`, tone: "warn" };
}

export function describeSpread(madMs: number): { label: string; tone: "good" | "neutral" | "warn" } {
  if (!Number.isFinite(madMs)) return { label: "Not enough hits", tone: "neutral" };
  if (madMs <= 14) return { label: "Very consistent timing", tone: "good" };
  if (madMs <= 22) return { label: "Steady timing", tone: "good" };
  if (madMs <= 30) return { label: "Moderate timing spread", tone: "neutral" };
  return { label: "Timing varies considerably", tone: "warn" };
}

export function describeEarlyLate(earlyFrac: number, lateFrac: number): string {
  const e = Math.round(earlyFrac * 100);
  const l = Math.round(lateFrac * 100);
  if (e >= 68) return `${e}% of hits were early`;
  if (l >= 68) return `${l}% of hits were late`;
  return `Balanced (${e}% early / ${l}% late)`;
}

export function describeDrift(drift: SessionAnalysis["drift"]): { label: string; value: string; tone: "good" | "warn" | "neutral" } | null {
  if (!drift || !Number.isFinite(drift.slope_ms_per_min) || !Number.isFinite(drift.t)) return null;
  const sig = Math.abs(drift.t) >= 2.0 && Math.abs(drift.slope_ms_per_min) >= 4.0;
  const sign = drift.slope_ms_per_min >= 0 ? "+" : "";
  const val = `${sign}${drift.slope_ms_per_min.toFixed(1)} ms/min`;
  if (!sig) return { label: "No clear linear timing drift", value: val, tone: "neutral" };
  if (drift.slope_ms_per_min < 0) return { label: "Timing became earlier over the song", value: val, tone: "warn" };
  return { label: "Timing drifted later over the song", value: val, tone: "warn" };
}

/** True when this chart's bias is explained by the map's own timing rather than the player's offset. */
export function isMapTimingOff(baseline: TimingBaseline | null | undefined): baseline is TimingBaseline {
  return baseline?.verdict === "map" && Math.abs(baseline.player_median_ms) < 8;
}

export function buildMainFinding(play: PlaySummary, a: SessionAnalysis, baseline?: TimingBaseline | null): MainFinding {
  const med = a.heads.median;
  const absMed = Number.isFinite(med) ? Math.abs(med) : 0;
  const dir = med < 0 ? "early" : "late";
  const ab = a.accuracy_breakdown;
  const drift = a.drift;
  const driftSig = drift != null && Math.abs(drift.t) >= 2.0 && Math.abs(drift.slope_ms_per_min) >= 4.0;
  const misses = play.counts[5] ?? 0;

  const biasDominant = ab
    ? ab.loss_from_bias >= 2.0 && ab.loss_from_bias >= ab.loss_from_spread && ab.loss_from_bias >= ab.loss_from_misses
    : absMed >= 14;
  const missDominant = ab
    ? ab.loss_from_misses >= 2.5 && ab.loss_from_misses > ab.loss_from_bias && ab.loss_from_misses >= ab.loss_from_spread
    : misses >= 12 && absMed < 12;
  const spreadDominant = ab
    ? ab.loss_from_spread >= 2.0 && ab.loss_from_spread > ab.loss_from_bias
    : a.heads.mad >= 28;

  if (biasDominant && absMed >= 10 && isMapTimingOff(baseline)) {
    const rel = baseline.chart_vs_player_ms;
    const mapDir = rel < 0 ? "early" : "late";
    const repeated = baseline.chart_plays >= 2;
    const local = baseline.suggested_local_offset_ms;
    return {
      eyebrow: "Main finding",
      headlinePrefix: "This map looks timed ",
      headlineEmphasis: `${Math.abs(rel).toFixed(0)} ms off.`,
      headlineSuffix: "",
      badge: `${fmtMs(med, 0)} here · ${fmtMs(baseline.player_median_ms, 0)} usual`,
      body: `You landed ${absMed.toFixed(0)} ms ${dir} on this chart, but across ${baseline.n_charts} other charts at the same offset your usual timing is ${fmtMs(baseline.player_median_ms, 0)}. Maps are often timed a little early or late, so this points at the map${repeated ? ` (it repeated over ${baseline.chart_plays} plays)` : ""}, not your global offset.`,
      causeNote:
        local != null
          ? `Leave your global offset alone. To fix just this map, set its local offset in Quaver to ${local} ms (hits here land ${mapDir}).`
          : `Leave your global offset alone. If this chart feels ${mapDir} again next time, RhythmSync will suggest a local offset for this map only.`,
      primaryAction: "replay",
      primaryLabel: "Explore in Replay Studio",
    };
  }

  if (biasDominant && absMed >= 10) {
    const driftSentence = driftSig
      ? ` Your timing also became ${drift!.slope_ms_per_min < 0 ? "earlier" : "later"} as the song progressed.`
      : "";
    const usual =
      baseline?.verdict === "player"
        ? ` That matches your usual ${fmtMs(baseline.player_median_ms, 0)} across ${baseline.n_charts} other charts, so it is not just this map.`
        : "";
    return {
      eyebrow: "Main finding",
      headlinePrefix: "You're consistently hitting ",
      headlineEmphasis: `too ${dir}.`,
      headlineSuffix: "",
      badge: `${fmtMs(med, 0)} ${dir} (median)`,
      body: `Across ${a.heads.n.toLocaleString()} judged note heads, your median hit landed ${absMed.toFixed(0)} ms ${dir === "early" ? "ahead of" : "behind"} the beat.${usual}${driftSentence}`,
      causeNote:
        "Measured timing bias alone cannot separate audio/display offset from a personal timing habit — verify with a calibration test before changing your game offset.",
      primaryAction: "calibration",
      primaryLabel: "Investigate timing in Calibration",
    };
  }

  if (missDominant) {
    const costliest = ab?.costliest_patterns[0];
    return {
      eyebrow: "Main finding",
      headlinePrefix: "Misses cost the most accuracy",
      headlineEmphasis: costliest ? ` on ${costliest.label.toLowerCase()}.` : ".",
      headlineSuffix: "",
      badge: `${misses} miss${misses === 1 ? "" : "es"}`,
      body: costliest
        ? `You missed ${misses} notes overall, with ${costliest.label.toLowerCase()} accounting for the steepest drop (${costliest.accuracy.toFixed(1)}% accuracy on ${costliest.n_events} events).`
        : `You missed ${misses} notes in this play. Isolating the dense sections in Replay Studio will show whether misses came from reading, speed, or early/late misreads.`,
      causeNote: null,
      primaryAction: "clip",
      primaryLabel: "Practise hardest section",
    };
  }

  if (spreadDominant) {
    const costliest = ab?.costliest_patterns[0];
    return {
      eyebrow: "Main finding",
      headlinePrefix: "Timing spread widened",
      headlineEmphasis: costliest ? ` during ${costliest.label.toLowerCase()}.` : " across this run.",
      headlineSuffix: "",
      badge: `${fmtNum(a.heads.mad)} ms spread`,
      body: `Your timing centre stayed reasonably close (${fmtMs(med)}), but hit-to-hit consistency varied (${fmtNum(a.heads.mad)} ms spread).${costliest ? ` ${costliest.label} showed the widest drop.` : ""}`,
      causeNote: null,
      primaryAction: "replay",
      primaryLabel: "Inspect sections in Replay Studio",
    };
  }

  return {
    eyebrow: "Main finding",
    headlinePrefix: "Controlled, well-centred ",
    headlineEmphasis: "timing.",
    headlineSuffix: "",
    badge: `${fmtMs(med)} median · ${fmtNum(a.heads.mad)} ms spread`,
    body: `Your hits landed close to zero with steady consistency across ${a.heads.n.toLocaleString()} note heads. Use Replay Studio to tighten individual tough patterns and push your Marvelous ratio higher.`,
    causeNote: null,
    primaryAction: "replay",
    primaryLabel: "Explore in Replay Studio",
  };
}

export function buildPlainMetrics(
  play: PlaySummary,
  a: SessionAnalysis,
  quaverTiming?: QuaverTimingConfig | null,
): PlainMetric[] {
  const med = describeMedian(a.heads.median);
  const spread = describeSpread(a.heads.mad);
  const marv = play.counts[0] ?? 0;
  const perf = play.counts[1] ?? 0;
  const maRatio = marv === 0 && perf === 0 ? "—" : perf === 0 ? `${marv}:0` : `${(marv / perf).toFixed(2)} : 1`;
  const drift = describeDrift(a.drift);

  const items: PlainMetric[] = [
    {
      key: "median",
      label: med.label,
      plainStatus: "Median note-head timing",
      value: fmtMs(a.heads.median),
      technicalTooltip: "Median hit error across judged note heads (negative = early, positive = late). Robust against outliers.",
      tone: med.tone,
    },
    {
      key: "spread",
      label: spread.label,
      plainStatus: "Hit-to-hit consistency (MAD)",
      value: `${fmtNum(a.heads.mad)} ms`,
      technicalTooltip: "Median Absolute Deviation (MAD) scaled to standard deviation units. Lower means tighter rhythm.",
      tone: spread.tone,
    },
    {
      key: "ma",
      label: "Marvelous-to-Perfect ratio",
      plainStatus: `${marv} Marv · ${perf} Perf`,
      value: maRatio,
      technicalTooltip: "Ratio of Marvelous judgements to Perfect judgements across the play.",
      tone: "neutral",
    },
    {
      key: "early_late",
      label: describeEarlyLate(a.heads.early_frac, a.heads.late_frac),
      plainStatus: "Early / late split",
      value: `${Math.round(a.heads.early_frac * 100)}% / ${Math.round(a.heads.late_frac * 100)}%`,
      technicalTooltip: "Share of non-miss note heads landing before 0 ms vs after 0 ms.",
      tone: Math.abs(a.heads.early_frac - 0.5) >= 0.25 ? "warn" : "neutral",
    },
  ];

  if (drift) {
    items.push({
      key: "drift",
      label: drift.label,
      plainStatus: "Timing trend over song",
      value: drift.value,
      technicalTooltip: "Linear drift slope estimated with Newey–West HAC standard errors to account for autocorrelation.",
      tone: drift.tone,
    });
  }

  if (a.co_hold && a.co_hold.co_onset_same_hand.n >= 5) {
    const ch = a.co_hold;
    const same = ch.co_onset_same_hand;
    const pct = Math.round(same.co_hold_rate * 100);
    const baseDwell = Number.isFinite(ch.baseline_tap_dwell_ms) ? `${Math.round(ch.baseline_tap_dwell_ms)} ms normal` : `${Math.round(ch.threshold_ms)} ms threshold`;
    items.push({
      key: "co_hold",
      label: pct >= 40 ? "Tap finger held with LN" : pct >= 25 ? "Some LN+tap co-holding" : "Clean LN+tap separation",
      plainStatus: `Same-hand co-onset (${same.co_held}/${same.n}) · ${Math.round(same.median_dwell_ms)} ms dwell`,
      value: `${pct}%`,
      technicalTooltip: `Simultaneous same-hand LN+tap chords where the tap key stayed held past ${Math.round(ch.threshold_ms)} ms (median ${Math.round(same.median_dwell_ms)} ms vs ${baseDwell}). Measured from raw key-release timestamps.`,
      tone: pct >= 40 ? "warn" : pct <= 20 ? "good" : "neutral",
    });
  }

  const gridDiag = diagnoseReplayGrid(play, quaverTiming);
  if (gridDiag) {
    items.push({
      key: "quant",
      label:
        gridDiag.kind === "audio_clock"
          ? "Quaver audio-clock step"
          : gridDiag.kind === "historical"
            ? "Replay timing grid"
            : gridDiag.stepMs >= 4.5
              ? "Limited replay timing precision"
              : "Replay timing grid",
      plainStatus: gridDiag.plainStatus,
      value: `${gridDiag.stepMs.toFixed(1)} ms grid`,
      technicalTooltip: gridDiag.tooltip,
      tone: gridDiag.kind === "historical" ? "neutral" : gridDiag.stepMs >= 4.5 ? "warn" : "neutral",
    });
  }

  return items;
}

export function buildNextSteps(
  play: PlaySummary,
  a: SessionAnalysis,
  hardestSection: { start_ms: number; end_ms: number } | null,
  rate: number,
  baseline?: TimingBaseline | null,
): NextStep[] {
  const steps: NextStep[] = [];
  const absMed = Number.isFinite(a.heads.median) ? Math.abs(a.heads.median) : 0;
  const dir = a.heads.median < 0 ? "early" : "late";
  const costliest = a.accuracy_breakdown?.costliest_patterns[0] ?? null;

  if (absMed >= 10 && !isMapTimingOff(baseline)) {
    steps.push({
      id: "calibrate",
      title: "Check your timing & calibration",
      detail: `Verify whether the ${absMed.toFixed(0)} ms ${dir} bias repeats across charts or shows up in a controlled tap test.`,
      action: "calibration",
      primary: true,
    });
  }

  if (costliest && costliest.worst_section_ms != null && play.chart_id) {
    steps.push({
      id: "clip_pattern",
      title: `Practise ${costliest.label.toLowerCase()}`,
      detail: `Clip around ${fmtTime(costliest.worst_section_ms, rate)} (${costliest.accuracy.toFixed(0)}% acc, ${costliest.n_miss} misses) and launch straight into Quaver.`,
      action: "clip_hardest",
      primary: steps.length === 0,
      startMs: Math.max(0, costliest.worst_section_ms - 6000),
      endMs: costliest.worst_section_ms + 10000,
      focusLabel: costliest.label,
      tagBit: costliest.tag_bit,
    });
  } else if (hardestSection && play.chart_id) {
    steps.push({
      id: "clip_hardest",
      title: `Clip hardest section (${fmtTime(hardestSection.start_ms, rate)})`,
      detail: "Build a focused loopable Quaver practice clip around the toughest stretch of this chart.",
      action: "clip_hardest",
      primary: steps.length === 0,
      startMs: Math.max(0, hardestSection.start_ms - 4000),
      endMs: hardestSection.end_ms + 6000,
      focusLabel: "Hardest section",
    });
  }

  if (costliest) {
    steps.push({
      id: "inspect_pattern",
      title: `Inspect ${costliest.label.toLowerCase()} in Replay Studio`,
      detail: "Slow down playback to 0.5× and compare expected chart notes against your actual keypresses.",
      action: "replay_pattern",
      tagBit: costliest.tag_bit,
    });
  } else {
    steps.push({
      id: "training",
      title: "Open structured Training drills",
      detail: "Auto-graded drills track recurring weaknesses across your recent replays.",
      action: "training",
    });
  }

  if (steps.length < 3) {
    steps.push({
      id: "reattempt",
      title: "Re-attempt in Quaver & compare",
      detail: "Launch this chart again and check Progress to verify whether timing and accuracy improved.",
      action: "launch_quaver",
    });
  }

  return steps.slice(0, 3);
}

export function summarizePopulations(play: PlaySummary, a: SessionAnalysis): PopulationSummary {
  const recordedTotal = play.counts.reduce((acc, c) => acc + c, 0);
  const misses = play.counts[5] ?? 0;
  return {
    noteHeads: a.heads.n,
    lnReleases: a.releases.n,
    misses,
    recordedTotal,
    hasLn: a.ln_count > 0,
  };
}

/** Exact Quaver Standard judgement weights for dynamic section accuracy computation. */
const J_WEIGHT: Record<string, number> = {
  marv: 100,
  perf: 98.25,
  great: 65,
  good: 25,
  okay: -100,
  miss: -50,
};

export function computeRangeStats(events: AnalysedEvent[], startMs: number, endMs: number): RangeStats {
  const lo = Math.min(startMs, endMs);
  const hi = Math.max(startMs, endMs);
  const errors: number[] = [];
  let nEvents = 0;
  let nMisses = 0;
  let early = 0;
  let late = 0;
  let weightSum = 0;

  const binMs = 4;
  const startBin = -120;
  const binCount = 60; // -120..+120 ms
  const counts = new Array<number>(binCount).fill(0);

  for (let i = 0; i < events.length; i++) {
    const e = events[i];
    if (e.kind === "mine") continue;
    if (e.target_ms < lo || e.target_ms > hi) continue;
    nEvents++;
    weightSum += J_WEIGHT[e.judgement] ?? 0;
    if (e.judgement === "miss") {
      nMisses++;
    } else if (e.kind === "head" && e.hit_error_ms != null && Number.isFinite(e.hit_error_ms)) {
      const err = e.hit_error_ms;
      errors.push(err);
      if (err < 0) early++;
      else if (err > 0) late++;
      const idx = Math.floor((err - startBin) / binMs);
      if (idx >= 0 && idx < binCount) counts[idx]++;
    }
  }

  let medianMs: number | null = null;
  let madMs: number | null = null;
  if (errors.length > 0) {
    const sorted = [...errors].sort((a, b) => a - b);
    const mid = Math.floor(sorted.length / 2);
    medianMs = sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
    const devs = sorted.map((v) => Math.abs(v - medianMs!)).sort((a, b) => a - b);
    const dMid = Math.floor(devs.length / 2);
    const rawMad = devs.length % 2 ? devs[dMid] : (devs[dMid - 1] + devs[dMid]) / 2;
    madMs = rawMad * 1.4826;
  }

  const nHits = errors.length;
  const earlyPct = nHits > 0 ? (early / nHits) * 100 : 0;
  const latePct = nHits > 0 ? (late / nHits) * 100 : 0;
  const accuracy = nEvents > 0 ? Math.max(0, Math.min(100, weightSum / nEvents)) : 0;

  return {
    startMs: lo,
    endMs: hi,
    nEvents,
    nHits,
    nMisses,
    earlyPct,
    latePct,
    medianMs,
    madMs,
    accuracy,
    histogram: { start_ms: startBin, bin_ms: binMs, counts },
  };
}
