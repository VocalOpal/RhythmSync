import { useState } from "react";
import { api, type ApplyQuaverSettingResult } from "../lib/api";
import { useNav } from "./ui";

export interface PendingSettingConflict {
  setting: string;
  label: string;
  value: number;
  inGamePath: string;
}

/**
 * Shown whenever the user tries to apply a Quaver config setting while Quaver is open.
 * Because Quaver reads `quaver.cfg` only on launch and overwrites it on exit
 * (`QuaverGame.Dispose -> WriteConfigFileAsync`), RhythmSync avoids silently doomed edits
 * and lets the user either cleanly restart Quaver, queue the edit for exit, or change it live in-game.
 */
export function QuaverSettingPrompt({
  conflict,
  onDone,
}: {
  conflict: PendingSettingConflict;
  onDone: () => void;
}) {
  const nav = useNav();
  const [busy, setBusy] = useState<"restart" | "queue" | null>(null);

  const run = async (mode: "restart" | "queue") => {
    setBusy(mode);
    try {
      const res: ApplyQuaverSettingResult = await api.applyQuaverSetting(conflict.setting, conflict.value, mode);
      if (res.status === "restarted") {
        nav.toast(`Restarted Quaver with ${conflict.label} applied (backup saved)!`);
      } else if (res.status === "applied") {
        nav.toast(`Applied ${conflict.label} to quaver.cfg (backup saved).`);
      } else if (res.status === "queued") {
        nav.toast(
          res.reason ??
            `Queued ${conflict.label} — it will write to quaver.cfg automatically the moment you close Quaver.`,
        );
      }
      nav.bump();
      onDone();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="callout warn small" role="status" style={{ marginTop: 10 }}>
      <div style={{ fontWeight: 600, marginBottom: 4 }}>
        Quaver is currently open — can’t hot-patch <code>quaver.cfg</code> live
      </div>
      <div className="muted" style={{ marginBottom: 8 }}>
        Quaver reads <code>quaver.cfg</code> once on startup and overwrites it when closing (no live config IPC), so editing the file while open gets wiped on exit.
        Choose how to apply <b>{conflict.label}</b>:
      </div>
      <div className="row wrap" style={{ gap: 8, marginBottom: 6 }}>
        <button className="btn primary small" disabled={busy != null} onClick={() => void run("restart")}>
          {busy === "restart" ? "Restarting Quaver…" : "Restart Quaver & apply now"}
        </button>
        <button className="btn small" disabled={busy != null} onClick={() => void run("queue")}>
          {busy === "queue" ? "Queueing…" : "Queue until Quaver closes"}
        </button>
        <button className="btn ghost small" disabled={busy != null} onClick={onDone}>
          Cancel
        </button>
      </div>
      <div className="faint" style={{ fontSize: 12 }}>
        Or change it live inside Quaver right now: <span className="mono">{conflict.inGamePath}</span>
      </div>
    </div>
  );
}
