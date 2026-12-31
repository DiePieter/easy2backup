import { useEffect, useState } from "react";
import { X, FolderPlus, Trash2 } from "lucide-react";
import type {
  BackupJob,
  BackupMode,
  Destination,
  ScheduleKind,
} from "../types/backup";
import { api, DESTINATION_LABELS } from "../lib/api";

interface Props {
  initialJob: BackupJob | null;
  destinations: Destination[];
  onClose: () => void;
  onSave: (job: BackupJob) => Promise<void>;
}

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

export function JobEditorModal({ initialJob, destinations, onClose, onSave }: Props) {
  const [name, setName] = useState(initialJob?.name ?? "");
  const [sources, setSources] = useState<string[]>(initialJob?.sources ?? []);
  const [destinationId, setDestinationId] = useState(
    initialJob?.destinationId ?? destinations[0]?.id ?? ""
  );
  const [mode, setMode] = useState<BackupMode>(initialJob?.mode ?? "incremental");
  const [scheduleKind, setScheduleKind] = useState<ScheduleKind>(
    initialJob?.schedule.kind ?? "daily"
  );
  const [intervalMinutes, setIntervalMinutes] = useState(
    initialJob?.schedule.intervalMinutes ?? 60
  );
  const [timeOfDay, setTimeOfDay] = useState(initialJob?.schedule.timeOfDay ?? "02:00");
  const [daysOfWeek, setDaysOfWeek] = useState<number[]>(
    initialJob?.schedule.daysOfWeek?.length ? initialJob.schedule.daysOfWeek : [1, 3, 5]
  );
  const [dayOfMonth, setDayOfMonth] = useState(initialJob?.schedule.dayOfMonth ?? 1);
  const [runOnMissed, setRunOnMissed] = useState(initialJob?.schedule.runOnMissed ?? true);
  const [keepLastN, setKeepLastN] = useState(initialJob?.retention.keepLastN ?? 10);
  const [keepDays, setKeepDays] = useState(initialJob?.retention.keepDays ?? 30);
  const [exclusionsText, setExclusionsText] = useState(
    (initialJob?.exclusions ?? []).join("\n")
  );
  const [encrypt, setEncrypt] = useState(initialJob?.encrypt ?? false);
  const [encryptionPassword, setEncryptionPassword] = useState(
    initialJob?.encryptionPassword ?? ""
  );
  const [verifyChecksums, setVerifyChecksums] = useState(
    initialJob?.verifyChecksums ?? true
  );
  const [useShadowCopy, setUseShadowCopy] = useState(initialJob?.useShadowCopy ?? false);
  // null while unknown, so the install prompt does not flash
  const [helperInstalled, setHelperInstalled] = useState<boolean | null>(null);
  const [installingHelper, setInstallingHelper] = useState(false);
  const [helperError, setHelperError] = useState("");
  const [manualSource, setManualSource] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  const usesTimeOfDay =
    scheduleKind === "daily" || scheduleKind === "weekly" || scheduleKind === "monthly";
  // Retention by age can delete monthly backups much sooner than people expect
  const monthlyBackupsKept = Math.min(Math.floor(keepDays / 31) + 1, keepLastN || Infinity);

  useEffect(() => {
    api.snapshotHelperInstalled().then(setHelperInstalled, () => setHelperInstalled(null));
  }, []);

  const handleInstallHelper = async () => {
    setInstallingHelper(true);
    setHelperError("");
    try {
      await api.installSnapshotHelper();
      setHelperInstalled(true);
    } catch (err) {
      setHelperError(String(err));
    } finally {
      setInstallingHelper(false);
    }
  };

  const handleAddFolder = async () => {
    try {
      const folder = await api.pickFolder("Select Source Folder to Back Up");
      if (folder && !sources.includes(folder)) {
        setSources([...sources, folder]);
      }
    } catch {
      // ignore if dialog unavailable
    }
  };

  const handleAddManualSource = () => {
    const trimmed = manualSource.trim();
    if (trimmed && !sources.includes(trimmed)) {
      setSources([...sources, trimmed]);
      setManualSource("");
    }
  };

  const toggleDay = (d: number) => {
    setDaysOfWeek((prev) =>
      prev.includes(d) ? prev.filter((x) => x !== d) : [...prev, d].sort()
    );
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError("Please give this backup job a name.");
    if (sources.length === 0) return setError("Add at least one source folder.");
    if (!destinationId) return setError("Select a destination first.");
    if (encrypt && !initialJob?.encrypt && !encryptionPassword.trim()) {
      return setError("Enter an encryption password or disable AES-256 encryption.");
    }

    setError("");
    setSaving(true);
    try {
      await onSave({
        id: initialJob?.id ?? "",
        name: name.trim(),
        enabled: initialJob?.enabled ?? true,
        sources,
        destinationId,
        mode,
        schedule: {
          kind: scheduleKind,
          intervalMinutes: scheduleKind === "interval" ? Number(intervalMinutes) || 60 : null,
          timeOfDay: usesTimeOfDay ? timeOfDay : null,
          daysOfWeek: scheduleKind === "weekly" ? daysOfWeek : [],
          dayOfMonth: scheduleKind === "monthly" ? dayOfMonth : null,
          runOnMissed,
        },
        retention: {
          keepLastN: mode === "snapshot" ? Number(keepLastN) || null : null,
          keepDays: mode === "snapshot" ? Number(keepDays) || null : null,
        },
        exclusions: exclusionsText
          .split("\n")
          .map((l) => l.trim())
          .filter(Boolean),
        encrypt,
        encryptionPassword: encrypt && encryptionPassword.trim() ? encryptionPassword : null,
        verifyChecksums,
        useShadowCopy,
        lastRunAt: initialJob?.lastRunAt ?? null,
        lastStatus: initialJob?.lastStatus ?? null,
        lastError: initialJob?.lastError ?? null,
        nextRunAt: initialJob?.nextRunAt ?? null,
        createdAt: initialJob?.createdAt ?? new Date().toISOString(),
      });
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4">
      <div className="w-full max-w-2xl max-h-[90vh] overflow-y-auto rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 shadow-2xl">
        <div className="sticky top-0 flex items-center justify-between border-b border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 px-6 py-4 z-10">
          <h2 className="text-lg font-semibold text-slate-900 dark:text-white">
            {initialJob ? "Edit Backup Job" : "New Backup Job"}
          </h2>
          <button
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
          >
            <X className="h-5 w-5" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="p-6 space-y-5">
          {error && (
            <div className="rounded-lg bg-red-50 dark:bg-red-950/40 border border-red-200 dark:border-red-900 px-4 py-2.5 text-sm text-red-700 dark:text-red-300">
              {error}
            </div>
          )}

          {/* Name */}
          <div>
            <label className="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1.5">
              Job Name
            </label>
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="e.g. Documents & Photos"
              className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-blue-500"
            />
          </div>

          {/* Sources */}
          <div>
            <div className="flex items-center justify-between mb-1.5">
              <label className="text-sm font-medium text-slate-700 dark:text-slate-300">
                Source Folders
              </label>
              <button
                type="button"
                onClick={handleAddFolder}
                className="inline-flex items-center gap-1.5 text-xs font-medium text-blue-600 hover:text-blue-700 cursor-pointer"
              >
                <FolderPlus className="h-3.5 w-3.5" /> Browse Folder
              </button>
            </div>
            <div className="flex gap-2 mb-2">
              <input
                value={manualSource}
                onChange={(e) => setManualSource(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    handleAddManualSource();
                  }
                }}
                placeholder="Or paste folder path (e.g. C:\Users\You\Documents)"
                className="flex-1 rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm focus:outline-none focus:ring-2 focus:ring-blue-500"
              />
              <button
                type="button"
                onClick={handleAddManualSource}
                className="rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-1.5 text-xs font-medium hover:bg-slate-50 dark:hover:bg-slate-800 cursor-pointer"
              >
                Add
              </button>
            </div>
            {sources.length > 0 && (
              <ul className="space-y-1.5">
                {sources.map((src) => (
                  <li
                    key={src}
                    className="flex items-center justify-between rounded-lg bg-slate-50 dark:bg-slate-800/60 px-3 py-1.5 text-xs text-slate-700 dark:text-slate-300"
                  >
                    <span className="truncate font-mono">{src}</span>
                    <button
                      type="button"
                      onClick={() => setSources(sources.filter((s) => s !== src))}
                      className="text-slate-400 hover:text-red-500 ml-2 cursor-pointer"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>

          {/* Destination & Mode */}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
            <div>
              <label className="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1.5">
                Destination
              </label>
              <select
                value={destinationId}
                onChange={(e) => setDestinationId(e.target.value)}
                className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-blue-500"
              >
                {destinations.length === 0 && (
                  <option value="">No destinations configured</option>
                )}
                {destinations.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.name} ({DESTINATION_LABELS[d.kind]})
                  </option>
                ))}
              </select>
            </div>

            <div>
              <label className="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1.5">
                Backup Mode
              </label>
              <select
                value={mode}
                onChange={(e) => setMode(e.target.value as BackupMode)}
                className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-blue-500"
              >
                <option value="incremental">Incremental (only changed files)</option>
                <option value="mirror">Mirror (1:1 sync, deletes removed files)</option>
                <option value="snapshot">Versioned Snapshots (with retention)</option>
              </select>
            </div>
          </div>

          {/* Retention (Snapshot mode) */}
          {mode === "snapshot" && (
            <div className="grid grid-cols-2 gap-4 rounded-xl bg-slate-50 dark:bg-slate-800/40 p-4 border border-slate-200 dark:border-slate-800">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Keep Last N Snapshots
                </label>
                <input
                  type="number"
                  min={1}
                  value={keepLastN}
                  onChange={(e) => setKeepLastN(Number(e.target.value))}
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Keep for X Days
                </label>
                <input
                  type="number"
                  min={1}
                  value={keepDays}
                  onChange={(e) => setKeepDays(Number(e.target.value))}
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                />
              </div>
            </div>
          )}

          {/* Schedule */}
          <div className="space-y-3 rounded-xl bg-slate-50 dark:bg-slate-800/40 p-4 border border-slate-200 dark:border-slate-800">
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Schedule
                </label>
                <select
                  value={scheduleKind}
                  onChange={(e) => setScheduleKind(e.target.value as ScheduleKind)}
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                >
                  <option value="daily">Daily</option>
                  <option value="weekly">Weekly</option>
                  <option value="monthly">Monthly</option>
                  <option value="interval">Every X minutes</option>
                  <option value="manual">Manual only</option>
                </select>
              </div>

              {scheduleKind === "interval" && (
                <div>
                  <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                    Interval (minutes)
                  </label>
                  <input
                    type="number"
                    min={5}
                    value={intervalMinutes}
                    onChange={(e) => setIntervalMinutes(Number(e.target.value))}
                    className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                  />
                </div>
              )}

              {usesTimeOfDay && (
                <div>
                  <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                    Time (local 24h)
                  </label>
                  <input
                    type="time"
                    value={timeOfDay}
                    onChange={(e) => setTimeOfDay(e.target.value)}
                    className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                  />
                </div>
              )}
            </div>

            {scheduleKind === "weekly" && (
              <div className="flex flex-wrap gap-1.5">
                {WEEKDAYS.map((label, idx) => (
                  <button
                    key={label}
                    type="button"
                    onClick={() => toggleDay(idx)}
                    className={`rounded-md px-2.5 py-1 text-xs font-medium cursor-pointer transition-colors ${
                      daysOfWeek.includes(idx)
                        ? "bg-blue-600 text-white"
                        : "bg-white dark:bg-slate-900 border border-slate-300 dark:border-slate-700 text-slate-600 dark:text-slate-300"
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
            )}

            {scheduleKind === "monthly" && (
              <div>
                <label
                  htmlFor="day-of-month"
                  className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1"
                >
                  Day of the month
                </label>
                <select
                  id="day-of-month"
                  value={dayOfMonth}
                  onChange={(e) => setDayOfMonth(Number(e.target.value))}
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                >
                  {Array.from({ length: 30 }, (_, i) => i + 1).map((d) => (
                    <option key={d} value={d}>
                      {d}
                    </option>
                  ))}
                  <option value={31}>Last day of the month</option>
                </select>
                {(dayOfMonth === 29 || dayOfMonth === 30) && (
                  <p className="mt-1 text-xs text-slate-500 dark:text-slate-400">
                    In shorter months it runs on the last day.
                  </p>
                )}
                {mode === "snapshot" && keepDays > 0 && monthlyBackupsKept < 3 && (
                  <p className="mt-2 rounded-lg border border-amber-200 dark:border-amber-900 bg-amber-50 dark:bg-amber-950/40 px-3 py-2 text-xs text-amber-800 dark:text-amber-200">
                    With the retention settings above, only about {monthlyBackupsKept} monthly{" "}
                    {monthlyBackupsKept === 1 ? "backup is" : "backups are"} kept. To keep about a
                    year, set "Keep Last N Snapshots" to 12 and "Keep for X Days" to 366.
                  </p>
                )}
              </div>
            )}

            {scheduleKind !== "manual" && (
              <label className="inline-flex items-center gap-2 text-xs text-slate-600 dark:text-slate-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={runOnMissed}
                  onChange={(e) => setRunOnMissed(e.target.checked)}
                  className="rounded accent-blue-600"
                />
                Run on missed schedule (catch up if PC was asleep or off)
              </label>
            )}
          </div>

          {/* Security & Integrity */}
          <div className="space-y-3">
            <label className="flex items-start gap-2 text-sm text-slate-700 dark:text-slate-300 cursor-pointer">
              <input
                type="checkbox"
                checked={useShadowCopy}
                onChange={(e) => setUseShadowCopy(e.target.checked)}
                className="mt-0.5 rounded accent-blue-600"
              />
              <span>
                Copy files safely while they're in use (Windows snapshot)
                <span className="block text-xs text-slate-500 dark:text-slate-400">
                  Copies everything as it was at one moment. Recommended for Pastel and other
                  databases. Works for folders on this PC, not network drives.
                </span>
              </span>
            </label>

            {useShadowCopy && helperInstalled === false && (
              <div className="rounded-lg border border-amber-200 dark:border-amber-900 bg-amber-50 dark:bg-amber-950/40 px-4 py-3 text-xs text-amber-800 dark:text-amber-200 space-y-2">
                <p>
                  Snapshots need a small helper. Windows asks for administrator approval once.
                  Until it's installed, files are copied the normal way and each backup shows a
                  warning.
                </p>
                <button
                  type="button"
                  onClick={handleInstallHelper}
                  disabled={installingHelper}
                  className="rounded-md bg-blue-600 px-3 py-1.5 font-medium text-white hover:bg-blue-700 disabled:opacity-50 cursor-pointer"
                >
                  {installingHelper ? "Installing..." : "Install Snapshot Helper"}
                </button>
                {helperError && (
                  <p role="alert" className="text-red-700 dark:text-red-300">
                    {helperError}
                  </p>
                )}
              </div>
            )}

            <label className="flex items-center gap-2 text-sm text-slate-700 dark:text-slate-300 cursor-pointer">
              <input
                type="checkbox"
                checked={verifyChecksums}
                onChange={(e) => setVerifyChecksums(e.target.checked)}
                className="rounded accent-blue-600"
              />
              Verify file integrity with SHA-256 checksums
            </label>

            <label className="flex items-center gap-2 text-sm text-slate-700 dark:text-slate-300 cursor-pointer">
              <input
                type="checkbox"
                checked={encrypt}
                onChange={(e) => setEncrypt(e.target.checked)}
                className="rounded accent-blue-600"
              />
              Encrypt backed-up files with AES-256-GCM (password protected)
            </label>

            {encrypt && (
              <input
                type="password"
                value={encryptionPassword}
                onChange={(e) => setEncryptionPassword(e.target.value)}
                placeholder={
                  initialJob?.encrypt
                    ? "Leave blank to keep saved password in OS keyring"
                    : "Encryption password (stored securely in OS keyring)"
                }
                className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm focus:outline-none focus:ring-2 focus:ring-blue-500"
              />
            )}
          </div>

          {/* Exclusions */}
          <div>
            <label className="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1.5">
              Extra Exclusion Patterns (one per line)
            </label>
            <textarea
              rows={3}
              value={exclusionsText}
              onChange={(e) => setExclusionsText(e.target.value)}
              placeholder={"*.log\ncache/**\nbuild/**"}
              className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-xs font-mono focus:outline-none focus:ring-2 focus:ring-blue-500"
            />
          </div>

          {/* Actions */}
          <div className="flex justify-end gap-3 border-t border-slate-200 dark:border-slate-800 pt-4">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-slate-300 dark:border-slate-700 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800 cursor-pointer"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={saving}
              className="rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 disabled:opacity-50 cursor-pointer"
            >
              {saving ? "Saving..." : initialJob ? "Save Changes" : "Create Job"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
