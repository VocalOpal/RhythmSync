export type GuideCategory = "warmup" | "hands" | "ln" | "jacks" | "streams" | "timing" | "pain";

export interface VideoGuide {
  id: string;
  title: string;
  creator: string;
  url: string;
  category: GuideCategory;
  tags: string[];
  summary: string;
}

export const HAND_SAFETY_NOTE =
  "Stop playing if you feel sharp pain, burning, tingling, or numbness. Start sessions with light movement or 1–2 easy slower plays; save gentle static stretches for breaks or after play, and see a doctor / GP if symptoms persist (NHS RSI guidance).";

/**
 * Curated, live-verified YouTube guides for hand warm-ups, finger independence,
 * and 4K/7K VSRG technique. Every video ID below was verified via YouTube oEmbed.
 * Clinical/medical topics ("pain") are kept strictly separate and never auto-surfaced on timing drills.
 */
export const VIDEO_GUIDES: VideoGuide[] = [
  {
    id: "EiRC80FJbHU",
    title: "Hand + Wrist Exercises For Gamers",
    creator: "Dr Levi Harrison",
    url: "https://www.youtube.com/watch?v=EiRC80FJbHU",
    category: "warmup",
    tags: ["warmup", "mobility", "wrist", "ergonomics"],
    summary: "A short hand and wrist mobility routine to loosen up before or between sessions (move gently; never force cold joints).",
  },
  {
    id: "pvzUMBYz7EM",
    title: "Tendon & Nerve Gliding Exercises for Gamers",
    creator: "Dr Levi Harrison",
    url: "https://www.youtube.com/watch?v=pvzUMBYz7EM",
    category: "warmup",
    tags: ["warmup", "tendon", "glides", "mobility"],
    summary: "Gentle tendon-gliding movements commonly used during breaks to keep fingers moving smoothly.",
  },
  {
    id: "pwEw52Dq5CY",
    title: "Wrist Exercises for Gamers!",
    creator: "Dr Levi Harrison",
    url: "https://www.youtube.com/watch?v=pwEw52Dq5CY",
    category: "warmup",
    tags: ["wrist", "warmup", "jacks", "chordjack"],
    summary: "Short wrist mobility routine helpful between intense jack or chordjack blocks.",
  },
  {
    id: "4zbH7avO7I0",
    title: "Stop Tapping So Hard!",
    creator: "VSRG DOG",
    url: "https://www.youtube.com/watch?v=4zbH7avO7I0",
    category: "hands",
    tags: ["relaxation", "stamina", "drift", "density", "streams", "jacks", "hands"],
    summary: "Community VSRG guide on light, relaxed tapping for better endurance and tighter timing across 4K/7K.",
  },
  {
    id: "GgXjy0fGLS8",
    title: "Simple Trick to Improve Finger Independence",
    creator: "Learn Piano with Jazer Lee",
    url: "https://www.youtube.com/watch?v=GgXjy0fGLS8",
    category: "hands",
    tags: ["lane", "independence", "ring_finger", "ln", "streams", "trills"],
    summary: "Practical finger-isolation drill for outer/ring fingers that lag behind your index and middle lanes.",
  },
  {
    id: "G78DQpEDDWE",
    title: "Hand Independence Exercises (for Beginners)",
    creator: "Become a Piano Superhuman",
    url: "https://www.youtube.com/watch?v=G78DQpEDDWE",
    category: "hands",
    tags: ["lane", "hands", "independence", "ln", "hold_and_tap", "chords"],
    summary: "Coordinate holding one finger down lightly while tapping cleanly with the other fingers.",
  },
  {
    id: "gPpJJHF4j0g",
    title: "How To Play LNs",
    creator: "VSRG DOG",
    url: "https://www.youtube.com/watch?v=gPpJJHF4j0g",
    category: "ln",
    tags: ["ln", "release", "early_release", "shield", "hold_and_tap"],
    summary: "Focused VSRG breakdown of reading LN heads/tails, timing clean releases, and avoiding early lifts.",
  },
  {
    id: "Ur6O4VS6UdM",
    title: "How to Stop Sucking at Jacks on osu!mania",
    creator: "Biggerboids",
    url: "https://www.youtube.com/watch?v=Ur6O4VS6UdM",
    category: "jacks",
    tags: ["jack", "minijack", "longjack", "chordjack"],
    summary: "Community guide to hand posture, wrist bounce, and pacing on minijacks, longjacks, and chordjacks.",
  },
  {
    id: "2C2pmUbM0WI",
    title: "Rice Skillset Explained: Chordjack",
    creator: "NamelessFanatic",
    url: "https://www.youtube.com/watch?v=2C2pmUbM0WI",
    category: "jacks",
    tags: ["chordjack", "chord", "jack", "density"],
    summary: "How chordjack synchronization works and how to make chords land as one crisp hit instead of flams.",
  },
  {
    id: "n_FEbWNhMec",
    title: "[osu!mania / 4K] How to Jumptrill",
    creator: "Tenshi Sato",
    url: "https://www.youtube.com/watch?v=n_FEbWNhMec",
    category: "streams",
    tags: ["trill", "jumptrill", "stream", "jumpstream", "handstream"],
    summary: "Keeping alternating fingers even on trills, jumptrills, and streams without galloping.",
  },
  {
    id: "YHgyTTSYex4",
    title: "All 4K Mania Patterns Explained",
    creator: "Synix",
    url: "https://www.youtube.com/watch?v=YHgyTTSYex4",
    category: "streams",
    tags: ["stream", "jack", "trill", "ln", "chord", "patterns"],
    summary: "Visual tour of every core 4K VSRG pattern (streams, jumpstreams, jacks, trills, LNs).",
  },
  {
    id: "6kEUxmXvfmA",
    title: "Find Your Scroll Speed in osu!mania",
    creator: "Kozi",
    url: "https://www.youtube.com/watch?v=6kEUxmXvfmA",
    category: "timing",
    tags: ["bias", "timing", "scroll", "reading", "density"],
    summary: "How scroll speed interacts with reading and early/late bias so notes feel legible on the beat.",
  },
  {
    id: "XNABHgtyg98",
    title: "How To Improve In osu!mania?",
    creator: "Saragi",
    url: "https://www.youtube.com/watch?v=XNABHgtyg98",
    category: "timing",
    tags: ["general", "timing", "bias", "accuracy", "practice"],
    summary: "Structured 4K improvement mindset: rate training, accuracy habits, and balanced skillset practice.",
  },
  {
    id: "_tIXWC3m5Os",
    title: "If Your Hands Hurt: Hand & Finger Tendonitis Info",
    creator: "Dr Levi Harrison",
    url: "https://www.youtube.com/watch?v=_tIXWC3m5Os",
    category: "pain",
    tags: ["pain"],
    summary: "Educational overview only — not a substitute for medical care. Stop playing on pain, tingling, or numbness and consult a doctor / GP if symptoms persist.",
  },
];

/** Pick the 2–3 most relevant verified technique/warm-up guides for a drill (never auto-surfaces medical pain videos). */
export function guidesForDrill(metricKey: string, weaknessKey = ""): VideoGuide[] {
  const k = `${metricKey} ${weaknessKey}`.toLowerCase();
  const pick = (ids: string[]) =>
    ids.map((id) => VIDEO_GUIDES.find((g) => g.id === id)).filter((g): g is VideoGuide => Boolean(g));

  if (k.includes("ln:") || k.includes("release") || k.includes("hold_and_tap") || k.includes("shield")) {
    return pick(["gPpJJHF4j0g", "G78DQpEDDWE", "EiRC80FJbHU"]);
  }
  if (k.includes("chordjack") || k.includes("chord")) {
    return pick(["2C2pmUbM0WI", "Ur6O4VS6UdM", "pwEw52Dq5CY"]);
  }
  if (k.includes("jack")) {
    return pick(["Ur6O4VS6UdM", "4zbH7avO7I0", "pwEw52Dq5CY"]);
  }
  if (k.includes("trill") || k.includes("stream")) {
    return pick(["n_FEbWNhMec", "4zbH7avO7I0", "YHgyTTSYex4"]);
  }
  if (k.includes("lane:")) {
    return pick(["GgXjy0fGLS8", "G78DQpEDDWE", "4zbH7avO7I0"]);
  }
  if (k.includes("stamina") || k.includes("drift") || k.includes("density")) {
    return pick(["4zbH7avO7I0", "EiRC80FJbHU", "pvzUMBYz7EM"]);
  }
  if (k.includes("bias")) {
    return pick(["6kEUxmXvfmA", "XNABHgtyg98", "4zbH7avO7I0"]);
  }
  return pick(["EiRC80FJbHU", "4zbH7avO7I0", "YHgyTTSYex4"]);
}
