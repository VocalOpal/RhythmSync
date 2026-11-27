import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  CiTrack,
  Empty,
  ErrorNote,
  KindTag,
  Loading,
  SignedTimingGauge,
  SubNav,
  TelemetryStrip,
  useLoad,
  useNav,
  type CalibrationView,
} from "../components/ui";
import { api, type CalibrationRun, type TapResult, type TestKind } from "../lib/api";
import { chirpBuffer, detectChirpOnsets, makeChirpTemplate, type CapturedChunk } from "../lib/dsp";
import { fmtCi, fmtDateTime, fmtMs, fmtNum } from "../lib/format";
import { OffsetPanel } from "./calibration/OffsetPanel";

type TapKind = "audio_tap" | "visual_tap" | "audio_visual_tap";
type SoundStyle = "woodblock" | "crisp" | "soft";
type ScrollPreset = "slow" | "medium" | "fast" | "quaver";

const TABS: { id: CalibrationView; label: string }[] = [
  { id: "offset", label: "Offset" },
  { id: "taps", label: "Tap tests" },
  { id: "loopback", label: "Loopback" },
  { id: "history", label: "Run history" },
];

const TAP_SUBS: { k: TapKind; label: string; blurb: string }[] = [
  { k: "audio_tap", label: "Audio", blurb: "Eyes off the lane — tap purely to the 4/4 click." },
  { k: "visual_tap", label: "Visual", blurb: "Silent highway — tap as notes cross the receptor." },
  { k: "audio_visual_tap", label: "Audio + visual", blurb: "Click and falling notes locked together." },
];

const KIND_LABEL: Record<TestKind, string> = {
  audio_tap: "Audio tap",
  visual_tap: "Visual tap",
  audio_visual_tap: "Audio + visual tap",
  loopback: "Loopback",
};

const BPM_PRESETS = [100, 120, 140, 160];
const BEAT_PRESETS = [36, 44, 64];

const SCROLL_PRESETS: { id: ScrollPreset; label: string; approachMs: number }[] = [
  { id: "slow", label: "Slow", approachMs: 650 },
  { id: "medium", label: "Med", approachMs: 500 },
  { id: "fast", label: "Fast", approachMs: 360 },
  { id: "quaver", label: "Quaver", approachMs: 420 },
];

/** Map Quaver 4K scroll speed (e.g. 249 = 24.9) to a comfortable highway approach window (ms). */
function quaverScrollApproachMs(scrollSpeed4k?: number | null): number {
  if (!scrollSpeed4k || !Number.isFinite(scrollSpeed4k) || scrollSpeed4k <= 0) return 440;
  const spd = scrollSpeed4k / 10; // e.g. 24.9
  // Quaver ~25 scroll ≈ ~420 ms visible approach; ~30 ≈ ~350 ms; ~18 ≈ ~580 ms.
  return Math.round(Math.max(240, Math.min(720, 10500 / spd)));
}

export function Calibration() {
  const nav = useNav();
  const tab = nav.views.calibration;
  const setTab = (next: CalibrationView) => nav.setView("calibration", next);
  const [tapKind, setTapKind] = useState<TapKind>("audio_tap");
  const { data: meta } = useLoad(
    () => Promise.all([api.listDevices(), api.appInfo(), api.listCalibrationRuns()]),
    [nav.version],
  );
  const devices = meta?.[0] ?? null;
  const appInfo = meta?.[1] ?? null;
  const calHistory = meta?.[2] ?? null;
  const active = devices?.find((d) => d.activated_at != null) ?? null;

  return (
    <div className="page-inner">
      <div className="page-header">
        <div className="page-header-copy">
          <h1 className="page-title">Calibration Lab</h1>
          <p className="page-sub">
            Separate audio and display latency from playing habits. Quaver settings are only edited when you click Apply (saving a timestamped backup first).
          </p>
        </div>
        <div className="page-header-actions">
          <span className="faint xs">Active profile:</span>
          <button type="button" className="btn small" onClick={() => nav.go("devices", undefined, "profiles")}>
            {active ? active.name : "Set up profile"}
          </button>
        </div>
      </div>
      <SubNav items={TABS} active={tab} onSelect={setTab} label="Calibration views" />
      {tab === "offset" && <OffsetPanel />}
      {tab === "taps" && (
        <TapTestsWorkspace
          tapKind={tapKind}
          setTapKind={setTapKind}
          runs={calHistory?.runs ?? []}
          quaverScroll4k={appInfo?.quaver_scroll_speed_4k ?? null}
          quaverOffset={appInfo?.quaver_audio_offset ?? null}
          onOpenHistory={() => setTab("history")}
        />
      )}
      {tab === "loopback" && <Loopback />}
      {tab === "history" && <History />}
    </div>
  );
}

// ---------------- Shared audio helpers ----------------

function makeClickBuffers(ctx: AudioContext, style: SoundStyle): { normal: AudioBuffer; accent: AudioBuffer; tap: AudioBuffer } {
  const mk = (freq: number, decay: number, noiseGain: number, gain: number, dur = 0.055) => {
    const len = Math.round(ctx.sampleRate * dur);
    const b = ctx.createBuffer(1, len, ctx.sampleRate);
    const d = b.getChannelData(0);
    for (let i = 0; i < len; i++) {
      const t = i / ctx.sampleRate;
      const noise = i < ctx.sampleRate * 0.0018 ? (Math.random() * 2 - 1) * noiseGain : 0;
      const body = Math.sin(2 * Math.PI * freq * t) * Math.exp(-t * decay);
      const over = style === "woodblock" ? 0.35 * Math.sin(2 * Math.PI * freq * 2.42 * t) * Math.exp(-t * decay * 1.8) : 0;
      d[i] = (noise + (body + over) * gain);
    }
    return b;
  };
  const normal =
    style === "crisp"
      ? mk(1550, 95, 0.55, 0.68)
      : style === "soft"
        ? mk(880, 55, 0.15, 0.58)
        : mk(1040, 68, 0.28, 0.68);
  const accent =
    style === "crisp"
      ? mk(2200, 85, 0.65, 0.8)
      : style === "soft"
        ? mk(1240, 52, 0.2, 0.7)
        : mk(1480, 62, 0.36, 0.82);
  const tap = mk(620, 120, 0.12, 0.35, 0.03);
  return { normal, accent, tap };
}

/** Offset (ms) that maps AudioContext time×1000 to performance.now() at the speaker (capped ring buffer). */
function outputClockOffset(ctx: AudioContext, samples: number[]): void {
  const ts = ctx.getOutputTimestamp?.();
  if (ts && ts.performanceTime && ts.contextTime) {
    samples.push(ts.performanceTime - ts.contextTime * 1000);
    if (samples.length > 200) samples.shift();
  }
}

const median = (v: number[]) => {
  const s = [...v].sort((a, b) => a - b);
  return s.length ? s[Math.floor(s.length / 2)] : NaN;
};

function envInfo(ctx: AudioContext | null) {
  return {
    user_agent: navigator.userAgent,
    sample_rate: ctx?.sampleRate ?? null,
    base_latency_ms: ctx ? ctx.baseLatency * 1000 : null,
    output_latency_ms: ctx && "outputLatency" in ctx ? (ctx as AudioContext & { outputLatency: number }).outputLatency * 1000 : null,
    refresh_estimate_hz: null as number | null,
  };
}

// ---------------- Tap tests workspace ----------------

function latestByKind(runs: CalibrationRun[], kind: TestKind): CalibrationRun | null {
  const suff = runs.find((r) => r.kind === kind && r.result.sufficient);
  return suff ?? runs.find((r) => r.kind === kind) ?? null;
}

function TapTestsWorkspace({
  tapKind,
  setTapKind,
  runs,
  quaverScroll4k,
  quaverOffset,
  onOpenHistory,
}: {
  tapKind: TapKind;
  setTapKind: (k: TapKind) => void;
  runs: CalibrationRun[];
  quaverScroll4k: number | null;
  quaverOffset: number | null;
  onOpenHistory: () => void;
}) {
  const lastAudio = latestByKind(runs, "audio_tap");
  const lastVisual = latestByKind(runs, "visual_tap");
  const lastAv = latestByKind(runs, "audio_visual_tap");
  const lastLoopback = latestByKind(runs, "loopback");
  const avDiff =
    lastAudio && lastVisual
      ? lastAudio.result.summary.median - lastVisual.result.summary.median
      : null;
  const prevSameKind = useMemo(() => runs.find((r) => r.kind === tapKind) ?? null, [runs, tapKind]);

  return (
    <div className="stack" style={{ gap: 16 }}>
      <div className="band">
        <TelemetryStrip
          items={[
            {
              label: "Audio tap",
              value: lastAudio ? fmtMs(lastAudio.result.summary.median) : "Not run",
              tone: lastAudio?.result.sufficient ? "good" : "default",
              sub: lastAudio
                ? `±${fmtNum(lastAudio.result.summary.mad)} ms spread${lastAudio.result.sufficient ? "" : " · high variance"}`
                : "Pure audio timing",
            },
            {
              label: "Visual tap",
              value: lastVisual ? fmtMs(lastVisual.result.summary.median) : "Not run",
              tone: lastVisual?.result.sufficient ? "good" : "default",
              sub: lastVisual
                ? `±${fmtNum(lastVisual.result.summary.mad)} ms spread${lastVisual.result.sufficient ? "" : " · high variance"}`
                : "Silent falling highway",
            },
            {
              label: "Audio vs. visual",
              value: avDiff != null ? `${avDiff >= 0 ? "+" : ""}${avDiff.toFixed(1)} ms` : lastAv ? fmtMs(lastAv.result.summary.median) : "—",
              tone: avDiff != null && Math.abs(avDiff) >= 25 ? "warn" : "default",
              sub: avDiff != null
                ? avDiff < 0
                  ? "Audio taps earlier than visual"
                  : "Audio taps later than visual"
                : "Run both Audio & Visual to compare",
            },
            {
              label: "Hardware loopback",
              value: lastLoopback ? `${fmtNum(lastLoopback.result.summary.median)} ms` : "Not run",
              tone: lastLoopback?.result.sufficient ? "accent" : "default",
              sub: quaverOffset != null
                ? `Quaver offset ${quaverOffset > 0 ? "+" : ""}${quaverOffset} ms`
                : "Round-trip ceiling",
            },
          ]}
        />
      </div>

      <div className="toolbar-strip">
        <div className="seg" role="tablist" aria-label="Tap test mode">
          {TAP_SUBS.map((s) => (
            <button
              key={s.k}
              type="button"
              role="tab"
              aria-selected={tapKind === s.k}
              className={tapKind === s.k ? "on" : ""}
              onClick={() => setTapKind(s.k)}
            >
              {s.label}
            </button>
          ))}
        </div>
        <span className="faint xs">{TAP_SUBS.find((s) => s.k === tapKind)?.blurb}</span>
        <span className="spacer" />
        {runs.length > 0 && (
          <button type="button" className="btn ghost small" onClick={onOpenHistory}>
            Compare {runs.length} saved run{runs.length === 1 ? "" : "s"} →
          </button>
        )}
      </div>

      <TapTest
        key={tapKind}
        kind={tapKind}
        quaverScroll4k={quaverScroll4k}
        previousRun={prevSameKind}
        onOpenHistory={onOpenHistory}
      />
    </div>
  );
}

// ---------------- Precision Canvas Tap Test ----------------

type RunState = "idle" | "running" | "saving" | "done";

function TapTest({
  kind,
  quaverScroll4k,
  previousRun,
  onOpenHistory,
}: {
  kind: TapKind;
  quaverScroll4k: number | null;
  previousRun: CalibrationRun | null;
  onOpenHistory: () => void;
}) {
  const nav = useNav();
  const [bpm, setBpm] = useState(120);
  const [beats, setBeats] = useState(44);
  const [note, setNote] = useState("");
  const [visualStyle, setVisualStyle] = useState<"highway" | "pulse">("highway");
  const [scrollPreset, setScrollPreset] = useState<ScrollPreset>(quaverScroll4k ? "quaver" : "medium");
  const [soundStyle, setSoundStyle] = useState<SoundStyle>("woodblock");
  const [accentDownbeat, setAccentDownbeat] = useState(true);
  const [tapHitsound, setTapHitsound] = useState(false);
  const [blindRun, setBlindRun] = useState(true);
  const [state, setState] = useState<RunState>("idle");
  const [result, setResult] = useState<TapResult | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [lastKey, setLastKey] = useState<string | null>(null);

  const stageRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const counterRef = useRef<HTMLDivElement>(null);
  const statusPillRef = useRef<HTMLDivElement>(null);

  const runRef = useRef<{
    ctx: AudioContext | null;
    tapBuf: AudioBuffer | null;
    stimuli: number[];
    planned: number[];
    taps: number[];
    liveErrors: number[];
    raf: number;
    stop: boolean;
    frames: number[];
    lastTapAt: number;
    lastBeatAt: number;
    lastBeatIndex: number;
  } | null>(null);

  const safeBpm = Math.min(240, Math.max(40, bpm || 120));
  const safeBeats = Math.min(200, Math.max(24, beats || 44));
  const warmup = 4;
  const interval = 60000 / safeBpm;
  const audio = kind !== "visual_tap";
  const visual = kind !== "audio_tap";
  const approachMs =
    scrollPreset === "quaver"
      ? quaverScrollApproachMs(quaverScroll4k)
      : SCROLL_PRESETS.find((s) => s.id === scrollPreset)?.approachMs ?? 500;

  useEffect(() => {
    if (state === "running") {
      document.body.dataset.calibrating = "1";
    } else {
      delete document.body.dataset.calibrating;
    }
    const onVis = () => {
      if (document.hidden && runRef.current && !runRef.current.stop) {
        cancel();
        setErr("Test cancelled because the window went into the background (background throttling invalidates timing).");
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (state === "running" && e.key === "Escape" && !e.defaultPrevented) {
        e.preventDefault();
        cancel();
      }
    };
    window.addEventListener("keydown", onKey);
    document.addEventListener("visibilitychange", onVis);
    return () => {
      window.removeEventListener("keydown", onKey);
      document.removeEventListener("visibilitychange", onVis);
      delete document.body.dataset.calibrating;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state]);

  useEffect(() => () => {
    if (runRef.current) {
      runRef.current.stop = true;
      cancelAnimationFrame(runRef.current.raf);
      runRef.current.ctx?.close().catch(() => {});
    }
    delete document.body.dataset.calibrating;
  }, []);

  // Draw crisp idle preview on the canvas so the stage always looks like an instrument.
  useEffect(() => {
    if (state === "running") return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = canvas.getBoundingClientRect();
    const w = Math.max(240, Math.round(rect.width));
    const h = Math.max(220, Math.round(rect.height));
    if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
      canvas.width = w * dpr;
      canvas.height = h * dpr;
    }
    const g = canvas.getContext("2d");
    if (!g) return;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);

    if (visual && visualStyle === "highway") {
      const laneW = Math.min(148, w * 0.34);
      const lx = (w - laneW) / 2;
      const receptorY = h - 54;
      g.fillStyle = "rgba(184, 161, 221, 0.045)";
      g.fillRect(lx, 0, laneW, h);
      g.strokeStyle = "rgba(255, 255, 255, 0.09)";
      g.lineWidth = 1;
      g.beginPath();
      g.moveTo(lx, 0); g.lineTo(lx, h);
      g.moveTo(lx + laneW, 0); g.lineTo(lx + laneW, h);
      g.stroke();
      // Receptor line
      g.strokeStyle = "rgba(238, 234, 243, 0.42)";
      g.lineWidth = 2;
      g.strokeRect(lx + 14, receptorY - 10, laneW - 28, 20);
      // Static preview note
      g.fillStyle = "rgba(184, 161, 221, 0.25)";
      g.fillRect(lx + 18, receptorY - 110, laneW - 36, 13);
    } else {
      const cx = w / 2;
      const cy = h / 2 - 8;
      g.strokeStyle = "rgba(255, 255, 255, 0.1)";
      g.lineWidth = 1.5;
      g.beginPath();
      g.arc(cx, cy, 74, 0, Math.PI * 2);
      g.stroke();
      g.strokeStyle = "rgba(184, 161, 221, 0.22)";
      g.beginPath();
      g.arc(cx, cy, 42, 0, Math.PI * 2);
      g.stroke();
    }
  }, [state, visual, visualStyle]);

  const onTap = (t: number, keyLabel: string) => {
    const r = runRef.current;
    if (!r || r.stop) return;
    r.taps.push(t);
    r.lastTapAt = t;
    setLastKey(keyLabel);

    if (tapHitsound && r.ctx && r.tapBuf) {
      const src = r.ctx.createBufferSource();
      src.buffer = r.tapBuf;
      src.connect(r.ctx.destination);
      src.start();
    }

    const refTimes = r.planned.length ? r.planned : r.stimuli;
    if (refTimes.length) {
      let near = refTimes[0];
      let bestAbs = Math.abs(t - near);
      for (let i = 1; i < refTimes.length; i++) {
        const a = Math.abs(t - refTimes[i]);
        if (a < bestAbs) {
          bestAbs = a;
          near = refTimes[i];
        }
      }
      const d = t - near;
      if (Math.abs(d) < interval / 2) {
        r.liveErrors.push(d);
        if (r.liveErrors.length > 48) r.liveErrors.shift();
        if (!blindRun && statusPillRef.current) {
          const sign = d >= 0 ? "+" : "";
          statusPillRef.current.textContent = `${sign}${d.toFixed(0)} ms ${d < -3 ? "early" : d > 3 ? "late" : "on beat"}`;
        }
      }
    }
  };

  const start = async () => {
    setErr(null);
    setResult(null);
    setLastKey(null);
    stageRef.current?.focus();

    const needCtx = audio || tapHitsound;
    const ctx = needCtx ? new AudioContext({ latencyHint: "interactive" }) : null;
    const bufs = ctx ? makeClickBuffers(ctx, soundStyle) : null;
    const r = {
      ctx,
      tapBuf: bufs?.tap ?? null,
      stimuli: [] as number[],
      planned: [] as number[],
      taps: [] as number[],
      liveErrors: [] as number[],
      raf: 0,
      stop: false,
      frames: [] as number[],
      lastTapAt: -9999,
      lastBeatAt: -9999,
      lastBeatIndex: -1,
    };
    runRef.current = r;
    setState("running");

    if (ctx) {
      await ctx.resume();
      if (r.stop) { ctx.close().catch(() => {}); return; }
    }

    const lead = 900;
    let planned: number[] = [];
    const offs: number[] = [];
    let ctxTimes: number[] = [];

    if (audio && ctx && bufs) {
      const t0 = ctx.currentTime + lead / 1000;
      ctxTimes = Array.from({ length: safeBeats }, (_, k) => t0 + (k * interval) / 1000);
      ctxTimes.forEach((t, k) => {
        const s = ctx.createBufferSource();
        s.buffer = accentDownbeat && k % 4 === 0 ? bufs.accent : bufs.normal;
        s.connect(ctx.destination);
        s.start(t);
      });
      await new Promise((res) => setTimeout(res, 110));
      if (r.stop) { ctx.close().catch(() => {}); return; }
      outputClockOffset(ctx, offs);
      const off = offs.length ? offs[0] : performance.now() - ctx.currentTime * 1000;
      planned = ctxTimes.map((t) => t * 1000 + off);
      r.planned = planned;
      r.stimuli = planned;
    } else {
      const t0 = performance.now() + lead;
      planned = Array.from({ length: safeBeats }, (_, k) => t0 + k * interval);
      r.planned = planned;
      // In pure visual mode, stimuli are recorded at actual rendered frame arrival.
      r.stimuli = [];
    }

    let next = 0;
    let frameTick = 0;
    const frameMs = { v: 1000 / 165 };
    let lastTs = 0;

    const canvas = canvasRef.current;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);

    const drawFrame = (ts: number) => {
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      const w = Math.max(240, Math.round(rect.width));
      const h = Math.max(220, Math.round(rect.height));
      if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
        canvas.width = w * dpr;
        canvas.height = h * dpr;
      }
      const g = canvas.getContext("2d");
      if (!g) return;
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      g.clearRect(0, 0, w, h);

      const tapAge = ts - r.lastTapAt;
      const beatAge = ts - r.lastBeatAt;
      const tapFlash = tapAge >= 0 && tapAge < 120 ? 1 - tapAge / 120 : 0;
      const beatFlash = beatAge >= 0 && beatAge < 110 ? 1 - beatAge / 110 : 0;

      if (visual && visualStyle === "highway") {
        const laneW = Math.min(156, w * 0.34);
        const lx = (w - laneW) / 2;
        const receptorY = h - 56;
        const travelPx = receptorY - 12;

        // Lane backdrop & borders
        g.fillStyle = "rgba(184, 161, 221, 0.045)";
        g.fillRect(lx, 0, laneW, h);
        if (tapFlash > 0) {
          const grad = g.createLinearGradient(0, receptorY, 0, 20);
          grad.addColorStop(0, `rgba(222, 166, 189, ${(0.28 * tapFlash).toFixed(3)})`);
          grad.addColorStop(1, "rgba(222, 166, 189, 0)");
          g.fillStyle = grad;
          g.fillRect(lx + 1, 0, laneW - 2, receptorY);
        }
        g.strokeStyle = "rgba(255, 255, 255, 0.1)";
        g.lineWidth = 1;
        g.beginPath();
        g.moveTo(lx, 0); g.lineTo(lx, h);
        g.moveTo(lx + laneW, 0); g.lineTo(lx + laneW, h);
        g.stroke();

        // Draw all upcoming notes & measure barlines in the approach window
        for (let k = Math.max(0, next - 1); k < planned.length; k++) {
          const rem = planned[k] - ts;
          if (rem > approachMs + 40) break;
          if (rem < -70) continue;
          const progress = 1 - rem / approachMs;
          const y = 12 + progress * travelPx;
          const isDownbeat = k % 4 === 0;
          const isWarmup = k < warmup;

          // Subtle measure line
          g.strokeStyle = isDownbeat ? "rgba(255, 255, 255, 0.16)" : "rgba(255, 255, 255, 0.05)";
          g.lineWidth = isDownbeat ? 1.5 : 1;
          g.beginPath();
          g.moveTo(lx + 2, y);
          g.lineTo(lx + laneW - 2, y);
          g.stroke();

          // Note bar
          const alpha = rem < 0 ? Math.max(0, 1 + rem / 70) : 1;
          g.fillStyle = isWarmup
            ? `rgba(139, 199, 214, ${(0.82 * alpha).toFixed(3)})`
            : isDownbeat
              ? `rgba(222, 166, 189, ${(0.95 * alpha).toFixed(3)})`
              : `rgba(184, 161, 221, ${(0.95 * alpha).toFixed(3)})`;
          g.beginPath();
          g.roundRect(lx + 16, y - 7, laneW - 32, 14, 3);
          g.fill();
        }

        // Receptor
        g.fillStyle =
          tapFlash > 0
            ? `rgba(222, 166, 189, ${(0.18 + 0.25 * tapFlash).toFixed(3)})`
            : beatFlash > 0
              ? `rgba(184, 161, 221, ${(0.1 + 0.14 * beatFlash).toFixed(3)})`
              : "rgba(184, 161, 221, 0.08)";
        g.strokeStyle = tapFlash > 0 ? "#ffffff" : beatFlash > 0 ? "rgba(238, 234, 243, 0.78)" : "rgba(238, 234, 243, 0.45)";
        g.lineWidth = 2;
        g.beginPath();
        g.roundRect(lx + 12, receptorY - 10, laneW - 24, 20, 4);
        g.fill();
        g.stroke();
      } else {
        // Precision converging ring (for Audio-only or Visual Pulse)
        const cx = w / 2;
        const cy = h / 2 - 10;
        const targetR = 54;

        // Outer reference ring
        g.strokeStyle = "rgba(255, 255, 255, 0.1)";
        g.lineWidth = 1.5;
        g.beginPath();
        g.arc(cx, cy, targetR, 0, Math.PI * 2);
        g.stroke();

        // Converging anticipation ring (visual pulse only — hidden in pure audio mode so eyes cannot cue)
        if (visual && next < planned.length) {
          const rem = planned[next] - ts;
          if (rem >= 0 && rem <= interval) {
            const p = 1 - rem / interval;
            const ringR = targetR + (1 - p) * 58;
            g.strokeStyle = next % 4 === 0 ? "rgba(222, 166, 189, 0.65)" : "rgba(184, 161, 221, 0.55)";
            g.lineWidth = 2;
            g.beginPath();
            g.arc(cx, cy, ringR, 0, Math.PI * 2);
            g.stroke();
          }
        }

        // Visual flash burst at beat arrival (visual pulse only)
        if (visual && beatFlash > 0) {
          const rad = g.createRadialGradient(cx, cy, 4, cx, cy, targetR * 1.15);
          rad.addColorStop(0, `rgba(255, 255, 255, ${(0.85 * beatFlash).toFixed(3)})`);
          rad.addColorStop(0.55, `rgba(184, 161, 221, ${(0.45 * beatFlash).toFixed(3)})`);
          rad.addColorStop(1, "rgba(184, 161, 221, 0)");
          g.fillStyle = rad;
          g.beginPath();
          g.arc(cx, cy, targetR * 1.15, 0, Math.PI * 2);
          g.fill();
        }

        // Tap feedback ripple
        if (tapFlash > 0) {
          g.strokeStyle = `rgba(222, 166, 189, ${(0.75 * tapFlash).toFixed(3)})`;
          g.lineWidth = 2.5;
          g.beginPath();
          g.arc(cx, cy, targetR + (1 - tapFlash) * 26, 0, Math.PI * 2);
          g.stroke();
        }

        // Pure audio center prompt
        if (!visual) {
          g.fillStyle = "rgba(238, 234, 243, 0.72)";
          g.font = "600 13px 'Outfit', system-ui, sans-serif";
          g.textAlign = "center";
          const phaseLabel =
            next <= warmup
              ? next === 0
                ? "Listen…"
                : `Count-in ${next} / ${warmup}`
              : "Tap to the click";
          g.fillText(phaseLabel, cx, cy + 4);
        }
      }

      // 4/4 beat indicator dots (top-right inside canvas, subtle)
      const beatInBar = r.lastBeatIndex >= 0 ? r.lastBeatIndex % 4 : -1;
      for (let b = 0; b < 4; b++) {
        const bx = w - 74 + b * 16;
        const by = 22;
        g.fillStyle =
          b === beatInBar
            ? b === 0
              ? "#dea6bd"
              : "#b8a1dd"
            : "rgba(255, 255, 255, 0.14)";
        g.beginPath();
        g.arc(bx, by, b === 0 ? 4 : 3, 0, Math.PI * 2);
        g.fill();
      }

      // Bottom bar: either live error dots (non-blind) or clean progress bar (blind)
      const barY = h - 18;
      if (!blindRun) {
        const barW = Math.min(340, w - 48);
        const bx0 = (w - barW) / 2;
        const span = Math.max(60, ...r.liveErrors.map((x) => Math.abs(x) + 10));
        g.strokeStyle = "rgba(255, 255, 255, 0.14)";
        g.lineWidth = 1;
        g.beginPath();
        g.moveTo(bx0, barY); g.lineTo(bx0 + barW, barY);
        g.moveTo(w / 2, barY - 7); g.lineTo(w / 2, barY + 7);
        g.stroke();
        for (let i = 0; i < r.liveErrors.length; i++) {
          const d = r.liveErrors[i];
          const px = w / 2 + (d / span) * (barW / 2);
          const alpha = 0.25 + (0.75 * (i + 1)) / r.liveErrors.length;
          g.fillStyle = d < -10 ? `rgba(139, 199, 214, ${alpha.toFixed(2)})` : d > 10 ? `rgba(230, 190, 122, ${alpha.toFixed(2)})` : `rgba(143, 209, 166, ${alpha.toFixed(2)})`;
          g.beginPath();
          g.arc(px, barY, 3.2, 0, Math.PI * 2);
          g.fill();
        }
      } else {
        const barW = Math.min(260, w - 64);
        const bx0 = (w - barW) / 2;
        const frac = Math.min(1, next / safeBeats);
        g.fillStyle = "rgba(255, 255, 255, 0.1)";
        g.beginPath();
        g.roundRect(bx0, barY - 2, barW, 4, 2);
        g.fill();
        g.fillStyle = "#b8a1dd";
        g.beginPath();
        g.roundRect(bx0, barY - 2, Math.max(4, barW * frac), 4, 2);
        g.fill();
      }
    };

    const updateCounter = (idx: number) => {
      if (counterRef.current) {
        counterRef.current.textContent =
          idx <= warmup
            ? `Count-in ${Math.min(idx, warmup)}/${warmup}`
            : `Beat ${idx - warmup}/${safeBeats - warmup}`;
      }
    };

    const loop = (ts: number) => {
      if (r.stop) return;
      frameTick++;
      if (lastTs) {
        const dt = ts - lastTs;
        frameMs.v = frameMs.v * 0.92 + dt * 0.08;
        r.frames.push(dt);
      }
      lastTs = ts;

      if (audio && ctx && frameTick % 15 === 0) {
        outputClockOffset(ctx, offs);
        if (offs.length >= 3) {
          const medOff = median(offs);
          planned = ctxTimes.map((t) => t * 1000 + medOff);
          r.planned = planned;
          r.stimuli = planned;
        }
      }

      if (visual && next < planned.length && ts >= planned[next] - frameMs.v / 2) {
        if (!audio) r.stimuli.push(ts);
        r.lastBeatAt = ts;
        r.lastBeatIndex = next;
        next++;
        updateCounter(next);
      } else if (!visual) {
        while (next < planned.length && ts >= planned[next]) {
          r.lastBeatAt = ts;
          r.lastBeatIndex = next;
          next++;
          updateCounter(next);
        }
      }

      drawFrame(ts);

      if (ts > planned[planned.length - 1] + interval) {
        void finish();
        return;
      }
      r.raf = requestAnimationFrame(loop);
    };
    r.raf = requestAnimationFrame(loop);

    const finish = async () => {
      if (r.stop) return;
      r.stop = true;
      setState("saving");
      let stimuli = r.stimuli;
      if (audio && ctx) {
        outputClockOffset(ctx, offs);
        const off = median(offs);
        if (!Number.isFinite(off)) {
          setErr("This system did not report audio output timing (getOutputTimestamp), so the audio test can't be timed.");
          setState("idle");
          ctx.close().catch(() => {});
          return;
        }
        stimuli = ctxTimes.map((t) => t * 1000 + off);
      }
      const env = {
        ...envInfo(ctx),
        refresh_estimate_hz: r.frames.length ? Math.round(1000 / median(r.frames)) : null,
        stimulus_clock: audio ? "audio output timestamp mapped to performance.now()" : "requestAnimationFrame frame time",
        visual_style: visual ? visualStyle : null,
        approach_ms: visual && visualStyle === "highway" ? approachMs : null,
        sound_style: audio ? soundStyle : null,
        accent_downbeat: audio ? accentDownbeat : null,
        blind_feedback: blindRun,
        bpm: safeBpm,
      };
      const reported = audio && ctx ? (env.base_latency_ms ?? 0) + (env.output_latency_ms ?? 0) : null;
      ctx?.close().catch(() => {});
      try {
        const saved = await api.saveTapRun({
          kind,
          interval_ms: interval,
          stimuli_ms: stimuli,
          taps_ms: r.taps,
          warmup,
          reported_latency_ms: reported,
          note,
          environment: env,
        });
        setResult(saved.result);
        setState("done");
        nav.bump();
      } catch (e) {
        setErr(String(e));
        setState("idle");
      }
    };
  };

  const cancel = () => {
    const r = runRef.current;
    if (r) {
      r.stop = true;
      cancelAnimationFrame(r.raf);
      r.ctx?.close().catch(() => {});
    }
    setState("idle");
  };

  return (
    <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1.35fr) minmax(0, 1fr)", alignItems: "start" }}>
      <div className="card">
        <div
          ref={stageRef}
          className={`tap-stage tap-stage-v2 ${state === "running" ? "running" : ""}`}
          tabIndex={0}
          role="group"
          aria-label="Tap test area"
          onKeyDown={(e) => {
            if (state !== "running" || e.target !== e.currentTarget || e.repeat || e.ctrlKey || e.altKey || e.metaKey) return;
            if (!(e.key === "Enter" || e.key.length === 1 || /^Numpad/.test(e.code))) return;
            e.preventDefault();
            onTap(e.timeStamp, e.key === " " ? "Space" : e.key.toUpperCase());
          }}
          onPointerDown={(e) => e.button === 0 && state === "running" && onTap(e.timeStamp, "Click")}
        >
          <canvas ref={canvasRef} className="tap-canvas" aria-hidden="true" />

          {state === "running" && (
            <>
              <div ref={counterRef} className="tap-counter mono faint xs">
                Count-in 0/{warmup}
              </div>
              {!blindRun && (
                <div ref={statusPillRef} className="tap-live-pill mono xs">
                  Listening…
                </div>
              )}
              <div className="tap-key-hint faint xs">
                {lastKey ? <span className="kbd">{lastKey}</span> : "Tap any key"} · <span className="kbd">Esc</span> stop
              </div>
            </>
          )}

          {state === "idle" && (
            <div className="tap-overlay">
              <button type="button" className="btn primary" onClick={start}>
                Start {KIND_LABEL[kind].toLowerCase()} test
              </button>
              <div className="faint xs mono" style={{ marginTop: 10 }}>
                {safeBeats - warmup} scored beats (+{warmup} count-in) · {safeBpm} BPM ({Math.round(interval)} ms)
                {visual && visualStyle === "highway" ? ` · ${approachMs} ms scroll` : ""}
              </div>
              <div className="faint xs" style={{ marginTop: 4 }}>
                Tap with any keyboard key or mouse click · Esc cancels
              </div>
            </div>
          )}

          {state === "saving" && (
            <div className="tap-overlay">
              <div className="muted small">Analysing tap distribution &amp; 95% CI…</div>
            </div>
          )}

          {state === "done" && (
            <div className="tap-overlay">
              <div className="mono" style={{ fontSize: 24, fontWeight: 600, color: "var(--text)" }}>
                {result ? fmtMs(result.summary.median) : "Done"}
              </div>
              <div className="faint xs mono" style={{ marginTop: 2 }}>
                {result ? `±${fmtNum(result.summary.mad)} ms spread · ${result.n_matched}/${result.n_stimuli - warmup} beats` : ""}
              </div>
              <div className="row" style={{ gap: 8, marginTop: 12, justifyContent: "center" }}>
                <button type="button" className="btn primary small" onClick={start}>Run again</button>
                <button type="button" className="btn ghost small" onClick={() => setState("idle")}>Change setup</button>
              </div>
            </div>
          )}
        </div>

        {/* Structured, scannable configuration deck */}
        <div className="tap-controls">
          <div className="tap-control-row">
            <span className="tap-control-label">Tempo</span>
            <div className="seg">
              {BPM_PRESETS.map((b) => (
                <button key={b} type="button" className={bpm === b ? "on" : ""} disabled={state === "running"} onClick={() => setBpm(b)}>
                  {b}
                </button>
              ))}
            </div>
            <input
              className="input mono"
              type="number"
              min={40}
              max={240}
              value={bpm}
              disabled={state === "running"}
              onChange={(e) => setBpm(Number(e.target.value) || 0)}
              onBlur={() => setBpm((v) => Math.min(240, Math.max(40, v || 120)))}
              style={{ width: 68 }}
              aria-label="Custom BPM"
            />
            <span className="faint xs">BPM</span>
            <span className="spacer" />
            <span className="tap-control-label">Beats</span>
            <div className="seg">
              {BEAT_PRESETS.map((n) => (
                <button key={n} type="button" className={beats === n ? "on" : ""} disabled={state === "running"} onClick={() => setBeats(n)}>
                  {n - warmup}
                </button>
              ))}
            </div>
          </div>

          {visual && (
            <div className="tap-control-row">
              <span className="tap-control-label">Visual</span>
              <div className="seg">
                <button type="button" className={visualStyle === "highway" ? "on" : ""} disabled={state === "running"} onClick={() => setVisualStyle("highway")}>
                  Highway
                </button>
                <button type="button" className={visualStyle === "pulse" ? "on" : ""} disabled={state === "running"} onClick={() => setVisualStyle("pulse")}>
                  Pulse ring
                </button>
              </div>
              {visualStyle === "highway" && (
                <>
                  <span className="tap-control-label" style={{ marginLeft: 8 }}>Scroll</span>
                  <div className="seg">
                    {SCROLL_PRESETS.map((p) => (
                      <button
                        key={p.id}
                        type="button"
                        className={scrollPreset === p.id ? "on" : ""}
                        disabled={state === "running"}
                        onClick={() => setScrollPreset(p.id)}
                        title={p.id === "quaver" && quaverScroll4k ? `Matched to Quaver 4K scroll ${(quaverScroll4k / 10).toFixed(1)}` : `${p.approachMs} ms approach`}
                      >
                        {p.id === "quaver" && quaverScroll4k ? `Quaver (${(quaverScroll4k / 10).toFixed(0)})` : p.label}
                      </button>
                    ))}
                  </div>
                </>
              )}
            </div>
          )}

          {audio && (
            <div className="tap-control-row">
              <span className="tap-control-label">Sound</span>
              <div className="seg">
                {(["woodblock", "crisp", "soft"] as SoundStyle[]).map((s) => (
                  <button key={s} type="button" className={soundStyle === s ? "on" : ""} disabled={state === "running"} onClick={() => setSoundStyle(s)}>
                    {s === "woodblock" ? "Woodblock" : s === "crisp" ? "Crisp click" : "Soft tick"}
                  </button>
                ))}
              </div>
              <label className="row xs muted" style={{ gap: 6, marginLeft: 6 }}>
                <input type="checkbox" checked={accentDownbeat} disabled={state === "running"} onChange={(e) => setAccentDownbeat(e.target.checked)} />
                4/4 downbeat accent
              </label>
            </div>
          )}

          <div className="tap-control-row">
            <input
              className="input"
              style={{ flex: 1, minWidth: 180 }}
              placeholder="Run label (e.g. Wired IEMs, Bluetooth, 180 Hz monitor)"
              value={note}
              disabled={state === "running"}
              onChange={(e) => setNote(e.target.value)}
            />
            <label className="row xs muted" style={{ gap: 6 }} title="Live visual error dots alter natural anticipation mid-run (Aschersleben 2002)">
              <input type="checkbox" checked={blindRun} disabled={state === "running"} onChange={(e) => setBlindRun(e.target.checked)} />
              Blind run
            </label>
            <label className="row xs muted" style={{ gap: 6 }} title="Play a subtle tick when your keypress lands">
              <input type="checkbox" checked={tapHitsound} disabled={state === "running"} onChange={(e) => setTapHitsound(e.target.checked)} />
              Key sound
            </label>
          </div>
        </div>

        {err && <div style={{ marginTop: 12 }}><ErrorNote error={err} /></div>}
      </div>

      <div className="card">
        {result ? (
          <TapResultView r={result} previousRun={previousRun} onOpenHistory={onOpenHistory} />
        ) : (
          <TapExplainer kind={kind} previousRun={previousRun} />
        )}
      </div>
    </div>
  );
}

function TapExplainer({ kind, previousRun }: { kind: TapKind; previousRun: CalibrationRun | null }) {
  const details: Record<TapKind, { title: string; body: string; tip: string }> = {
    audio_tap: {
      title: "Pure audio timing",
      body: "Measures each keypress against the moment the click reaches your audio output (via WebAudio output timestamping). Visual cues are intentionally hidden so your ears drive the beat.",
      tip: "Best for A/B testing wired vs. wireless headphones, WASAPI settings, or Bluetooth delay.",
    },
    visual_tap: {
      title: "Silent visual highway",
      body: "Measures each keypress against the exact frame each falling note crosses the receptor. Includes your display + compositor delay and visual anticipation.",
      tip: "Match Scroll to your Quaver speed so your eyes track at the velocity you actually play.",
    },
    audio_visual_tap: {
      title: "Combined audio + visual",
      body: "Click and falling notes arrive together — closest to real gameplay feel. Compare against pure Audio and pure Visual to see which cue dominates your timing.",
      tip: "If Audio+Visual matches Visual rather than Audio, your timing is heavily note-driven.",
    },
  };
  const info = details[kind];

  return (
    <div className="stack" style={{ gap: 12 }}>
      <div className="section-head" style={{ marginBottom: 0 }}>
        <h3>{info.title}</h3>
        <span className="grow" />
        <KindTag k="measured" />
      </div>
      <p className="small muted" style={{ margin: 0, lineHeight: 1.5 }}>{info.body}</p>
      <div className="callout info small">{info.tip}</div>
      {previousRun && (
        <div className="compare-tile">
          <div className="faint xs">Latest saved {KIND_LABEL[kind].toLowerCase()} ({fmtDateTime(previousRun.created_at)})</div>
          <div className="row" style={{ justifyContent: "space-between", marginTop: 6 }}>
            <span className="mono" style={{ fontSize: 16, fontWeight: 600 }}>{fmtMs(previousRun.result.summary.median)}</span>
            <span className="mono xs faint">
              ±{fmtNum(previousRun.result.summary.mad)} ms spread · {previousRun.result.sufficient ? "Reliable" : "Wide CI"}
            </span>
          </div>
          {previousRun.note && <div className="faint xs" style={{ marginTop: 4 }}>{previousRun.note}</div>}
        </div>
      )}
      <p className="faint xs" style={{ margin: 0, lineHeight: 1.45 }}>
        Human tapping naturally anticipates a steady beat by ~15–40 ms (negative mean asynchrony), so treat tap medians as relative A/B measurements rather than raw hardware latency. For absolute audio ceiling, use Loopback.
      </p>
    </div>
  );
}

export function TapResultView({
  r,
  previousRun,
  onOpenHistory,
}: {
  r: TapResult;
  previousRun?: CalibrationRun | null;
  onOpenHistory?: () => void;
}) {
  const offs = r.offsets_ms ?? [];
  const span = Math.max(55, ...offs.map((x) => Math.abs(x) + 8));
  const deltaVsPrev =
    previousRun && previousRun.kind === r.kind
      ? r.summary.median - previousRun.result.summary.median
      : null;

  // Build 15-bin histogram across [-span, +span]
  const bins = useMemo(() => {
    const nBins = 15;
    const counts = new Array<number>(nBins).fill(0);
    for (const o of offs) {
      const idx = Math.floor(((o + span) / (2 * span)) * nBins);
      counts[Math.max(0, Math.min(nBins - 1, idx))]++;
    }
    const maxC = Math.max(1, ...counts);
    return counts.map((c, i) => ({
      count: c,
      height: c / maxC,
      centerMs: -span + ((i + 0.5) / nBins) * (2 * span),
    }));
  }, [offs, span]);

  const scoredStimuli = r.kind === "loopback" ? r.n_stimuli : Math.max(r.n_matched, r.n_stimuli - 4);

  return (
    <div className="stack" style={{ gap: 12 }}>
      <div className="section-head" style={{ marginBottom: 0 }}>
        <h3>{KIND_LABEL[r.kind]} result</h3>
        <span className="grow" />
        <span className={`chip ${r.sufficient ? "on" : ""}`} style={{ color: r.sufficient ? "var(--green)" : "var(--amber)" }}>
          {r.sufficient ? "Reliable" : "Wide CI"}
        </span>
      </div>

      {r.kind !== "loopback" && (
        <div style={{ padding: "2px 0" }}>
          <SignedTimingGauge value={r.summary.median} ci={r.median_ci} span={Math.min(120, Math.max(40, Math.ceil(span / 10) * 10))} width={240} />
        </div>
      )}

      <div className="inspector-metrics">
        <div>
          <span className="faint xs">{r.kind === "loopback" ? "Round-trip median" : "Median offset"}</span>
          <strong className="mono">{fmtMs(r.summary.median)}</strong>
          <span className="faint xs mono">{fmtCi(r.median_ci)}</span>
        </div>
        <div>
          <span className="faint xs">Consistency (MAD)</span>
          <strong className="mono">{fmtNum(r.summary.mad)} ms</strong>
          <span className="faint xs mono">
            {r.n_matched}/{scoredStimuli} {r.kind === "loopback" ? "echoes" : "beats"}
            {r.n_extra_taps > 0 ? ` · +${r.n_extra_taps} extra` : ""}
          </span>
        </div>
      </div>

      {deltaVsPrev != null && (
        <div className="row" style={{ justifyContent: "space-between", fontSize: 12 }}>
          <span className="faint">
            vs previous {KIND_LABEL[r.kind].toLowerCase()}:{" "}
            <strong className="mono" style={{ color: "var(--text)" }}>
              {deltaVsPrev >= 0 ? "+" : ""}{deltaVsPrev.toFixed(1)} ms
            </strong>
          </span>
          {onOpenHistory && (
            <button type="button" className="link-inline" onClick={onOpenHistory}>
              Statistical A/B compare →
            </button>
          )}
        </div>
      )}

      {/* Distribution Histogram */}
      {offs.length > 0 && (
        <div>
          <div className="row" style={{ justifyContent: "space-between", marginBottom: 4 }}>
            <span className="faint xs">Timing distribution (±{Math.round(span)} ms)</span>
            <span className="faint xs mono">0 ms center</span>
          </div>
          <svg width="100%" height="62" viewBox="0 0 240 62" preserveAspectRatio="none" className="tap-chart-svg">
            <line x1="120" x2="120" y1="2" y2="58" stroke="var(--line-2)" strokeDasharray="2 2" />
            {bins.map((b, i) => {
              const bw = 240 / bins.length - 2;
              const bh = Math.max(b.count > 0 ? 3 : 0, b.height * 50);
              const x = i * (240 / bins.length) + 1;
              const fill =
                b.centerMs < -12
                  ? "rgba(139, 199, 214, 0.72)"
                  : b.centerMs > 12
                    ? "rgba(230, 190, 122, 0.72)"
                    : "rgba(143, 209, 166, 0.8)";
              return <rect key={i} x={x} y={56 - bh} width={bw} height={bh} rx="2" fill={fill} />;
            })}
            {/* Median vertical marker */}
            <line
              x1={120 + (r.summary.median / span) * 116}
              x2={120 + (r.summary.median / span) * 116}
              y1="0"
              y2="58"
              stroke="var(--pink)"
              strokeWidth="1.8"
            />
          </svg>
        </div>
      )}

      {/* Beat-by-beat stability & drift plot */}
      {offs.length >= 6 && (
        <div>
          <div className="row" style={{ justifyContent: "space-between", marginBottom: 4 }}>
            <span className="faint xs">Beat-by-beat stability (1 → {offs.length})</span>
            {r.drift_ms_per_min != null ? (
              <span className="xs mono" style={{ color: "var(--amber)" }}>
                Drift {r.drift_ms_per_min >= 0 ? "+" : ""}{r.drift_ms_per_min.toFixed(0)} ms/min
              </span>
            ) : (
              <span className="faint xs">No significant drift</span>
            )}
          </div>
          <svg width="100%" height="58" viewBox="0 0 240 58" preserveAspectRatio="none" className="tap-chart-svg">
            <line x1="0" x2="240" y1="29" y2="29" stroke="var(--line-2)" strokeDasharray="2 2" />
            <line
              x1="0"
              x2="240"
              y1={29 - (r.summary.median / span) * 24}
              y2={29 - (r.summary.median / span) * 24}
              stroke="rgba(222, 166, 189, 0.45)"
              strokeWidth="1"
            />
            <polyline
              fill="none"
              stroke="rgba(184, 161, 221, 0.5)"
              strokeWidth="1.2"
              points={offs
                .map((o, i) => {
                  const x = (i / Math.max(1, offs.length - 1)) * 234 + 3;
                  const y = Math.max(4, Math.min(54, 29 - (o / span) * 24));
                  return `${x.toFixed(1)},${y.toFixed(1)}`;
                })
                .join(" ")}
            />
            {offs.map((o, i) => {
              const x = (i / Math.max(1, offs.length - 1)) * 234 + 3;
              const y = Math.max(4, Math.min(54, 29 - (o / span) * 24));
              return <circle key={i} cx={x} cy={y} r="2.1" fill="var(--violet)" />;
            })}
          </svg>
        </div>
      )}

      {r.notes.length > 0 && (
        <div className="callout small">
          {r.notes.map((n, i) => <div key={i}>{n}</div>)}
        </div>
      )}

      <details className="adv-pop">
        <summary>What this measures &amp; caveats</summary>
        <div className="adv-body stack" style={{ gap: 6 }}>
          <div className="xs muted"><strong style={{ color: "var(--text)" }}>Includes:</strong> {r.components}</div>
          <ul className="xs faint" style={{ margin: 0, paddingLeft: 16 }}>
            {r.limitations.map((x, i) => <li key={i} style={{ marginBottom: 3 }}>{x}</li>)}
          </ul>
        </div>
      </details>
    </div>
  );
}

// ---------------- Loopback ----------------

function Loopback() {
  const nav = useNav();
  const microphoneId = useId();
  const [state, setState] = useState<"idle" | "running" | "saving">("idle");
  const [level, setLevel] = useState(0);
  const [result, setResult] = useState<TapResult | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [note, setNote] = useState("");
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  const [mic, setMic] = useState("");
  const cleanup = useRef<() => void>(() => {});
  const abortRef = useRef<{ cancelled: boolean; timer: number | null }>({ cancelled: false, timer: null });
  useEffect(() => () => {
    abortRef.current.cancelled = true;
    if (abortRef.current.timer != null) clearTimeout(abortRef.current.timer);
    cleanup.current();
    delete document.body.dataset.calibrating;
  }, []);
  useEffect(() => {
    navigator.mediaDevices?.enumerateDevices().then((d) => setDevices(d.filter((x) => x.kind === "audioinput"))).catch(() => {});
  }, [state]);

  const stop = () => {
    abortRef.current.cancelled = true;
    if (abortRef.current.timer != null) {
      clearTimeout(abortRef.current.timer);
      abortRef.current.timer = null;
    }
    cleanup.current();
    delete document.body.dataset.calibrating;
    setLevel(0);
    setState("idle");
  };

  const start = async () => {
    setErr(null); setResult(null);
    const token = { cancelled: false, timer: null as number | null };
    abortRef.current = token;
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: { deviceId: mic ? { ideal: mic } : undefined, echoCancellation: false, noiseSuppression: false, autoGainControl: false } });
    } catch (e) {
      setErr(`Microphone access failed: ${e}`);
      return;
    }
    if (token.cancelled) { stream.getTracks().forEach((t) => t.stop()); return; }
    const ctx = new AudioContext({ latencyHint: "interactive" });
    cleanup.current = () => { stream.getTracks().forEach((t) => t.stop()); ctx.close().catch(() => {}); };
    try {
      await ctx.audioWorklet.addModule("/onset-worklet.js");
    } catch (e) {
      cleanup.current();
      setErr(`Could not start the onset detector: ${e}`);
      return;
    }
    if (token.cancelled) { cleanup.current(); return; }
    document.body.dataset.calibrating = "1";
    setState("running");
    const src = ctx.createMediaStreamSource(stream);
    const det = new AudioWorkletNode(ctx, "onset-detector");
    const mute = ctx.createGain();
    mute.gain.value = 0;
    src.connect(det).connect(mute).connect(ctx.destination);
    const chunks: CapturedChunk[] = [];
    det.port.onmessage = (m) => {
      if (token.cancelled) return;
      if (m.data.samples != null) chunks.push({ frame: m.data.frame, samples: m.data.samples });
      if (m.data.level != null) setLevel(m.data.level);
    };
    const interval = 600, n = 30;
    const buf = chirpBuffer(ctx);
    const template = makeChirpTemplate(ctx.sampleRate);
    const t0 = ctx.currentTime + 1.0;
    const scheduled = Array.from({ length: n }, (_, k) => t0 + (k * interval) / 1000);
    scheduled.forEach((t) => { const s = ctx.createBufferSource(); s.buffer = buf; s.connect(ctx.destination); s.start(t); });
    await new Promise<void>((res) => {
      token.timer = window.setTimeout(() => { token.timer = null; res(); }, 1000 + n * interval + 900);
    });
    if (token.cancelled) return;
    const sampleRate = ctx.sampleRate;
    const { onsetsMs, medianSnr, gapCount, droppedSamples } = detectChirpOnsets(chunks, scheduled, interval, sampleRate, template);
    const env = {
      ...envInfo(ctx),
      method: "lfm_chirp_matched_filter_fft",
      chirp_hz: [1000, 6000],
      median_snr: medianSnr,
      capture_gaps: gapCount,
      dropped_samples: droppedSamples,
      microphone: devices.find((d) => d.deviceId === mic)?.label || "default",
      track_settings: stream.getAudioTracks()[0]?.getSettings() ?? null,
    };
    cleanup.current();
    delete document.body.dataset.calibrating;
    if (token.cancelled) return;
    setState("saving");
    try {
      const saved = await api.saveLoopbackRun({ scheduled_ms: scheduled.map((t) => t * 1000), onsets_ms: onsetsMs, interval_ms: interval, note, environment: env });
      if (token.cancelled) return;
      if (gapCount > 0) {
        nav.toast(`Loopback saved (${gapCount} audio capture gap${gapCount === 1 ? "" : "s"} detected — repeat if spread looks wide).`);
      }
      setResult(saved.result);
      nav.bump();
    } catch (e) {
      if (!token.cancelled) setErr(String(e));
    }
    if (!token.cancelled) setState("idle");
  };

  return (
    <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1.3fr) minmax(0, 1fr)" }}>
      <div className="card">
        <div className="section-head"><h3>Acoustic loopback</h3><span className="grow" /><span className="chip on">Chirp matched filter</span><KindTag k="measured" /></div>
        <p className="small muted">
          Plays 30 short frequency-swept chirps (1–6 kHz) and locates each echo in RAM via FFT cross-correlation with parabolic sub-sample interpolation — immune to volume/distance threshold bias. Put the microphone right against a headphone cup or speaker. Only the detected arrival times are saved.
        </p>
        <div className="row wrap">
          <div className="field-inline">
            <label htmlFor={microphoneId}>Microphone</label>
            <select id={microphoneId} className="input" value={mic} onChange={(e) => setMic(e.target.value)} disabled={state !== "idle"}>
              <option value="">Default microphone</option>
              {devices.map((d) => <option key={d.deviceId} value={d.deviceId}>{d.label || "Microphone"}</option>)}
            </select>
          </div>
          <input className="input" style={{ flex: 1, minWidth: 180 }} placeholder="Note (e.g. Bluetooth, WASAPI exclusive)" value={note} onChange={(e) => setNote(e.target.value)} />
          {state === "running" ? (
            <button className="btn" onClick={stop}>Stop</button>
          ) : (
            <button className="btn primary" disabled={state !== "idle"} onClick={start}>{state === "saving" ? "Analysing…" : "Start"}</button>
          )}
        </div>
        <div className="progress-line" style={{ marginTop: 14 }}><div style={{ width: `${Math.min(100, level * 300)}%`, height: "100%", background: "var(--violet)" }} /></div>
        <div className="faint small" style={{ marginTop: 6 }}>Microphone level</div>
        {err && <div style={{ marginTop: 12 }}><ErrorNote error={err} /></div>}
        <div className="callout small" style={{ marginTop: 14 }}>
          The result is output latency plus input latency plus the sound's travel time. It's an upper bound on how late you hear the game, not the exact figure. It's most useful for comparing outputs (wired vs Bluetooth, shared vs exclusive mode) with the same microphone.
        </div>
      </div>
      <div className="card">{result ? <TapResultView r={result} /> : <div className="muted small">Results appear here after a run.</div>}</div>
    </div>
  );
}

// ---------------- History ----------------

function History() {
  const nav = useNav();
  const { data, error, reload } = useLoad(() => api.listCalibrationRuns(), [nav.version]);
  const [sel, setSel] = useState<number[]>([]);
  const [cmp, setCmp] = useState<Awaited<ReturnType<typeof api.compareRuns>> | null>(null);
  const [open, setOpen] = useState<CalibrationRun | null>(null);
  if (error) return <ErrorNote error={error} />;
  if (!data) return <Loading />;
  const toggle = (id: number) => { setCmp(null); setSel((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s.slice(-1), id])); };
  return (
    <div className="stack">
      {data.runs.length === 0 ? (
        <div className="card"><Empty title="No calibration runs yet">Run a tap or loopback test and it'll be kept here with its device profile.</Empty></div>
      ) : (
        <div className="card tight">
          <div className="row" style={{ padding: "4px 8px 10px" }}>
            <span className="muted small">Select two runs of the same kind to compare them.</span>
            <span className="spacer" />
            <button className="btn" disabled={sel.length !== 2} onClick={async () => { try { setCmp(await api.compareRuns(sel[0], sel[1])); } catch (e) { nav.toast(String(e), "err"); } }}>Compare selected</button>
          </div>
          <table className="table">
            <thead><tr><th /><th>When</th><th>Test</th><th>Device</th><th className="r">Median</th><th>95% interval</th><th className="r">Spread</th><th>Reliable</th><th>Note</th><th /></tr></thead>
            <tbody>
              {data.runs.map((r) => (
                <tr key={r.id}>
                  <td><input type="checkbox" aria-label={`Select run from ${fmtDateTime(r.created_at)} (${KIND_LABEL[r.kind]})`} checked={sel.includes(r.id)} onChange={() => toggle(r.id)} /></td>
                  <td>
                    <button type="button" className="btn ghost small" onClick={() => setOpen(r)}>
                      {fmtDateTime(r.created_at)}
                    </button>
                  </td>
                  <td>{KIND_LABEL[r.kind]}</td>
                  <td className="small muted">{r.device_name ?? "—"}</td>
                  <td className="r mono">{fmtMs(r.result.summary.median)}</td>
                  <td className="small mono faint">{fmtCi(r.result.median_ci)}</td>
                  <td className="r mono">{fmtNum(r.result.summary.mad)}</td>
                  <td>{r.result.sufficient ? "yes" : "no"}</td>
                  <td className="small muted">{r.note}</td>
                  <td><button type="button" className="btn ghost small" onClick={async () => { if (confirm("Delete this run?")) { try { await api.deleteCalibrationRun(r.id); setSel([]); reload(); } catch (err) { nav.toast(String(err), "err"); } } }}>Delete</button></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {cmp && (
        <div className="card">
          <div className="section-head"><h3>{cmp.label_b} vs {cmp.label_a}</h3><span className="grow" /><span className={`chip ${cmp.conclusive ? "on" : ""}`}>{cmp.conclusive ? "Real difference" : "Inconclusive"}</span></div>
          {cmp.difference && <><CiTrack ci={cmp.difference} span={Math.max(10, Math.abs(cmp.difference.lo) * 1.3, Math.abs(cmp.difference.hi) * 1.3)} badWhen="never" /><div className="faint small">Difference in medians: {fmtCi(cmp.difference)}</div></>}
          <p className="small">{cmp.explanation}</p>
        </div>
      )}
      {data.repeatability.length > 0 && (
        <div className="card">
          <div className="section-head"><h3>Repeatability</h3><span className="grow" /><span className="faint small">same test, same device</span></div>
          <table className="table">
            <thead><tr><th>Device</th><th>Test</th><th className="r">Runs</th><th className="r">Median of runs</th><th className="r">Run-to-run SD</th></tr></thead>
            <tbody>
              {data.repeatability.map((x, i) => (
                <tr key={i}>
                  <td className="small">{data.runs.find((r) => r.device_profile_id === x.device_profile_id)?.device_name ?? "No profile"}</td>
                  <td>{KIND_LABEL[x.kind as TestKind] ?? x.kind}</td>
                  <td className="r mono">{x.runs}</td>
                  <td className="r mono">{fmtMs(x.median_of_runs)}</td>
                  <td className="r mono">{x.sd_between_runs != null ? `${fmtNum(x.sd_between_runs)} ms` : "needs 2+ runs"}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <div className="faint small" style={{ marginTop: 8 }}>A difference between two setups smaller than the run-to-run SD is probably noise.</div>
        </div>
      )}
      {open && (
        <div className="card">
          <div className="row"><span className="faint small">{fmtDateTime(open.created_at)} · {open.device_name ?? "no device profile"}</span><span className="spacer" /><button className="btn ghost small" onClick={() => setOpen(null)}>Close</button></div>
          <TapResultView r={open.result} />
        </div>
      )}
    </div>
  );
}
