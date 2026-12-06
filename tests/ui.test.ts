import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer, type ViteDevServer } from "vite";
import type { AnalysedEvent, PlaySummary, SessionAnalysis } from "../src/lib/api.ts";
import {
  buildHandComparison,
  buildMainFinding,
  buildNextSteps,
  buildPlainMetrics,
  computeRangeStats,
  describeDrift,
  diagnoseReplayGrid,
  summarizePopulations,
} from "../src/lib/coach.ts";
import { HAND_SAFETY_NOTE, VIDEO_GUIDES } from "../src/lib/guides.ts";
import { arrangePicks, patternOptions } from "../src/lib/picks.ts";
import { PAGE_HELP, TOUR_STEPS } from "../src/lib/help.ts";
import type { PlannedItem } from "../src/lib/api.ts";
import { DEFAULT_VIEW, PAGE_LABELS, PAGE_SUBVIEWS } from "../src/lib/navigation.ts";
import { formatUpdateError, shouldAutoCheckUpdates, summarizeReleaseNotes } from "../src/lib/updater.ts";

const samplePlay: PlaySummary = {
  id: 1,
  played_at: 1764200000000,
  status: "verified",
  status_detail: "",
  rate: 1,
  mod_names: "",
  tags: "",
  chart_id: 42,
  title: "Ascension to Heaven",
  artist: "xi",
  difficulty_name: "Demigod (Hard)",
  creator: "UnluckyCroco",
  key_count: 4,
  avg_nps: 8.2,
  game_difficulty: 20.5,
  accuracy: 63.54,
  grade: "F",
  counts: [400, 770, 500, 180, 104, 10],
  max_combo: 42,
  spread: 32.6,
  bias: -40.0,
  ended_early: false,
  device_profile_id: null,
  device_name: null,
  game_offset_ms: 41,
  game_offset_source: "cfg",
  background_path: null,
  scroll_speed: 280,
  frame_quant_ms: 8.0,
};

describe("Library and shared tab accessibility", () => {
  let vite: ViteDevServer;
  let library: typeof import("../src/pages/Library.tsx");
  let ui: typeof import("../src/components/ui.tsx");

  before(async () => {
    vite = await createServer({
      configFile: false,
      appType: "custom",
      optimizeDeps: { noDiscovery: true, include: [] },
      server: { middlewareMode: true, ws: false, watch: null },
    });
    [library, ui] = await Promise.all([
      vite.ssrLoadModule("/src/pages/Library.tsx"),
      vite.ssrLoadModule("/src/components/ui.tsx"),
    ]);
  });

  after(async () => { await vite?.close(); });

  it("restores the six saved Library filters without persisting device or date filters", () => {
    const saved = library.parseLibraryFilters(JSON.stringify({
      query: "stream", status: "verified", grade: "A", minAcc: "95", sortKey: "accuracy", sortDir: 1,
      device: "1", from: "2026-01-01", to: "2026-12-31",
    }));
    assert.deepEqual(saved, {
      q: "stream", status: "verified", grade: "A", minAcc: "95", sortKey: "accuracy", sortDir: 1,
      device: "all", from: "", to: "",
    });
  });

  it("falls back safely when saved Library filters are corrupt or obsolete", () => {
    assert.deepEqual(library.parseLibraryFilters("{"), ui.INITIAL_LIBRARY_STATE);
    assert.deepEqual(library.parseLibraryFilters("null"), ui.INITIAL_LIBRARY_STATE);
    assert.deepEqual(library.parseLibraryFilters(JSON.stringify({
      query: "stream", status: "old", grade: false, minAcc: "Infinity", sortKey: "removed", sortDir: 0,
    })), { ...ui.INITIAL_LIBRARY_STATE, q: "stream" });
  });

  it("keeps Library result pages at 100 rows even with over 10,000 plays", () => {
    const plays = Array.from({ length: 10_005 }, (_, i) => i + 1);
    assert.deepEqual(library.getLibraryPage(plays, 0).visible, plays.slice(0, 100));
    assert.deepEqual(library.getLibraryPage(plays, 1).visible, plays.slice(100, 200));
    assert.deepEqual(library.getLibraryPage(plays, 101).visible, [10_001, 10_002, 10_003, 10_004, 10_005]);
  });

  it("puts only the selected shared tab in the sequential tab order", () => {
    const html = renderToStaticMarkup(createElement(ui.SubNav<"first" | "second">, {
      items: [{ id: "first", label: "First" }, { id: "second", label: "Second" }],
      active: "second",
      onSelect: () => {},
      label: "Sections",
    }));
    assert.match(html, /role="tablist" aria-label="Sections"/);
    assert.match(html, /role="tab"[^>]*aria-selected="false"[^>]*tabindex="-1"[^>]*><span>First/);
    assert.match(html, /role="tab"[^>]*aria-selected="true"[^>]*tabindex="0"[^>]*><span>Second/);
  });

  it("renders progressive disclosure and data-derived rhythm motifs only when backed by data", () => {
    const discHtml = renderToStaticMarkup(createElement(ui.DisclosureLayer, {
      title: "Investigate · Evidence",
      meta: "n = 1954",
      children: createElement("p", null, "Raw CI"),
    }));
    assert.match(discHtml, /<details class="investigate-layer">/);
    assert.match(discHtml, /Investigate · Evidence/);

    assert.equal(renderToStaticMarkup(createElement(ui.TimingCadenceStrip, { plays: [] })), "");
    const cadenceHtml = renderToStaticMarkup(createElement(ui.TimingCadenceStrip, {
      plays: [{ id: 1, title: "Test", bias: -18, accuracy: 95 }],
    }));
    assert.match(cadenceHtml, /cadence-note/);

    assert.equal(renderToStaticMarkup(createElement(ui.LaneRhythmColumns, { lanes: [] })), "");
    const laneHtml = renderToStaticMarkup(createElement(ui.LaneRhythmColumns, {
      lanes: [{ lane: 1, label: "Lane 1 (Z)", accuracy: 96.4, mad: 12.1, median: -3, nMiss: 0 }],
    }));
    assert.match(laneHtml, /lane-motif-receptor[^>]*>Z</);
  });
});

const sampleAnalysis: SessionAnalysis = {
  version: "test",
  rate: 1,
  heads: { n: 1954, mean: -39.2, median: -40.0, sd: 35.0, mad: 32.6, p05: -90, p25: -62, p75: -18, p95: 12, early_frac: 0.91, late_frac: 0.08, outlier_frac: 0.02 },
  head_median_ci: { estimate: -40.0, lo: -42.1, hi: -37.9 },
  releases: { n: 0, mean: 0, median: 0, sd: 0, mad: 0, p05: 0, p25: 0, p75: 0, p95: 0, early_frac: 0, late_frac: 0, outlier_frac: 0 },
  release_median_ci: null,
  ln_count: 0,
  early_releases: 0,
  held_too_long: 0,
  lag1_autocorr: 0.25,
  drift: { slope_ms_per_min: -12.4, t: -3.2, start_ms: 0, end_ms: 120000 },
  head_histogram: { start_ms: -120, bin_ms: 4, counts: new Array(60).fill(5) },
  release_histogram: { start_ms: -120, bin_ms: 4, counts: new Array(60).fill(0) },
  lanes: [],
  patterns: [],
  density: [],
  thirds: [],
  sections: [{ start_ms: 25000, end_ms: 34000, n_hits: 142, n_miss: 10, median: -40.3, mad: 33.4, accuracy: 61.2, nps: 15.8 }],
  chord_spread: { n: 0, mean: 0, median: 0, sd: 0, mad: 0, p05: 0, p25: 0, p75: 0, p95: 0, early_frac: 0, late_frac: 0, outlier_frac: 0 },
  map_dna: {
    primary_style: "Jumpstream",
    secondary_style: "Technical",
    summary: "Dense 4K jumpstream",
    note_count: 1964,
    peak_nps: 16.4,
    median_nps: 8.2,
    chord_pct: 61,
    hand_quad_pct: 12,
    ln_pct: 7,
    jack_pct: 17,
    stream_pct: 85,
    tech_pct: 62,
    skillset_bars: [
      { key: "streams", label: "Jumpstreams", pct: 85, count: 900, detail: "8+ note runs" },
      { key: "tech", label: "Technical", pct: 62, count: 400, detail: "anchors & trills" },
      { key: "chords", label: "Chords", pct: 61, count: 550, detail: "jumps & hands" },
      { key: "jacks", label: "Jacks", pct: 17, count: 140, detail: "same-lane repeats" },
      { key: "ln", label: "Long notes", pct: 7, count: 60, detail: "holds" },
    ],
  },
  accuracy_breakdown: {
    actual_accuracy: 63.54,
    centered_accuracy: 82.6,
    actual_grade: "F",
    centered_grade: "B",
    center_shift_ms: -40.0,
    loss_from_bias: 19.0,
    loss_from_spread: 8.6,
    loss_from_misses: 8.8,
    counts: [400, 770, 500, 180, 104, 10],
    centered_counts: [900, 620, 300, 90, 44, 10],
    loss_by_judgement: [0, 1, 5, 8, 12, 8.8],
    total_events: 1964,
    hit_rate_pct: 99.5,
    takeaway: "Consistent early timing was the largest estimated contributor to accuracy loss.",
    strongest_patterns: [],
    costliest_patterns: [
      {
        key: "pattern:jumpstream",
        tag_bit: 1,
        label: "Jumpstreams",
        category: "Core",
        n_events: 400,
        n_miss: 6,
        accuracy: 58.0,
        centered_accuracy: 80.2,
        mad: 35.1,
        median: -42.0,
        miss_rate: 0.015,
        acc_loss_pts: 9.4,
        worst_section_ms: 28000,
      },
    ],
  },
  insights: [],
};

describe("UI safety copy, coaching synthesis, and SSR component smoke checks", () => {
  it("hand safety notice includes NHS stop-on-pain guidance and zero overclaims", () => {
    assert.match(HAND_SAFETY_NOTE, /sharp pain/i);
    assert.match(HAND_SAFETY_NOTE, /tingling/i);
    assert.match(HAND_SAFETY_NOTE, /numbness/i);
    assert.match(HAND_SAFETY_NOTE, /doctor|GP/i);
    for (const g of VIDEO_GUIDES) {
      assert.doesNotMatch(g.summary, /prevent carpal tunnel|staying injury-free/i);
    }
  });

  it("synthesizes plain-English main finding, metrics, populations, and next steps without overclaiming cause", () => {
    const finding = buildMainFinding(samplePlay, sampleAnalysis);
    assert.match(finding.headlineEmphasis, /too early/i);
    assert.ok(finding.causeNote && /calibration/i.test(finding.causeNote));

    const metrics = buildPlainMetrics(samplePlay, sampleAnalysis);
    assert.ok(metrics.some((m) => m.label.includes("Hitting 40 ms too early")));
    assert.ok(metrics.some((m) => m.label.includes("91% of hits were early")));
    assert.ok(metrics.some((m) => m.label.includes("Limited replay timing precision")));

    const steps = buildNextSteps(samplePlay, sampleAnalysis, sampleAnalysis.sections[0], 1);
    assert.equal(steps.length, 3);
    assert.equal(steps[0].action, "calibration");

    const pop = summarizePopulations(samplePlay, sampleAnalysis);
    assert.equal(pop.noteHeads, 1954);
    assert.equal(pop.misses, 10);
    assert.equal(pop.recordedTotal, 1964);
  });

  it("blames the map, not the offset, when only this chart is off from the player's usual timing", () => {
    const mapOff = {
      player_median_ms: -2,
      n_charts: 12,
      chart_median_ms: -38,
      chart_plays: 3,
      chart_vs_player_ms: -36,
      verdict: "map" as const,
      suggested_local_offset_ms: -36,
    };
    const finding = buildMainFinding(samplePlay, sampleAnalysis, mapOff);
    assert.doesNotMatch(finding.headlineEmphasis, /too early/i);
    assert.match(`${finding.headlinePrefix}${finding.headlineEmphasis}`, /map|chart/i);
    assert.notEqual(finding.primaryAction, "calibration");
    assert.match(finding.causeNote ?? "", /local offset/i);
    assert.match(finding.causeNote ?? "", /-36/);
    const steps = buildNextSteps(samplePlay, sampleAnalysis, sampleAnalysis.sections[0], 1, mapOff);
    assert.ok(!steps.some((s) => s.action === "calibration"));

    // When every chart is early, the global offset finding stays.
    const everywhere = { ...mapOff, player_median_ms: -37, chart_vs_player_ms: -1, verdict: "player" as const, suggested_local_offset_ms: null };
    const global = buildMainFinding(samplePlay, sampleAnalysis, everywhere);
    assert.match(global.headlineEmphasis, /too early/i);
    assert.equal(global.primaryAction, "calibration");
    assert.match(global.body, /12 other charts/);
  });

  it("sorts and filters playlist picks by ease and pattern without losing the plan order", () => {
    const pick = (md5: string, acc: number, tags: string[]) => ({ md5, predicted_acc: acc, p_clear: acc / 100, pattern_tags: tags }) as PlannedItem;
    const items = [pick("a", 93, ["Jacks"]), pick("b", 97, ["Streams", "Jacks"]), pick("c", 90, ["Streams"]), pick("d", 95, ["Tech"])];
    assert.deepEqual(arrangePicks(items, "recommended").map((i) => i.md5), ["a", "b", "c", "d"]);
    assert.deepEqual(arrangePicks(items, "easiest").map((i) => i.md5), ["b", "d", "a", "c"]);
    assert.deepEqual(arrangePicks(items, "hardest").map((i) => i.md5), ["c", "a", "d", "b"]);
    assert.deepEqual(patternOptions(items), ["Jacks", "Streams", "Tech"]);
    assert.deepEqual(arrangePicks(items, "recommended", "Jacks").map((i) => i.md5), ["a", "b"]);
    // Grouped by main pattern; groups ordered by how common the tag is, plan order inside.
    assert.deepEqual(arrangePicks(items, "pattern").map((i) => i.md5), ["a", "b", "c", "d"]);
    assert.deepEqual(items.map((i) => i.md5), ["a", "b", "c", "d"], "input is not mutated");
  });

  it("has help for every area and a tour whose steps point at real views", () => {
    for (const page of Object.keys(PAGE_LABELS) as (keyof typeof PAGE_HELP)[]) {
      assert.ok(PAGE_HELP[page]?.sections.length, `missing help for ${page}`);
    }
    for (const step of TOUR_STEPS) {
      if (step.view) assert.ok(PAGE_SUBVIEWS[step.page].some((v) => v.id === step.view), `${step.page}/${step.view}`);
    }
  });

  it("computes accurate section range stats for Replay Studio", () => {
    const evs: AnalysedEvent[] = [
      { note_index: 0, lane: 1, kind: "head", target_ms: 1000, input_ms: 960, judgement: "great", game_hit_difference: -40, hit_error_ms: -40, miss_kind: null, tags: 1, local_nps: 8, position: 0.1 },
      { note_index: 1, lane: 2, kind: "head", target_ms: 1200, input_ms: 1180, judgement: "perf", game_hit_difference: -20, hit_error_ms: -20, miss_kind: null, tags: 1, local_nps: 8, position: 0.2 },
      { note_index: 2, lane: 3, kind: "head", target_ms: 1400, input_ms: null, judgement: "miss", game_hit_difference: null, hit_error_ms: null, miss_kind: "no_input", tags: 1, local_nps: 8, position: 0.3 },
    ];
    const stats = computeRangeStats(evs, 900, 1500);
    assert.equal(stats.nEvents, 3);
    assert.equal(stats.nHits, 2);
    assert.equal(stats.nMisses, 1);
    assert.equal(stats.medianMs, -30);
    assert.equal(stats.earlyPct, 100);
  });

  it("renders React markup cleanly via react-dom/server without browser globals", () => {
    const finding = buildMainFinding(samplePlay, sampleAnalysis);
    const html = renderToStaticMarkup(
      createElement(
        "section",
        { className: "review-top" },
        createElement("h2", { className: "finding-headline" }, finding.headlinePrefix, finding.headlineEmphasis),
        createElement("div", { className: "callout warn", role: "alert" }, HAND_SAFETY_NOTE),
      ),
    );
    assert.ok(html.includes('role="alert"'));
    assert.ok(html.includes("too early"));
    assert.ok(html.includes("sharp pain"));
  });

  it("exposes consistent sub-area navigation defaults across all multi-view areas", () => {
    assert.equal(Object.keys(PAGE_LABELS).length, 8);
    assert.equal(PAGE_LABELS.home, "Today");
    assert.equal(PAGE_LABELS.training, "Practice");
    assert.equal(PAGE_LABELS.library, "Plays");
    assert.equal(PAGE_LABELS.research, "Research Lab");
    assert.equal(PAGE_SUBVIEWS.session.length, 4);
    assert.ok(PAGE_SUBVIEWS.session.some((s) => s.id === "hands"));
    assert.equal(PAGE_SUBVIEWS.training.length, 4);
    assert.equal(PAGE_SUBVIEWS.progress.length, 4);
    assert.equal(PAGE_SUBVIEWS.calibration.length, 4);
    assert.equal(PAGE_SUBVIEWS.research.length, 2);
    assert.equal(PAGE_SUBVIEWS.settings.length, 5);
    assert.ok(PAGE_SUBVIEWS.settings.some((s) => s.id === "games"));

    for (const [page, subs] of Object.entries(PAGE_SUBVIEWS)) {
      if (subs.length > 0) {
        const def = DEFAULT_VIEW[page as keyof typeof DEFAULT_VIEW];
        assert.ok(subs.some((s) => s.id === def), `Default view ${def} missing in PAGE_SUBVIEWS.${page}`);
      }
    }
  });

  it("distinguishes Quaver BASS audio-clock stepping from low FPS caps", () => {
    const at1000Off = diagnoseReplayGrid(
      { frame_quant_ms: 8.0, fps_limit: 1000, rate: 1 },
      { fps_limiter_type: "Custom", custom_fps_limit: 1000, smooth_audio_timing: false, device_period_ms: 2, device_buffer_mult: 4, device_buffer_ms: 8 },
    );
    assert.equal(at1000Off?.kind, "audio_clock");
    assert.equal(at1000Off?.actionSetting, "SmoothAudioTimingGameplay");
    assert.equal(at1000Off?.showBanner, true);

    const at1000On = diagnoseReplayGrid(
      { frame_quant_ms: 8.0, fps_limit: 1000, rate: 1 },
      { fps_limiter_type: "Custom", custom_fps_limit: 1000, smooth_audio_timing: true, device_period_ms: 2, device_buffer_mult: 4, device_buffer_ms: 8 },
    );
    assert.equal(at1000On?.kind, "historical");
    assert.equal(at1000On?.showBanner, false);

    const at144Cap = diagnoseReplayGrid(
      { frame_quant_ms: 6.9, fps_limit: 144, rate: 1 },
      { fps_limiter_type: "Custom", custom_fps_limit: 144, smooth_audio_timing: false, device_period_ms: 2, device_buffer_mult: 4, device_buffer_ms: 8 },
    );
    assert.equal(at144Cap?.kind, "fps_cap");
    assert.equal(at144Cap?.actionSetting, "CustomFpsLimit");
  });

  it("keeps the correct hand boundaries across key modes and skips unknown layouts", () => {
    for (const [keys, leftEnd, center, rightStart] of [
      [5, 2, 3, 4], [6, 3, null, 4], [8, 4, null, 5], [9, 4, 5, 6], [10, 5, null, 6],
    ] as const) {
      const analysis = { ...sampleAnalysis, hands: [], lanes: [] };
      const events: AnalysedEvent[] = Array.from({ length: keys }, (_, i) => ({
        note_index: i, lane: i + 1, kind: "head", target_ms: i * 100,
        input_ms: i * 100, judgement: "marv", game_hit_difference: 0,
        hit_error_ms: 0, miss_kind: null, tags: 0, local_nps: 10, position: 0.5,
      }));
      const cmp = buildHandComparison(analysis, events, keys, [], []);
      assert.ok(cmp);
      assert.equal(cmp.left.lanes.at(-1)?.label, `Lane ${leftEnd}`);
      assert.equal(cmp.center?.lanes[0].label ?? null, center === null ? null : `Lane ${center}`);
      assert.equal(cmp.right.lanes[0].label, `Lane ${rightStart}`);
      assert.equal(cmp.right.lanes.at(-1)?.label, `Lane ${keys}`);
      assert.equal(buildHandComparison(analysis, events, 0, [], []), null);
    }
  });

  it("compares left vs right hand accurately and identifies the stronger hand", () => {
    const mkEv = (i: number, lane: number, err: number | null, judgement: AnalysedEvent["judgement"]): AnalysedEvent => ({
      note_index: i,
      lane,
      kind: "head",
      target_ms: 1000 + i * 100,
      input_ms: err != null ? 1000 + i * 100 + err : null,
      judgement,
      game_hit_difference: err,
      hit_error_ms: err,
      miss_kind: judgement === "miss" ? "no_input" : null,
      tags: 1,
      local_nps: 8,
      position: 0.5,
    });
    const evs: AnalysedEvent[] = [];
    // Left hand (lanes 1, 2): looser & misses
    for (let i = 0; i < 20; i++) {
      evs.push(mkEv(i, (i % 2) + 1, i < 4 ? null : (i % 2 ? 32 : -28), i < 4 ? "miss" : "great"));
    }
    // Right hand (lanes 3, 4): tight & accurate
    for (let i = 0; i < 20; i++) {
      evs.push(mkEv(20 + i, (i % 2) + 3, i % 2 ? 4 : -3, "marv"));
    }
    const cmp = buildHandComparison(sampleAnalysis, evs, 4, ["Z", "X", "Num2", "Num3"], [
      { bit: 1, key: "stream", label: "Streams", tier: "core" },
    ]);
    assert.ok(cmp);
    assert.equal(cmp.betterHand, "right");
    assert.match(cmp.headline, /Right hand performed better/);
    assert.equal(cmp.left.nMiss, 4);
    assert.equal(cmp.right.nMiss, 0);
    assert.equal(cmp.left.lanes[0].label, "Lane 1 (Z)");
    assert.equal(cmp.right.lanes[1].label, "Lane 4 (Num3)");
    assert.equal(cmp.patterns.length, 1);
    assert.equal(cmp.patterns[0].better, "right");
  });

  it("compares hands by miss rate (not raw count) and does not conflate 7K left-vs-rest CI with left-vs-right", () => {
    const mkEv = (i: number, lane: number, err: number | null, judgement: AnalysedEvent["judgement"]): AnalysedEvent => ({
      note_index: i,
      lane,
      kind: "head",
      target_ms: 1000 + i * 100,
      input_ms: err != null ? 1000 + i * 100 + err : null,
      judgement,
      game_hit_difference: err,
      hit_error_ms: err,
      miss_kind: judgement === "miss" ? "no_input" : null,
      tags: 0,
      local_nps: 8,
      position: 0.5,
    });
    // Left hand has 200 notes with 4 misses (2% miss rate); Right hand has 50 notes with 4 misses (8% miss rate).
    // Equal spread (~10 ms MAD) and equal raw miss count (4 vs 4) -> Left has clearly lower miss rate & wins.
    const evs: AnalysedEvent[] = [];
    for (let i = 0; i < 200; i++) {
      evs.push(mkEv(i, (i % 2) + 1, i < 4 ? null : (i % 2 ? 10 : -10), i < 4 ? "miss" : "perf"));
    }
    for (let i = 0; i < 50; i++) {
      evs.push(mkEv(200 + i, (i % 2) + 3, i < 4 ? null : (i % 2 ? 10 : -10), i < 4 ? "miss" : "perf"));
    }
    const cmp4k = buildHandComparison(sampleAnalysis, evs, 4, [], []);
    assert.ok(cmp4k);
    assert.equal(cmp4k.betterHand, "left", "hand with lower miss rate must win even when raw miss counts are equal");

    // 7K (even with NO center row present): odd key count must NOT treat left-vs-rest CI as left-vs-right.
    const analysis7kNoCenter: SessionAnalysis = {
      ...sampleAnalysis,
      hands: [
        {
          key: "hand:left",
          label: "Left hand",
          rule: "",
          n_events: 200,
          n_hits: 196,
          n_miss: 4,
          miss_rate: 0.02,
          accuracy: 95.0,
          summary: { ...sampleAnalysis.heads, mad: 15.0, median: 0 },
          spread_vs_rest: { estimate: 3.0, lo: 1.0, hi: 5.0 },
          bias_vs_rest: null,
        },
        {
          key: "hand:right",
          label: "Right hand",
          rule: "",
          n_events: 50,
          n_hits: 46,
          n_miss: 4,
          miss_rate: 0.08,
          accuracy: 95.0,
          summary: { ...sampleAnalysis.heads, mad: 15.0, median: 0 },
          spread_vs_rest: null,
          bias_vs_rest: null,
        },
      ],
    };
    const cmp7kNoCenter = buildHandComparison(analysis7kNoCenter, evs, 7, [], []);
    assert.ok(cmp7kNoCenter);
    assert.equal(cmp7kNoCenter.statisticallyClear, false);

    // Drift helper uses 4.0 ms/min threshold (so 3.6 ms/min even at |t| >= 2 stays neutral, not "steady").
    const driftSubThresh = describeDrift({ slope_ms_per_min: 3.6, t: 2.5, start_ms: 0, end_ms: 60000 });
    assert.equal(driftSubThresh?.tone, "neutral");
    assert.match(driftSubThresh?.label ?? "", /No clear linear/i);

    // Empty Replay Studio range reports nEvents === 0 cleanly.
    const emptyRange = computeRangeStats(evs, 90_000, 95_000);
    assert.equal(emptyRange.nEvents, 0);
  });

  it("handles updater settings defaults, release note summaries, and plain-English errors", () => {
    assert.equal(shouldAutoCheckUpdates({}), true);
    assert.equal(shouldAutoCheckUpdates({ auto_check_updates: "1" }), true);
    assert.equal(shouldAutoCheckUpdates({ auto_check_updates: "0" }), false);

    assert.equal(
      summarizeReleaseNotes("## Highlights\n- **Faster sync** with [Quaver](https://quaver.org)\n"),
      "Highlights",
    );
    assert.equal(summarizeReleaseNotes("   \n\n"), null);
    assert.match(formatUpdateError("HTTP 404 Not Found"), /No published GitHub update manifest/i);
    assert.match(formatUpdateError("signature verify failed"), /blocked for safety/i);
    assert.match(formatUpdateError("network timed out"), /Could not reach GitHub/i);
  });
});
