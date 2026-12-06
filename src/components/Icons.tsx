// Precision duotone-accent icon set tailored for VSRG / mania analysis (24px grid, 1.65 stroke).
import type { SVGProps } from "react";

const base = {
  width: 24,
  height: 24,
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.65,
  strokeLinecap: "round",
  strokeLinejoin: "round",
} as const;
type P = SVGProps<SVGSVGElement>;

export const IHome = (p: P) => (
  <svg {...base} {...p}>
    <path d="M5.5 10.2V19a1.5 1.5 0 0 0 1.5 1.5h10a1.5 1.5 0 0 0 1.5-1.5v-8.8L12 4.5 5.5 10.2Z" fill="currentColor" fillOpacity="0.12" stroke="none" />
    <path d="M3.2 10.8 12 3.8l8.8 7" />
    <path d="M5.5 9.4V19a1.5 1.5 0 0 0 1.5 1.5h10a1.5 1.5 0 0 0 1.5-1.5V9.4" />
    <path d="M9.8 20.5v-5.2a1.2 1.2 0 0 1 1.2-1.2h2a1.2 1.2 0 0 1 1.2 1.2v5.2" />
  </svg>
);

export const ILibrary = (p: P) => (
  <svg {...base} {...p}>
    <rect x="4" y="4.5" width="12.5" height="15" rx="2" fill="currentColor" fillOpacity="0.12" stroke="none" />
    <rect x="4" y="4.5" width="12.5" height="15" rx="2" />
    <path d="M16.5 7.5H18a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H8.5" />
    <path d="M7.5 9h5.5M7.5 12.5h5.5M7.5 16h3.2" />
  </svg>
);

/** VSRG 4-lane timing distribution / hit-error scope icon. */
export const IAnalysis = (p: P) => (
  <svg {...base} {...p}>
    <rect x="3.5" y="13" width="3.2" height="7" rx="1.2" fill="currentColor" fillOpacity="0.16" />
    <rect x="10.4" y="4.5" width="3.2" height="15.5" rx="1.2" fill="currentColor" fillOpacity="0.22" />
    <rect x="17.3" y="9.5" width="3.2" height="10.5" rx="1.2" fill="currentColor" fillOpacity="0.16" />
    <path d="M2.5 20h19" strokeOpacity="0.45" />
  </svg>
);

/** Precision calibration bullseye with cardinal micro-ticks. */
export const ITarget = (p: P) => (
  <svg {...base} {...p}>
    <circle cx="12" cy="12" r="6.8" fill="currentColor" fillOpacity="0.12" />
    <circle cx="12" cy="12" r="2.4" fill="currentColor" fillOpacity="0.26" />
    <path d="M12 2.4v2.8M12 18.8v2.8M2.4 12h2.8M18.8 12h2.8" />
  </svg>
);

export const ISettings = (p: P) => (
  <svg {...base} {...p}>
    <circle cx="12" cy="12" r="3.2" fill="currentColor" fillOpacity="0.18" />
    <path d="M19.4 13.5a7.6 7.6 0 0 0 0-3l2-1.5-2-3.4-2.3.9a7.5 7.5 0 0 0-2.6-1.5L14 2.5h-4l-.5 2.5A7.5 7.5 0 0 0 6.9 6.5l-2.3-.9-2 3.4 2 1.5a7.6 7.6 0 0 0 0 3l-2 1.5 2 3.4 2.3-.9a7.5 7.5 0 0 0 2.6 1.5l.5 2.5h4l.5-2.5a7.5 7.5 0 0 0 2.6-1.5l2.3.9 2-3.4Z" />
  </svg>
);

/** Mania 4-lane drill / falling-note receptor icon (replaces gym dumbbell). */
export const ITraining = (p: P) => (
  <svg {...base} {...p}>
    <rect x="4" y="3.5" width="16" height="17" rx="2.5" fill="currentColor" fillOpacity="0.1" />
    <path d="M8 7h2.4M13.6 10.5H16M8 13.5h2.4" strokeWidth="2.1" />
    <path d="M6.5 17.2h11" strokeOpacity="0.75" />
    <path d="M12 3.5v17" strokeOpacity="0.28" strokeWidth="1.2" />
  </svg>
);

export const IProgress = (p: P) => (
  <svg {...base} {...p}>
    <path d="M3.8 18.5 9 12.6l4 3.4 7.2-8.2V18.5Z" fill="currentColor" fillOpacity="0.12" stroke="none" />
    <path d="M3.8 18.5 9 12.6l4 3.4 7.2-8.2" />
    <path d="M15.4 7.8h4.8v4.8" />
    <circle cx="9" cy="12.6" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="13" cy="16" r="1.4" fill="currentColor" stroke="none" />
  </svg>
);

export const IFolder = (p: P) => (
  <svg {...base} {...p}>
    <path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2Z" fill="currentColor" fillOpacity="0.12" />
    <path d="M3.5 10.5h17" />
  </svg>
);

export const ISync = (p: P) => (
  <svg {...base} {...p}>
    <path d="M19.5 8.5A8 8 0 0 0 5 7.2L3.8 9" />
    <path d="M3.8 4.5V9h4.5" />
    <path d="M4.5 15.5A8 8 0 0 0 19 16.8l1.2-1.8" />
    <path d="M20.2 19.5V15h-4.5" />
  </svg>
);

export const IArrow = (p: P) => (<svg {...base} {...p}><path d="M5 12h14M13 6l6 6-6 6" /></svg>);
export const IBack = (p: P) => (<svg {...base} {...p}><path d="m15 6-6 6 6 6" /></svg>);
export const IMin = (p: P) => (<svg {...base} {...p}><path d="M5 12h14" /></svg>);
export const IMax = (p: P) => (<svg {...base} {...p}><rect x="5.5" y="5.5" width="13" height="13" rx="1.8" /></svg>);
export const IClose = (p: P) => (<svg {...base} {...p}><path d="M6 6l12 12M18 6 6 18" /></svg>);

export const ICheck = (p: P) => (<svg {...base} {...p}><path d="m5 12.5 4.5 4.5L19 7.5" /></svg>);

export const IPlay = (p: P) => (
  <svg {...base} {...p}>
    <path d="M7 5.5 19 12 7 18.5Z" fill="currentColor" fillOpacity="0.22" />
  </svg>
);

export const IPause = (p: P) => (
  <svg {...base} {...p}>
    <rect x="6.5" y="5.5" width="3.8" height="13" rx="1" fill="currentColor" fillOpacity="0.22" />
    <rect x="13.7" y="5.5" width="3.8" height="13" rx="1" fill="currentColor" fillOpacity="0.22" />
  </svg>
);

export const ISkipBack = (p: P) => (
  <svg {...base} {...p}>
    <path d="M6 6v12" />
    <path d="M18 6.5 9.5 12 18 17.5Z" fill="currentColor" fillOpacity="0.18" />
  </svg>
);

export const ISkipFwd = (p: P) => (
  <svg {...base} {...p}>
    <path d="M18 6v12" />
    <path d="M6 6.5 14.5 12 6 17.5Z" fill="currentColor" fillOpacity="0.18" />
  </svg>
);

export const ILoop = (p: P) => (
  <svg {...base} {...p}>
    <path d="M17 4.5 20 7.5 17 10.5" />
    <path d="M4 11.5V9.5a2 2 0 0 1 2-2h14" />
    <path d="M7 19.5 4 16.5 7 13.5" />
    <path d="M20 12.5v2a2 2 0 0 1-2 2H4" />
  </svg>
);

export const ISidebar = (p: P) => (
  <svg {...base} {...p}>
    <rect x="3.5" y="4.5" width="17" height="15" rx="2" fill="currentColor" fillOpacity="0.08" />
    <path d="M9 4.5v15" />
  </svg>
);

export const ISliders = (p: P) => (
  <svg {...base} {...p}>
    <path d="M4 7h16M4 12h16M4 17h16" strokeOpacity="0.45" />
    <circle cx="9" cy="7" r="2" fill="currentColor" fillOpacity="0.25" />
    <circle cx="15.5" cy="12" r="2" fill="currentColor" fillOpacity="0.25" />
    <circle cx="11" cy="17" r="2" fill="currentColor" fillOpacity="0.25" />
  </svg>
);

export const IZoomIn = (p: P) => (
  <svg {...base} {...p}>
    <circle cx="10.5" cy="10.5" r="6" fill="currentColor" fillOpacity="0.1" />
    <path d="m15 15 5 5M10.5 8v5M8 10.5h5" />
  </svg>
);

export const IZoomOut = (p: P) => (
  <svg {...base} {...p}>
    <circle cx="10.5" cy="10.5" r="6" fill="currentColor" fillOpacity="0.1" />
    <path d="m15 15 5 5M8 10.5h5" />
  </svg>
);

/** Research Lab flask / controlled experiment icon. */
export const ILab = (p: P) => (
  <svg {...base} {...p}>
    <path d="M9.5 3.5h5M10.5 3.5v5.2L5.4 17.8a2 2 0 0 0 1.75 2.95h9.7a2 2 0 0 0 1.75-2.95l-5.1-9.1V3.5" />
    <path d="M7.6 15.2h8.8l1.6 2.8a1.2 1.2 0 0 1-1.05 1.8h-9.9A1.2 1.2 0 0 1 6 18l1.6-2.8Z" fill="currentColor" fillOpacity="0.18" stroke="none" />
    <path d="M8.2 14.5h7.6" strokeOpacity="0.7" />
  </svg>
);

/** Contextual right-side inspector drawer toggle icon. */
export const IInspector = (p: P) => (
  <svg {...base} {...p}>
    <rect x="3.5" y="4.5" width="17" height="15" rx="2" fill="currentColor" fillOpacity="0.08" />
    <path d="M14.5 4.5v15" />
    <path d="M16.8 9h1.4M16.8 12h1.4" strokeOpacity="0.7" />
  </svg>
);
