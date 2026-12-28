import { useState, useEffect } from "react";
import { Save, CheckCircle2, Lock, RefreshCw, Download } from "lucide-react";
import type { AppSettings } from "../types/backup";
import { api } from "../lib/api";
import type { Update } from "@tauri-apps/plugin-updater";

interface Props {
  settings: AppSettings;
  onSave: (settings: AppSettings) => Promise<void>;
  onLockUpdated: () => Promise<void>;
}

export function SettingsView({ settings, onSave, onLockUpdated }: Props) {
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [exclusionsText, setExclusionsText] = useState(
    settings.defaultExclusions.join("\n")
  );
  const [savedBanner, setSavedBanner] = useState(false);

  // App Lock state
  const [lockEnabled, setLockEnabled] = useState(settings.appLockEnabled);
  const [lockScope, setLockScope] = useState<"app" | "settings">(
    settings.appLockScope || "app"
  );
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [lockMessage, setLockMessage] = useState<{ ok: boolean; text: string } | null>(
    null
  );
  const [savingLock, setSavingLock] = useState(false);

  // Updates state
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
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
        setUpdateMessage("You are on the latest version (v0.1.0).");
      }
    } catch (e) {
      setUpdateMessage(`Update check failed: ${String(e)}`);
    } finally {
      setCheckingUpdates(false);
    }
  };

  const handleInstallUpdate = async () => {
    if (!pendingUpdate) return;
    setInstallingUpdate(true);
    try {
      await pendingUpdate.downloadAndInstall();
      await api.relaunchApp();
    } catch (e) {
      setUpdateMessage(`Failed to install update: ${String(e)}`);
      setInstallingUpdate(false);
    }
  };

  useEffect(() => {
    setDraft(settings);
    setExclusionsText(settings.defaultExclusions.join("\n"));
    setLockEnabled(settings.appLockEnabled);
    setLockScope(settings.appLockScope || "app");
  }, [settings]);

  const handleSave = async () => {
    await onSave({
      ...draft,
      defaultExclusions: exclusionsText
        .split("\n")
        .map((s) => s.trim())
        .filter(Boolean),
    });
    setSavedBanner(true);
    setTimeout(() => setSavedBanner(false), 2500);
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
          description="Prevent unauthorized changes to Easy2Backup. Scheduled backups still run normally in the background."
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
                  <option value="settings">Settings & configuration only</option>
                </select>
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
            v0.1.0
          </span>
        </div>

        <ToggleRow
          label="Automatically check for updates on startup"
          description="Silently checks GitHub Releases on launch and notifies you when a signed update is ready."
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
                onClick={handleInstallUpdate}
                disabled={installingUpdate}
                className="inline-flex items-center gap-1.5 rounded-md bg-blue-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-blue-700 disabled:opacity-50 cursor-pointer"
              >
                <Download className="h-3.5 w-3.5" />
                {installingUpdate
                  ? "Downloading & Installing..."
                  : `Download & Install v${pendingUpdate.version}`}
              </button>
            )}
          </div>
        )}

        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={handleCheckUpdates}
            disabled={checkingUpdates || installingUpdate}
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
