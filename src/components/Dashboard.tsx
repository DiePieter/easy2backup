import {
  Play,
  Plus,
  Pencil,
  Trash2,
  ShieldCheck,
  Lock,
  Clock,
  CheckCircle2,
  AlertTriangle,
  XCircle,
  Loader2,
  HardDrive,
  FolderOpen,
  Square,
} from "lucide-react";
import type {
  BackupJob,
  BackupProgressEvent,
  Destination,
  Snapshot,
} from "../types/backup";
import {
  DESTINATION_LABELS,
  formatBytes,
  formatDate,
  scheduleSummary,
} from "../lib/api";

interface Props {
  jobs: BackupJob[];
  destinations: Destination[];
  snapshots: Snapshot[];
  progress: Record<string, BackupProgressEvent>;
  onNewJob: () => void;
  onEditJob: (job: BackupJob) => void;
  onDeleteJob: (id: string) => void;
  onToggleJob: (id: string, enabled: boolean) => void;
  onRunJob: (id: string) => void;
  onCancelJob: (id: string) => void;
  onOpenDestinations: () => void;
}

export function Dashboard({
  jobs,
  destinations,
  snapshots,
  progress,
  onNewJob,
  onEditJob,
  onDeleteJob,
  onToggleJob,
  onRunJob,
  onCancelJob,
  onOpenDestinations,
}: Props) {
  const destMap = new Map(destinations.map((d) => [d.id, d]));
  const totalBackedUpBytes = snapshots.reduce((sum, s) => sum + s.totalBytes, 0);
  const enabledCount = jobs.filter((j) => j.enabled).length;
  const lastSuccessCount = jobs.filter((j) => j.lastStatus === "success").length;

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-slate-900 dark:text-white">
            Dashboard
          </h1>
          <p className="text-sm text-slate-500 dark:text-slate-400">
            Lightweight automated backups powered by a native Rust engine.
          </p>
        </div>
        <button
          onClick={onNewJob}
          className="inline-flex items-center gap-2 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white shadow-sm hover:bg-blue-700 transition-colors cursor-pointer"
        >
          <Plus className="h-4 w-4" />
          New Backup Job
        </button>
      </div>

      {/* Summary Cards */}
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
        <StatCard label="Scheduled Jobs" value={`${enabledCount} / ${jobs.length}`} sub="Active schedules" />
        <StatCard label="Destinations" value={String(destinations.length)} sub="Configured targets" />
        <StatCard label="Snapshots" value={String(snapshots.length)} sub="Restore points" />
        <StatCard label="Tracked Data" value={formatBytes(totalBackedUpBytes)} sub={`${lastSuccessCount} healthy`} />
      </div>

      {/* Jobs List */}
      {jobs.length === 0 ? (
        <div className="rounded-xl border border-dashed border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-900 p-10 text-center">
          <HardDrive className="mx-auto h-10 w-10 text-slate-400 mb-3" />
          <h3 className="text-base font-medium text-slate-900 dark:text-white">
            No backup jobs yet
          </h3>
          <p className="mt-1 text-sm text-slate-500 dark:text-slate-400 max-w-md mx-auto">
            {destinations.length === 0
              ? "Start by adding a backup destination (local drive, NAS, S3, SFTP, or cloud folder), then create your first backup job."
              : "Create your first backup job to start protecting your folders automatically."}
          </p>
          <div className="mt-5 flex items-center justify-center gap-3">
            {destinations.length === 0 && (
              <button
                onClick={onOpenDestinations}
                className="inline-flex items-center gap-2 rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-800 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-700 cursor-pointer"
              >
                Add Destination
              </button>
            )}
            <button
              onClick={onNewJob}
              className="inline-flex items-center gap-2 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 cursor-pointer"
            >
              <Plus className="h-4 w-4" />
              Create Backup Job
            </button>
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-1 xl:grid-cols-2 gap-4">
          {jobs.map((job) => {
            const dest = destMap.get(job.destinationId);
            const prog = progress[job.id];
            const isRunning = job.lastStatus === "running" || (prog && prog.phase !== "done");

            return (
              <div
                key={job.id}
                className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 shadow-xs flex flex-col gap-4"
              >
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <h3 className="text-base font-semibold text-slate-900 dark:text-white truncate">
                        {job.name}
                      </h3>
                      <StatusBadge status={job.lastStatus} />
                    </div>
                    <p className="mt-1 text-xs text-slate-500 dark:text-slate-400 flex items-center gap-1.5">
                      <FolderOpen className="h-3.5 w-3.5 shrink-0" />
                      <span className="truncate">
                        {job.sources.length} source{job.sources.length === 1 ? "" : "s"} →{" "}
                        {dest ? `${dest.name} (${DESTINATION_LABELS[dest.kind]})` : "Missing destination"}
                      </span>
                    </p>
                  </div>

                  <label className="relative inline-flex items-center cursor-pointer shrink-0">
                    <input
                      type="checkbox"
                      checked={job.enabled}
                      onChange={(e) => onToggleJob(job.id, e.target.checked)}
                      className="sr-only peer"
                    />
                    <div className="w-9 h-5 bg-slate-200 peer-focus:outline-none rounded-full peer dark:bg-slate-700 peer-checked:bg-blue-600 after:content-[''] after:absolute after:top-[2px] after:left-[2px] after:bg-white after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:after:translate-x-4" />
                  </label>
                </div>

                {/* Badges */}
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="rounded-md bg-slate-100 dark:bg-slate-800 px-2 py-1 font-medium text-slate-700 dark:text-slate-300 capitalize">
                    {job.mode}
                  </span>
                  <span className="inline-flex items-center gap-1 rounded-md bg-slate-100 dark:bg-slate-800 px-2 py-1 text-slate-600 dark:text-slate-300">
                    <Clock className="h-3 w-3" />
                    {scheduleSummary(job)}
                  </span>
                  {job.encrypt && (
                    <span className="inline-flex items-center gap-1 rounded-md bg-emerald-50 dark:bg-emerald-950/50 text-emerald-700 dark:text-emerald-300 px-2 py-1">
                      <Lock className="h-3 w-3" />
                      AES-256
                    </span>
                  )}
                  {job.verifyChecksums && (
                    <span className="inline-flex items-center gap-1 rounded-md bg-blue-50 dark:bg-blue-950/50 text-blue-700 dark:text-blue-300 px-2 py-1">
                      <ShieldCheck className="h-3 w-3" />
                      SHA-256
                    </span>
                  )}
                </div>

                {/* Live Progress */}
                {isRunning && prog && (
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between text-xs text-slate-500 dark:text-slate-400">
                      <span className="truncate max-w-[70%] capitalize">
                        {prog.phase}: {prog.currentFile || "preparing..."}
                      </span>
                      <span>{Math.round(prog.percent)}%</span>
                    </div>
                    <div className="h-1.5 w-full rounded-full bg-slate-100 dark:bg-slate-800 overflow-hidden">
                      <div
                        className="h-full bg-blue-600 transition-all duration-150"
                        style={{ width: `${Math.min(100, Math.max(2, prog.percent))}%` }}
                      />
                    </div>
                  </div>
                )}

                {job.lastError && (
                  <p className="text-xs text-red-600 dark:text-red-400 bg-red-50 dark:bg-red-950/30 rounded-md px-2.5 py-1.5">
                    {job.lastError}
                  </p>
                )}

                {/* Footer */}
                <div className="flex items-center justify-between border-t border-slate-100 dark:border-slate-800 pt-3 text-xs text-slate-500 dark:text-slate-400">
                  <div className="flex flex-col sm:flex-row sm:gap-4">
                    <span>Last: {formatDate(job.lastRunAt)}</span>
                    <span>Next: {job.enabled ? formatDate(job.nextRunAt) : "Paused"}</span>
                  </div>
                  <div className="flex items-center gap-1.5">
                    {isRunning ? (
                      <button
                        onClick={() => onCancelJob(job.id)}
                        className="inline-flex items-center gap-1 rounded-md bg-red-600 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-red-700 cursor-pointer"
                        title="Cancel running backup"
                      >
                        <Square className="h-3 w-3 fill-current" />
                        Cancel
                      </button>
                    ) : (
                      <button
                        onClick={() => onRunJob(job.id)}
                        className="inline-flex items-center gap-1 rounded-md bg-blue-600 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-blue-700 cursor-pointer"
                      >
                        <Play className="h-3.5 w-3.5" />
                        Run Now
                      </button>
                    )}
                    <button
                      onClick={() => onEditJob(job)}
                      className="rounded-md p-1.5 text-slate-500 hover:bg-slate-100 dark:hover:bg-slate-800 hover:text-slate-700 dark:hover:text-slate-200 cursor-pointer"
                      title="Edit Job"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                    </button>
                    <button
                      onClick={() => onDeleteJob(job.id)}
                      className="rounded-md p-1.5 text-slate-500 hover:bg-red-50 dark:hover:bg-red-950/40 hover:text-red-600 cursor-pointer"
                      title="Delete Job"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function StatCard({ label, value, sub }: { label: string; value: string; sub: string }) {
  return (
    <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-xs">
      <p className="text-xs font-medium text-slate-500 dark:text-slate-400">{label}</p>
      <p className="mt-1 text-2xl font-semibold text-slate-900 dark:text-white">{value}</p>
      <p className="mt-0.5 text-xs text-slate-400 dark:text-slate-500">{sub}</p>
    </div>
  );
}

function StatusBadge({ status }: { status: BackupJob["lastStatus"] }) {
  if (!status) return null;
  if (status === "running") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full bg-blue-50 dark:bg-blue-950/50 px-2 py-0.5 text-[11px] font-medium text-blue-700 dark:text-blue-300">
        <Loader2 className="h-3 w-3 animate-spin" /> Running
      </span>
    );
  }
  if (status === "success") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full bg-emerald-50 dark:bg-emerald-950/50 px-2 py-0.5 text-[11px] font-medium text-emerald-700 dark:text-emerald-300">
        <CheckCircle2 className="h-3 w-3" /> Healthy
      </span>
    );
  }
  if (status === "warning") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full bg-amber-50 dark:bg-amber-950/50 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300">
        <AlertTriangle className="h-3 w-3" /> Warning
      </span>
    );
  }
  return (
    <span className="inline-flex items-center gap-1 rounded-full bg-red-50 dark:bg-red-950/50 px-2 py-0.5 text-[11px] font-medium text-red-700 dark:text-red-300">
      <XCircle className="h-3 w-3" /> Failed
    </span>
  );
}
