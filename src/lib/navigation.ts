// Typed navigation and sub-area registry shared across the desktop shell, command palette, and pages.

export type Page = "home" | "library" | "session" | "training" | "progress" | "calibration" | "devices" | "settings";
export type SessionTab = "review" | "hands" | "replay" | "technical";
export type TrainingView = "today" | "playlists" | "drills" | "experiments" | "guides";
export type ProgressView = "trends" | "sitting" | "charts" | "skills" | "validation";
export type CalibrationView = "offset" | "taps" | "loopback" | "history";
export type DevicesView = "quaver" | "osu" | "system" | "profiles";
export type SettingsView = "general" | "automation" | "data" | "methods";

export interface PageViews {
  home: "overview";
  library: "all";
  session: SessionTab;
  training: TrainingView;
  progress: ProgressView;
  calibration: CalibrationView;
  devices: DevicesView;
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
  home: "Home",
  library: "Library",
  session: "Analysis",
  training: "Training",
  progress: "Progress",
  calibration: "Calibration",
  devices: "Games & Devices",
  settings: "Settings",
};

export const DEFAULT_VIEW: PageViews = {
  home: "overview",
  library: "all",
  session: "review",
  training: "today",
  progress: "trends",
  calibration: "offset",
  devices: "quaver",
  settings: "general",
};

export const PAGE_SUBVIEWS: { [K in Page]: SubViewDef<PageViews[K]>[] } = {
  home: [],
  library: [],
  session: [
    { id: "review", label: "Performance Review", shortLabel: "Review", description: "Main timing finding, distribution, and next steps" },
    { id: "hands", label: "Hand Breakdown", shortLabel: "Hands", description: "Left vs right hand comparison, accuracy, bias, and per-finger lanes" },
    { id: "replay", label: "Replay Studio", shortLabel: "Replay", description: "Frame-by-frame lane highway, timeline, and section clipper" },
    { id: "technical", label: "Technical Analysis", shortLabel: "Technical", description: "Populations, lanes, patterns, sections, and metadata" },
  ],
  training: [
    { id: "today", label: "Today", description: "Focused session plan and active drill status" },
    { id: "playlists", label: "Playlists", description: "Adaptive Quaver playlists and chart forecasts" },
    { id: "drills", label: "Drills", description: "Surgical 20-second section drills and rep history" },
    { id: "experiments", label: "Experiments", description: "Controlled coaching experiments and evidence ledger" },
    { id: "guides", label: "Guides", description: "Hand warm-ups, technique videos, and safety notes" },
  ],
  progress: [
    { id: "trends", label: "Trends", description: "Then-vs-now comparisons, session trend, and milestones" },
    { id: "sitting", label: "Latest sitting", description: "Play-by-play breakdown of your most recent session" },
    { id: "charts", label: "Chart comparisons", description: "Same chart then vs now across repeated attempts" },
    { id: "skills", label: "Skill profile", description: "8-skillset frontier, stamina curve, and spread vs density" },
    { id: "validation", label: "Model validation", description: "Walk-forward prediction accuracy and calibration audit" },
  ],
  calibration: [
    { id: "offset", label: "Offset", description: "Cross-chart global and visual offset coaching" },
    { id: "taps", label: "Tap tests", description: "Audio, visual, and combined sensorimotor tap tests" },
    { id: "loopback", label: "Loopback", description: "Acoustic chirp round-trip latency measurement" },
    { id: "history", label: "Run history", description: "Saved calibration runs, A/B comparisons, and repeatability" },
  ],
  devices: [
    { id: "quaver", label: "Quaver", description: "Quaver folder, replay sync, FPS settings, and drill clips" },
    { id: "osu", label: "osu!mania", description: "osu!lazer / osu!stable folders and replay sync" },
    { id: "system", label: "System checks", description: "Local Windows audio, display, input, and power audit" },
    { id: "profiles", label: "Profiles", description: "Hardware setups tagged on plays and calibration runs" },
  ],
  settings: [
    { id: "general", label: "General", description: "Display name, banner, motion, and default metric" },
    { id: "automation", label: "Automation", description: "Live replay watching, playlist sync, and clip cleanup" },
    { id: "data", label: "Data & backups", description: "Local library stats, backups, restore, and recompute" },
    { id: "methods", label: "Privacy & methods", description: "Offline guarantees and peer-reviewed statistical notes" },
  ],
};
