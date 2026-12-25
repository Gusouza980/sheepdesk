import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconExternalLink,
  IconGitBranch,
  IconGitHub,
  IconGitLab,
  IconRefresh,
  IconSearch,
  IconSparkles,
  IconTasks,
  IconX,
} from "./Icons";
import type { InitialLaunch } from "./AiSessionsTab";
import { language, locale, tr } from "./i18n";

export type GitHubIssue = {
  number: number;
  title: string;
  state: string;
  author: string;
  assignees: string[];
  labels: string[];
  url: string;
  body: string;
  updated_at: string;
};

type BranchOption = { name: string; remote: boolean };

type Props = {
  projectId: number;
  projectName: string;
  branches?: BranchOption[];
  provider?: string;
  close: () => void;
  openSettings: () => void;
  onImported: (createdBranch: boolean) => void;
  startWithAi?: (launch: InitialLaunch) => void;
};

function formatAgo(iso: string): string {
  const ts = new Date(iso).getTime();
  if (Number.isNaN(ts)) return iso;
  const minutes = Math.floor((Date.now() - ts) / 60000);
  if (minutes < 1) return tr.common.now;
  if (minutes < 60) return tr.common.minAgo2(minutes);
  if (minutes < 60 * 24) return tr.common.hAgo(Math.floor(minutes / 60));
  const days = Math.floor(minutes / 1440);
  return days < 30 ? tr.pulls.daysAgo(days) : new Date(iso).toLocaleDateString(locale());
}

function isForgeConfigError(message: string): boolean {
  return /401|403|404|auth|token|login|permiss|credencial|credential|not found|encontrad|acesso|access|scope|escopo|sem-login|remote|reposit|github|gitlab/i.test(
    message,
  );
}

function pickDefaultBase(branches?: BranchOption[]): string {
  if (!branches || branches.length === 0) return "";
  const locals = branches.filter((b) => !b.remote);
  const preferred = locals.find((b) => b.name === "main" || b.name === "master" || b.name === "develop");
  return preferred?.name ?? "";
}

export default function IssuesModal({
  projectId,
  projectName,
  branches,
  provider,
  close,
  openSettings,
  onImported,
  startWithAi,
}: Props) {
  const isGitLab = provider === "gitlab";
  const isGitHub = provider === "github";
  const providerLabel = isGitLab ? "GitLab" : isGitHub ? "GitHub" : tr.pulls.repositoryLabel;
  const ProviderIcon = isGitLab ? IconGitLab : isGitHub ? IconGitHub : IconTasks;
  const [issues, setIssues] = useState<GitHubIssue[] | null>(null);
  const [onlyMine, setOnlyMine] = useState(false);
  const [query, setQuery] = useState("");
  const [base, setBase] = useState(() => pickDefaultBase(branches));
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [importing, setImporting] = useState<{ number: number; createBranch: boolean } | null>(null);
  const [imported, setImported] = useState<Record<number, { taskId: number; createdBranch: boolean }>>({});
  const searchRef = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const list = await invoke<GitHubIssue[]>("github_issues", { id: projectId, onlyMine });
      setIssues(list);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [projectId, onlyMine]);

  useEffect(() => {
    load();
  }, [load]);

  useEffect(() => {
    searchRef.current?.focus();
  }, []);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !importing) {
        e.preventDefault();
        close();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close, importing]);

  const branchOptions = useMemo(() => {
    if (!branches || branches.length === 0) return [];
    const seen = new Set<string>();
    const ordered: BranchOption[] = [];
    for (const b of [...branches.filter((item) => !item.remote), ...branches.filter((item) => item.remote)]) {
      if (!b.name || b.name.endsWith("/HEAD") || seen.has(b.name)) continue;
      seen.add(b.name);
      ordered.push(b);
    }
    return ordered;
  }, [branches]);

  const filtered = useMemo(() => {
    const list = issues ?? [];
    const q = query.trim().toLowerCase();
    if (!q) return list;
    return list.filter((issue) => {
      const haystack = `#${issue.number} ${issue.number} ${issue.title} ${issue.labels.join(" ")}`.toLowerCase();
      return haystack.includes(q);
    });
  }, [issues, query, language()]);

  async function handleImport(issue: GitHubIssue, createBranch: boolean) {
    setImporting({ number: issue.number, createBranch });
    setError("");
    try {
      const taskId = await invoke<number>("import_github_issue", {
        id: projectId,
        number: issue.number,
        title: issue.title,
        url: issue.url,
        body: issue.body,
        createBranch,
        base: createBranch ? base || null : null,
      });
      setImported((prev) => ({
        ...prev,
        [issue.number]: { taskId, createdBranch: createBranch },
      }));
      onImported(createBranch);
    } catch (e) {
      setError(String(e));
    } finally {
      setImporting(null);
    }
  }

  return (
    <div
      className="overlay"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !importing) close();
      }}
    >
      <div className="modal wide" role="dialog" aria-modal="true" aria-label={tr.pulls.issues(providerLabel, projectName)}>
        <div className="row">
          <ProviderIcon size={18} className="ok" />
          <h2 className="grow ellipsis">
            {tr.pulls.issues2(providerLabel)} · <span className="muted">{projectName}</span>
          </h2>
          {issues && (
            <span className="pill mono" title={tr.pulls.issuesShown}>
              {filtered.length}/{issues.length}
            </span>
          )}
          <button
            type="button"
            className="ghost icon-btn"
            aria-label={tr.pulls.closeIssuesDialog}
            disabled={!!importing}
            onClick={close}
          >
            <IconX size={16} />
          </button>
        </div>

        <div className="toolbar-card">
          <div className="row grow" style={{ minWidth: 200 }}>
            <IconSearch size={14} className="muted" />
            <input
              ref={searchRef}
              className="grow"
              type="search"
              aria-label={tr.pulls.searchIssuesByNumberTitleOr}
              placeholder={tr.pulls.searchByNumberTitleOrLabel}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>

          <label className="check">
            <input
              type="checkbox"
              checked={onlyMine}
              disabled={loading || !!importing}
              onChange={(e) => setOnlyMine(e.target.checked)}
            />
            <span>{tr.pulls.assignedToMeOnly}</span>
          </label>

          <div className="row" title={tr.pulls.baseBranchUsedByImportBranch}>
            <IconGitBranch size={14} className="muted" />
            <select
              aria-label={tr.common.baseBranch}
              value={base}
              disabled={!!importing}
              onChange={(e) => setBase(e.target.value)}
            >
              <option value="">{tr.pulls.headCurrent}</option>
              {branchOptions.length > 0 ? (
                branchOptions.map((b) => (
                  <option key={b.name} value={b.name}>
                    {b.name}
                    {b.remote ? tr.pulls.remote : ""}
                  </option>
                ))
              ) : (
                <option value="main">main</option>
              )}
            </select>
          </div>

          <button type="button" disabled={loading || !!importing} onClick={load}>
            <IconRefresh size={14} />
            {loading ? tr.common.refreshing : tr.common.refresh}
          </button>
        </div>

        {error && (
          <div role="alert" className="banner danger">
            <IconAlert size={16} />
            <pre className="grow wrap">{error}</pre>
            {isForgeConfigError(error) && (
              <button
                type="button"
                onClick={() => {
                  close();
                  openSettings();
                }}
              >
                {isGitLab ? tr.pulls.setUpGitlab : isGitHub ? tr.pulls.setUpGithub : tr.pulls.setUpIntegrations}
              </button>
            )}
          </div>
        )}

        {loading && issues === null && <div className="empty muted">{tr.pulls.fetchingIssuesFrom(providerLabel)}</div>}

        {!loading && filtered.length === 0 && !error && (
          <div className="empty muted">
            <ProviderIcon size={28} />
            <p>
              {issues && issues.length > 0
                ? tr.pulls.noIssuesMatchFilter
                : onlyMine
                  ? tr.pulls.noIssuesAssignedToYou
                  : tr.pulls.noOpenIssuesFoundInThis}
            </p>
          </div>
        )}

        {filtered.length > 0 && (
          <div className="stack" style={{ maxHeight: "56vh", overflowY: "auto", paddingRight: 2 }}>
            {filtered.map((issue) => {
              const info = imported[issue.number];
              const isImportingTask = importing?.number === issue.number && !importing.createBranch;
              const isImportingBranch = importing?.number === issue.number && importing.createBranch;
              const preview = issue.body.replace(/\s+/g, " ").trim();

              return (
                <article
                  key={issue.number}
                  className="card"
                  style={info ? { borderColor: "var(--accent-border)" } : undefined}
                >
                  <div className="row">
                    <span className="mono muted">#{issue.number}</span>
                    <strong className="grow wrap">{issue.title}</strong>
                    {info && (
                      <span className="pill ok-pill" title={tr.pulls.taskCreated(info.taskId)}>
                        <IconCheck size={12} />
                        {tr.pulls.imported}
                      </span>
                    )}
                    <button
                      type="button"
                      className="ghost small"
                      title={isGitLab ? tr.pulls.openIssueOnGitlab : isGitHub ? tr.pulls.openIssueOnGithub : tr.pulls.openIssue}
                      onClick={() => openUrl(issue.url)}
                    >
                      <IconExternalLink size={14} />
                      {isGitLab ? "GitLab" : isGitHub ? "GitHub" : tr.common.open}
                    </button>
                  </div>

                  <div className="row small muted">
                    <span>
                      {tr.pulls.by(issue.author, (text) => <strong style={{ color: "var(--text-2)" }}>{text}</strong>)} · {formatAgo(issue.updated_at)}
                    </span>
                    {issue.state && issue.state !== "open" && <span className="tag">{issue.state}</span>}
                    {issue.assignees.length > 0 && (
                      <span className="chip">{issue.assignees.map((a) => `@${a}`).join(", ")}</span>
                    )}
                    {issue.labels.map((label) => (
                      <span key={label} className="tag">
                        {label}
                      </span>
                    ))}
                  </div>

                  {preview && <div className="muted small ellipsis">{preview}</div>}

                  <div className="row end">
                    {startWithAi && (
                      <button
                        type="button"
                        disabled={!!importing}
                        onClick={() => {
                          close();
                          startWithAi({ projectId, base: base || undefined, taskId: info?.taskId, issue: { number: issue.number, title: issue.title, url: issue.url }, about: { title: issue.title, body: issue.body } });
                        }}
                      >
                        <IconSparkles size={14} />
                        {tr.job.startWithAi}
                      </button>
                    )}
                    <button type="button" disabled={!!importing} onClick={() => handleImport(issue, false)}>
                      <IconTasks size={14} />
                      {isImportingTask ? tr.common.importing : tr.pulls.importTask}
                    </button>
                    <button type="button" className="primary" disabled={!!importing} onClick={() => handleImport(issue, true)}>
                      <IconGitBranch size={14} />
                      {isImportingBranch ? tr.common.creating : tr.pulls.importBranchFeat(issue.number)}
                    </button>
                  </div>
                </article>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
