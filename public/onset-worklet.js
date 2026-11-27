// Sample-accurate microphone capture for matched-filter acoustic loopback.
// Runs on the audio rendering thread and streams raw mono chunks tagged with
// exact AudioContext frame numbers (kept in RAM only for cross-correlation,
// never written to disk) alongside ~15 Hz level updates for the mic meter.
class OnsetDetector extends AudioWorkletProcessor {
  constructor() {
    super();
    this.chunkSize = 2048;
    this.buf = new Float32Array(this.chunkSize);
    this.pos = 0;
    this.chunkStartFrame = 0;
    this.peak = 0;
    this.blocks = 0;
  }

  process(inputs) {
    const ch = inputs[0] && inputs[0][0];
    if (!ch) return true;
    for (let i = 0; i < ch.length; i++) {
      const v = ch[i];
      const a = Math.abs(v);
      if (a > this.peak) this.peak = a;
      if (this.pos === 0) this.chunkStartFrame = currentFrame + i;
      this.buf[this.pos++] = v;
      if (this.pos >= this.chunkSize) {
        const out = this.buf;
        this.port.postMessage({ frame: this.chunkStartFrame, samples: out }, [out.buffer]);
        this.buf = new Float32Array(this.chunkSize);
        this.pos = 0;
      }
    }
    if (++this.blocks >= 24) {
      this.port.postMessage({ level: this.peak });
      this.peak = 0;
      this.blocks = 0;
    }
    return true;
  }
}

registerProcessor("onset-detector", OnsetDetector);
