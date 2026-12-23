import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Project } from "./api";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconCopy,
  IconCpu,
  IconFolder,
  IconPlay,
  IconRefresh,
  IconSearch,
  IconSparkles,
  IconTerminal,
  IconX,
} from "./Icons";
import Markdown from "./Markdown";
import { notify } from "./notifications";
import { GENERAL, openTerminal } from "./terminals";
import { locale, tr } from "./i18n";

export type CliSessionSummary = {
  id: string;
  cli: string;
  project_id: number | null;
  project_name: string | null;
  cwd: string;
  title: string;
  model: string;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cost_usd: number;
  messages_count: number;
  started_at: number;
  updated_at: number;
  duration_secs: number;
  resume_command: string;
};

export type HandoffPayload = {
  summary_markdown: string;
  target_command: string;
  cwd: string;
};

export type InitialHandoff = {
  projectId: number | null;
  cwd: string;
  title: string;
  cli?: string;
  sessionId?: string;
};

type Props = {
  projects: Project[];
  initialHandoff?: InitialHandoff | null;
  onConsumeInitialHandoff?: () => void;
  onFocusTerminal: (projectId: number, sessionKey: number) => void;
  onOpenSettings: () => void;
};

const TARGET_AGENTS: { id: string; label: string }[] = [
  { id: "claude", label: "Claude Code" },
  { id: "codex", label: "Codex" },
  { id: "cursor", label: "Cursor" },
  { id: "gemini", label: "Gemini CLI" },
];

type CliFilter = "all" | "claude" | "codex" | "cursor" | "gemini";

function normalizeCliId(cli: string): string {
  const lower = cli.trim().toLowerCase();
  if (lower.includes("claude")) return "claude";
  if (lower.includes("codex")) return "codex";
  if (lower.includes("cursor")) return "cursor";
  if (lower.includes("gemini")) return "gemini";
  return lower;
}

function cliLabel(cli: string): string {
  const norm = normalizeCliId(cli);
  const found = TARGET_AGENTS.find((a) => a.id === norm);
  return found ? found.label : cli || "CLI";
}

function formatTokens(count: number): string {
  const n = Number.isFinite(count) ? Math.max(0, count) : 0;
  if (n >= 1_000_000_000) return `${(n / 1_000_000_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}B`;
  if (n >= 1_000_000) return `${(n / 1_000_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}M`;
  if (n >= 1_000) return `${(n / 1_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}k`;
  return String(Math.round(n));
}

function formatDateTime(ts: number): { relative: string; full: string } {
  if (!ts) return { relative: "—", full: "" };
  const ms = ts < 1_000_000_000_000 ? ts * 1000 : ts;
  const date = new Date(ms);
  const full = date.toLocaleString(locale());
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 60) return { relative: tr.common.now, full };
  if (diffSec < 3600) return { relative: tr.common.minAgo(Math.floor(diffSec / 60)), full };
  if (diffSec < 86400) return { relative: tr.common.hAgo(Math.floor(diffSec / 3600)), full };
  if (diffSec < 7 * 86400) return { relative: tr.aiHub.dAgo(Math.floor(diffSec / 86400)), full };
  return { relative: date.toLocaleDateString(locale()), full };
}

function formatDuration(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return "< 1m";
  const total = Math.floor(secs);
  if (total < 60) return "< 1m";
  const hours = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const remSecs = total % 60;
  if (hours > 0) {
    return `${hours}h ${String(mins).padStart(2, "0")}m`;
  }
  return `${mins}m ${String(remSecs).padStart(2, "0")}s`;
}

function defaultTargetAgent(originCli?: string): string {
  const norm = normalizeCliId(originCli ?? "");
  if (norm === "claude") return "codex";
  return "claude";
}

export default function AiHistoryTab({
  projects,
  initialHandoff,
  onConsumeInitialHandoff,
  onFocusTerminal,
  onOpenSettings,
}: Props) {
  const [sessions, setSessions] = useState<CliSessionSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [cliFilter, setCliFilter] = useState<CliFilter>("all");
  const [projectFilter, setProjectFilter] = useState<string>("all");
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [handoffDraft, setHandoffDraft] = useState<InitialHandoff | null>(null);

  const copyTimer = useRef<number | null>(null);

  const loadSessions = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const list = await invoke<CliSessionSummary[]>("ai_cli_sessions", { limit: 150 });
      setSessions(list);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadSessions();
  }, [loadSessions]);

  useEffect(() => {
    if (!initialHandoff) return;
    setHandoffDraft(initialHandoff);
    onConsumeInitialHandoff?.();
  }, [initialHandoff, onConsumeInitialHandoff]);

  useEffect(() => {
    return () => {
      if (copyTimer.current != null) window.clearTimeout(copyTimer.current);
    };
  }, []);

  const filteredSessions = useMemo(() => {
    const q = query.trim().toLowerCase();
    const selectedProj =
      projectFilter !== "all" ? projects.find((p) => p.id === Number(projectFilter)) : undefined;

    return [...sessions]
      .filter((s) => {
        if (cliFilter !== "all" && normalizeCliId(s.cli) !== cliFilter) {
          return false;
        }
        if (projectFilter !== "all") {
          const pid = Number(projectFilter);
          const byId = s.project_id === pid;
          const byPath =
            s.project_id == null &&
            selectedProj?.path &&
            s.cwd.toLowerCase().startsWith(selectedProj.path.toLowerCase());
          if (!byId && !byPath) return false;
        }
        if (q) {
          const haystack = `${s.title} ${s.cwd} ${s.project_name ?? ""} ${s.model} ${s.id}`.toLowerCase();
          if (!haystack.includes(q)) return false;
        }
        return true;
      })
      .sort((a, b) => (b.updated_at || 0) - (a.updated_at || 0));
  }, [sessions, cliFilter, projectFilter, query, projects]);

  function handleCopyCommand(id: string, command: string) {
    navigator.clipboard.writeText(command).then(() => {
      setCopiedId(id);
      if (copyTimer.current != null) window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopiedId(null), 1800);
    });
  }

  function handleResume(s: CliSessionSummary) {
    const targetProjectId = s.project_id ?? GENERAL;
    const pty = openTerminal({
      projectId: targetProjectId,
      title: `${cliLabel(s.cli)} · ${tr.aiHub.resume}`,
      shell: "default",
      cwd: s.cwd || undefined,
      command: s.resume_command,
      agent: normalizeCliId(s.cli),
    });
    notify(tr.aiHub.sessionResumedInTerminal, s.title || s.cwd, "info");
    onFocusTerminal(targetProjectId, pty.key);
  }

  return (
    <section className="section-block ai-history-tab">
      <div className="toolbar-card">
        <div className="row grow" style={{ minWidth: 220 }}>
          <IconSearch size={15} className="muted" />
          <input
            type="search"
            className="grow"
            aria-label={tr.aiHub.searchSessionsByTitleOrFolder}
            placeholder={tr.aiHub.searchByTitlePromptOrFolder}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>

        <div className="segmented" role="group" aria-label={tr.aiHub.filterByCli}>
          <button
            type="button"
            className={cliFilter === "all" ? "active" : ""}
            aria-pressed={cliFilter === "all"}
            onClick={() => setCliFilter("all")}
          >
            {tr.common.all}
          </button>
          <button
            type="button"
            className={cliFilter === "claude" ? "active" : ""}
            aria-pressed={cliFilter === "claude"}
            onClick={() => setCliFilter("claude")}
          >
            Claude Code
          </button>
          <button
            type="button"
            className={cliFilter === "codex" ? "active" : ""}
            aria-pressed={cliFilter === "codex"}
            onClick={() => setCliFilter("codex")}
          >
            Codex
          </button>
          <button
            type="button"
            className={cliFilter === "cursor" ? "active" : ""}
            aria-pressed={cliFilter === "cursor"}
            onClick={() => setCliFilter("cursor")}
          >
            Cursor
          </button>
          <button
            type="button"
            className={cliFilter === "gemini" ? "active" : ""}
            aria-pressed={cliFilter === "gemini"}
            onClick={() => setCliFilter("gemini")}
          >
            Gemini CLI
          </button>
        </div>

        <select
          aria-label={tr.aiHub.filterHistoryByProject}
          value={projectFilter}
          onChange={(e) => setProjectFilter(e.target.value)}
        >
          <option value="all">{tr.common.allProjects}</option>
          {projects.map((p) => (
            <option key={p.id} value={String(p.id)}>
              {p.name}
            </option>
          ))}
        </select>

        <button type="button" className="ghost" disabled={loading} onClick={() => void loadSessions()}>
          <IconRefresh size={14} />
          {loading ? tr.common.refreshing : tr.common.refresh}
        </button>

        <button
          type="button"
          className="dashed"
          onClick={() => {
            const proj =
              projectFilter !== "all" ? projects.find((p) => p.id === Number(projectFilter)) : projects[0];
            setHandoffDraft({
              projectId: proj?.id ?? null,
              cwd: proj?.path ?? "",
              title: proj ? tr.aiHub.handoffIn(proj.name) : tr.aiHub.standaloneHandoff,
            });
          }}
        >
          <IconSparkles size={14} />
          {tr.aiHub.newHandoff}
        </button>
      </div>

      {error && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <span className="grow">{tr.aiHub.couldNotLoadSessionHistory(error)}</span>
          <button type="button" className="ghost" onClick={() => void loadSessions()}>
            {tr.common.tryAgain}
          </button>
        </div>
      )}

      {loading && sessions.length === 0 ? (
        <div className="empty">
          <span className="spinner" />
          <div className="muted">{tr.aiHub.readingLocalSessionHistoryClaudeCode}</div>
        </div>
      ) : filteredSessions.length === 0 ? (
        <div className="empty">
          <IconClock size={28} className="muted" />
          <strong>{tr.aiHub.noSessionsFound}</strong>
          <p className="muted small">
            {sessions.length === 0
              ? tr.aiHub.noPreviousClaudeCodeCodexCursor
              : tr.aiHub.noSessionsMatchCurrentFilters}
          </p>
          {(query || cliFilter !== "all" || projectFilter !== "all") && (
            <button
              type="button"
              className="ghost"
              onClick={() => {
                setQuery("");
                setCliFilter("all");
                setProjectFilter("all");
              }}
            >
              {tr.common.clearFilters}
            </button>
          )}
        </div>
      ) : (
        <div className="ai-history-list">
          {filteredSessions.map((s) => {
            const date = formatDateTime(s.updated_at);
            const totalTokens = s.input_tokens + s.output_tokens + s.cache_read_tokens;

            return (
              <article key={`${s.cli}:${s.id}`} className="card ai-history-card">
                <div className="row">
                  <span className="pill ok-pill">
                    <IconTerminal size={12} />
                    {cliLabel(s.cli)}
                  </span>
                  {s.model && <span className="chip mono small">{s.model}</span>}
                  <span className="tag">
                    <IconFolder size={12} />
                    {s.project_name || tr.aiHub.externalFolder}
                  </span>
                  <span className="muted small row" style={{ marginLeft: "auto" }} title={date.full}>
                    <IconClock size={12} />
                    {date.relative}
                  </span>
                </div>

                <div className="card-title">{s.title || tr.aiHub.untitledSession}</div>

                <div className="row small" title={s.cwd}>
                  <span className="mono muted ellipsis grow">{s.cwd || tr.aiHub.directoryNotProvided}</span>
                  {s.started_at > 0 && <span
                    className="chip mono small"
                    title={
                      s.started_at
                        ? tr.aiHub.started(formatDateTime(s.started_at).full)
                        : tr.aiHub.sessionDuration
                    }
                  >
                    {tr.aiHub.duration(formatDuration(s.duration_secs))}
                  </span>}
                  <span className="chip mono small">
                    {s.messages_count} {s.messages_count === 1 ? tr.aiHub.message : tr.aiHub.messages}
                  </span>
                </div>

                {totalTokens > 0 && <div className="row chips mono small">
                  <span className="chip" title={tr.aiHub.inputOutputCache({ tokens: formatTokens(s.input_tokens), tokens2: formatTokens(s.output_tokens), tokens3: formatTokens(s.cache_read_tokens) })}>
                    <IconCpu size={12} style={{ verticalAlign: "-2px", marginRight: 4 }} />
                    {formatTokens(totalTokens)} tokens
                  </span>
                  <span className="chip muted">In {formatTokens(s.input_tokens)}</span>
                  <span className="chip muted">Out {formatTokens(s.output_tokens)}</span>
                  {s.cache_read_tokens > 0 && (
                    <span className="chip muted">Cache {formatTokens(s.cache_read_tokens)}</span>
                  )}
                </div>}

                <div className="card-foot">
                  {(s.resume_command || normalizeCliId(s.cli) !== "cursor") && <button
                    type="button"
                    className="start"
                    disabled={!s.resume_command}
                    title={s.resume_command || tr.aiHub.resumeCommandUnavailable}
                    onClick={() => handleResume(s)}
                  >
                    <IconPlay size={14} />
                    {tr.aiHub.resumeResume}
                  </button>}

                  <button
                    type="button"
                    className="ghost"
                    onClick={() =>
                      setHandoffDraft({
                        projectId: s.project_id,
                        cwd: s.cwd,
                        title: s.title || s.cwd,
                        cli: s.cli,
                        sessionId: s.id,
                      })
                    }
                  >
                    <IconSparkles size={14} />
                    Handoff
                  </button>

                  {s.resume_command && (
                    <button
                      type="button"
                      className="ghost"
                      style={{ marginLeft: "auto" }}
                      title={tr.aiHub.copyCommand(s.resume_command)}
                      onClick={() => handleCopyCommand(s.id, s.resume_command)}
                    >
                      {copiedId === s.id ? <IconCheck size={13} /> : <IconCopy size={13} />}
                      {copiedId === s.id ? tr.common.copied : tr.common.copyCommand}
                    </button>
                  )}
                </div>
              </article>
            );
          })}
        </div>
      )}

      {handoffDraft && (
        <HandoffModal
          projects={projects}
          draft={handoffDraft}
          close={() => setHandoffDraft(null)}
          onFocusTerminal={onFocusTerminal}
          onOpenSettings={onOpenSettings}
        />
      )}
    </section>
  );
}

function HandoffModal({
  projects,
  draft,
  close,
  onFocusTerminal,
  onOpenSettings,
}: {
  projects: Project[];
  draft: InitialHandoff;
  close: () => void;
  onFocusTerminal: (projectId: number, sessionKey: number) => void;
  onOpenSettings: () => void;
}) {
  const [targetAgent, setTargetAgent] = useState<string>(() => defaultTargetAgent(draft.cli));
  const [useAiSummary, setUseAiSummary] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [payload, setPayload] = useState<HandoffPayload | null>(null);
  const [showRaw, setShowRaw] = useState(false);
  const [copiedSummary, setCopiedSummary] = useState(false);
  const [copiedCmd, setCopiedCmd] = useState(false);

  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !busy) {
        e.preventDefault();
        close();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, close]);

  useEffect(() => {
    return () => {
      if (timerRef.current != null) window.clearTimeout(timerRef.current);
    };
  }, []);

  async function buildHandoff() {
    setBusy(true);
    setError("");
    try {
      const res = await invoke<HandoffPayload>("ai_build_handoff", {
        projectId: draft.projectId,
        cwd: draft.cwd,
        sessionId: draft.sessionId ?? null,
        cli: draft.cli ?? null,
        targetAgent,
        useAiSummary,
      });
      setPayload(res);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  function copySummary() {
    if (!payload) return;
    navigator.clipboard.writeText(payload.summary_markdown).then(() => {
      setCopiedSummary(true);
      if (timerRef.current != null) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => setCopiedSummary(false), 1800);
    });
  }

  function copyTargetCommand() {
    if (!payload) return;
    navigator.clipboard.writeText(payload.target_command).then(() => {
      setCopiedCmd(true);
      if (timerRef.current != null) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => setCopiedCmd(false), 1800);
    });
  }

  function openTargetInTerminal() {
    if (!payload) return;
    const targetProjectId = draft.projectId ?? GENERAL;
    const cwd = payload.cwd || draft.cwd || undefined;
    const pty = openTerminal({
      projectId: targetProjectId,
      title: `${cliLabel(targetAgent)} · Handoff`,
      shell: "default",
      cwd,
      command: payload.target_command || undefined,
      agent: targetAgent,
    });
    notify(tr.aiHub.handoffOpenedInTerminal, tr.aiHub.starting(cliLabel(targetAgent)), "success");
    close();
    onFocusTerminal(targetProjectId, pty.key);
  }

  return (
    <div className="overlay" onClick={() => !busy && close()}>
      <div
        className="modal wide"
        role="dialog"
        aria-label={tr.aiHub.handoffBetweenAiAgents}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="row">
          <IconSparkles size={18} className="ok" />
          <h2 className="grow">{tr.aiHub.handoffBetweenAiAgents2}</h2>
          <button type="button" className="ghost" disabled={busy} aria-label={tr.common.close} onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        <div className="banner info">
          <div className="grow" style={{ minWidth: 0 }}>
            <div className="small">
              <strong>{tr.aiHub.source}</strong> {draft.title || tr.aiHub.session}
              {draft.cli ? ` (${cliLabel(draft.cli)})` : ""}
            </div>
            {draft.cwd && <div className="mono small muted ellipsis">{draft.cwd}</div>}
          </div>
        </div>

        <label>
          {tr.aiHub.targetAgent}
          <div className="row">
            {TARGET_AGENTS.map((a) => (
              <button
                key={a.id}
                type="button"
                disabled={busy}
                className={"pick" + (targetAgent === a.id ? " active" : "")}
                onClick={() => setTargetAgent(a.id)}
              >
                {a.label}
              </button>
            ))}
          </div>
        </label>

        <div className="row" style={{ justifyContent: "space-between" }}>
          <label className="check">
            <input
              type="checkbox"
              checked={useAiSummary}
              disabled={busy}
              onChange={(e) => setUseAiSummary(e.target.checked)}
            />
            <span>{tr.aiHub.summarizeContextAndDiffWithAi}</span>
          </label>

          <button
            type="button"
            className="ghost small"
            onClick={() => {
              close();
              onOpenSettings();
            }}
          >
            {tr.aiHub.setUpAiProvider}
          </button>
        </div>

        <div className="row">
          <button type="button" className="primary" disabled={busy} onClick={() => void buildHandoff()}>
            {busy ? <span className="spinner" /> : <IconSparkles size={14} />}
            {busy ? tr.aiHub.generatingHandoffSummary : tr.aiHub.generateHandoff}
          </button>
        </div>

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={15} />
            <span className="grow">{error}</span>
            <button
              type="button"
              className="ghost"
              onClick={() => {
                close();
                onOpenSettings();
              }}
            >
              {tr.aiHub.aiSettings}
            </button>
          </div>
        )}

        {payload && (
          <div className="stack">
            <div className="row">
              <strong className="small grow">{tr.aiHub.contextSummaryGenerated}</strong>
              <button type="button" className="ghost small" onClick={() => setShowRaw((v) => !v)}>
                {showRaw ? tr.aiHub.viewFormatted : tr.aiHub.viewMarkdown}
              </button>
              <button type="button" className="ghost small" onClick={copySummary}>
                {copiedSummary ? <IconCheck size={13} /> : <IconCopy size={13} />}
                {copiedSummary ? tr.aiHub.summaryCopied : tr.aiHub.copySummary}
              </button>
            </div>

            {showRaw ? (
              <textarea
                readOnly
                rows={9}
                className="mono"
                value={payload.summary_markdown}
                aria-label={tr.aiHub.summaryInMarkdown}
              />
            ) : (
              <div className="handoff-summary panel">
                <Markdown text={payload.summary_markdown} />
              </div>
            )}

            <div>
              <div className="row">
                <span className="small muted grow">{tr.aiHub.commandForTargetAgent}</span>
                <button type="button" className="ghost small" onClick={copyTargetCommand}>
                  {copiedCmd ? <IconCheck size={13} /> : <IconCopy size={13} />}
                  {copiedCmd ? tr.common.copied : tr.common.copyCommand}
                </button>
              </div>
              <code className="command">{payload.target_command}</code>
            </div>

            <div className="row" style={{ justifyContent: "flex-end" }}>
              <button type="button" className="ghost" onClick={copySummary}>
                {copiedSummary ? <IconCheck size={14} /> : <IconCopy size={14} />}
                {tr.aiHub.copySummary}
              </button>
              <button type="button" className="start" onClick={openTargetInTerminal}>
                <IconTerminal size={14} />
                {tr.aiHub.openNewAiInTerminal}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
