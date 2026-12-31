export type DestinationType =
  | "local"
  | "smb"
  | "s3"
  | "sftp"
  | "google_drive"
  | "one_drive"
  | "dropbox";

export interface Destination {
  id: string;
  name: string;
  kind: DestinationType;
  path: string;
  config: Record<string, string>;
  createdAt: string;
}

export type BackupMode = "incremental" | "mirror" | "snapshot";
export type ScheduleKind = "manual" | "interval" | "daily" | "weekly" | "monthly";
export type RunStatus = "running" | "success" | "warning" | "failed";

export interface Schedule {
  kind: ScheduleKind;
  intervalMinutes: number | null;
  timeOfDay: string | null;
  daysOfWeek: number[];
  /** 1-31 for monthly. Shorter months use their last day, so 31 means the last day. */
  dayOfMonth: number | null;
  runOnMissed: boolean;
}

export interface RetentionPolicy {
  keepLastN: number | null;
  keepDays: number | null;
}

export interface BackupJob {
  id: string;
  name: string;
  enabled: boolean;
  sources: string[];
  destinationId: string;
  mode: BackupMode;
  schedule: Schedule;
  retention: RetentionPolicy;
  exclusions: string[];
  encrypt: boolean;
  encryptionPassword: string | null;
  verifyChecksums: boolean;
  useShadowCopy: boolean;
  lastRunAt: string | null;
  lastStatus: RunStatus | null;
  lastError: string | null;
  nextRunAt: string | null;
  createdAt: string;
}

export interface RunningWork {
  label: string;
  stoppable: boolean;
}

export interface SnapshotFileEntry {
  sourceRoot: string;
  relativePath: string;
  storedRelativePath: string;
  size: number;
  modifiedEpochSecs: number;
  sha256: string | null;
  encrypted: boolean;
}

export interface Snapshot {
  id: string;
  jobId: string;
  jobName: string;
  destinationPath: string;
  snapshotDir: string;
  mode: BackupMode;
  createdAt: string;
  totalFiles: number;
  copiedFiles: number;
  skippedFiles: number;
  deletedFiles: number;
  totalBytes: number;
  copiedBytes: number;
  encrypted: boolean;
  verified: boolean;
  entries: SnapshotFileEntry[];
}

export interface RunLog {
  id: string;
  jobId: string;
  jobName: string;
  snapshotId: string | null;
  status: RunStatus;
  startedAt: string;
  finishedAt: string | null;
  durationMs: number;
  filesProcessed: number;
  filesCopied: number;
  filesSkipped: number;
  filesDeleted: number;
  bytesCopied: number;
  message: string;
  details: string[];
}

export interface EmailSettings {
  enabled: boolean;
  smtpHost: string;
  smtpPort: number;
  security: "starttls" | "ssl" | "none";
  username: string;
  fromEmail: string;
  fromName: string;
  recipients: string[];
  notifyOnSuccess: boolean;
  notifyOnWarning: boolean;
  notifyOnFailed: boolean;
  jobFilterMode: "all" | "selected";
  selectedJobIds: string[];
}

export interface AppSettings {
  theme: "system" | "light" | "dark";
  startWithOs: boolean;
  minimizeToTray: boolean;
  showNotifications: boolean;
  runMissedOnStartup: boolean;
  appLockEnabled: boolean;
  appLockScope: "app" | "settings";
  /** Minutes the whole PC must be unused before the app locks itself */
  autoLockMinutes: number;
  autoCheckUpdates: boolean;
  skippedUpdateVersion?: string | null;
  updateManifestUrl: string;
  email: EmailSettings;
  defaultExclusions: string[];
}

export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion: string | null;
  updateAvailable: boolean;
  releaseUrl: string | null;
  notes: string | null;
  message: string;
}

export interface AppStateData {
  destinations: Destination[];
  jobs: BackupJob[];
  snapshots: Snapshot[];
  logs: RunLog[];
  settings: AppSettings;
}

export interface BackupProgressEvent {
  jobId: string;
  jobName: string;
  phase: string;
  currentFile: string;
  filesDone: number;
  filesTotal: number;
  bytesCopied: number;
  percent: number;
}

export interface RestoreRequest {
  snapshotId: string;
  targetDir: string;
  password: string | null;
  selectedPaths: string[];
}

export interface RestoreResult {
  restoredFiles: number;
  restoredBytes: number;
  verifiedFiles: number;
  targetDir: string;
  warnings: string[];
}

export interface ConnectionTestResult {
  ok: boolean;
  message: string;
  detectedPath: string | null;
}

export interface CloudDetectionResult {
  provider: DestinationType;
  detectedPaths: string[];
}
