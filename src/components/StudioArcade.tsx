import { useCallback, useEffect, useRef, useState } from "react";

interface DropNote {
  id: number;
  lane: number;
  timeMs: number;
  hit: boolean;
  missed: boolean;
}

const KEYS = ["d", "f", "j", "k"] as const;
const LABELS = ["D", "F", "J", "K"] as const;
const LANE_COLORS = ["#b8a1dd", "#8bc7d6", "#dea6bd", "#8fd1a6"] as const;

const PATTERN = [
  0, 1, 2, 3, 2, 1, 0, 2,
  1, 3, 0, 2, 3, 2, 1, 0,
  0, 3, 1, 2, 0, 1, 3, 2,
  2, 1, 3, 0, 1, 2, 3, 0,
];

function playSynthTick(ctx: AudioContext, step: number, accent: boolean) {
  const now = ctx.currentTime;
  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  const freqs = [261.63, 329.63, 392.0, 493.88, 523.25, 392.0, 329.63, 293.66];
  osc.type = accent ? "triangle" : "sine";
  osc.frequency.setValueAtTime(freqs[step % freqs.length], now);
  gain.gain.setValueAtTime(accent ? 0.09 : 0.055, now);
  gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.16);
  osc.connect(gain).connect(ctx.destination);
  osc.start(now);
  osc.stop(now + 0.17);
}

function playHitBlip(ctx: AudioContext, lane: number, marv: boolean) {
  const now = ctx.currentTime;
  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  const base = [523.25, 587.33, 659.25, 783.99][lane] ?? 587.33;
  osc.type = "sine";
  osc.frequency.setValueAtTime(marv ? base * 1.5 : base, now);
  gain.gain.setValueAtTime(0.06, now);
  gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.09);
  osc.connect(gain).connect(ctx.destination);
  osc.start(now);
  osc.stop(now + 0.1);
}

export function StudioArcade({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [running, setRunning] = useState(false);
  const [bpm, setBpm] = useState(128);
  const [combo, setCombo] = useState(0);
  const [bestCombo, setBestCombo] = useState(0);
  const [lastJudge, setLastJudge] = useState<{ label: string; err: number | null; color: string } | null>(null);
  const [errors, setErrors] = useState<number[]>([]);
  const [counts, setCounts] = useState([0, 0, 0, 0]);
  const [pressed, setPressed] = useState([false, false, false, false]);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  const stateRef = useRef<{
    ctx: AudioContext | null;
    startMs: number;
    nextNoteTime: number;
    step: number;
    noteId: number;
    notes: DropNote[];
    raf: number;
    lastTickStep: number;
  }>({
    ctx: null,
    startMs: 0,
    nextNoteTime: 0,
    step: 0,
    noteId: 1,
    notes: [],
    raf: 0,
    lastTickStep: -1,
  });

  const stopSession = useCallback(() => {
    const s = stateRef.current;
    cancelAnimationFrame(s.raf);
    s.ctx?.close().catch(() => {});
    s.ctx = null;
    setRunning(false);
  }, []);

  const startSession = useCallback(() => {
    stopSession();
    const ctx = new AudioContext({ latencyHint: "interactive" });
    ctx.resume().catch(() => {});
    const now = performance.now();
    const beatMs = 60000 / bpm / 2;
    const notes: DropNote[] = [];
    for (let i = 0; i < 16; i++) {
      notes.push({
        id: i + 1,
        lane: PATTERN[i % PATTERN.length],
        timeMs: now + 900 + i * beatMs,
        hit: false,
        missed: false,
      });
    }
    stateRef.current = {
      ctx,
      startMs: now,
      nextNoteTime: now + 900 + 16 * beatMs,
      step: 16,
      noteId: 17,
      notes,
      raf: 0,
      lastTickStep: -1,
    };
    setCombo(0);
    setLastJudge(null);
    setErrors([]);
    setCounts([0, 0, 0, 0]);
    setRunning(true);
  }, [bpm, stopSession]);

  useEffect(() => {
    if (!open) {
      stopSession();
      return;
    }
    document.body.dataset.calibrating = "1";
    return () => {
      stopSession();
      delete document.body.dataset.calibrating;
    };
  }, [open, stopSession]);

  useEffect(() => {
    if (!open || !running) return;
    const beatMs = 60000 / bpm / 2;
    const scrollMs = 760;
    const hitY = 292;
    const canvas = canvasRef.current;
    const g = canvas?.getContext("2d");

    const loop = (now: number) => {
      const s = stateRef.current;
      while (s.nextNoteTime < now + scrollMs + 600) {
        s.notes.push({
          id: s.noteId++,
          lane: PATTERN[s.step % PATTERN.length],
          timeMs: s.nextNoteTime,
          hit: false,
          missed: false,
        });
        s.step++;
        s.nextNoteTime += beatMs;
      }

      const elapsedBeat = Math.floor((now - (s.startMs + 900)) / beatMs);
      if (elapsedBeat >= 0 && elapsedBeat > s.lastTickStep) {
        s.lastTickStep = elapsedBeat;
        if (s.ctx) playSynthTick(s.ctx, elapsedBeat, elapsedBeat % 4 === 0);
      }

      let missedNow = 0;
      for (const n of s.notes) {
        if (!n.hit && !n.missed && now - n.timeMs > 130) {
          n.missed = true;
          missedNow++;
        }
      }
      if (missedNow > 0) {
        setCombo(0);
        setCounts((c) => [c[0], c[1], c[2], c[3] + missedNow]);
        setLastJudge({ label: "MISS", err: null, color: "#e68692" });
      }
      s.notes = s.notes.filter((n) => !n.hit && now - n.timeMs < 240);

      if (canvas && g) {
        const W = canvas.width;
        const H = canvas.height;
        const laneW = W / 4;
        g.clearRect(0, 0, W, H);
        g.fillStyle = "#141219";
        g.fillRect(0, 0, W, H);

        for (let l = 0; l < 4; l++) {
          g.fillStyle = l % 2 === 0 ? "rgba(255,255,255,0.018)" : "rgba(255,255,255,0.008)";
          g.fillRect(l * laneW, 0, laneW, H);
          g.strokeStyle = "rgba(238,234,243,0.06)";
          g.beginPath();
          g.moveTo(l * laneW, 0);
          g.lineTo(l * laneW, H);
          g.stroke();
        }

        // Receptor line
        g.fillStyle = "rgba(238,234,243,0.12)";
        g.fillRect(0, hitY - 2, W, 4);

        for (let l = 0; l < 4; l++) {
          g.strokeStyle = LANE_COLORS[l];
          g.globalAlpha = 0.55;
          g.lineWidth = 1.5;
          g.strokeRect(l * laneW + 10, hitY - 10, laneW - 20, 20);
          g.globalAlpha = 1;
        }

        // Falling notes
        for (const n of s.notes) {
          if (n.hit) continue;
          const dt = n.timeMs - now;
          if (dt > scrollMs || dt < -140) continue;
          const y = hitY - (dt / scrollMs) * (hitY - 12);
          const x = n.lane * laneW + 11;
          const w = laneW - 22;
          g.fillStyle = n.missed ? "rgba(230,134,146,0.45)" : LANE_COLORS[n.lane];
          g.beginPath();
          g.roundRect(x, y - 7, w, 14, 4);
          g.fill();
        }
      }

      s.raf = requestAnimationFrame(loop);
    };

    stateRef.current.raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(stateRef.current.raf);
  }, [open, running, bpm]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
        return;
      }
      if (!running || e.repeat) return;
      const lane = KEYS.indexOf(e.key.toLowerCase() as (typeof KEYS)[number]);
      if (lane < 0) return;
      e.preventDefault();
      setPressed((p) => p.map((v, i) => (i === lane ? true : v)));

      const s = stateRef.current;
      const now = e.timeStamp || performance.now();
      let best: DropNote | null = null;
      let bestAbs = 140;
      for (const n of s.notes) {
        if (n.lane !== lane || n.hit || n.missed) continue;
        const diff = Math.abs(now - n.timeMs);
        if (diff < bestAbs) {
          bestAbs = diff;
          best = n;
        }
      }
      if (!best) return;
      const err = now - best.timeMs;
      best.hit = true;
      setErrors((prev) => [...prev.slice(-49), err]);
      if (s.ctx) playHitBlip(s.ctx, lane, bestAbs <= 22);

      if (bestAbs <= 22) {
        setLastJudge({ label: "MARV", err, color: "#f1ecfb" });
        setCounts((c) => [c[0] + 1, c[1], c[2], c[3]]);
      } else if (bestAbs <= 48) {
        setLastJudge({ label: "PERF", err, color: "#eccb83" });
        setCounts((c) => [c[0], c[1] + 1, c[2], c[3]]);
      } else {
        setLastJudge({ label: "GREAT", err, color: "#8fd1a6" });
        setCounts((c) => [c[0], c[1], c[2] + 1, c[3]]);
      }
      setCombo((c) => {
        const next = c + 1;
        setBestCombo((b) => Math.max(b, next));
        return next;
      });
    };
    const onUp = (e: KeyboardEvent) => {
      const lane = KEYS.indexOf(e.key.toLowerCase() as (typeof KEYS)[number]);
      if (lane < 0) return;
      setPressed((p) => p.map((v, i) => (i === lane ? false : v)));
    };
    window.addEventListener("keydown", onDown);
    window.addEventListener("keyup", onUp);
    return () => {
      window.removeEventListener("keydown", onDown);
      window.removeEventListener("keyup", onUp);
    };
  }, [open, running, onClose]);

  if (!open) return null;

  const meanErr = errors.length ? errors.reduce((a, b) => a + b, 0) / errors.length : null;
  const total = counts[0] + counts[1] + counts[2] + counts[3];
  const acc = total > 0 ? ((counts[0] * 100 + counts[1] * 98.25 + counts[2] * 65) / total) : 100;

  return (
    <div
      className="palette-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="4K Warmup Bench"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="arcade-modal">
        <div className="row" style={{ justifyContent: "space-between", marginBottom: 12 }}>
          <div>
            <div style={{ fontWeight: 600, fontSize: 15 }}>4K Studio Bench</div>
            <div className="faint xs">Keys D · F · J · K · Esc to close</div>
          </div>
          <div className="row" style={{ gap: 8 }}>
            <div className="seg">
              {[104, 128, 152].map((b) => (
                <button key={b} type="button" className={bpm === b ? "on" : ""} disabled={running} onClick={() => setBpm(b)}>
                  {b} BPM
                </button>
              ))}
            </div>
            <button type="button" className="btn small primary" onClick={running ? stopSession : startSession}>
              {running ? "Stop" : "Start"}
            </button>
            <button type="button" className="btn ghost small" onClick={onClose}>Close</button>
          </div>
        </div>

        <div className="arcade-body">
          <div className="arcade-stage">
            <canvas ref={canvasRef} width={280} height={336} />
            <div className="arcade-keys">
              {LABELS.map((k, i) => (
                <div key={k} className={`arcade-key ${pressed[i] ? "down" : ""}`} style={{ borderColor: pressed[i] ? LANE_COLORS[i] : undefined }}>
                  {k}
                </div>
              ))}
            </div>
          </div>
          <div className="arcade-stats">
            <div className="arcade-judge" style={{ color: lastJudge?.color ?? "var(--text-3)" }}>
              {lastJudge ? lastJudge.label : running ? "READY" : "IDLE"}
              <span className="mono xs faint" style={{ display: "block", marginTop: 2 }}>
                {lastJudge?.err != null ? `${lastJudge.err >= 0 ? "+" : ""}${lastJudge.err.toFixed(1)} ms` : "—"}
              </span>
            </div>
            <dl className="arcade-dl">
              <div><dt>Combo</dt><dd className="mono">{combo} <span className="faint xs">(best {bestCombo})</span></dd></div>
              <div><dt>Accuracy</dt><dd className="mono">{acc.toFixed(2)}%</dd></div>
              <div><dt>Mean error</dt><dd className="mono">{meanErr != null ? `${meanErr >= 0 ? "+" : ""}${meanErr.toFixed(1)} ms` : "—"}</dd></div>
              <div><dt>M / P / G / X</dt><dd className="mono">{counts.join(" / ")}</dd></div>
            </dl>
          </div>
        </div>
      </div>
    </div>
  );
}
