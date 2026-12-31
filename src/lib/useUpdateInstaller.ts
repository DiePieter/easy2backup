import { useCallback, useEffect, useRef, useState } from "react";
import type { Update } from "@tauri-apps/plugin-updater";
import type { RunningWork } from "../types/backup";
import { api } from "./api";

/**
 * idle: nothing requested. choose: work is running, so the user picks wait or stop.
 * waiting / stopping: installs by itself once nothing is running.
 */
export type UpdatePhase = "idle" | "choose" | "waiting" | "stopping" | "installing";

const POLL_MS = 2000;

/** Installs updates without cutting off running backups, restores or email reports. */
export function useUpdateInstaller() {
  const [phase, setPhase] = useState<UpdatePhase>("idle");
  const [running, setRunning] = useState<RunningWork[]>([]);
  const [error, setError] = useState<string | null>(null);
  const updateRef = useRef<Update | null>(null);

  const fail = useCallback((e: unknown) => {
    setError(`Failed to install update: ${String(e)}`);
    setPhase("idle");
  }, []);

  /** Installs if nothing is running. Returns false if something still is. */
  const installIfIdle = useCallback(async (): Promise<boolean> => {
    const update = updateRef.current;
    if (!update || !(await api.beginUpdate())) return false;
    setPhase("installing");
    try {
      await update.downloadAndInstall();
      await api.relaunchApp();
    } catch (e) {
      await api.endUpdate().catch(() => {});
      fail(e);
    }
    return true;
  }, [fail]);

  const request = useCallback(
    async (update: Update) => {
      updateRef.current = update;
      setError(null);
      try {
        if (await installIfIdle()) return;
        setRunning(await api.runningWork());
        setPhase("choose");
      } catch (e) {
        fail(e);
      }
    },
    [installIfIdle, fail]
  );

  useEffect(() => {
    if (phase !== "choose" && phase !== "waiting" && phase !== "stopping") return;
    let active = true;
    let busy = false;
    const check = async () => {
      if (busy) return;
      busy = true;
      try {
        // Repeated so that a backup that starts meanwhile is stopped as well.
        if (phase === "stopping") await api.cancelAllBackups();
        const work = await api.runningWork();
        if (!active) return;
        setRunning(work);
        if (work.length > 0) return;
        if (phase === "choose") setPhase("idle");
        else await installIfIdle();
      } catch (e) {
        if (active) fail(e);
      } finally {
        busy = false;
      }
    };
    check();
    const timer = setInterval(check, POLL_MS);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [phase, installIfIdle, fail]);

  return {
    phase,
    running,
    error,
    request,
    wait: () => setPhase("waiting"),
    stopNow: () => setPhase("stopping"),
    cancel: () => {
      setError(null);
      setPhase("idle");
    },
  };
}

export type UpdateInstaller = ReturnType<typeof useUpdateInstaller>;
