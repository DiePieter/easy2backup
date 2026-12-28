import { useState, useEffect } from "react";
import {
  HardDrive,
  Network,
  Cloud,
  Server,
  Plus,
  Trash2,
  CheckCircle2,
  XCircle,
  FolderOpen,
  Sparkles,
  ExternalLink,
  Info,
} from "lucide-react";
import type {
  CloudDetectionResult,
  ConnectionTestResult,
  Destination,
  DestinationType,
} from "../types/backup";
import { api, DESTINATION_LABELS } from "../lib/api";

interface Props {
  destinations: Destination[];
  onSave: (dest: Destination) => Promise<void>;
  onDelete: (id: string) => Promise<void>;
}

const DEST_TYPES: DestinationType[] = [
  "local",
  "smb",
  "one_drive",
  "google_drive",
  "dropbox",
  "s3",
  "sftp",
];

function destIcon(kind: DestinationType) {
  switch (kind) {
    case "local":
      return <HardDrive className="h-5 w-5 text-blue-500" />;
    case "smb":
      return <Network className="h-5 w-5 text-indigo-500" />;
    case "sftp":
      return <Server className="h-5 w-5 text-amber-500" />;
    default:
      return <Cloud className="h-5 w-5 text-sky-500" />;
  }
}

const OAUTH_GUIDES: Partial<
  Record<
    DestinationType,
    {
      title: string;
      consoleLabel: string;
      consoleUrl: string;
      tokenHelperLabel?: string;
      tokenHelperUrl?: string;
      scopes: string;
      steps: string[];
    }
  >
> = {
  one_drive: {
    title: "OneDrive OAuth Setup (Microsoft Entra)",
    consoleLabel: "Open Microsoft Entra App Registrations",
    consoleUrl: "https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade",
    tokenHelperLabel: "Microsoft Graph Explorer",
    tokenHelperUrl: "https://developer.microsoft.com/en-us/graph/graph-explorer",
    scopes: "Files.ReadWrite.All offline_access",
    steps: [
      "Register a new app (choose personal + organizational accounts) and copy the Application (client) ID.",
      "Under Certificates & secrets, create a Client Secret (optional for public/device flows).",
      "Request an authorization token with the scopes below to get a Refresh Token (recommended) or short-lived Access Token.",
    ],
  },
  google_drive: {
    title: "Google Drive OAuth Setup (Google Cloud)",
    consoleLabel: "Open Google Cloud Credentials",
    consoleUrl: "https://console.cloud.google.com/apis/credentials",
    tokenHelperLabel: "Google OAuth 2.0 Playground",
    tokenHelperUrl: "https://developers.google.com/oauthplayground/",
    scopes: "https://www.googleapis.com/auth/drive.file",
    steps: [
      "Enable the Google Drive API in your Google Cloud project and create an OAuth 2.0 Client ID (Desktop or Web app).",
      "In the OAuth 2.0 Playground, click the gear icon, check 'Use your own OAuth credentials', and paste your Client ID & Secret.",
      "Authorize the scope below and exchange the code for a Refresh Token (recommended) or Access Token.",
    ],
  },
  dropbox: {
    title: "Dropbox OAuth Setup (App Console)",
    consoleLabel: "Open Dropbox App Console",
    consoleUrl: "https://www.dropbox.com/developers/apps",
    tokenHelperLabel: "Dropbox OAuth Guide",
    tokenHelperUrl: "https://www.dropbox.com/developers/reference/oauth-guide",
    scopes: "files.content.write files.content.read account_info.read",
    steps: [
      "Create a new Scoped App (Full Dropbox or App folder) and copy your App key (Client ID) and App secret.",
      "Under the Permissions tab, enable the scopes below and click Submit.",
      "Generate a short-lived Access Token directly in the Settings tab, or use OAuth2 offline access to obtain a Refresh Token.",
    ],
  },
};

export function DestinationsView({ destinations, onSave, onDelete }: Props) {
  const [name, setName] = useState("");
  const [kind, setKind] = useState<DestinationType>("local");
  const [path, setPath] = useState("");
  const [config, setConfig] = useState<Record<string, string>>({});
  const [testResult, setTestResult] = useState<ConnectionTestResult | null>(null);
  const [detected, setDetected] = useState<CloudDetectionResult[]>([]);
  const [error, setError] = useState("");
  const [testing, setTesting] = useState(false);

  useEffect(() => {
    api.detectCloudFolders().then(setDetected).catch(() => {});
  }, []);

  const isCloud = kind === "google_drive" || kind === "one_drive" || kind === "dropbox";
  const detectedForKind =
    detected.find((d) => d.provider === kind)?.detectedPaths ?? [];

  const handleBrowse = async () => {
    try {
      const folder = await api.pickFolder("Select Backup Destination Folder");
      if (folder) setPath(folder);
    } catch {
      // ignore
    }
  };

  const buildDraft = (): Destination => ({
    id: "",
    name: name.trim() || DESTINATION_LABELS[kind],
    kind,
    path: path.trim(),
    config,
    createdAt: new Date().toISOString(),
  });

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const res = await api.testDestination(buildDraft());
      setTestResult(res);
      if (res.detectedPath && !path) setPath(res.detectedPath);
    } catch (e) {
      setTestResult({ ok: false, message: String(e), detectedPath: null });
    } finally {
      setTesting(false);
    }
  };

  const handleAdd = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError("Destination name is required.");
    setError("");
    try {
      await onSave(buildDraft());
      setName("");
      setPath("");
      setConfig({});
      setTestResult(null);
    } catch (err) {
      setError(String(err));
    }
  };

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-2xl font-semibold tracking-tight text-slate-900 dark:text-white">
          Destinations
        </h1>
        <p className="text-sm text-slate-500 dark:text-slate-400">
          Configure local drives, NAS/SMB shares, S3-compatible buckets, SFTP servers, and cloud drives.
        </p>
      </div>

      {/* Add Form */}
      <form
        onSubmit={handleAdd}
        className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-4 shadow-xs"
      >
        <h2 className="text-sm font-semibold text-slate-900 dark:text-white flex items-center gap-2">
          <Plus className="h-4 w-4 text-blue-600" /> Add Destination
        </h2>

        {error && (
          <p className="text-xs text-red-600 dark:text-red-400 bg-red-50 dark:bg-red-950/30 rounded-md px-3 py-2">
            {error}
          </p>
        )}

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
              Name
            </label>
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="e.g. External USB Drive"
              className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
          </div>

          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-slate-400 mb-1">
              Backend Type
            </label>
            <select
              value={kind}
              onChange={(e) => {
                setKind(e.target.value as DestinationType);
                setConfig({});
                setTestResult(null);
              }}
              className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            >
              {DEST_TYPES.map((t) => (
                <option key={t} value={t}>
                  {DESTINATION_LABELS[t]}
                </option>
              ))}
            </select>
          </div>
        </div>

        {(kind === "local" || kind === "smb" || (isCloud && config.useOAuth !== "true")) && (
          <div className="space-y-2">
            <label className="block text-xs font-medium text-slate-600 dark:text-slate-400">
              {kind === "smb"
                ? "Network Share Path (e.g. \\\\NAS\\Backups)"
                : "Folder Path"}
            </label>
            <div className="flex gap-2">
              <input
                value={path}
                onChange={(e) => setPath(e.target.value)}
                placeholder={kind === "smb" ? "\\\\NAS\\Backups" : "D:\\Backups"}
                className="flex-1 rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm font-mono"
              />
              <button
                type="button"
                onClick={handleBrowse}
                className="inline-flex items-center gap-1.5 rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-2 text-sm font-medium hover:bg-slate-50 dark:hover:bg-slate-800 cursor-pointer"
              >
                <FolderOpen className="h-4 w-4" /> Browse
              </button>
            </div>
            {isCloud && detectedForKind.length > 0 && (
              <div className="flex flex-wrap items-center gap-2 text-xs">
                <span className="inline-flex items-center gap-1 text-emerald-600 dark:text-emerald-400">
                  <Sparkles className="h-3.5 w-3.5" /> Detected:
                </span>
                {detectedForKind.map((dp) => (
                  <button
                    key={dp}
                    type="button"
                    onClick={() => setPath(dp)}
                    className="rounded-md bg-emerald-50 dark:bg-emerald-950/40 px-2 py-1 text-emerald-700 dark:text-emerald-300 font-mono hover:underline cursor-pointer"
                  >
                    {dp}
                  </button>
                ))}
              </div>
            )}
          </div>
        )}

        {isCloud && (
          <div className="space-y-3 rounded-lg bg-slate-50 dark:bg-slate-800/40 p-3 border border-slate-200 dark:border-slate-800">
            <label className="inline-flex items-center gap-2 text-xs text-slate-600 dark:text-slate-300 cursor-pointer">
              <input
                type="checkbox"
                checked={config.useOAuth === "true"}
                onChange={(e) => {
                  const next = e.target.checked;
                  setConfig({ ...config, useOAuth: next ? "true" : "false" });
                  // Avoid leaving a local Windows drive path (e.g. D:\OneDrive) as a remote folder prefix
                  if (next && /^[a-zA-Z]:\\/.test(path)) {
                    setPath("");
                  }
                }}
                className="rounded accent-blue-600"
              />
              Use custom OAuth Client ID instead of local synced folder
            </label>
            {config.useOAuth === "true" && (
              <div className="space-y-3">
                {OAUTH_GUIDES[kind] && (
                  <div className="rounded-lg border border-blue-200 dark:border-blue-900/60 bg-blue-50/70 dark:bg-blue-950/30 p-3.5 text-xs space-y-2">
                    <div className="flex items-center justify-between gap-2 flex-wrap">
                      <p className="font-semibold text-blue-900 dark:text-blue-200 flex items-center gap-1.5">
                        <Info className="h-3.5 w-3.5 shrink-0" />
                        {OAUTH_GUIDES[kind]!.title}
                      </p>
                      <div className="flex items-center gap-3">
                        <button
                          type="button"
                          onClick={() => api.openExternalUrl(OAUTH_GUIDES[kind]!.consoleUrl)}
                          className="inline-flex items-center gap-1 font-medium text-blue-700 dark:text-blue-300 hover:underline cursor-pointer"
                        >
                          {OAUTH_GUIDES[kind]!.consoleLabel}
                          <ExternalLink className="h-3 w-3" />
                        </button>
                        {OAUTH_GUIDES[kind]!.tokenHelperUrl && (
                          <button
                            type="button"
                            onClick={() =>
                              api.openExternalUrl(OAUTH_GUIDES[kind]!.tokenHelperUrl!)
                            }
                            className="inline-flex items-center gap-1 font-medium text-blue-700 dark:text-blue-300 hover:underline cursor-pointer"
                          >
                            {OAUTH_GUIDES[kind]!.tokenHelperLabel}
                            <ExternalLink className="h-3 w-3" />
                          </button>
                        )}
                      </div>
                    </div>
                    <ol className="list-decimal list-inside space-y-1 text-blue-900/90 dark:text-blue-100/90">
                      {OAUTH_GUIDES[kind]!.steps.map((step, idx) => (
                        <li key={idx}>{step}</li>
                      ))}
                    </ol>
                    <p className="text-[11px] text-blue-800 dark:text-blue-200/80">
                      Required scopes:{" "}
                      <code className="rounded bg-blue-100 dark:bg-blue-900/60 px-1.5 py-0.5 font-mono">
                        {OAUTH_GUIDES[kind]!.scopes}
                      </code>
                    </p>
                    <p className="text-[11px] text-slate-600 dark:text-slate-400">
                      Secrets are stored in your OS keyring (Windows Credential Manager / macOS Keychain / Secret Service). For the easiest setup, leave OAuth unchecked and use a local synced folder.
                    </p>
                  </div>
                )}
                <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                  <input
                    value={config.clientId ?? ""}
                    onChange={(e) => setConfig({ ...config, clientId: e.target.value })}
                    placeholder="OAuth Client ID"
                    className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                  />
                  <input
                    type="password"
                    value={config.clientSecret ?? ""}
                    onChange={(e) => setConfig({ ...config, clientSecret: e.target.value })}
                    placeholder="OAuth Client Secret (optional)"
                    className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                  />
                  <input
                    type="password"
                    value={config.refreshToken ?? ""}
                    onChange={(e) => setConfig({ ...config, refreshToken: e.target.value })}
                    placeholder="OAuth Refresh Token (recommended)"
                    className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                  />
                  <input
                    type="password"
                    value={config.accessToken ?? ""}
                    onChange={(e) => setConfig({ ...config, accessToken: e.target.value })}
                    placeholder="Direct Access Token (optional)"
                    className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm"
                  />
                </div>
                <input
                  value={path}
                  onChange={(e) => setPath(e.target.value)}
                  placeholder="Optional remote folder prefix (e.g. Backups)"
                  className="w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-1.5 text-sm font-mono"
                />
              </div>
            )}
          </div>
        )}

        {kind === "s3" && (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            <input
              value={config.endpoint ?? ""}
              onChange={(e) => setConfig({ ...config, endpoint: e.target.value })}
              placeholder="Endpoint (optional for AWS, required for R2/B2/MinIO)"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
            <input
              value={config.bucket ?? ""}
              onChange={(e) => setConfig({ ...config, bucket: e.target.value })}
              placeholder="Bucket name"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
            <input
              value={config.region ?? "us-east-1"}
              onChange={(e) => setConfig({ ...config, region: e.target.value })}
              placeholder="Region (e.g. us-east-1)"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
            <input
              value={config.prefix ?? ""}
              onChange={(e) => setConfig({ ...config, prefix: e.target.value })}
              placeholder="Key prefix (e.g. backups/)"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
            <input
              value={config.accessKey ?? ""}
              onChange={(e) => setConfig({ ...config, accessKey: e.target.value })}
              placeholder="Access Key ID"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
            <input
              type="password"
              value={config.secretKey ?? ""}
              onChange={(e) => setConfig({ ...config, secretKey: e.target.value })}
              placeholder="Secret Access Key"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
          </div>
        )}

        {kind === "sftp" && (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            <input
              value={config.host ?? ""}
              onChange={(e) => setConfig({ ...config, host: e.target.value })}
              placeholder="Host (e.g. backup.example.com)"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
            <input
              value={config.port ?? "22"}
              onChange={(e) => setConfig({ ...config, port: e.target.value })}
              placeholder="Port (22)"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
            <input
              value={config.username ?? ""}
              onChange={(e) => setConfig({ ...config, username: e.target.value })}
              placeholder="Username"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm"
            />
            <input
              value={path}
              onChange={(e) => setPath(e.target.value)}
              placeholder="Remote path (e.g. /home/user/backups)"
              className="rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm font-mono"
            />
            <input
              value={config.identityFile ?? ""}
              onChange={(e) => setConfig({ ...config, identityFile: e.target.value })}
              placeholder="SSH private key path (optional, e.g. C:\Users\You\.ssh\id_ed25519)"
              className="md:col-span-2 rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-950 px-3 py-2 text-sm font-mono"
            />
          </div>
        )}

        {testResult && (
          <div
            className={`flex items-start gap-2 rounded-lg px-3 py-2 text-xs ${
              testResult.ok
                ? "bg-emerald-50 dark:bg-emerald-950/40 text-emerald-700 dark:text-emerald-300"
                : "bg-red-50 dark:bg-red-950/40 text-red-700 dark:text-red-300"
            }`}
          >
            {testResult.ok ? (
              <CheckCircle2 className="h-4 w-4 shrink-0 mt-0.5" />
            ) : (
              <XCircle className="h-4 w-4 shrink-0 mt-0.5" />
            )}
            <span>{testResult.message}</span>
          </div>
        )}

        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={handleTest}
            disabled={testing}
            className="rounded-lg border border-slate-300 dark:border-slate-700 px-3.5 py-2 text-sm font-medium hover:bg-slate-50 dark:hover:bg-slate-800 cursor-pointer"
          >
            {testing ? "Testing..." : "Test Connection"}
          </button>
          <button
            type="submit"
            className="rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 cursor-pointer"
          >
            Save Destination
          </button>
        </div>
      </form>

      {/* Saved List */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        {destinations.map((dest) => (
          <div
            key={dest.id}
            className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 flex items-start justify-between gap-3 shadow-xs"
          >
            <div className="flex items-start gap-3 min-w-0">
              <div className="rounded-lg bg-slate-100 dark:bg-slate-800 p-2 shrink-0">
                {destIcon(dest.kind)}
              </div>
              <div className="min-w-0">
                <h3 className="text-sm font-semibold text-slate-900 dark:text-white truncate">
                  {dest.name}
                </h3>
                <p className="text-xs text-slate-500 dark:text-slate-400">
                  {DESTINATION_LABELS[dest.kind]}
                </p>
                <p className="mt-1 text-xs font-mono text-slate-600 dark:text-slate-300 truncate">
                  {dest.path || dest.config.bucket || dest.config.host || "Custom OAuth"}
                </p>
              </div>
            </div>
            <button
              onClick={() => onDelete(dest.id)}
              className="rounded-md p-1.5 text-slate-400 hover:text-red-600 hover:bg-red-50 dark:hover:bg-red-950/40 cursor-pointer"
              title="Delete Destination"
            >
              <Trash2 className="h-4 w-4" />
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
