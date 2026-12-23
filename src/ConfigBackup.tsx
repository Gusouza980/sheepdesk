import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ChangeEvent, useEffect, useRef, useState } from "react";
import { IconAlert, IconCheck, IconDownload, IconExternalLink, IconGitHub, IconPlus, IconRefresh, IconShield, IconX } from "./Icons";
import { locale, tr } from "./i18n";

type SyncStatus = {
  gist_id: string | null;
  gist_url: string | null;
  last_sync_at: number | null;
  has_github_token: boolean;
};

export type ImportSummary = {
  projects_added: number;
  projects_matched: number;
  profiles_saved: number;
  commands_added: number;
  healthchecks_added: number;
  http_requests_added: number;
  queries_added: number;
  ai_settings_restored: boolean;
};

type Props = {
  onImported?: () => void;
};

type PendingImport = {
  fileName: string;
  json: string;
};

function todayDateStamp(): string {
  const now = new Date();
  const yyyy = now.getFullYear();
  const mm = String(now.getMonth() + 1).padStart(2, "0");
  const dd = String(now.getDate()).padStart(2, "0");
  return `${yyyy}-${mm}-${dd}`;
}

export default function ConfigBackup({ onImported }: Props) {
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState<"export" | "import" | "sync-push" | "sync-pull" | null>(null);
  const [error, setError] = useState("");
  const [exportedFile, setExportedFile] = useState("");
  const [pending, setPending] = useState<PendingImport | null>(null);
  const [summary, setSummary] = useState<ImportSummary | null>(null);
  const [syncStatus, setSyncStatus] = useState<SyncStatus | null>(null);
  const [gistIdInput, setGistIdInput] = useState("");

  useEffect(() => {
    invoke<SyncStatus>("config_sync_status")
      .then((s) => {
        setSyncStatus(s);
        if (s.gist_id) setGistIdInput(s.gist_id);
      })
      .catch(() => {});
  }, []);

  async function handleSyncPush() {
    setBusy("sync-push");
    setError("");
    try {
      const next = await invoke<SyncStatus>("config_sync_push", {
        gistId: gistIdInput.trim() || null,
      });
      setSyncStatus(next);
      if (next.gist_id) setGistIdInput(next.gist_id);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function handleSyncPull() {
    const id = gistIdInput.trim();
    if (!id) {
      setError(tr.system.enterGistIdOrUrlTo);
      return;
    }
    setBusy("sync-pull");
    setError("");
    try {
      const res = await invoke<ImportSummary>("config_sync_pull", { gistId: id });
      setSummary(res);
      const next = await invoke<SyncStatus>("config_sync_status").catch(() => null);
      if (next) setSyncStatus(next);
      onImported?.();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function handleExport() {
    setBusy("export");
    setError("");
    setExportedFile("");
    try {
      const json = await invoke<string>("export_config");
      const fileName = `sheepdesk-config-${todayDateStamp()}.json`;
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = fileName;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      URL.revokeObjectURL(url);
      setExportedFile(fileName);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function handleFileSelected(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;

    setError("");
    setExportedFile("");
    setSummary(null);
    try {
      const text = await file.text();
      JSON.parse(text);
      setPending({ fileName: file.name, json: text });
    } catch (err) {
      setPending(null);
      setError(tr.system.invalidJsonFile(String(err)));
    }
  }

  async function confirmImport() {
    if (!pending) return;
    setBusy("import");
    setError("");
    try {
      const res = await invoke<ImportSummary>("import_config", { json: pending.json });
      setSummary(res);
      setPending(null);
      onImported?.();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  return (
    <section className="panel">
      <div className="panel-head">
        <div className="section-title">
          <IconShield size={16} />
          <h2>{tr.system.exportAndImportSettings}</h2>
        </div>
      </div>

      <div className="banner info small">
        <IconShield size={15} />
        <span className="grow">
          {tr.system.forYourSecurityAuthenticationTokensGithub}
        </span>
      </div>

      <div className="row">
        <button type="button" className="primary" disabled={busy !== null} onClick={handleExport}>
          <IconDownload size={14} />
          {busy === "export" ? tr.system.exporting : tr.system.exportSettingsJson}
        </button>

        <button
          type="button"
          disabled={busy !== null}
          onClick={() => fileInputRef.current?.click()}
        >
          <IconPlus size={14} />
          {busy === "import" ? tr.common.importing : tr.system.importSettingsJson}
        </button>

        <input
          ref={fileInputRef}
          type="file"
          accept=".json,application/json"
          hidden
          onChange={handleFileSelected}
        />
      </div>

      {pending && (
        <div role="status" className="banner warning">
          <span className="grow small">
            {tr.system.selectedFileImportTheseSettings(pending.fileName)}
          </span>
          <button type="button" className="start" disabled={busy !== null} onClick={confirmImport}>
            <IconCheck size={14} />
            {busy === "import" ? tr.common.applying : tr.system.confirmImport}
          </button>
          <button type="button" className="ghost" disabled={busy !== null} onClick={() => setPending(null)}>
            <IconX size={14} />
            {tr.common.cancel}
          </button>
        </div>
      )}

      <div className="card stack" style={{ marginTop: 12 }}>
        <div className="row between wrap">
          <div className="row">
            <IconGitHub size={15} />
            <strong>{tr.system.cloudSyncGithubSecretGist}</strong>
          </div>
          {syncStatus && (
            <span className={syncStatus.has_github_token ? "pill ok-pill" : "tag"}>
              {syncStatus.has_github_token ? tr.system.githubConnected : tr.system.connectGithubAbove}
            </span>
          )}
        </div>
        <p className="muted small">
          {tr.system.saveWorkspacesProjectsProfilesSkillsSnippets}
        </p>
        <div className="row wrap">
          <input
            className="grow mono small"
            placeholder={tr.system.gistIdOrUrlLeaveEmpty}
            value={gistIdInput}
            onChange={(e) => setGistIdInput(e.target.value)}
          />
          <button
            type="button"
            className="primary"
            disabled={busy !== null || !syncStatus?.has_github_token}
            onClick={handleSyncPush}
          >
            <IconRefresh size={14} className={busy === "sync-push" ? "spin" : ""} />
            {busy === "sync-push" ? tr.common.uploading : tr.system.uploadToSecretGist}
          </button>
          <button
            type="button"
            disabled={busy !== null || !syncStatus?.has_github_token || !gistIdInput.trim()}
            onClick={handleSyncPull}
          >
            <IconDownload size={14} />
            {busy === "sync-pull" ? tr.system.restoring : tr.system.pullFromGist}
          </button>
          {syncStatus?.gist_url && (
            <button type="button" className="ghost" onClick={() => openUrl(syncStatus.gist_url!)}>
              <IconExternalLink size={14} /> {tr.system.openGist}
            </button>
          )}
        </div>
        {syncStatus?.last_sync_at && (
          <span className="small muted">
            {tr.system.lastSync(new Date(syncStatus.last_sync_at * 1000).toLocaleString(locale()))}
          </span>
        )}
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={16} />
          <span className="grow small wrap">{error}</span>
          <button type="button" className="ghost icon-btn" aria-label={tr.common.dismissError} onClick={() => setError("")}>
            <IconX size={14} />
          </button>
        </div>
      )}

      {exportedFile && (
        <div role="status" className="banner success">
          <IconCheck size={15} />
          <span className="grow small">
            {tr.system.settingsExportedTo(exportedFile)}.
          </span>
        </div>
      )}

      {summary && (
        <div role="status" className="card">
          <div className="row">
            <IconCheck size={15} className="ok" />
            <strong className="grow">{tr.system.settingsImported}</strong>
          </div>
          <div className="row chips">
            <span className="chip">
              {tr.system.projectsAdded(summary.projects_added)}
            </span>
            <span className="chip">
              {tr.system.projectsMatched(summary.projects_matched)}
            </span>
            <span className="chip">
              {tr.system.profilesSaved(summary.profiles_saved)}
            </span>
            <span className="chip">
              {tr.system.commandsAdded(summary.commands_added)}
            </span>
            <span className="chip">
              {tr.system.healthChecksAdded(summary.healthchecks_added)}
            </span>
            <span className="chip">
              {tr.system.httpRequestsAdded(summary.http_requests_added)}
            </span>
            <span className="chip">
              {tr.system.queriesAdded(summary.queries_added)}
            </span>
            <span className={summary.ai_settings_restored ? "pill ok-pill" : "tag"}>
              {tr.system.aiSettingsRestored} {summary.ai_settings_restored ? tr.system.yes : tr.system.no}
            </span>
          </div>
        </div>
      )}
    </section>
  );
}
