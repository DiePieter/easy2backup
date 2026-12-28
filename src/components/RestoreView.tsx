import { useState, useMemo } from "react";
import { RotateCcw, FolderOpen, Lock, ShieldCheck, CheckCircle2, Search } from "lucide-react";
import type { RestoreResult, Snapshot } from "../types/backup";
import { api, formatBytes, formatDate } from "../lib/api";

interface Props {
  snapshots: Snapshot[];
}

export function RestoreView({ snapshots }: Props) {
  const validSnapshots = snapshots.filter(
    (s) => s.totalFiles > 0 && s.entries.length > 0
  );
  const [selectedId, setSelectedId] = useState(validSnapshots[0]?.id ?? "");
  const [targetDir, setTargetDir] = useState("");
  const [password, setPassword] = useState("");
  const [selectiveMode, setSelectiveMode] = useState(false);
  const [selectedPaths, setSelectedPaths] = useState<string[]>([]);
  const [fileQuery, setFileQuery] = useState("");
  const [restoring, setRestoring] = useState(false);
  const [result, setResult] = useState<RestoreResult | null>(null);
  const [error, setError] = useState("");

  const activeSnap =
    validSnapshots.find((s) => s.id === selectedId) ?? validSnapshots[0];

  const filteredEntries = useMemo(() => {
    if (!activeSnap) return [];
    const q = fileQuery.trim().toLowerCase();
    if (!q) return activeSnap.entries;
    return activeSnap.entries.filter((e) =>
      e.relativePath.toLowerCase().includes(q)
    );
  }, [activeSnap, fileQuery]);

  const toggleFile = (relPath: string) => {
    setSelectedPaths((prev) =>
      prev.includes(relPath)
        ? prev.filter((p) => p !== relPath)
        : [...prev, relPath]
    );
  };

  const handleBrowse = async () => {
    try {
      const folder = await api.pickFolder("Select Target Folder for Restore");
      if (folder) setTargetDir(folder);
    } catch {
      // ignore
    }
  };

  const handleRestore = async () => {
    if (!activeSnap) return;
    if (!targetDir.trim()) return setError("Please choose a target restore folder.");
    if (activeSnap.encrypted && !password.trim()) {
      return setError("This snapshot is encrypted. Enter the decryption password.");
    }
    if (selectiveMode && selectedPaths.length === 0) {
      return setError("Select at least one file to restore, or switch back to Restore all files.");
    }

    setError("");
    setResult(null);
    setRestoring(true);
    try {
      const res = await api.restoreFromSnapshot({
        snapshotId: activeSnap.id,
        targetDir: targetDir.trim(),
        password: activeSnap.encrypted ? password : null,
        selectedPaths: selectiveMode ? selectedPaths : [],
      });
      setResult(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setRestoring(false);
    }
  };

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-2xl font-semibold tracking-tight text-slate-900 dark:text-white">
          Restore Wizard
        </h1>
        <p className="text-sm text-slate-500 dark:text-slate-400">
          One-click restore with automatic decryption and SHA-256 verification.
        </p>
      </div>

      {validSnapshots.length === 0 ? (
        <div className="rounded-xl border border-dashed border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-900 p-10 text-center">
          <RotateCcw className="mx-auto h-10 w-10 text-slate-400 mb-3" />
          <p className="text-sm text-slate-500 dark:text-slate-400">
            No snapshots yet. Run a backup job to create your first restore point.
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-3 gap-5">
          {/* Snapshot List */}
          <div className="lg:col-span-2 space-y-2 max-h-[65vh] overflow-y-auto pr-1">
            {validSnapshots.map((snap) => {
              const selected = activeSnap?.id === snap.id;
              return (
                <button
                  key={snap.id}
                  onClick={() => {
                    setSelectedId(snap.id);
                    setSelectedPaths([]);
                    setFileQuery("");
                    setResult(null);
                    setError("");
                  }}
                  className={`w-full text-left rounded-xl border p-4 transition-colors cursor-pointer ${
                    selected
                      ? "border-blue-500 bg-blue-50/50 dark:bg-blue-950/20"
                      : "border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 hover:border-slate-300 dark:hover:border-slate-700"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <h3 className="text-sm font-semibold text-slate-900 dark:text-white">
                      {snap.jobName}
                    </h3>
                    <span className="text-xs text-slate-500 dark:text-slate-400">
                      {formatDate(snap.createdAt)}
                    </span>
                  </div>
                  <div className="mt-1.5 flex flex-wrap items-center gap-3 text-xs text-slate-500 dark:text-slate-400">
                    <span className="capitalize">{snap.mode}</span>
                    <span>{snap.totalFiles} files</span>
                    <span>{formatBytes(snap.totalBytes)}</span>
                    {snap.encrypted && (
                      <span className="inline-flex items-center gap-1 text-emerald-600 dark:text-emerald-400">
                        <Lock className="h-3 w-3" /> Encrypted
                      </span>
                    )}
                    {snap.verified && (
                      <span className="inline-flex items-center gap-1 text-blue-600 dark:text-blue-400">
                        <ShieldCheck className="h-3 w-3" /> Verified
                      </span>
                    )}
                  </div>
                </button>
              );
            })}
          </div>

          {/* Restore Panel */}
          <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-4 h-fit shadow-xs">
            <h2 className="text-sm font-semibold text-slate-900 dark:text-white">
              Restore Options
            </h2>

            {activeSnap && (
              <div className="text-xs text-slate-500 dark:text-slate-400 space-y-1">
                <p>
                  <strong className="text-slate-700 dark:text-slate-200">Job:</strong>{" "}
                  {activeSnap.jobName}
                </p>
                <p>
                  <strong className="text-slate-700 dark:text-slate-200">Files:</strong>{" "}
                  {activeSnap.totalFiles} ({formatBytes(activeSnap.totalBytes)})
                </p>
              </div>
            )}

            <div>
              <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                Restore To Folder
              </label>
              <div className="flex gap-2">
                <input
                  value={targetDir}
                  onChange={(e) => setTargetDir(e.target.value)}
                  placeholder="C:\Restored"
                  className="flex-1 rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-xs font-mono"
                />
                <button
                  onClick={handleBrowse}
                  className="rounded-lg border border-slate-300 dark:border-slate-700 px-2.5 py-2 hover:bg-slate-50 dark:hover:bg-slate-800 cursor-pointer"
                  title="Browse"
                >
                  <FolderOpen className="h-4 w-4" />
                </button>
              </div>
            </div>

            {activeSnap?.encrypted && (
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Decryption Password
                </label>
                <input
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="Enter backup password"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
            )}

            {activeSnap && (
              <div className="space-y-2 border-t border-slate-100 dark:border-slate-800 pt-3">
                <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-slate-300 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={selectiveMode}
                    onChange={(e) => setSelectiveMode(e.target.checked)}
                    className="rounded accent-blue-600"
                  />
                  Select specific files to restore
                </label>

                {selectiveMode && (
                  <div className="space-y-2">
                    <div className="relative">
                      <Search className="h-3.5 w-3.5 text-slate-400 absolute left-2.5 top-2.5" />
                      <input
                        value={fileQuery}
                        onChange={(e) => setFileQuery(e.target.value)}
                        placeholder="Filter files..."
                        className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 pl-8 pr-3 py-1.5 text-xs"
                      />
                    </div>
                    <div className="flex items-center justify-between text-[11px] text-slate-500">
                      <span>{selectedPaths.length} selected</span>
                      <div className="flex gap-2">
                        <button
                          type="button"
                          onClick={() =>
                            setSelectedPaths(filteredEntries.map((e) => e.relativePath))
                          }
                          className="text-blue-600 hover:underline cursor-pointer"
                        >
                          Select all
                        </button>
                        <button
                          type="button"
                          onClick={() => setSelectedPaths([])}
                          className="text-slate-500 hover:underline cursor-pointer"
                        >
                          Clear
                        </button>
                      </div>
                    </div>
                    <div className="max-h-44 overflow-y-auto rounded-lg border border-slate-200 dark:border-slate-800 divide-y divide-slate-100 dark:divide-slate-800">
                      {filteredEntries.map((entry) => (
                        <label
                          key={entry.relativePath}
                          className="flex items-center justify-between gap-2 px-2.5 py-1.5 text-[11px] hover:bg-slate-50 dark:hover:bg-slate-800/50 cursor-pointer"
                        >
                          <span className="flex items-center gap-2 min-w-0">
                            <input
                              type="checkbox"
                              checked={selectedPaths.includes(entry.relativePath)}
                              onChange={() => toggleFile(entry.relativePath)}
                              className="rounded accent-blue-600 shrink-0"
                            />
                            <span className="truncate font-mono text-slate-700 dark:text-slate-300">
                              {entry.relativePath}
                            </span>
                          </span>
                          <span className="text-slate-400 shrink-0">
                            {formatBytes(entry.size)}
                          </span>
                        </label>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            )}

            {error && (
              <p className="text-xs text-red-600 dark:text-red-400 bg-red-50 dark:bg-red-950/30 rounded-md px-3 py-2">
                {error}
              </p>
            )}

            {result && (
              <div className="rounded-lg bg-emerald-50 dark:bg-emerald-950/40 p-3 text-xs text-emerald-700 dark:text-emerald-300 space-y-1">
                <p className="font-medium flex items-center gap-1.5">
                  <CheckCircle2 className="h-4 w-4" /> Restore complete!
                </p>
                <p>
                  {result.restoredFiles} file(s) restored ({formatBytes(result.restoredBytes)}).{" "}
                  {result.verifiedFiles} verified by SHA-256.
                </p>
                {result.warnings.length > 0 && (
                  <p className="text-amber-600 dark:text-amber-400">
                    {result.warnings.length} warning(s) occurred.
                  </p>
                )}
              </div>
            )}

            <button
              onClick={handleRestore}
              disabled={restoring || !activeSnap}
              className="w-full inline-flex items-center justify-center gap-2 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 disabled:opacity-50 cursor-pointer"
            >
              <RotateCcw className="h-4 w-4" />
              {restoring ? "Restoring..." : "Restore Snapshot"}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
