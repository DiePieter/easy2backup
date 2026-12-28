import { useState } from "react";
import { Trash2, CheckCircle2, AlertTriangle, XCircle } from "lucide-react";
import type { RunLog } from "../types/backup";
import { formatBytes, formatDate, formatDuration } from "../lib/api";

interface Props {
  logs: RunLog[];
  onClear: () => void;
}

export function LogsView({ logs, onClear }: Props) {
  const [filter, setFilter] = useState<"all" | "success" | "warning" | "failed">("all");
  const filtered = filter === "all" ? logs : logs.filter((l) => l.status === filter);

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-slate-900 dark:text-white">
            Logs & Run History
          </h1>
          <p className="text-sm text-slate-500 dark:text-slate-400">
            Inspect past backup runs, transferred bytes, durations, and warnings.
          </p>
        </div>

        <div className="flex items-center gap-2">
          <select
            value={filter}
            onChange={(e) => setFilter(e.target.value as typeof filter)}
            className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-1.5 text-sm"
          >
            <option value="all">All runs</option>
            <option value="success">Success</option>
            <option value="warning">Warnings</option>
            <option value="failed">Failed</option>
          </select>
          {logs.length > 0 && (
            <button
              onClick={onClear}
              className="inline-flex items-center gap-1.5 rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-1.5 text-sm text-slate-600 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800 cursor-pointer"
            >
              <Trash2 className="h-4 w-4" /> Clear
            </button>
          )}
        </div>
      </div>

      {filtered.length === 0 ? (
        <div className="rounded-xl border border-dashed border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-900 p-10 text-center text-sm text-slate-500 dark:text-slate-400">
          No backup logs match this filter.
        </div>
      ) : (
        <div className="space-y-3">
          {filtered.map((log) => (
            <div
              key={log.id}
              className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-xs"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  {log.status === "success" && (
                    <CheckCircle2 className="h-4 w-4 text-emerald-500" />
                  )}
                  {log.status === "warning" && (
                    <AlertTriangle className="h-4 w-4 text-amber-500" />
                  )}
                  {log.status === "failed" && (
                    <XCircle className="h-4 w-4 text-red-500" />
                  )}
                  <span className="text-sm font-semibold text-slate-900 dark:text-white">
                    {log.jobName}
                  </span>
                </div>
                <span className="text-xs text-slate-500 dark:text-slate-400">
                  {formatDate(log.startedAt)} · {formatDuration(log.durationMs)}
                </span>
              </div>

              <p className="mt-1.5 text-xs text-slate-600 dark:text-slate-300">
                {log.message}
              </p>

              <div className="mt-2 flex flex-wrap gap-4 text-[11px] text-slate-500 dark:text-slate-400">
                <span>Copied: {log.filesCopied}</span>
                <span>Skipped: {log.filesSkipped}</span>
                <span>Deleted: {log.filesDeleted}</span>
                <span>Transferred: {formatBytes(log.bytesCopied)}</span>
              </div>

              {log.details.length > 0 && (
                <ul className="mt-2.5 rounded-lg bg-slate-50 dark:bg-slate-950 p-2.5 text-[11px] font-mono text-amber-700 dark:text-amber-300 space-y-1 max-h-32 overflow-y-auto">
                  {log.details.map((d, idx) => (
                    <li key={idx}>• {d}</li>
                  ))}
                </ul>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
