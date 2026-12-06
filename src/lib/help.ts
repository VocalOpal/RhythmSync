// Plain-English help for each area and the first-run guided tour.
import type { AnyView, Page } from "./navigation.ts";

export interface HelpSection {
  heading: string;
  text: string;
}

export interface PageHelp {
  title: string;
  summary: string;
  sections: HelpSection[];
}

export const PAGE_HELP: Record<Page, PageHelp> = {
  home: {
    title: "Today",
    summary: "Your personal coaching priority for today, three supporting measurements, and recent activity.",
    sections: [
      { heading: "One priority at a time", text: "RhythmSync surfaces the single most actionable next step backed by your verified replays — whether an active section drill, a recurring weakness, or calibration." },
      { heading: "Supporting measurements", text: "Recent median accuracy, timing centre, and spread compare your recent plays against your earlier window so you can see whether today feels typical or unusual." },
    ],
  },
  library: {
    title: "Plays",
    summary: "Every replay RhythmSync has imported, with fast search, keyboard navigation, and an optional quick inspector.",
    sections: [
      { heading: "Keyboard navigation", text: "Use ↑ and ↓ to step through plays, Enter to open Play Review, R for Replay Studio, and I to toggle the contextual inspector." },
      { heading: "Status", text: "\"Verified\" means RhythmSync re-judged the replay and matched the game's score exactly. \"Approximate\" is within one or two judgements. Only these two count towards stats." },
      { heading: "Missing charts", text: "If a replay's chart isn't installed, it waits as \"chart missing\" and is analysed automatically once the chart appears." },
    ],
  },
  session: {
    title: "Play Analysis",
    summary: "Contextual workspace for one play: editorial Play Review, symmetrical Hands comparison, Replay Studio, and expandable Technical evidence.",
    sections: [
      { heading: "Main finding", text: "The single biggest thing that cost accuracy: timing bias (early/late), spread (inconsistency) or misses." },
      { heading: "Early or late?", text: "Negative ms = early, positive = late. If only this chart is off compared with your other charts, RhythmSync blames the map's timing and suggests a local offset for that map instead of changing your global offset." },
      { heading: "Hands, Replay Studio, Technical", text: "Hands compares left vs right symmetrically. Replay Studio behaves as a focused timeline workstation with section clipping. Technical holds expandable raw per-lane and per-pattern evidence." },
    ],
  },
  training: {
    title: "Practice",
    summary: "Structured sessions, adaptive playlists picked from your installed songs, surgical section drills, and technique guides.",
    sections: [
      { heading: "Today's session", text: "A balanced session that starts with comfortable charts and ramps up to harder ones. Sort by easiest, hardest or pattern, or filter to one pattern type." },
      { heading: "Zones", text: "Comfort: you should clear it easily. Reinforce: solid practice. Razor's Edge: right at your limit. Breakthrough: slightly beyond it. The % on each row is your predicted accuracy, \"clr\" is the clear chance." },
      { heading: "Intensity", text: "Gentler/Harder shifts every playlist easier or harder. \"Swap picks\" re-rolls near-equal choices. Picks you skip rotate out after a day or two." },
      { heading: "Sync to the game", text: "Playlists can be written into Quaver (backup first) so you can play them in-game. \"Not for me\" hides a chart from future picks." },
    ],
  },
  progress: {
    title: "Progress",
    summary: "Whether you're actually improving, shown as then-vs-now comparisons, sitting recaps, chart comparisons, and your skill profile.",
    sections: [
      { heading: "Trends", text: "Compares a recent window with an earlier one on the same measures, and only calls it improvement when the difference is bigger than normal noise." },
      { heading: "Chart comparisons", text: "Same chart, same rate, earlier vs latest attempt: the fairest comparison there is." },
      { heading: "Skill profile", text: "Your 8-skillset frontier, stamina curve, and spread vs density across validated plays." },
    ],
  },
  calibration: {
    title: "Calibration Lab",
    summary: "Work out whether your offset needs changing, without chasing single-chart noise.",
    sections: [
      { heading: "Offset", text: "Uses the middle of your per-chart timing, so one map that is timed early or late can't move the recommendation. Maps that look off are listed separately with a local-offset suggestion." },
      { heading: "Tap tests & loopback", text: "Optional controlled tests. They can't separate hardware latency from your own habit perfectly, and RhythmSync says so." },
    ],
  },
  research: {
    title: "Research Lab",
    summary: "Advanced scientific tools: controlled coaching experiments, confounding checks, and walk-forward model validation.",
    sections: [
      { heading: "Experiments", text: "Structured A/B protocols and hypotheses generated from your replays, with an evidence ledger tracking confirmed and refuted findings." },
      { heading: "Model validation", text: "How accurate RhythmSync's predictions have been on plays it hadn't seen yet. If it's poorly calibrated, treat recommendations as rough." },
    ],
  },
  settings: {
    title: "Settings",
    summary: "General preferences, Games & Devices integration (Quaver, osu!mania, hardware profiles), automation, and local backups.",
    sections: [
      { heading: "Games & Devices", text: "Point RhythmSync at your Quaver or osu! install and tag hardware profiles. New replays import automatically while the app is open." },
      { heading: "Both games", text: "If you play Quaver and osu!mania, the switch in the title bar picks which game the coach, Practice and offset advice look at. Games are never mixed." },
      { heading: "Data & backups", text: "Back up or restore your RhythmSync database, and re-analyse everything after an update. Everything stays on this computer." },
    ],
  },
};

export interface TourStep {
  page: Page;
  view?: AnyView;
  title: string;
  body: string;
}

export const TOUR_STEPS: TourStep[] = [
  { page: "home", title: "Welcome to RhythmSync", body: "A 30-second tour of where things are. You can reopen it any time from the ? button in the top bar." },
  { page: "settings", view: "games", title: "1. Connect your game", body: "Link your Quaver or osu! folder under Settings › Games & Devices, then sync your replays." },
  { page: "library", title: "2. Your plays", body: "Every imported play in one keyboard-driven table. Select any play to inspect or analyse it." },
  { page: "session", view: "review", title: "3. Contextual analysis", body: "Play Review surfaces the main thing that cost accuracy, with symmetrical Hands, Replay Studio, and expandable Technical evidence right beside it." },
  { page: "training", view: "today", title: "4. Practice", body: "Structured sessions and adaptive playlists from your installed songs, starting comfortable and ramping up." },
  { page: "progress", view: "trends", title: "5. Progress", body: "Then-vs-now comparisons, chart comparisons, and your skill profile so you can see whether practice is paying off." },
  { page: "calibration", view: "offset", title: "6. Calibration & Research Labs", body: "Offset advice that ignores one-off maps lives in Calibration Lab, while Experiments and Model Validation live in Research Lab." },
];

const TOUR_DONE_KEY = "rhythmsync.tour_done";

export function tourDone(): boolean {
  try {
    return localStorage.getItem(TOUR_DONE_KEY) === "1";
  } catch {
    return true; // no storage: don't auto-start every launch
  }
}

export function markTourDone(): void {
  try {
    localStorage.setItem(TOUR_DONE_KEY, "1");
  } catch {
    /* storage unavailable */
  }
}
