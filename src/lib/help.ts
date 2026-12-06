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
    title: "Home",
    summary: "A quick look at your latest play and what RhythmSync suggests next.",
    sections: [
      { heading: "Latest play", text: "Accuracy, timing centre (early/late) and spread for your most recent replay. Click it to open the full analysis." },
      { heading: "Suggestions", text: "Short links into Training, Calibration and Progress based on what your recent plays show." },
    ],
  },
  library: {
    title: "Library",
    summary: "Every replay RhythmSync has imported, with search and filters.",
    sections: [
      { heading: "Status", text: "\"Verified\" means RhythmSync re-judged the replay and matched the game's score exactly. \"Approximate\" is within one or two judgements. Only these two count towards stats." },
      { heading: "Missing charts", text: "If a replay's chart isn't installed, it waits as \"chart missing\" and is analysed automatically once the chart appears." },
    ],
  },
  session: {
    title: "Analysis",
    summary: "Everything about one play: what cost you accuracy and what to practise.",
    sections: [
      { heading: "Main finding", text: "The single biggest thing that cost accuracy: timing bias (early/late), spread (inconsistency) or misses." },
      { heading: "Early or late?", text: "Negative ms = early, positive = late. If only this chart is off compared with your other charts, RhythmSync blames the map's timing (maps are often timed a few ms off) and suggests a local offset for that map instead of changing your global offset." },
      { heading: "Hands, Replay, Technical", text: "Hands compares left vs right. Replay Studio replays your inputs on the chart and can clip a hard section into a practice map. Technical has the raw per-lane and per-pattern numbers." },
    ],
  },
  training: {
    title: "Training",
    summary: "Adaptive playlists picked from your installed songs, based on your replays.",
    sections: [
      { heading: "Today's picks", text: "A balanced session that starts with comfortable charts and ramps up to harder ones. Sort by easiest, hardest or pattern, or filter to one pattern type." },
      { heading: "Zones", text: "Comfort: you should clear it easily. Reinforce: solid practice. Razor's Edge: right at your limit. Breakthrough: slightly beyond it. The % on each row is your predicted accuracy, \"clr\" is the clear chance." },
      { heading: "Intensity", text: "Gentler/Harder shifts every playlist easier or harder. \"Swap picks\" re-rolls near-equal choices. Picks you skip rotate out after a day or two." },
      { heading: "Sync to the game", text: "Playlists can be written into Quaver (backup first) so you can play them in-game. \"Not for me\" hides a chart from future picks." },
    ],
  },
  progress: {
    title: "Progress",
    summary: "Whether you're actually improving, shown as then-vs-now comparisons.",
    sections: [
      { heading: "Trends", text: "Compares a recent window with an earlier one on the same measures, and only calls it improvement when the difference is bigger than normal noise." },
      { heading: "Chart comparisons", text: "Same chart, same rate, earlier vs latest attempt: the fairest comparison there is." },
      { heading: "Model validation", text: "How accurate RhythmSync's predictions have been on plays it hadn't seen yet. If it's poorly calibrated, treat recommendations as rough." },
    ],
  },
  calibration: {
    title: "Calibration",
    summary: "Work out whether your offset needs changing, without chasing noise.",
    sections: [
      { heading: "Offset", text: "Uses the middle of your per-chart timing, so one map that is timed early or late can't move the recommendation. Maps that look off are listed separately with a local-offset suggestion." },
      { heading: "Tap tests & loopback", text: "Optional controlled tests. They can't separate hardware latency from your own habit perfectly, and RhythmSync says so." },
    ],
  },
  devices: {
    title: "Games & Devices",
    summary: "Connect your game folders and describe your setup.",
    sections: [
      { heading: "Games", text: "Point RhythmSync at your Quaver or osu! install. Quaver replays import automatically while the app is open; for osu!mania, press Sync replays after playing." },
      { heading: "Both games", text: "If you play Quaver and osu!mania, the switch in the title bar picks which game the coach, Training and offset advice look at. Games are never mixed." },
      { heading: "Profiles", text: "Optional hardware setups (keyboard, audio) you can tag plays with, to compare setups later." },
    ],
  },
  settings: {
    title: "Settings",
    summary: "Display, automation and backups. Everything stays on this computer.",
    sections: [
      { heading: "Data & backups", text: "Back up or restore your RhythmSync database, and re-analyse everything after an update." },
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
  { page: "devices", title: "1. Connect your game", body: "Link your Quaver or osu! folder here, then sync your replays." },
  { page: "library", title: "2. Your replays", body: "Every imported play. Click one to analyse it." },
  { page: "session", view: "review", title: "3. Analysis", body: "One play in detail: the main thing that cost you accuracy and what to practise. Early/late timing on a single map is often the map's own timing, and RhythmSync tells you when that's the case." },
  { page: "training", view: "today", title: "4. Training", body: "Picks from your installed songs, starting comfortable and ramping up. Sort them by easiest, hardest or pattern." },
  { page: "progress", view: "trends", title: "5. Progress", body: "Then-vs-now comparisons, so you can see whether practice is paying off." },
  { page: "calibration", view: "offset", title: "6. Calibration", body: "Offset advice that ignores one-off maps. Only change your offset when it says the evidence is there." },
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
