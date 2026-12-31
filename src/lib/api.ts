import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { disable as disableAutostart, enable as enableAutostart } from "@tauri-apps/plugin-autostart";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import type {
  AppSettings,
  AppStateData,
  BackupJob,
  BackupProgressEvent,
  CloudDetectionResult,
  ConnectionTestResult,
  Destination,
  EmailSettings,
  RestoreRequest,
  RestoreResult,
  RunLog,
  RunningWork,
  UpdateCheckResult,
} from "../types/backup";

export const api = {
  getState: () => invoke<AppStateData>("get_state"),
  saveDestination: (destination: Destination) =>
    invoke<Destination>("save_destination", { destination }),
  deleteDestination: (id: string) => invoke<void>("delete_destination", { id }),
  testDestination: (destination: Destination) =>
    invoke<ConnectionTestResult>("test_destination", { destination }),
  detectCloudFolders: () => invoke<CloudDetectionResult[]>("detect_cloud_folders"),
  saveJob: (job: BackupJob) => invoke<BackupJob>("save_job", { job }),
  deleteJob: (id: string) => invoke<void>("delete_job", { id }),
  toggleJob: (id: string, enabled: boolean) =>
    invoke<void>("toggle_job", { id, enabled }),
  runJobNow: (id: string) => invoke<RunLog>("run_job_now", { id }),
  cancelJob: (id: string) => invoke<boolean>("cancel_job", { id }),
  runningWork: () => invoke<RunningWork[]>("running_work"),
  cancelAllBackups: () => invoke<void>("cancel_all_backups"),
  beginUpdate: () => invoke<boolean>("begin_update"),
  endUpdate: () => invoke<void>("end_update"),
  restoreFromSnapshot: (request: RestoreRequest) =>
    invoke<RestoreResult>("restore_from_snapshot", { request }),
  saveSettings: (settings: AppSettings) =>
    invoke<AppSettings>("save_settings", { settings }),
  clearLogs: () => invoke<void>("clear_logs"),
  verifyAppLock: (password: string) =>
    invoke<boolean>("verify_app_lock", { password }),
  quitApp: (password: string) => invoke<void>("quit_app", { password }),
  setAppLock: (params: {
    enabled: boolean;
    scope: "app" | "settings";
    autoLockMinutes: number;
    password: string | null;
    currentPassword: string | null;
  }) => invoke<AppSettings>("set_app_lock", params),
  saveSmtpPassword: (password: string) =>
    invoke<void>("save_smtp_password", { password }),
  sendTestEmail: (emailSettings: EmailSettings, smtpPassword?: string | null) =>
    invoke<void>("send_test_email", {
      emailSettings,
      smtpPassword: smtpPassword ?? null,
    }),
  checkForUpdates: async (): Promise<Update | null> => {
    try {
      return await check();
    } catch {
      return null;
    }
  },
  relaunchApp: () => relaunch(),
  snapshotHelperInstalled: () => invoke<boolean>("snapshot_helper_installed"),
  installSnapshotHelper: () => invoke<void>("install_snapshot_helper"),
  removeSnapshotHelper: () => invoke<void>("remove_snapshot_helper"),

  pickFolder: async (title = "Select Folder"): Promise<string | null> => {
    const selected = await open({ directory: true, multiple: false, title });
    return typeof selected === "string" ? selected : null;
  },

  openExternalUrl: async (url: string) => {
    try {
      await openUrl(url);
    } catch {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  },

  setAutostart: async (enabled: boolean) => {
    try {
      if (enabled) {
        await enableAutostart();
      } else {
        await disableAutostart();
      }
    } catch {
      // Ignored in non-Tauri preview environments
    }
  },

  onStateChanged: (cb: () => void): Promise<UnlistenFn> =>
    listen("easy2backup://state-changed", () => cb()),

  onQuitRequested: (cb: () => void): Promise<UnlistenFn> =>
    listen("easy2backup://confirm-quit", () => cb()),

  onAutoLock: (cb: () => void): Promise<UnlistenFn> =>
    listen("easy2backup://auto-lock", () => cb()),

  onProgress: (cb: (event: BackupProgressEvent) => void): Promise<UnlistenFn> =>
    listen<BackupProgressEvent>("easy2backup://progress", (e) => cb(e.payload)),

  onUpdateAvailable: (cb: (result: UpdateCheckResult) => void): Promise<UnlistenFn> =>
    listen<UpdateCheckResult>("easy2backup://update-available", (e) => cb(e.payload)),
};

export function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(bytes / Math.pow(1024, i)).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}

export function formatDate(iso: string | null): string {
  if (!iso) return "Never";
  const d = new Date(iso);
  return d.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  const secs = ms / 1000;
  if (secs < 60) return `${secs.toFixed(1)} s`;
  const mins = Math.floor(secs / 60);
  const rem = Math.round(secs % 60);
  return `${mins}m ${rem}s`;
}

export function scheduleSummary(job: BackupJob): string {
  const s = job.schedule;
  if (s.kind === "manual") return "Manual only";
  if (s.kind === "interval") {
    const mins = s.intervalMinutes ?? 60;
    return mins >= 60 && mins % 60 === 0
      ? `Every ${mins / 60} hr`
      : `Every ${mins} min`;
  }
  const time = s.timeOfDay ?? "02:00";
  if (s.kind === "daily") return `Daily at ${time}`;
  if (s.kind === "monthly") {
    const day = s.dayOfMonth ?? 1;
    return `Monthly on ${day === 31 ? "the last day" : `day ${day}`} at ${time}`;
  }
  const labels = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
  const days = (s.daysOfWeek || []).map((d) => labels[d]).join(", ");
  return `${days || "Mon"} at ${time}`;
}

export const DESTINATION_LABELS: Record<Destination["kind"], string> = {
  local: "Local / USB Drive",
  smb: "Network Share (SMB / NAS)",
  s3: "S3-Compatible Cloud",
  sftp: "SFTP / SSH Server",
  google_drive: "Google Drive",
  one_drive: "OneDrive",
  dropbox: "Dropbox",
};
