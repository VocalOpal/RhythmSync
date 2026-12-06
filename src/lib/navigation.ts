// Typed navigation and sub-area registry shared across the desktop shell, command palette, and pages.
// RhythmSync 2.0: 4 primary destinations (Today, Practice, Plays, Progress), contextual Analysis,
// and a quiet Tools section (Calibration Lab, Research Lab, Settings with Games & Devices).

export type Page = "home" | "training" | "library" | "progress" | "session" | "calibration" | "research" | "settings";
export type SessionTab = "review" | "hands" | "replay" | "technical";
export type TrainingView = "today" | "playlists" | "drills" | "guides";
export type ProgressView = "trends" | "sitting" | "charts" | "skills";
export type CalibrationView = "offset" | "taps" | "loopback" | "history";
export type ResearchView = "experiments" | "validation";
export type DevicesView = "quaver" | "osu" | "system" | "profiles";
export type SettingsView = "general" | "games" | "automation" | "data" | "methods";

export interface PageViews {
  home: "overview";
  training: TrainingView;
  library: "all";
  progress: ProgressView;
  session: SessionTab;
  calibration: CalibrationView;
  research: ResearchView;
  settings: SettingsView;
}

export type AnyView = PageViews[Page];

export interface SubViewDef<V extends string = string> {
  id: V;
  label: string;
  shortLabel?: string;
  description?: string;
}

export const PAGE_LABELS: Record<Page, string> = {
  home: "Today",
  training: "Practice",
  library: "Plays",
  progress: "Progress",
  session: "Analysis",
  calibration: "Calibration Lab",
  research: "Research Lab",
  settings: "Settings",
};

export const DEFAULT_VIEW: PageViews = {
  home: "overview",
  training: "today",
  library: "all",
  progress: "trends",
  session: "review",
  calibration: "offset",
  research: "experiments",
  settings: "general",
};

export const PAGE_SUBVIEWS: { [K in Page]: SubViewDef<PageViews[K]>[] } = {
  home: [],
  training: [
    { id: "today", label: "Today's session", shortLabel: "Session", description: "Structured daily session journey and active drill" },
    { id: "playlists", label: "Playlists", description: "Adaptive Quaver playlists and chart forecasts" },
    { id: "drills", label: "Drills", description: "Surgical 20-second section drills and rep history" },
    { id: "guides", label: "Guides", description: "Hand warm-ups, technique videos, and safety notes" },
  ],
  library: [],
  progress: [
    { id: "trends", label: "Trends", description: "Then-vs-now comparisons, session trend, and milestones" },
    { id: "sitting", label: "Latest sitting", description: "Play-by-play breakdown of your most recent session" },
    { id: "charts", label: "Chart comparisons", description: "Same chart then vs now across repeated attempts" },
    { id: "skills", label: "Skill profile", description: "8-skillset frontier, stamina curve, and spread vs density" },
  ],
  session: [
    { id: "review", label: "Play Review", shortLabel: "Review", description: "Editorial performance report, main timing finding, and next steps" },
    { id: "hands", label: "Hands", description: "Symmetrical left vs right hand comparison and per-finger lanes" },
    { id: "replay", label: "Replay Studio", shortLabel: "Replay", description: "Dedicated timeline workstation, lane highway, and section clipper" },
    { id: "technical", label: "Technical", description: "Expandable evidence, populations, lanes, patterns, and metadata" },
  ],
  calibration: [
    { id: "offset", label: "Offset", description: "Cross-chart global and visual offset coaching" },
    { id: "taps", label: "Tap tests", description: "Audio, visual, and combined sensorimotor tap tests" },
    { id: "loopback", label: "Loopback", description: "Acoustic chirp round-trip latency measurement" },
    { id: "history", label: "Run history", description: "Saved calibration runs, A/B comparisons, and repeatability" },
  ],
  research: [
    { id: "experiments", label: "Experiments", description: "Controlled coaching experiments, hypotheses, and evidence ledger" },
    { id: "validation", label: "Model validation", description: "Walk-forward prediction accuracy and calibration audit" },
  ],
  settings: [
    { id: "general", label: "General", description: "Display name, banner, motion, updates, and default metric" },
    { id: "games", label: "Games & Devices", shortLabel: "Games", description: "Quaver & osu!mania folders, system checks, and hardware profiles" },
    { id: "automation", label: "Automation", description: "Live replay watching, playlist sync, and clip cleanup" },
    { id: "data", label: "Data & backups", description: "Local library stats, backups, restore, and recompute" },
    { id: "methods", label: "Privacy & methods", description: "Offline guarantees and peer-reviewed statistical notes" },
  ],
};
