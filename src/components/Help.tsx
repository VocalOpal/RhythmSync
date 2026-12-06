import { useEffect, useRef } from "react";
import { PAGE_HELP, TOUR_STEPS } from "../lib/help";
import type { Page } from "../lib/navigation";

/** Per-page help: what this area is for and how to read it. */
export function HelpDialog({ page, onClose, onStartTour }: { page: Page; onClose: () => void; onStartTour: () => void }) {
  const help = PAGE_HELP[page];
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => closeRef.current?.focus(), []);
  return (
    <div
      className="palette-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="help-title"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <div className="palette-box help-box">
        <div className="help-head">
          <div>
            <div className="eyebrow">Help</div>
            <h2 id="help-title">{help.title}</h2>
          </div>
          <button ref={closeRef} type="button" className="btn ghost small" aria-label="Close help" onClick={onClose}>
            ✕
          </button>
        </div>
        <p className="help-summary">{help.summary}</p>
        <dl className="help-list">
          {help.sections.map((s) => (
            <div key={s.heading}>
              <dt>{s.heading}</dt>
              <dd>{s.text}</dd>
            </div>
          ))}
        </dl>
        <div className="help-foot">
          <span className="faint xs">Ctrl+K jumps anywhere · Alt+1–8 switches area</span>
          <button type="button" className="btn primary small" onClick={onStartTour}>
            Take the tour
          </button>
        </div>
      </div>
    </div>
  );
}

/** One step of the guided tour, pinned to the bottom of the window while pages change behind it. */
export function TourCard({ index, onBack, onNext, onClose }: { index: number; onBack: () => void; onNext: () => void; onClose: () => void }) {
  const step = TOUR_STEPS[index];
  const last = index === TOUR_STEPS.length - 1;
  const nextRef = useRef<HTMLButtonElement>(null);
  useEffect(() => nextRef.current?.focus(), [index]);
  return (
    <div
      className="tour-card card"
      role="dialog"
      aria-modal="false"
      aria-labelledby="tour-title"
      aria-describedby="tour-body"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <div className="tour-progress" aria-hidden="true">
        {TOUR_STEPS.map((s, i) => (
          <span key={s.title} className={i <= index ? "on" : ""} />
        ))}
      </div>
      <h3 id="tour-title">{step.title}</h3>
      <p id="tour-body">{step.body}</p>
      <div className="tour-actions">
        <button type="button" className="btn ghost small" onClick={onClose}>
          {last ? "Close" : "Skip tour"}
        </button>
        <span className="grow" />
        {index > 0 && (
          <button type="button" className="btn ghost small" onClick={onBack}>
            Back
          </button>
        )}
        <button ref={nextRef} type="button" className="btn primary small" onClick={last ? onClose : onNext}>
          {last ? "Done" : "Next"}
        </button>
      </div>
      <span className="sr-only" aria-live="polite">{`Step ${index + 1} of ${TOUR_STEPS.length}`}</span>
    </div>
  );
}
