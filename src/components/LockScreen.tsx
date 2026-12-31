import { useState } from "react";
import { Lock, ArrowRight } from "lucide-react";
import { api } from "../lib/api";

interface Props {
  title?: string;
  subtitle?: string;
  fullScreen?: boolean;
  onUnlock: () => void;
}

export function LockScreen({
  title = "Easy2Backup is Locked",
  subtitle = "Enter your password to access Easy2Backup. Scheduled backups continue running in the background.",
  fullScreen = true,
  onUnlock,
}: Props) {
  const [password, setPassword] = useState("");
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!password) {
      setError("Please enter your password.");
      return;
    }
    setChecking(true);
    setError("");
    try {
      const ok = await api.verifyAppLock(password);
      if (ok) {
        setPassword("");
        onUnlock();
      } else {
        setError("Incorrect password. Please try again.");
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setChecking(false);
    }
  };

  return (
    <div
      className={
        fullScreen
          ? "flex h-screen w-screen items-center justify-center bg-slate-50 dark:bg-slate-950 p-6"
          : "flex min-h-[60vh] items-center justify-center p-6"
      }
    >
      <form
        onSubmit={handleSubmit}
        className="w-full max-w-sm rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-7 shadow-xl space-y-5"
      >
        <div className="flex flex-col items-center text-center gap-2">
          {fullScreen ? (
            <img src="/logo.svg" alt="" className="h-16 w-16" />
          ) : (
            <div className="flex h-12 w-12 items-center justify-center rounded-xl bg-blue-600 text-white shadow-sm">
              <Lock className="h-6 w-6" />
            </div>
          )}
          <h1 className="text-lg font-semibold text-slate-900 dark:text-white mt-1">
            {title}
          </h1>
          <p className="text-xs text-slate-500 dark:text-slate-400">{subtitle}</p>
        </div>

        <div className="space-y-2">
          <input
            type="password"
            autoFocus
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            placeholder="Password"
            className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3.5 py-2.5 text-sm text-slate-900 dark:text-white focus:outline-none focus:ring-2 focus:ring-blue-500"
          />
          {error && (
            <p className="text-xs text-red-600 dark:text-red-400">{error}</p>
          )}
        </div>

        <button
          type="submit"
          disabled={checking}
          className="w-full inline-flex items-center justify-center gap-2 rounded-lg bg-blue-600 px-4 py-2.5 text-sm font-medium text-white hover:bg-blue-700 disabled:opacity-50 cursor-pointer"
        >
          {checking ? "Checking..." : "Unlock"}
          <ArrowRight className="h-4 w-4" />
        </button>
      </form>
    </div>
  );
}
