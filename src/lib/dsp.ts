// Matched-filter acoustic loopback DSP: Linear Frequency-Modulated (LFM) chirp
// stimulus + FFT cross-correlation with parabolic sub-sample peak interpolation.
// Eliminates amplitude-dependent threshold bias and maximizes SNR in room noise.

/** Generate a Hann-windowed LFM chirp (1.0 kHz -> 6.0 kHz, 24 ms) for acoustic loopback. */
export function makeChirpTemplate(sampleRate: number, durationSec = 0.024): Float32Array {
  const len = Math.max(64, Math.round(sampleRate * durationSec));
  const out = new Float32Array(len);
  const f0 = 1000;
  const f1 = 6000;
  const k = (f1 - f0) / durationSec;
  for (let i = 0; i < len; i++) {
    const t = i / sampleRate;
    const win = 0.5 * (1 - Math.cos((2 * Math.PI * i) / (len - 1)));
    out[i] = win * Math.sin(2 * Math.PI * (f0 * t + 0.5 * k * t * t)) * 0.85;
  }
  return out;
}

/** Build a Web Audio AudioBuffer containing the LFM chirp. */
export function chirpBuffer(ctx: AudioContext): AudioBuffer {
  const tpl = makeChirpTemplate(ctx.sampleRate);
  const b = ctx.createBuffer(1, tpl.length, ctx.sampleRate);
  b.getChannelData(0).set(tpl);
  return b;
}

/** In-place iterative radix-2 Cooley-Tukey FFT (inverse = true for IFFT) using exact trig twiddles. */
function fft(re: Float64Array, im: Float64Array, inverse: boolean): void {
  const n = re.length;
  for (let i = 1, j = 0; i < n; i++) {
    let bit = n >> 1;
    for (; j & bit; bit >>= 1) j ^= bit;
    j ^= bit;
    if (i < j) {
      let tmp = re[i]; re[i] = re[j]; re[j] = tmp;
      tmp = im[i]; im[i] = im[j]; im[j] = tmp;
    }
  }
  const sign = inverse ? 2 : -2;
  for (let len = 2; len <= n; len <<= 1) {
    const half = len >> 1;
    const step = (sign * Math.PI) / len;
    const wReArr = new Float64Array(half);
    const wImArr = new Float64Array(half);
    for (let j = 0; j < half; j++) {
      const ang = step * j;
      wReArr[j] = Math.cos(ang);
      wImArr[j] = Math.sin(ang);
    }
    for (let i = 0; i < n; i += len) {
      for (let j = 0; j < half; j++) {
        const uRe = re[i + j];
        const uIm = im[i + j];
        const wRe = wReArr[j];
        const wIm = wImArr[j];
        const vRe = re[i + j + half] * wRe - im[i + j + half] * wIm;
        const vIm = re[i + j + half] * wIm + im[i + j + half] * wRe;
        re[i + j] = uRe + vRe;
        im[i + j] = uIm + vIm;
        re[i + j + half] = uRe - vRe;
        im[i + j + half] = uIm - vIm;
      }
    }
  }
  if (inverse) {
    for (let i = 0; i < n; i++) {
      re[i] /= n;
      im[i] /= n;
    }
  }
}

function nextPow2(n: number): number {
  let p = 1;
  while (p < n) p <<= 1;
  return p;
}

export interface CapturedChunk {
  frame: number;
  samples: Float32Array;
}

export interface ChirpDetectionResult {
  onsetsMs: number[];
  medianSnr: number | null;
  gapCount: number;
  droppedSamples: number;
}

/**
 * Locate the arrival time (ms on the AudioContext clock) of each scheduled chirp
 * via FFT matched-filter cross-correlation and 3-point parabolic sub-sample interpolation.
 */
export function detectChirpOnsets(
  chunks: CapturedChunk[],
  scheduledSec: number[],
  intervalMs: number,
  sampleRate: number,
  template: Float32Array,
): ChirpDetectionResult {
  if (chunks.length === 0 || scheduledSec.length === 0) {
    return { onsetsMs: [], medianSnr: null, gapCount: 0, droppedSamples: 0 };
  }
  const ordered = [...chunks].sort((a, b) => a.frame - b.frame);
  const baseFrame = ordered[0].frame;
  let maxEndFrame = baseFrame;
  let gapCount = 0;
  let droppedSamples = 0;
  let prevEnd = baseFrame;
  for (let idx = 0; idx < ordered.length; idx++) {
    const c = ordered[idx];
    if (idx > 0 && c.frame > prevEnd) {
      gapCount += 1;
      droppedSamples += c.frame - prevEnd;
    }
    const endFrame = c.frame + c.samples.length;
    if (endFrame > maxEndFrame) maxEndFrame = endFrame;
    if (endFrame > prevEnd) prevEnd = endFrame;
  }
  const totalLen = Math.max(0, maxEndFrame - baseFrame);
  if (totalLen < template.length) return { onsetsMs: [], medianSnr: null, gapCount, droppedSamples };

  const buf = new Float32Array(totalLen);
  for (const c of ordered) {
    const off = c.frame - baseFrame;
    if (off >= 0 && off + c.samples.length <= totalLen) {
      buf.set(c.samples, off);
    }
  }

  // Widen echo window to 85% of interval to accommodate Bluetooth + buffer latency.
  const winSamples = Math.min(totalLen, Math.round((intervalMs * 0.85 * sampleRate) / 1000));
  const fftLen = nextPow2(winSamples + template.length);

  // Precompute FFT of chirp template.
  const tRe = new Float64Array(fftLen);
  const tIm = new Float64Array(fftLen);
  let tplEnergy = 0;
  for (let i = 0; i < template.length; i++) {
    tRe[i] = template[i];
    tplEnergy += template[i] * template[i];
  }
  fft(tRe, tIm, false);

  const sRe = new Float64Array(fftLen);
  const sIm = new Float64Array(fftLen);
  const onsetsMs: number[] = [];
  const snrs: number[] = [];

  for (const sched of scheduledSec) {
    const startFrame = Math.round(sched * sampleRate);
    const startIdx = startFrame - baseFrame;
    if (startIdx < 0 || startIdx + template.length >= totalLen) continue;
    const len = Math.min(winSamples, totalLen - startIdx);

    sRe.fill(0);
    sIm.fill(0);
    for (let i = 0; i < len; i++) sRe[i] = buf[startIdx + i];
    fft(sRe, sIm, false);

    // Cross-correlation in frequency domain: X * conj(T)
    for (let i = 0; i < fftLen; i++) {
      const a = sRe[i], b = sIm[i];
      const c = tRe[i], d = -tIm[i];
      sRe[i] = a * c - b * d;
      sIm[i] = a * d + b * c;
    }
    fft(sRe, sIm, true);

    const searchLen = Math.max(1, len - template.length);
    // Find peak magnitude (supports acoustic polarity inversion on speaker/mic pairs)
    // and evaluate noise floor outside ±template.length around the peak so the peak
    // does not inflate its own noise floor.
    let bestIdx = 0;
    let bestVal = -1;
    for (let i = 0; i < searchLen; i++) {
      const v = Math.abs(sRe[i]);
      if (v > bestVal) {
        bestVal = v;
        bestIdx = i;
      }
    }
    if (bestVal <= 1e-12) continue;

    const guard = template.length;
    const noiseVals: number[] = [];
    for (let i = 0; i < searchLen; i++) {
      if (Math.abs(i - bestIdx) > guard) {
        noiseVals.push(Math.abs(sRe[i]));
      }
    }
    let noiseScale = 0;
    if (noiseVals.length >= 16) {
      noiseVals.sort((a, b) => a - b);
      // Median absolute value scaled for Gaussian equivalence (1.4826 * median(|x|))
      noiseScale = noiseVals[Math.floor(noiseVals.length / 2)] * 1.4826;
    } else {
      let sumAbs = 0;
      for (let i = 0; i < searchLen; i++) sumAbs += Math.abs(sRe[i]);
      noiseScale = sumAbs / searchLen;
    }
    const snr = noiseScale > 1e-12 ? bestVal / noiseScale : Infinity;
    if (snr < 6.0) continue;

    // Normalize by local window energy to confirm genuine waveform match (not an impulsive click).
    let winEnergy = 0;
    for (let i = 0; i < template.length; i++) {
      const v = buf[startIdx + bestIdx + i];
      winEnergy += v * v;
    }
    const normCorr = winEnergy > 1e-12 ? bestVal / Math.sqrt(winEnergy * tplEnergy) : 0;
    if (normCorr < 0.22) continue;

    // 3-point parabolic sub-sample interpolation using consistent polarity around peak.
    let frac = 0;
    if (bestIdx > 0 && bestIdx + 1 < searchLen) {
      const pol = sRe[bestIdx] >= 0 ? 1 : -1;
      const y0 = sRe[bestIdx - 1] * pol;
      const y1 = sRe[bestIdx] * pol;
      const y2 = sRe[bestIdx + 1] * pol;
      const denom = y0 - 2 * y1 + y2;
      if (denom < -1e-12) {
        frac = Math.max(-0.5, Math.min(0.5, (0.5 * (y0 - y2)) / denom));
      }
    }

    const arrivalFrame = startFrame + bestIdx + frac;
    onsetsMs.push((arrivalFrame / sampleRate) * 1000);
    snrs.push(Number.isFinite(snr) ? snr : 100);
  }

  snrs.sort((a, b) => a - b);
  const medianSnr = snrs.length ? snrs[Math.floor(snrs.length / 2)] : null;
  return { onsetsMs, medianSnr, gapCount, droppedSamples };
}
