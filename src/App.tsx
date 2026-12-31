import { useEffect, useRef, useState, useCallback } from "react";
import {
  LayoutDashboard,
  HardDrive,
  RotateCcw,
  ScrollText,
  Settings,
  Shield,
  Lock,
  Download,
} from "lucide-react";
import type { Update } from "@tauri-apps/plugin-updater";
import type {
  AppSettings,
  AppStateData,
  BackupJob,
  BackupProgressEvent,
  Destination,
} from "./types/backup";
import { api } from "./lib/api";
import { useUpdateInstaller } from "./lib/useUpdateInstaller";
import { Dashboard } from "./components/Dashboard";
import { DestinationsView } from "./components/DestinationsView";
import { RestoreView } from "./components/RestoreView";
import { LogsView } from "./components/LogsView";
import { SettingsView } from "./components/SettingsView";
import { JobEditorModal } from "./components/JobEditorModal";
import { UpdateModal } from "./components/UpdateModal";
import { LockScreen } from "./components/LockScreen";

type NavTab = "dashboard" | "destinations" | "restore" | "logs" | "settings";

const EMPTY_STATE: AppStateData = {
  destinations: [],
  jobs: [],
  snapshots: [],
  logs: [],
  settings: {
    theme: "system",
    startWithOs: false,
    minimizeToTray: true,
    showNotifications: true,
    runMissedOnStartup: true,
    appLockEnabled: false,
    appLockScope: "app",
    autoCheckUpdates: true,
    skippedUpdateVersion: null,
    updateManifestUrl: "",
    email: {
      enabled: false,
      smtpHost: "",
      smtpPort: 587,
      security: "starttls",
      username: "",
      fromEmail: "",
      fromName: "Easy2Backup",
      recipients: [],
      notifyOnSuccess: false,
      notifyOnWarning: true,
      notifyOnFailed: true,
      jobFilterMode: "all",
      selectedJobIds: [],
    },
    defaultExclusions: [],
  },
};

export default function App() {
  const [tab, setTab] = useState<NavTab>("dashboard");
  const [state, setState] = useState<AppStateData>(EMPTY_STATE);
  const [progress, setProgress] = useState<Record<string, BackupProgressEvent>>({});
  const [editingJob, setEditingJob] = useState<BackupJob | null>(null);
  const [jobModalOpen, setJobModalOpen] = useState(false);
  const [noDestModalOpen, setNoDestModalOpen] = useState(false);
  const [unlocked, setUnlocked] = useState(false);
  const [availableUpdate, setAvailableUpdate] = useState<Update | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const installer = useUpdateInstaller();
  const updatePhaseRef = useRef(installer.phase);
  updatePhaseRef.current = installer.phase;

  const refreshState = useCallback(async () => {
    try {
      const next = await api.getState();
      setState(next);
    } catch {
      // Running in plain browser preview without Tauri backend
    }
  }, []);

  useEffect(() => {
    refreshState();
    let unlistenState: (() => void) | undefined;
    let unlistenProg: (() => void) | undefined;

    api
      .onStateChanged(() => {
        refreshState();
      })
      .then((fn) => {
        unlistenState = fn;
      })
      .catch(() => {});

    api
      .onProgress((evt) => {
        setProgress((prev) => ({ ...prev, [evt.jobId]: evt }));
      })
      .then((fn) => {
        unlistenProg = fn;
      })
      .catch(() => {});

    return () => {
      unlistenState?.();
      unlistenProg?.();
    };
  }, [refreshState]);

  // Auto check for updates on startup and prompt user with Update / Skip popup
  useEffect(() => {
    if (!state.settings.autoCheckUpdates) return;
    const timer = setTimeout(() => {
      api.checkForUpdates().then((u) => {
        // Leave an update that is already waiting or installing alone.
        if (updatePhaseRef.current !== "idle") return;
        if (u && u.version !== state.settings.skippedUpdateVersion) {
          setAvailableUpdate(u);
          setUpdateModalOpen(true);
        }
      });
    }, 4000);
    return () => clearTimeout(timer);
  }, [state.settings.autoCheckUpdates, state.settings.skippedUpdateVersion]);

  // Apply light/dark/system theme
  useEffect(() => {
    const root = document.documentElement;
    const apply = () => {
      const t = state.settings.theme;
      const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
      const isDark = t === "dark" || (t === "system" && prefersDark);
      root.classList.toggle("dark", isDark);
    };
    apply();
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [state.settings.theme]);

  const handleSaveJob = async (job: BackupJob) => {
    await api.saveJob(job);
    await refreshState();
  };

  const handleDeleteJob = async (id: string) => {
    await api.deleteJob(id);
    await refreshState();
  };

  const handleToggleJob = async (id: string, enabled: boolean) => {
    await api.toggleJob(id, enabled);
    await refreshState();
  };

  const handleRunJob = async (id: string) => {
    await api.runJobNow(id);
    await refreshState();
  };

  const handleCancelJob = async (id: string) => {
    await api.cancelJob(id);
  };

  const handleSaveDestination = async (dest: Destination) => {
    await api.saveDestination(dest);
    await refreshState();
  };

  const handleDeleteDestination = async (id: string) => {
    await api.deleteDestination(id);
    await refreshState();
  };

  const handleSaveSettings = async (settings: AppSettings) => {
    await api.saveSettings(settings);
    await api.setAutostart(settings.startWithOs);
    await refreshState();
  };

  const handleInstallUpdate = (update: Update) => {
    setAvailableUpdate(update);
    setUpdateModalOpen(true);
    if (installer.phase === "idle") installer.request(update);
  };

  const handleSkipUpdate = async () => {
    const skippedUpdateVersion = availableUpdate?.version;
    setUpdateModalOpen(false);
    try {
      await handleSaveSettings({ ...state.settings, skippedUpdateVersion });
    } catch {
      // Closing still respects skip for this session
    }
  };

  const handleClearLogs = async () => {
    await api.clearLogs();
    await refreshState();
  };

  const navItems: { id: NavTab; label: string; icon: React.ReactNode }[] = [
    { id: "dashboard", label: "Dashboard", icon: <LayoutDashboard className="h-4 w-4" /> },
    { id: "destinations", label: "Destinations", icon: <HardDrive className="h-4 w-4" /> },
    { id: "restore", label: "Restore", icon: <RotateCcw className="h-4 w-4" /> },
    { id: "logs", label: "Logs", icon: <ScrollText className="h-4 w-4" /> },
    { id: "settings", label: "Settings", icon: <Settings className="h-4 w-4" /> },
  ];

  const isLocked = state.settings.appLockEnabled && !unlocked;
  if (isLocked && state.settings.appLockScope !== "settings") {
    return <LockScreen fullScreen onUnlock={() => setUnlocked(true)} />;
  }

  return (
    <div className="flex h-screen w-screen bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100">
      {/* Sidebar */}
      <aside className="w-56 shrink-0 border-r border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 flex flex-col">
        <div className="flex items-center gap-2.5 px-5 py-5 border-b border-slate-100 dark:border-slate-800">
          <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-blue-600 text-white shadow-sm">
            <Shield className="h-4 w-4" />
          </div>
          <div>
            <p className="text-sm font-bold leading-tight tracking-tight">Easy2Backup</p>
            <p className="text-[10px] text-slate-400">v0.1.7 · Rust Engine</p>
          </div>
        </div>

        <nav className="flex-1 p-3 space-y-1">
          {navItems.map((item) => (
            <button
              key={item.id}
              onClick={() => setTab(item.id)}
              className={`w-full flex items-center gap-2.5 rounded-lg px-3 py-2 text-sm font-medium transition-colors cursor-pointer ${
                tab === item.id
                  ? "bg-blue-50 dark:bg-blue-950/60 text-blue-700 dark:text-blue-300"
                  : "text-slate-600 dark:text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-800 hover:text-slate-900 dark:hover:text-slate-200"
              }`}
            >
              {item.icon}
              {item.label}
            </button>
          ))}
        </nav>

        <div className="border-t border-slate-100 dark:border-slate-800 p-4 text-[11px] text-slate-400 space-y-2">
          <div>
            <p className="flex items-center gap-1.5">
              <span className="h-2 w-2 rounded-full bg-emerald-500 inline-block" />
              Scheduler active
            </p>
            <p className="mt-1">
              {state.jobs.filter((j) => j.enabled).length} active job(s)
            </p>
          </div>
          {!updateModalOpen && installer.phase !== "idle" && (
            <button
              onClick={() => setUpdateModalOpen(true)}
              className="w-full inline-flex items-center justify-center gap-1.5 rounded-md border border-blue-200 dark:border-blue-900 bg-blue-50 dark:bg-blue-950/40 px-2 py-1.5 text-xs font-medium text-blue-700 dark:text-blue-300 hover:bg-blue-100 dark:hover:bg-blue-950 cursor-pointer"
            >
              <Download className="h-3.5 w-3.5 shrink-0" /> Update waiting for backup
            </button>
          )}
          {state.settings.appLockEnabled && unlocked && (
            <button
              onClick={() => setUnlocked(false)}
              className="w-full inline-flex items-center justify-center gap-1.5 rounded-md border border-slate-200 dark:border-slate-700 py-1.5 text-xs font-medium text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
            >
              <Lock className="h-3.5 w-3.5" /> Lock Now
            </button>
          )}
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 overflow-y-auto p-6 lg:p-8">
        {tab === "dashboard" && (
          <Dashboard
            jobs={state.jobs}
            destinations={state.destinations}
            snapshots={state.snapshots}
            progress={progress}
            onNewJob={() => {
              if (state.destinations.length === 0) {
                setNoDestModalOpen(true);
                return;
              }
              setEditingJob(null);
              setJobModalOpen(true);
            }}
            onEditJob={(job) => {
              setEditingJob(job);
              setJobModalOpen(true);
            }}
            onDeleteJob={handleDeleteJob}
            onToggleJob={handleToggleJob}
            onRunJob={handleRunJob}
            onCancelJob={handleCancelJob}
            onOpenDestinations={() => setTab("destinations")}
          />
        )}
        {tab === "destinations" && (
          <DestinationsView
            destinations={state.destinations}
            onSave={handleSaveDestination}
            onDelete={handleDeleteDestination}
          />
        )}
        {tab === "restore" && <RestoreView snapshots={state.snapshots} />}
        {tab === "logs" && <LogsView logs={state.logs} onClear={handleClearLogs} />}
        {tab === "settings" &&
          (isLocked && state.settings.appLockScope === "settings" ? (
            <LockScreen
              fullScreen={false}
              title="Settings Are Locked"
              subtitle="Enter your password to view or change Easy2Backup settings."
              onUnlock={() => setUnlocked(true)}
            />
          ) : (
            <SettingsView
              settings={state.settings}
              jobs={state.jobs}
              onSave={handleSaveSettings}
              onLockUpdated={refreshState}
              onInstallUpdate={handleInstallUpdate}
            />
          ))}
      </main>

      {jobModalOpen && (
        <JobEditorModal
          initialJob={editingJob}
          destinations={state.destinations}
          onClose={() => setJobModalOpen(false)}
          onSave={handleSaveJob}
        />
      )}

      {noDestModalOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4">
          <div className="w-full max-w-md rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-2xl space-y-4">
            <div className="flex items-start gap-3">
              <div className="rounded-lg bg-amber-50 dark:bg-amber-950/50 p-2 text-amber-600 dark:text-amber-400 shrink-0">
                <HardDrive className="h-5 w-5" />
              </div>
              <div>
                <h2 className="text-base font-semibold text-slate-900 dark:text-white">
                  No Backup Destinations Set Up
                </h2>
                <p className="mt-1 text-sm text-slate-500 dark:text-slate-400">
                  Before creating a backup job, please add at least one backup destination
                  (such as a local folder, USB drive, NAS/SMB share, S3 bucket, SFTP server, or cloud drive).
                </p>
              </div>
            </div>
            <div className="flex justify-end gap-2.5 pt-2">
              <button
                onClick={() => setNoDestModalOpen(false)}
                className="rounded-lg border border-slate-300 dark:border-slate-700 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800 cursor-pointer"
              >
                Cancel
              </button>
              <button
                onClick={() => {
                  setNoDestModalOpen(false);
                  setTab("destinations");
                }}
                className="rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 cursor-pointer"
              >
                Go to Destinations
              </button>
            </div>
          </div>
        </div>
      )}
      {updateModalOpen && availableUpdate && (
        <UpdateModal
          update={availableUpdate}
          installer={installer}
          onSkip={handleSkipUpdate}
          onHide={() => setUpdateModalOpen(false)}
        />
      )}
    </div>
  );
}
