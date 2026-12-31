import { Download } from "lucide-react";
import type { Update } from "@tauri-apps/plugin-updater";
import type { UpdateInstaller } from "../lib/useUpdateInstaller";

interface Props {
  update: Update;
  installer: UpdateInstaller;
  onSkip: () => void;
  onHide: () => void;
}

const SECONDARY =
  "rounded-lg border border-slate-300 dark:border-slate-700 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-50 cursor-pointer";
const PRIMARY =
  "inline-flex items-center gap-2 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 disabled:opacity-50 cursor-pointer";

export function UpdateModal({ update, installer, onSkip, onHide }: Props) {
  const { phase, running, error } = installer;
  const canStop = running.some((w) => w.stoppable);

  const text = {
    idle: "A new version of Easy2Backup is available. Would you like to download and install it now, or skip this version?",
    choose: canStop
      ? "Updating restarts Easy2Backup, and a backup is still running. The update can install by itself when the backup finishes. If you stop the backup, you'll need to run it again."
      : "Updating restarts Easy2Backup, and it's still busy. The update can install by itself when this finishes.",
    waiting:
      "The update will install by itself when this finishes, and Easy2Backup will restart. You can keep using the app.",
    stopping:
      "Stopping the backup. It finishes the current file first, which can take a few minutes for a large file. Then the update installs.",
    installing: "Installing the update. Easy2Backup will restart in a moment.",
  }[phase];

  const title = {
    idle: `Update Available (v${update.version})`,
    choose: canStop ? "A Backup Is Running" : "Easy2Backup Is Busy",
    waiting: `Waiting to Install v${update.version}`,
    stopping: `Stopping to Install v${update.version}`,
    installing: `Installing v${update.version}`,
  }[phase];

  const showRunning = phase === "choose" || phase === "waiting" || phase === "stopping";

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="update-title"
        className="w-full max-w-md rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-2xl space-y-4"
      >
        <div className="flex items-start gap-3">
          <div className="rounded-lg bg-blue-50 dark:bg-blue-950/50 p-2 text-blue-600 dark:text-blue-400 shrink-0">
            <Download className="h-5 w-5" />
          </div>
          <div className="min-w-0">
            <h2
              id="update-title"
              className="text-base font-semibold text-slate-900 dark:text-white"
            >
              {title}
            </h2>
            <p className="mt-1 text-sm text-slate-500 dark:text-slate-400" aria-live="polite">
              {text}
            </p>
          </div>
        </div>

        {showRunning && running.length > 0 && (
          <ul className="max-h-36 overflow-y-auto rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-50 dark:bg-slate-950 p-3 text-xs text-slate-600 dark:text-slate-300 space-y-1">
            {running.map((w, i) => (
              <li key={i} className="truncate">
                {w.label}
              </li>
            ))}
          </ul>
        )}

        {phase === "idle" && update.body && (
          <div className="max-h-36 overflow-y-auto rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-50 dark:bg-slate-950 p-3 text-xs text-slate-600 dark:text-slate-300 whitespace-pre-wrap">
            {update.body}
          </div>
        )}

        {error && (
          <p
            role="alert"
            className="rounded-lg bg-red-50 dark:bg-red-950/40 px-3 py-2 text-xs text-red-700 dark:text-red-300"
          >
            {error}
          </p>
        )}

        <div className="flex flex-wrap justify-end gap-2.5 pt-2">
          {phase === "idle" && (
            <>
              <button type="button" onClick={onSkip} className={SECONDARY}>
                Skip
              </button>
              <button
                type="button"
                onClick={() => installer.request(update)}
                className={PRIMARY}
              >
                <Download className="h-4 w-4" />
                Update
              </button>
            </>
          )}
          {phase === "choose" && (
            <>
              <button type="button" onClick={installer.cancel} className={SECONDARY}>
                Cancel
              </button>
              {canStop && (
                <button type="button" onClick={installer.stopNow} className={SECONDARY}>
                  Stop & Update Now
                </button>
              )}
              <button type="button" onClick={installer.wait} className={PRIMARY}>
                Update When Finished
              </button>
            </>
          )}
          {phase === "waiting" && (
            <>
              <button type="button" onClick={installer.cancel} className={SECONDARY}>
                Cancel Update
              </button>
              {canStop && (
                <button type="button" onClick={installer.stopNow} className={SECONDARY}>
                  Stop & Update Now
                </button>
              )}
              <button type="button" onClick={onHide} className={PRIMARY}>
                Keep Working
              </button>
            </>
          )}
          {phase === "stopping" && (
            <button type="button" onClick={installer.cancel} className={SECONDARY}>
              Cancel Update
            </button>
          )}
          {phase === "installing" && (
            <button type="button" disabled className={PRIMARY}>
              Updating...
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
