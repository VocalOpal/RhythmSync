import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { detectChirpOnsets, makeChirpTemplate, type CapturedChunk } from "../src/lib/dsp.ts";

function makeChunks(samples: Float32Array, chunkSize = 2048, baseFrame = 0): CapturedChunk[] {
  const chunks: CapturedChunk[] = [];
  for (let i = 0; i < samples.length; i += chunkSize) {
    chunks.push({ frame: baseFrame + i, samples: samples.subarray(i, Math.min(samples.length, i + chunkSize)) });
  }
  return chunks;
}

describe("DSP matched-filter loopback detection", () => {
  const sr = 48000;

  it("recovers known integer and fractional echo delays to < 0.05 ms", () => {
    const tpl = makeChirpTemplate(sr, 0.024);
    const intervalMs = 600;
    const trueDelayMs = 47.35; // fractional sample delay
    const trueDelaySamples = (trueDelayMs / 1000) * sr;
    const sched = [0.2, 0.8, 1.4, 2.0];
    const total = Math.ceil(3.0 * sr);
    const sig = new Float32Array(total);

    for (const s of sched) {
      const start = s * sr + trueDelaySamples;
      const i0 = Math.floor(start);
      const f = start - i0;
      for (let i = 0; i < tpl.length; i++) {
        const idx = i0 + i;
        if (idx + 1 < sig.length) {
          sig[idx] += tpl[i] * (1 - f) * 0.6;
          sig[idx + 1] += tpl[i] * f * 0.6;
        }
      }
    }

    const res = detectChirpOnsets(makeChunks(sig), sched, intervalMs, sr, tpl);
    assert.equal(res.onsetsMs.length, sched.length);
    assert.equal(res.gapCount, 0);
    assert.equal(res.droppedSamples, 0);
    for (let i = 0; i < sched.length; i++) {
      const measured = res.onsetsMs[i] - sched[i] * 1000;
      assert.ok(
        Math.abs(measured - trueDelayMs) < 0.05,
        `expected ${trueDelayMs} ms, got ${measured.toFixed(4)} ms`,
      );
    }
  });

  it("handles inverted acoustic polarity and Bluetooth-range latency (320 ms)", () => {
    const tpl = makeChirpTemplate(sr, 0.024);
    const intervalMs = 600;
    const trueDelayMs = 320.0;
    const sched = [0.1, 0.7, 1.3];
    const total = Math.ceil(2.5 * sr);
    const sig = new Float32Array(total);
    for (const s of sched) {
      const i0 = Math.round((s + trueDelayMs / 1000) * sr);
      for (let i = 0; i < tpl.length; i++) {
        sig[i0 + i] -= tpl[i] * 0.5; // inverted phase
      }
    }
    const res = detectChirpOnsets(makeChunks(sig), sched, intervalMs, sr, tpl);
    assert.equal(res.onsetsMs.length, 3);
    for (let i = 0; i < sched.length; i++) {
      const measured = res.onsetsMs[i] - sched[i] * 1000;
      assert.ok(Math.abs(measured - trueDelayMs) < 0.05, `got ${measured}`);
    }
  });

  it("rejects pure room noise and impulsive clicks without false positives", () => {
    const tpl = makeChirpTemplate(sr, 0.024);
    const sig = new Float32Array(Math.ceil(2.0 * sr));
    // Deterministic pseudo-random noise + single-sample clicks
    let state = 1234567;
    for (let i = 0; i < sig.length; i++) {
      state = (state * 1664525 + 1013904223) >>> 0;
      sig[i] = ((state / 0xffffffff) - 0.5) * 0.02;
    }
    sig[Math.round(0.35 * sr)] = 1.0; // impulsive click (not a chirp)
    const res = detectChirpOnsets(makeChunks(sig), [0.2, 0.8], 600, sr, tpl);
    assert.equal(res.onsetsMs.length, 0);
  });

  it("reports capture gaps and sorts out-of-order chunks safely", () => {
    const tpl = makeChirpTemplate(sr, 0.024);
    const sig = new Float32Array(Math.ceil(1.5 * sr));
    const i0 = Math.round(0.25 * sr);
    for (let i = 0; i < tpl.length; i++) sig[i0 + i] = tpl[i];
    const chunks = makeChunks(sig, 2048);
    // Drop one chunk in the tail (creating a gap) and reverse chunk order
    const dropped = chunks.filter((_, idx) => idx !== chunks.length - 2).reverse();
    const res = detectChirpOnsets(dropped, [0.2], 600, sr, tpl);
    assert.equal(res.gapCount, 1);
    assert.equal(res.droppedSamples, 2048);
    assert.equal(res.onsetsMs.length, 1);
    assert.ok(Math.abs((res.onsetsMs[0] - 200) - 50.0) < 0.05);
  });
});
