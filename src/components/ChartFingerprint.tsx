// Chart Fingerprint (Map DNA): pattern diagrams instead of generic progress bars.
import type { MapDna, SkillsetShare } from "../lib/api";

interface DiagramSpec {
  color: string;
  notes: { lane: number; row: number; hold?: number }[];
  ruleKeys: string[];
}

const SPECS: Record<string, DiagramSpec> = {
  streams: {
    color: "var(--violet)",
    notes: [
      { lane: 0, row: 4 },
      { lane: 1, row: 3 },
      { lane: 2, row: 2 },
      { lane: 3, row: 1 },
      { lane: 1, row: 2 },
      { lane: 2, row: 3.8 },
    ],
    ruleKeys: ["jumpstream", "handstream", "stream", "roll"],
  },
  tech: {
    color: "var(--cyan)",
    notes: [
      { lane: 0, row: 1 },
      { lane: 2, row: 1.7 },
      { lane: 1, row: 2.5 },
      { lane: 3, row: 2.5 },
      { lane: 0, row: 3.4 },
      { lane: 2, row: 4.2 },
    ],
    ruleKeys: ["anchor", "running_man", "flam", "gallop", "shield", "split_trill", "one_hand_trill"],
  },
  chords: {
    color: "var(--amber)",
    notes: [
      { lane: 0, row: 1.2 },
      { lane: 2, row: 1.2 },
      { lane: 1, row: 2.5 },
      { lane: 3, row: 2.5 },
      { lane: 0, row: 3.8 },
      { lane: 1, row: 3.8 },
      { lane: 3, row: 3.8 },
    ],
    ruleKeys: ["chord", "jump", "hand", "quad"],
  },
  jacks: {
    color: "var(--pink)",
    notes: [
      { lane: 1, row: 0.9 },
      { lane: 1, row: 1.75 },
      { lane: 1, row: 2.6 },
      { lane: 1, row: 3.45 },
      { lane: 2, row: 4.2 },
    ],
    ruleKeys: ["jack", "minijack", "longjack", "chordjack"],
  },
  ln: {
    color: "var(--green)",
    notes: [
      { lane: 0, row: 1.0, hold: 2.3 },
      { lane: 2, row: 2.1, hold: 1.9 },
      { lane: 3, row: 1.3 },
    ],
    ruleKeys: ["ln", "long_note"],
  },
};

const ORDER = ["streams", "tech", "chords", "jacks", "ln"];

function PatternGlyph({ spec, active }: { spec: DiagramSpec; active: boolean }) {
  const w = 68;
  const h = 76;
  const padX = 6;
  const laneW = (w - padX * 2) / 4;
  const rowY = (r: number) => 8 + r * 12.5;

  return (
    <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden>
      {[0, 1, 2, 3].map((lane) => (
        <rect
          key={lane}
          x={padX + lane * laneW + 1}
          y={4}
          width={laneW - 2}
          height={h - 8}
          rx={2}
          fill={lane % 2 === 0 ? "rgba(255,255,255,0.025)" : "rgba(255,255,255,0.012)"}
        />
      ))}
      <line x1={padX} x2={w - padX} y1={h - 10} y2={h - 10} stroke="rgba(238,234,243,0.16)" strokeWidth="1" />
      {spec.notes.map((n, idx) => {
        const x = padX + n.lane * laneW + 2.5;
        const nw = laneW - 5;
        const y = rowY(n.row);
        if (n.hold) {
          const hh = n.hold * 12.5;
          return (
            <g key={idx}>
              <rect x={x + 1.5} y={y} width={nw - 3} height={hh} rx={2.5} fill={spec.color} opacity={active ? 0.45 : 0.3} />
              <rect x={x} y={y + hh - 5} width={nw} height={5} rx={2} fill={spec.color} opacity={active ? 1 : 0.9} />
            </g>
          );
        }
        return <rect key={idx} x={x} y={y} width={nw} height={5.5} rx={2} fill={spec.color} opacity={active ? 1 : 0.86} />;
      })}
    </svg>
  );
}

export function ChartFingerprint({
  dna,
  patternRules,
  activeTagBit,
  keyCount,
  bpm,
  onSelectPattern,
}: {
  dna: MapDna;
  patternRules: { bit: number; key: string; label: string }[];
  activeTagBit: number | null;
  keyCount: number | null;
  bpm: number | null;
  onSelectPattern?: (tagBit: number, label: string) => void;
}) {
  const byKey = new Map<string, SkillsetShare>();
  for (const b of dna.skillset_bars) byKey.set(b.key, b);

  const items: SkillsetShare[] = ORDER.map((k) => byKey.get(k)).filter((x): x is SkillsetShare => x != null);
  for (const b of dna.skillset_bars) {
    if (!ORDER.includes(b.key)) items.push(b);
  }

  const findRuleBit = (skillKey: string): number | null => {
    const candidates = SPECS[skillKey]?.ruleKeys ?? [skillKey];
    for (const c of candidates) {
      const exact = patternRules.find((r) => r.key.toLowerCase() === c || r.key.toLowerCase().includes(c));
      if (exact) return exact.bit;
    }
    return null;
  };

  return (
    <div>
      <div className="section-head">
        <h3>Chart fingerprint</h3>
        <span className="grow" />
        {keyCount ? <span className="kind-tag mono">{keyCount}K</span> : null}
        {bpm ? <span className="faint xs mono">{Math.round(bpm)} BPM</span> : null}
      </div>
      <div className="fp-grid">
        {items.slice(0, 5).map((item) => {
          const spec = SPECS[item.key] ?? SPECS.streams;
          const bit = findRuleBit(item.key);
          const isActive = bit != null && activeTagBit === bit;
          const clickable = bit != null && Boolean(onSelectPattern);
          const content = (
            <>
              <PatternGlyph spec={spec} active={isActive} />
              <span className="fp-label">{item.label}</span>
              <span className="fp-val" style={{ color: spec.color }}>{item.pct.toFixed(0)}%</span>
            </>
          );
          if (!clickable) {
            return (
              <div
                key={item.key}
                className="fp-tile static"
                title={`${item.label}: ${item.pct.toFixed(0)}% Map DNA index (${item.count} notes${item.detail ? ` · ${item.detail}` : ""}).`}
              >
                {content}
              </div>
            );
          }
          return (
            <button
              key={item.key}
              type="button"
              className={`fp-tile ${isActive ? "active" : ""}`}
              title={`${item.label}: ${item.pct.toFixed(0)}% Map DNA index (${item.count} notes${item.detail ? ` · ${item.detail}` : ""}). Click to inspect in Replay Studio.`}
              onClick={() => onSelectPattern!(bit!, item.label)}
            >
              {content}
            </button>
          );
        })}
      </div>
      <div className="faint xs" style={{ marginTop: 8, lineHeight: 1.45 }}>
        Map DNA prevalence indices (non-exclusive shares of chart patterns; peak{" "}
        <span className="mono">{dna.peak_nps.toFixed(1)} nps</span> · median{" "}
        <span className="mono">{dna.median_nps.toFixed(1)} nps</span>). Click a pattern to filter Replay Studio.
      </div>
    </div>
  );
}
