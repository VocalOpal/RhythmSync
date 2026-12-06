import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  fmtCi,
  fmtMs,
  fmtTime,
  parseLocalDateEnd,
  parseLocalDateStart,
  suggestNextRate,
} from "../src/lib/format.ts";
import { guidesForDrill, VIDEO_GUIDES } from "../src/lib/guides.ts";

describe("format helpers and learner logic", () => {
  it("normalizes -0.0 ms and handles NaN/null cleanly", () => {
    assert.equal(fmtMs(-0.04), "0.0 ms");
    assert.equal(fmtMs(-0.0), "0.0 ms");
    assert.equal(fmtMs(4.26), "+4.3 ms");
    assert.equal(fmtMs(-4.26), "-4.3 ms");
    assert.equal(fmtMs(NaN), "—");
    assert.equal(fmtMs(null), "—");
    assert.equal(fmtCi({ lo: -5.1, hi: 2.3 }), "95% CI -5.1 to +2.3 ms");
    assert.equal(fmtTime(90_000, 1.5), "1:00");
  });

  it("parses YYYY-MM-DD dates in local time without UTC day-boundary drift", () => {
    const start = parseLocalDateStart("2026-07-15");
    const end = parseLocalDateEnd("2026-07-15");
    assert.ok(start != null && end != null);
    const dStart = new Date(start);
    const dEnd = new Date(end);
    assert.equal(dStart.getFullYear(), 2026);
    assert.equal(dStart.getMonth(), 6);
    assert.equal(dStart.getDate(), 15);
    assert.equal(dStart.getHours(), 0);
    assert.equal(dStart.getMinutes(), 0);
    assert.equal(dEnd.getDate(), 15);
    assert.equal(dEnd.getHours(), 23);
    assert.equal(dEnd.getMinutes(), 59);
    assert.equal(parseLocalDateStart("not-a-date"), null);
  });

  it("computes adaptive Challenge-Point rate guidance from rep streaks", () => {
    // 2 consecutive clean reps -> +0.05x
    const up = suggestNextRate(0.85, [{ clean: true }, { clean: true }, { clean: false }]);
    assert.equal(up.nextRate, 0.9);
    assert.equal(up.delta, 0.05);

    // 2 consecutive rough reps -> -0.05x
    const down = suggestNextRate(0.85, [{ clean: false }, { clean: false }, { clean: true }]);
    assert.equal(down.nextRate, 0.8);
    assert.equal(down.delta, -0.05);

    // Only 1 clean rep -> hold
    const hold = suggestNextRate(0.85, [{ clean: true }, { clean: false }]);
    assert.equal(hold.nextRate, 0.85);
    assert.equal(hold.delta, 0);
    assert.equal(suggestNextRate(0.85, [{ clean: false }, { clean: true }, { clean: false }]).delta, 0);

    // Clamps at bounds [0.5, 2.0]
    assert.equal(suggestNextRate(2.0, [{ clean: true }, { clean: true }]).nextRate, 2.0);
    assert.equal(suggestNextRate(0.5, [{ clean: false }, { clean: false }]).nextRate, 0.5);
  });

  it("maps drills to verified YouTube hand-training guides", () => {
    assert.ok(VIDEO_GUIDES.length >= 10);
    for (const g of VIDEO_GUIDES) {
      assert.match(g.url, /^https:\/\/www\.youtube\.com\/watch\?v=[A-Za-z0-9_-]{11}$/);
    }
    assert.ok(guidesForDrill("ln:release_bias_abs").some((g) => g.category === "ln"));
    assert.ok(guidesForDrill("pattern:jack:spread").some((g) => g.category === "jacks"));
    assert.ok(guidesForDrill("lane:3:spread").some((g) => g.category === "hands"));
    // Never auto-surface clinical pain videos on ordinary timing/stamina drills
    assert.ok(guidesForDrill("stamina:spread").every((g) => g.category !== "pain"));
    assert.ok(guidesForDrill("drift_abs").every((g) => g.category !== "pain"));
  });
});
