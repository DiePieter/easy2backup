import { useState, useEffect } from "react";
import { Save, Camera, CheckCircle2, Lock, RefreshCw, Download, Mail, Send } from "lucide-react";
import type { AppSettings, BackupJob, EmailSettings } from "../types/backup";
import { api } from "../lib/api";
import type { Update } from "@tauri-apps/plugin-updater";

interface Props {
  settings: AppSettings;
  jobs: BackupJob[];
  onSave: (settings: AppSettings) => Promise<void>;
  onLockUpdated: () => Promise<void>;
  onInstallUpdate: (update: Update) => void;
}

const DEFAULT_EMAIL: EmailSettings = {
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
};

export function SettingsView({
  settings,
  jobs,
  onSave,
  onLockUpdated,
  onInstallUpdate,
}: Props) {
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [exclusionsText, setExclusionsText] = useState(
    settings.defaultExclusions.join("\n")
  );
  const [savedBanner, setSavedBanner] = useState(false);

  // Email notification state
  const [emailDraft, setEmailDraft] = useState<EmailSettings>(
    settings.email ?? DEFAULT_EMAIL
  );
  const [recipientsText, setRecipientsText] = useState(
    (settings.email?.recipients ?? []).join(", ")
  );
  const [smtpPassword, setSmtpPassword] = useState("");
  const [sendingTestEmail, setSendingTestEmail] = useState(false);
  const [emailMessage, setEmailMessage] = useState<{ ok: boolean; text: string } | null>(
    null
  );

  // App Lock state
  const [lockEnabled, setLockEnabled] = useState(settings.appLockEnabled);
  const [lockScope, setLockScope] = useState<"app" | "settings">(
    settings.appLockScope || "app"
  );
  const [autoLockMinutes, setAutoLockMinutes] = useState(settings.autoLockMinutes);
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [lockMessage, setLockMessage] = useState<{ ok: boolean; text: string } | null>(
    null
  );
  const [savingLock, setSavingLock] = useState(false);

  // Snapshot helper state (null while unknown or unavailable)
  const [helperInstalled, setHelperInstalled] = useState<boolean | null>(null);
  const [helperBusy, setHelperBusy] = useState(false);
  const [helperError, setHelperError] = useState("");

  useEffect(() => {
    api.snapshotHelperInstalled().then(setHelperInstalled, () => setHelperInstalled(null));
  }, []);

  const handleToggleHelper = async () => {
    setHelperBusy(true);
    setHelperError("");
    try {
      await (helperInstalled ? api.removeSnapshotHelper() : api.installSnapshotHelper());
      setHelperInstalled(!helperInstalled);
    } catch (e) {
      setHelperError(String(e));
    } finally {
      setHelperBusy(false);
    }
  };

  // Updates state
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [pendingUpdate, setPendingUpdate] = useState<Update | null>(null);
  const [updateMessage, setUpdateMessage] = useState<string | null>(null);

  const handleCheckUpdates = async () => {
    setCheckingUpdates(true);
    setUpdateMessage(null);
    setPendingUpdate(null);
    try {
      const update = await api.checkForUpdates();
      if (update) {
        setPendingUpdate(update);
        setUpdateMessage(`Update available: v${update.version}`);
      } else {
        setUpdateMessage("You are on the latest version (v0.1.9).");
      }
    } catch (e) {
      setUpdateMessage(`Update check failed: ${String(e)}`);
    } finally {
      setCheckingUpdates(false);
    }
  };

  useEffect(() => {
    setDraft(settings);
    setExclusionsText(settings.defaultExclusions.join("\n"));
    setLockEnabled(settings.appLockEnabled);
    setLockScope(settings.appLockScope || "app");
    setAutoLockMinutes(settings.autoLockMinutes);
    setEmailDraft(settings.email ?? DEFAULT_EMAIL);
    setRecipientsText((settings.email?.recipients ?? []).join(", "));
  }, [settings]);

  const parseRecipients = (raw: string) =>
    raw
      .split(/[\s,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);

  const toggleEmailJob = (jobId: string) => {
    setEmailDraft((prev) => {
      const exists = prev.selectedJobIds.includes(jobId);
      return {
        ...prev,
        selectedJobIds: exists
          ? prev.selectedJobIds.filter((id) => id !== jobId)
          : [...prev.selectedJobIds, jobId],
      };
    });
  };

  const handleSave = async () => {
    const normalizedEmail: EmailSettings = {
      ...emailDraft,
      recipients: parseRecipients(recipientsText),
    };
    if (smtpPassword.trim()) {
      await api.saveSmtpPassword(smtpPassword);
      setSmtpPassword("");
    }
    await onSave({
      ...draft,
      email: normalizedEmail,
      defaultExclusions: exclusionsText
        .split("\n")
        .map((s) => s.trim())
        .filter(Boolean),
    });
    setSavedBanner(true);
    setTimeout(() => setSavedBanner(false), 2500);
  };

  const handleSaveEmail = async () => {
    setEmailMessage(null);
    const normalizedEmail: EmailSettings = {
      ...emailDraft,
      recipients: parseRecipients(recipientsText),
    };
    try {
      if (smtpPassword.trim()) {
        await api.saveSmtpPassword(smtpPassword);
        setSmtpPassword("");
      }
      await onSave({
        ...draft,
        email: normalizedEmail,
        defaultExclusions: exclusionsText
          .split("\n")
          .map((s) => s.trim())
          .filter(Boolean),
      });
      setEmailMessage({
        ok: true,
        text: "Email notification settings saved (SMTP password stored in OS keyring).",
      });
    } catch (e) {
      setEmailMessage({ ok: false, text: String(e) });
    }
  };

  const handleSendTestEmail = async () => {
    setEmailMessage(null);
    setSendingTestEmail(true);
    const normalizedEmail: EmailSettings = {
      ...emailDraft,
      recipients: parseRecipients(recipientsText),
    };
    try {
      await api.sendTestEmail(
        normalizedEmail,
        smtpPassword.trim() ? smtpPassword : null
      );
      setEmailMessage({
        ok: true,
        text: "Test email sent! Check your recipient inbox(es).",
      });
    } catch (e) {
      setEmailMessage({ ok: false, text: String(e) });
    } finally {
      setSendingTestEmail(false);
    }
  };

  const handleSaveLock = async () => {
    setLockMessage(null);
    if (settings.appLockEnabled && !currentPassword) {
      return setLockMessage({
        ok: false,
        text: "Enter your current password to update or disable App Lock.",
      });
    }
    if (lockEnabled) {
      if (!settings.appLockEnabled && !newPassword.trim()) {
        return setLockMessage({
          ok: false,
          text: "Please enter a new password to enable App Lock.",
        });
      }
      if (newPassword && newPassword !== confirmPassword) {
        return setLockMessage({
          ok: false,
          text: "New password and confirmation do not match.",
        });
      }
    }

    setSavingLock(true);
    try {
      await api.setAppLock({
        enabled: lockEnabled,
        scope: lockScope,
        autoLockMinutes,
        password: newPassword.trim() ? newPassword : null,
        currentPassword: currentPassword || null,
      });
      setCurrentPassword("");
      setNewPassword("");
      setConfirmPassword("");
      setLockMessage({
        ok: true,
        text: lockEnabled
          ? "App Lock saved and hashed with Argon2id in your OS keyring."
          : "App Lock disabled.",
      });
      await onLockUpdated();
    } catch (e) {
      setLockMessage({ ok: false, text: String(e) });
    } finally {
      setSavingLock(false);
    }
  };

  return (
    <div className="space-y-6 max-w-2xl">
      <div>
        <h1 className="text-2xl font-semibold tracking-tight text-slate-900 dark:text-white">
          Settings
        </h1>
        <p className="text-sm text-slate-500 dark:text-slate-400">
          Customize appearance, background tray behavior, startup, and global exclusions.
        </p>
      </div>

      <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 space-y-5 shadow-xs">
        <div>
          <label className="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1.5">
            Theme
          </label>
          <select
            value={draft.theme}
            onChange={(e) =>
              setDraft({ ...draft, theme: e.target.value as AppSettings["theme"] })
            }
            className="w-full max-w-xs rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
          >
            <option value="system">System default (auto)</option>
            <option value="light">Light</option>
            <option value="dark">Dark</option>
          </select>
        </div>

        <div className="space-y-3 border-t border-slate-100 dark:border-slate-800 pt-4">
          <ToggleRow
            label="Start Easy2Backup with Windows"
            description="Launch silently to the system tray on login so schedules never stop."
            checked={draft.startWithOs}
            onChange={(v) => setDraft({ ...draft, startWithOs: v })}
          />
          <ToggleRow
            label="Minimize to system tray when closed"
            description="Keep the background scheduler running when closing the window."
            checked={draft.minimizeToTray}
            onChange={(v) => setDraft({ ...draft, minimizeToTray: v })}
          />
          <ToggleRow
            label="Desktop toast notifications"
            description="Show Windows notifications when backups succeed or fail."
            checked={draft.showNotifications}
            onChange={(v) => setDraft({ ...draft, showNotifications: v })}
          />
          <ToggleRow
            label="Catch up missed schedules on startup"
            description="Automatically run overdue jobs after sleep or shutdown."
            checked={draft.runMissedOnStartup}
            onChange={(v) => setDraft({ ...draft, runMissedOnStartup: v })}
          />
        </div>

        <div className="border-t border-slate-100 dark:border-slate-800 pt-4">
          <label className="block text-sm font-medium text-slate-700 dark:text-slate-300 mb-1">
            Global Default Exclusions
          </label>
          <p className="text-xs text-slate-500 dark:text-slate-400 mb-2">
            Glob patterns skipped across all backup jobs (one per line).
          </p>
          <textarea
            rows={7}
            value={exclusionsText}
            onChange={(e) => setExclusionsText(e.target.value)}
            className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-xs font-mono"
          />
        </div>

        <div className="flex items-center justify-between pt-2">
          <div className="text-xs text-emerald-600 dark:text-emerald-400 flex items-center gap-1.5">
            {savedBanner && (
              <>
                <CheckCircle2 className="h-4 w-4" /> Settings saved
              </>
            )}
          </div>
          <button
            onClick={handleSave}
            className="inline-flex items-center gap-2 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 cursor-pointer"
          >
            <Save className="h-4 w-4" /> Save Settings
          </button>
        </div>
      </div>

      {/* Email Notifications (SMTP) */}
      <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 space-y-4 shadow-xs">
        <div className="flex items-center gap-2">
          <Mail className="h-4 w-4 text-blue-600" />
          <h2 className="text-base font-semibold text-slate-900 dark:text-white">
            Email Notifications (SMTP)
          </h2>
        </div>

        <ToggleRow
          label="Enable email notifications"
          description="Send backup reports using your own SMTP server and choose which events and jobs trigger emails."
          checked={emailDraft.enabled}
          onChange={(v) => setEmailDraft({ ...emailDraft, enabled: v })}
        />

        {emailDraft.enabled && (
          <div className="space-y-4 pt-3 border-t border-slate-100 dark:border-slate-800">
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
              <div className="sm:col-span-2">
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  SMTP Host
                </label>
                <input
                  value={emailDraft.smtpHost}
                  onChange={(e) =>
                    setEmailDraft({ ...emailDraft, smtpHost: e.target.value })
                  }
                  placeholder="smtp.gmail.com"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Port
                </label>
                <input
                  type="number"
                  value={emailDraft.smtpPort}
                  onChange={(e) =>
                    setEmailDraft({
                      ...emailDraft,
                      smtpPort: Number(e.target.value) || 587,
                    })
                  }
                  placeholder="587"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Security
                </label>
                <select
                  value={emailDraft.security}
                  onChange={(e) =>
                    setEmailDraft({
                      ...emailDraft,
                      security: e.target.value as EmailSettings["security"],
                    })
                  }
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                >
                  <option value="starttls">STARTTLS (Port 587 — recommended)</option>
                  <option value="ssl">SSL / TLS (Port 465)</option>
                  <option value="none">None (unencrypted local relay)</option>
                </select>
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Sender Name
                </label>
                <input
                  value={emailDraft.fromName}
                  onChange={(e) =>
                    setEmailDraft({ ...emailDraft, fromName: e.target.value })
                  }
                  placeholder="Easy2Backup"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  SMTP Username
                </label>
                <input
                  value={emailDraft.username}
                  onChange={(e) =>
                    setEmailDraft({ ...emailDraft, username: e.target.value })
                  }
                  placeholder="you@example.com"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  SMTP Password / App Password
                </label>
                <input
                  type="password"
                  value={smtpPassword}
                  onChange={(e) => setSmtpPassword(e.target.value)}
                  placeholder="Leave blank to keep saved password"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  From Email
                </label>
                <input
                  value={emailDraft.fromEmail}
                  onChange={(e) =>
                    setEmailDraft({ ...emailDraft, fromEmail: e.target.value })
                  }
                  placeholder="backups@example.com (defaults to username)"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Recipient Email(s)
                </label>
                <input
                  value={recipientsText}
                  onChange={(e) => setRecipientsText(e.target.value)}
                  placeholder="you@example.com, team@example.com"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
            </div>

            <div className="space-y-2 pt-2 border-t border-slate-100 dark:border-slate-800">
              <p className="text-xs font-medium text-slate-700 dark:text-slate-300">
                Which emails to receive
              </p>
              <div className="flex flex-wrap gap-4 text-xs text-slate-700 dark:text-slate-300">
                <label className="inline-flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={emailDraft.notifyOnSuccess}
                    onChange={(e) =>
                      setEmailDraft({ ...emailDraft, notifyOnSuccess: e.target.checked })
                    }
                    className="rounded accent-blue-600"
                  />
                  Successful backups
                </label>
                <label className="inline-flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={emailDraft.notifyOnWarning}
                    onChange={(e) =>
                      setEmailDraft({ ...emailDraft, notifyOnWarning: e.target.checked })
                    }
                    className="rounded accent-blue-600"
                  />
                  Warnings / cancelled
                </label>
                <label className="inline-flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={emailDraft.notifyOnFailed}
                    onChange={(e) =>
                      setEmailDraft({ ...emailDraft, notifyOnFailed: e.target.checked })
                    }
                    className="rounded accent-blue-600"
                  />
                  Failed backups
                </label>
              </div>
            </div>

            <div className="space-y-2 pt-2 border-t border-slate-100 dark:border-slate-800">
              <p className="text-xs font-medium text-slate-700 dark:text-slate-300">
                Which backups trigger emails
              </p>
              <select
                value={emailDraft.jobFilterMode}
                onChange={(e) =>
                  setEmailDraft({
                    ...emailDraft,
                    jobFilterMode: e.target.value as EmailSettings["jobFilterMode"],
                  })
                }
                className="w-full max-w-xs rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
              >
                <option value="all">All backup jobs</option>
                <option value="selected">Only selected backup jobs</option>
              </select>

              {emailDraft.jobFilterMode === "selected" && (
                <div className="rounded-lg border border-slate-200 dark:border-slate-800 divide-y divide-slate-100 dark:divide-slate-800 max-h-40 overflow-y-auto">
                  {jobs.length === 0 ? (
                    <p className="p-2.5 text-xs text-slate-400">
                      No backup jobs created yet.
                    </p>
                  ) : (
                    jobs.map((job) => (
                      <label
                        key={job.id}
                        className="flex items-center gap-2 px-3 py-2 text-xs text-slate-700 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800/50 cursor-pointer"
                      >
                        <input
                          type="checkbox"
                          checked={emailDraft.selectedJobIds.includes(job.id)}
                          onChange={() => toggleEmailJob(job.id)}
                          className="rounded accent-blue-600"
                        />
                        {job.name}
                      </label>
                    ))
                  )}
                </div>
              )}
            </div>
          </div>
        )}

        {emailMessage && (
          <p
            className={`text-xs rounded-md px-3 py-2 ${
              emailMessage.ok
                ? "bg-emerald-50 dark:bg-emerald-950/40 text-emerald-700 dark:text-emerald-300"
                : "bg-red-50 dark:bg-red-950/40 text-red-700 dark:text-red-300"
            }`}
          >
            {emailMessage.text}
          </p>
        )}

        <div className="flex justify-end gap-2">
          {emailDraft.enabled && (
            <button
              type="button"
              onClick={handleSendTestEmail}
              disabled={sendingTestEmail}
              className="inline-flex items-center gap-1.5 rounded-lg border border-slate-300 dark:border-slate-700 px-3.5 py-2 text-sm font-medium text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-50 cursor-pointer"
            >
              <Send className="h-4 w-4" />
              {sendingTestEmail ? "Sending..." : "Send Test Email"}
            </button>
          )}
          <button
            type="button"
            onClick={handleSaveEmail}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 cursor-pointer"
          >
            <Save className="h-4 w-4" /> Save Email Settings
          </button>
        </div>
      </div>

      {/* Security / App Lock */}
      <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 space-y-4 shadow-xs">
        <div className="flex items-center gap-2">
          <Lock className="h-4 w-4 text-blue-600" />
          <h2 className="text-base font-semibold text-slate-900 dark:text-white">
            App Lock & Password Protection
          </h2>
        </div>

        <ToggleRow
          label="Require a password"
          description="Prevent unauthorized changes to Easy2Backup, and ask for the password before quitting. Scheduled backups still run while it is locked."
          checked={lockEnabled}
          onChange={setLockEnabled}
        />

        {(lockEnabled || settings.appLockEnabled) && (
          <div className="space-y-3 pt-2 border-t border-slate-100 dark:border-slate-800">
            {lockEnabled && (
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
                  Protect
                </label>
                <select
                  value={lockScope}
                  onChange={(e) =>
                    setLockScope(e.target.value as "app" | "settings")
                  }
                  className="w-full max-w-xs rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                >
                  <option value="app">Entire app (lock on startup)</option>
                  <option value="settings">Settings, jobs and destinations only</option>
                </select>
              </div>
            )}

            {lockEnabled && (
              <div>
                <label
                  htmlFor="auto-lock"
                  className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1"
                >
                  Lock automatically after
                </label>
                <select
                  id="auto-lock"
                  value={autoLockMinutes}
                  onChange={(e) => setAutoLockMinutes(Number(e.target.value))}
                  className="w-full max-w-xs rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                >
                  <option value={5}>5 minutes</option>
                  <option value={30}>30 minutes</option>
                  <option value={60}>1 hour</option>
                  <option value={360}>6 hours</option>
                </select>
                <p className="mt-1 text-xs text-slate-500 dark:text-slate-400">
                  Only counts while nobody is using this PC. Using any program restarts the timer.
                </p>
              </div>
            )}

            {settings.appLockEnabled && (
              <input
                type="password"
                value={currentPassword}
                onChange={(e) => setCurrentPassword(e.target.value)}
                placeholder="Current password (required to change or disable)"
                className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
              />
            )}

            {lockEnabled && (
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <input
                  type="password"
                  value={newPassword}
                  onChange={(e) => setNewPassword(e.target.value)}
                  placeholder={
                    settings.appLockEnabled
                      ? "New password (leave blank to keep)"
                      : "New password"
                  }
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
                <input
                  type="password"
                  value={confirmPassword}
                  onChange={(e) => setConfirmPassword(e.target.value)}
                  placeholder="Confirm new password"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
                />
              </div>
            )}
          </div>
        )}

        {lockMessage && (
          <p
            className={`text-xs rounded-md px-3 py-2 ${
              lockMessage.ok
                ? "bg-emerald-50 dark:bg-emerald-950/40 text-emerald-700 dark:text-emerald-300"
                : "bg-red-50 dark:bg-red-950/40 text-red-700 dark:text-red-300"
            }`}
          >
            {lockMessage.text}
          </p>
        )}

        <div className="flex justify-end">
          <button
            onClick={handleSaveLock}
            disabled={savingLock}
            className="inline-flex items-center gap-2 rounded-lg border border-slate-300 dark:border-slate-700 bg-slate-900 dark:bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
          >
            <Lock className="h-4 w-4" />
            {savingLock ? "Saving..." : "Update App Lock"}
          </button>
        </div>
      </div>

      {/* Windows Snapshot Helper */}
      {helperInstalled !== null && (
        <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 space-y-4 shadow-xs">
          <div className="flex items-center gap-2">
            <Camera className="h-4 w-4 text-blue-600" />
            <h2 className="text-base font-semibold text-slate-900 dark:text-white">
              Windows Snapshot Helper
            </h2>
          </div>
          <p className="text-xs text-slate-500 dark:text-slate-400">
            {helperInstalled
              ? "Installed. Backups with snapshots switched on can copy files that are in use. Remove it before uninstalling Easy2Backup."
              : "Not installed. It lets backups copy files that are in use, such as Pastel data. Switch snapshots on in each backup job."}
          </p>
          {helperError && (
            <p
              role="alert"
              className="text-xs rounded-md px-3 py-2 bg-red-50 dark:bg-red-950/40 text-red-700 dark:text-red-300"
            >
              {helperError}
            </p>
          )}
          <div className="flex justify-end">
            <button
              type="button"
              onClick={handleToggleHelper}
              disabled={helperBusy}
              className="rounded-lg border border-slate-300 dark:border-slate-700 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-50 cursor-pointer"
            >
              {helperBusy
                ? "Waiting for Windows..."
                : helperInstalled
                  ? "Remove Helper"
                  : "Install Helper"}
            </button>
          </div>
        </div>
      )}

      {/* Software Updates */}
      <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 space-y-4 shadow-xs">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <RefreshCw className="h-4 w-4 text-blue-600" />
            <h2 className="text-base font-semibold text-slate-900 dark:text-white">
              Software Updates
            </h2>
          </div>
          <span className="rounded-full bg-slate-100 dark:bg-slate-800 px-2.5 py-0.5 text-xs font-medium text-slate-600 dark:text-slate-300">
            v0.1.9
          </span>
        </div>

        <ToggleRow
          label="Auto check for Updates"
          description="Checks for a new version on startup and shows a popup so you can choose to update or skip."
          checked={draft.autoCheckUpdates}
          onChange={(v) => setDraft({ ...draft, autoCheckUpdates: v })}
        />

        {updateMessage && (
          <div
            className={`rounded-lg px-3.5 py-2.5 text-xs space-y-2 ${
              pendingUpdate
                ? "bg-blue-50 dark:bg-blue-950/40 text-blue-800 dark:text-blue-200 border border-blue-200 dark:border-blue-900"
                : "bg-slate-50 dark:bg-slate-800/60 text-slate-700 dark:text-slate-300"
            }`}
          >
            <p className="font-medium">{updateMessage}</p>
            {pendingUpdate?.body && (
              <p className="text-[11px] opacity-80 whitespace-pre-wrap line-clamp-4">
                {pendingUpdate.body}
              </p>
            )}
            {pendingUpdate && (
              <button
                type="button"
                onClick={() => onInstallUpdate(pendingUpdate)}
                className="inline-flex items-center gap-1.5 rounded-md bg-blue-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-blue-700 disabled:opacity-50 cursor-pointer"
              >
                <Download className="h-3.5 w-3.5" />
                {`Download & Install v${pendingUpdate.version}`}
              </button>
            )}
          </div>
        )}

        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={handleCheckUpdates}
            disabled={checkingUpdates}
            className="inline-flex items-center gap-2 rounded-lg border border-slate-300 dark:border-slate-700 px-4 py-2 text-sm font-medium text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-50 cursor-pointer"
          >
            <RefreshCw className={`h-4 w-4 ${checkingUpdates ? "animate-spin" : ""}`} />
            {checkingUpdates ? "Checking..." : "Check for Updates"}
          </button>
        </div>
      </div>
    </div>
  );
}

function ToggleRow({
  label,
  description,
  checked,
  onChange,
}: {
  label: string;
  description: string;
  checked: boolean;
  onChange: (val: boolean) => void;
}) {
  return (
    <label className="flex items-start justify-between gap-4 cursor-pointer">
      <div>
        <p className="text-sm font-medium text-slate-800 dark:text-slate-200">{label}</p>
        <p className="text-xs text-slate-500 dark:text-slate-400">{description}</p>
      </div>
      <input
        type="checkbox"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
        className="mt-1 h-4 w-4 rounded accent-blue-600 shrink-0"
      />
    </label>
  );
}
