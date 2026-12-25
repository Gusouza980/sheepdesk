import { invoke } from "@tauri-apps/api/core";
import OtherWorktrees from "./OtherWorktrees";
import PreReview from "./PreReview";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { SEVERITY_NAMES, type SettingsView, type Severity } from "./ai";
import type { SkillView } from "./AiSkillsTab";
import { Project } from "./api";
import { parseDiff } from "./diff";
import DiffView from "./DiffView";
import {
  IconAlert,
  IconBox,
  IconCheck,
  IconChevronRight,
  IconClock,
  IconCode,
  IconCopy,
  IconCpu,
  IconExternalLink,
  IconFolder,
  IconGitBranch,
  IconPlay,
  IconPlus,
  IconPullRequest,
  IconRefresh,
  IconSearch,
  IconShield,
  IconSparkles,
  IconTerminal,
  IconTrash,
  IconX,
  IconZap,
} from "./Icons";
import { notify } from "./notifications";
import { aiSessionById, closeSession, focusAiSession, getVersion, openTerminal, subscribe } from "./terminals";
import { decimal, locale, tr } from "./i18n";

export type InitialLaunch = {
  projectId: number;
  branch?: string;
  prompt?: string;
  taskId?: number;
};

export type AiCliInfo = {
  id: string;
  name: string;
  command: string;
  available: boolean;
  version: string;
};

export type AiSessionView = {
  id: string;
  project_id: number;
  project_name: string;
  agent: string;
  model: string;
  branch: string;
  base_branch: string;
  worktree_path: string;
  prompt: string;
  permission_mode: "plan" | "default" | "auto" | string;
  task_id: number | null;
  status: string;
  created_at: number;
  updated_at: number;
  changed_files: number;
  insertions: number;
  deletions: number;
  worktree_exists: boolean;
  ahead_commits: number;
  arena_id?: string | null;
};

export type ArenaLaunchResult = {
  arena_id: string;
  session_a: LaunchSessionResult;
  session_b: LaunchSessionResult;
};

export type ProjectPlaybook = {
  project_id: number;
  enabled: boolean;
  run_tests: boolean;
  custom_command: string;
  updated_at: number;
};

export type PlaybookRunResult = {
  ok: boolean;
  summary: string;
  tests_ok: boolean | null;
  command_ok: boolean | null;
  output: string;
  duration_ms: number;
};

export type LaunchSessionResult = {
  session: {
    id: string;
    project_id: number;
    agent: string;
    model: string;
    branch: string;
    base_branch: string;
    worktree_path: string;
    prompt: string;
    permission_mode: string;
    task_id: number | null;
    status: string;
    created_at: number;
    updated_at: number;
  };
  launch_command: string;
};

export type WorktreeFileChange = {
  path: string;
  orig: string | null;
  code: string;
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
  conflict: boolean;
};

export type WorktreeReview = {
  session_id: string;
  branch: string;
  base_branch: string;
  files: WorktreeFileChange[];
  diff: string;
  commits: { hash: string; author: string; date: string; subject: string }[];
};

export type TestFramework = {
  id: string;
  label: string;
  runner: string;
  command: string;
  via_container: boolean;
};

export type TestCaseResult = {
  name: string;
  status: string;
  duration_ms: number | null;
  message: string | null;
};

export type TestRunOutput = {
  framework: string;
  command: string;
  passed: number;
  failed: number;
  skipped: number;
  duration_ms: number;
  exit_code: number;
  ok: boolean;
  output: string;
  cases: TestCaseResult[];
  changed_only: boolean;
};

export type CreatedPull = {
  number: number;
  title: string;
  url: string;
  draft: boolean;
};

export type WorktreeCrossReviewFinding = {
  severity: Severity | string;
  file: string;
  line: number | null;
  title: string;
  description: string;
  suggestion: string | null;
};

export type WorktreeCrossReview = {
  session_id: string;
  reviewer_provider: string;
  reviewer_model: string;
  review: {
    summary: string;
    findings: WorktreeCrossReviewFinding[];
    unparsed: string[];
  };
  fix_prompt: string;
  created_at: number;
};

type SessionStatusFilter = "all" | "active" | "ready" | "done";
type ReviewModalTab = "diff" | "tests" | "cross-review" | "pr";
type TestCaseStatusFilter = "all" | "passed" | "failed" | "skipped";

type Props = {
  projects: Project[];
  addProject: () => void;
  initialLaunch?: InitialLaunch | null;
  onConsumeInitialLaunch?: () => void;
  onFocusTerminal: (projectId: number, sessionKey: number) => void;
  onOpenHandoff?: (session: AiSessionView) => void;
};

const AGENTS: { id: string; label: string }[] = [
  { id: "claude", label: "Claude Code" },
  { id: "codex", label: "Codex" },
  { id: "cursor", label: "Cursor" },
  { id: "gemini", label: "Gemini" },
];

const PERMISSION_MODES: { id: "plan" | "default" | "auto"; label: string; badge: string; hint: string }[] = [
  {
    id: "plan",
    get label() { return tr.aiSessions.readOnlyPlan; },
    get badge() { return tr.aiSessions.readOnly; },
    get hint() { return tr.aiSessions.analyzesAndProposesChangesWithoutAutomatically; },
  },
  {
    id: "default",
    get label() { return tr.aiSessions.defaultWithConfirmations; },
    get badge() { return tr.common.default2; },
    get hint() { return tr.aiSessions.asksForApprovalBeforeRunningCommands; },
  },
  {
    id: "auto",
    get label() { return tr.aiSessions.autonomousInIsolatedWorktree; },
    get badge() { return tr.aiSessions.autonomous; },
    get hint() { return tr.aiSessions.runsWithFullAutonomyInsideIsolated; },
  },
];

function agentLabel(agent: string): string {
  const found = AGENTS.find((a) => a.id === agent);
  return found ? found.label : agent;
}

function permissionInfo(mode: string) {
  const found = PERMISSION_MODES.find((m) => m.id === mode);
  if (found) return found;
  return { id: mode, label: mode, badge: mode, hint: "" };
}

function slugify(raw: string): string {
  return raw
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 32)
    .replace(/-+$/, "");
}

function suggestBranchName(prompt?: string): string {
  const slug = prompt ? slugify(prompt) : "";
  if (slug) return `ai/feat-${slug}`;
  const stamp = new Date().toISOString().slice(11, 16).replace(":", "");
  return `ai/feat-${stamp}`;
}

function formatTimestamp(ts: number): string {
  if (!ts) return tr.common.now;
  const ms = ts < 1_000_000_000_000 ? ts * 1000 : ts;
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 60) return tr.common.now;
  if (diffSec < 3600) return tr.common.minAgo(Math.floor(diffSec / 60));
  if (diffSec < 86400) return tr.common.hAgo(Math.floor(diffSec / 3600));
  return new Date(ms).toLocaleDateString(locale());
}

function splitGitDiffByFile(rawDiff: string): { path: string; text: string }[] {
  const trimmed = rawDiff.trim();
  if (!trimmed) return [];
  const lines = rawDiff.split("\n");
  const sections: { path: string; lines: string[] }[] = [];
  let current: { path: string; lines: string[] } | null = null;

  for (const line of lines) {
    if (line.startsWith("diff --git ")) {
      if (current) sections.push(current);
      const match = line.match(/^diff --git a\/(.+?) b\/(.+)$/);
      const path = (match?.[2] ?? line.slice(11)).replace(/^"|"$/g, "");
      current = { path, lines: [line] };
    } else if (current) {
      current.lines.push(line);
    }
  }
  if (current) sections.push(current);
  return sections.map((s) => ({ path: s.path, text: s.lines.join("\n") }));
}

function isSessionActive(s: AiSessionView): boolean {
  const pty = aiSessionById(s.id);
  return Boolean(pty && !pty.exited);
}

function isSessionReadyForReview(s: AiSessionView): boolean {
  return s.worktree_exists && s.status !== "merged" && (s.changed_files > 0 || s.ahead_commits > 0);
}

function isSessionDone(s: AiSessionView): boolean {
  return s.status === "done" || s.status === "merged";
}

function formatDurationMs(ms: number | null): string {
  if (ms === null || Number.isNaN(ms)) return "—";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const seconds = ms / 1000;
  if (seconds < 60) return `${decimal(seconds, 2)} s`;
  const mins = Math.floor(seconds / 60);
  const rem = decimal(seconds % 60, 1);
  return `${mins}min ${rem}s`;
}

function normalizeTestStatus(status: string): "passed" | "failed" | "skipped" {
  const s = status.toLowerCase();
  if (s === "passed" || s === "ok" || s === "success") return "passed";
  if (s === "failed" || s === "fail" || s === "error") return "failed";
  return "skipped";
}

function testStatusLabel(status: string): string {
  const norm = normalizeTestStatus(status);
  if (norm === "passed") return tr.common.passed;
  if (norm === "failed") return tr.common.failed;
  return tr.common.skipped;
}

function derivePrTitle(session: AiSessionView): string {
  const firstLine = session.prompt
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => line.length > 0);
  if (firstLine) {
    return firstLine.length > 100 ? `${firstLine.slice(0, 97)}...` : firstLine;
  }
  return session.branch;
}

function buildPrBody(session: AiSessionView, commits: WorktreeReview["commits"]): string {
  const parts: string[] = [];
  if (session.prompt.trim()) {
    parts.push(tr.aiSessions.summaryHeading, session.prompt.trim());
  }
  if (commits.length > 0) {
    parts.push(
      "## Commits",
      commits.map((c) => `- \`${c.hash.slice(0, 7)}\` ${c.subject}`).join("\n"),
    );
  }
  return parts.join("\n\n");
}

export default function AiSessionsTab({
  projects,
  addProject,
  initialLaunch,
  onConsumeInitialLaunch,
  onFocusTerminal,
  onOpenHandoff,
}: Props) {
  const termVersion = useSyncExternalStore(subscribe, getVersion);

  const [cliTools, setCliTools] = useState<AiCliInfo[]>([]);
  const [sessions, setSessions] = useState<AiSessionView[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshKey, setRefreshKey] = useState(0);
  const [error, setError] = useState("");
  const [projectFilter, setProjectFilter] = useState<string>("all");
  const [statusFilter, setStatusFilter] = useState<SessionStatusFilter>("all");
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const [launchDraft, setLaunchDraft] = useState<InitialLaunch | null>(null);
  const [arenaOpen, setArenaOpen] = useState(false);
  const [arenaCompare, setArenaCompare] = useState<[AiSessionView, AiSessionView] | null>(null);
  const [playbookModalOpen, setPlaybookModalOpen] = useState(false);
  const [playbookRunningId, setPlaybookRunningId] = useState<string | null>(null);
  const [playbookReport, setPlaybookReport] = useState<{ session: AiSessionView; res: PlaybookRunResult } | null>(null);
  const [reviewState, setReviewState] = useState<{ session: AiSessionView; initialTab: ReviewModalTab } | null>(null);
  const [cleanupSession, setCleanupSession] = useState<AiSessionView | null>(null);

  const copyTimer = useRef<number | null>(null);
  const prevAliveRef = useRef<Set<string>>(new Set());
  const playbookAutoRanRef = useRef<Set<string>>(new Set());

  const loadAll = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const [tools, list] = await Promise.all([
        invoke<AiCliInfo[]>("ai_cli_tools").catch(() => [] as AiCliInfo[]),
        invoke<AiSessionView[]>("ai_sessions_list"),
      ]);
      setCliTools(tools);
      setSessions(list);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    loadAll();
  }, [loadAll]);

  useEffect(() => {
    if (!initialLaunch) return;
    setLaunchDraft(initialLaunch);
    onConsumeInitialLaunch?.();
  }, [initialLaunch, onConsumeInitialLaunch]);

  useEffect(() => {
    return () => {
      if (copyTimer.current != null) window.clearTimeout(copyTimer.current);
    };
  }, []);

  const runPlaybookForSession = useCallback(async (s: AiSessionView, showModal = true) => {
    if (!s.worktree_exists) return;
    setPlaybookRunningId(s.id);
    try {
      const res = await invoke<PlaybookRunResult>("ai_session_run_playbook", { id: s.id });
      notify(
        res.ok ? `Playbook OK · ${s.branch}` : tr.aiSessions.playbookFailed(s.branch),
        res.summary,
        res.ok ? "success" : "danger",
      );
      if (showModal || !res.ok) {
        setPlaybookReport({ session: s, res });
      }
    } catch (e) {
      notify(tr.aiSessions.errorRunningThePlaybook, String(e), "danger");
    } finally {
      setPlaybookRunningId((cur) => (cur === s.id ? null : cur));
    }
  }, []);

  useEffect(() => {
    void termVersion;
    const nextAlive = new Set<string>();
    for (const s of sessions) {
      const pty = aiSessionById(s.id);
      const alive = Boolean(pty && !pty.exited);
      if (alive) {
        nextAlive.add(s.id);
      } else if (
        prevAliveRef.current.has(s.id) &&
        s.worktree_exists &&
        !playbookAutoRanRef.current.has(s.id)
      ) {
        playbookAutoRanRef.current.add(s.id);
        invoke<ProjectPlaybook>("ai_playbook_get", { projectId: s.project_id })
          .then((pb) => {
            if (pb.enabled) {
              void runPlaybookForSession(s, false);
            }
          })
          .catch(() => {});
      }
    }
    prevAliveRef.current = nextAlive;
  }, [termVersion, sessions, runPlaybookForSession]);

  const projectSessions = useMemo(() => {
    if (projectFilter === "all") return sessions;
    const pid = Number(projectFilter);
    return sessions.filter((s) => s.project_id === pid);
  }, [sessions, projectFilter]);

  const filterCounts = useMemo(() => {
    void termVersion;
    let active = 0;
    let ready = 0;
    let done = 0;
    for (const s of projectSessions) {
      if (isSessionActive(s)) active++;
      if (isSessionReadyForReview(s)) ready++;
      if (isSessionDone(s)) done++;
    }
    return {
      all: projectSessions.length,
      active,
      ready,
      done,
    };
  }, [projectSessions, termVersion]);

  const visibleSessions = useMemo(() => {
    void termVersion;
    if (statusFilter === "all") return projectSessions;
    if (statusFilter === "active") return projectSessions.filter(isSessionActive);
    if (statusFilter === "ready") return projectSessions.filter(isSessionReadyForReview);
    return projectSessions.filter(isSessionDone);
  }, [projectSessions, statusFilter, termVersion]);

  function copyPath(id: string, path: string) {
    navigator.clipboard.writeText(path).then(() => {
      setCopiedId(id);
      if (copyTimer.current != null) window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopiedId(null), 1800);
    });
  }

  function handleFocusLiveTerminal(s: AiSessionView) {
    const pty = focusAiSession(s.id);
    if (pty) onFocusTerminal(s.project_id, pty.key);
  }

  function handleReopenTerminal(s: AiSessionView) {
    const pty = openTerminal({
      projectId: s.project_id,
      title: `${agentLabel(s.agent)} · ${s.branch}`,
      shell: "default",
      cwd: s.worktree_path,
      aiSessionId: s.id,
      agent: s.agent,
    });
    if (s.status === "done") {
      invoke("ai_session_update_status", { id: s.id, status: "running" })
        .then(() => loadAll())
        .catch(() => {});
    }
    onFocusTerminal(s.project_id, pty.key);
  }

  async function handleSendFixToSession(s: AiSessionView, fixPrompt: string) {
    if (!fixPrompt.trim()) return;
    const livePty = aiSessionById(s.id);
    if (livePty && !livePty.exited && livePty.backend != null) {
      try {
        await invoke("term_write", { term: livePty.backend, data: `${fixPrompt}\n` });
        setReviewState(null);
        handleFocusLiveTerminal(s);
        notify(tr.aiSessions.fixesSent, tr.aiSessions.crossReviewFeedbackSentToTerminal(agentLabel(s.agent)), "success");
        return;
      } catch {
        // fallback abaixo
      }
    }
    try {
      await navigator.clipboard.writeText(fixPrompt);
    } catch {
      // ignora erro de clipboard
    }
    if (s.worktree_exists) {
      setReviewState(null);
      handleReopenTerminal(s);
      notify(tr.aiSessions.promptCopiedAndTerminalReopened, tr.aiSessions.pastePromptCtrlShiftVIn, "info");
    } else {
      notify(tr.aiSessions.fixPromptCopied, tr.aiSessions.crossReviewFeedbackWasCopiedTo, "info");
    }
  }

  return (
    <section className="section-block ai-sessions-tab">
      <div className="toolbar-card">
        <div className="ai-cli-bar row grow">
          <span className="muted small row">
            <IconCpu size={14} />
            CLIs:
          </span>
          {cliTools.length > 0 ? (
            cliTools.map((cli) => (
              <span
                key={cli.id}
                className={"chip row" + (cli.available ? " ai-cli-ok" : " muted")}
                title={cli.available ? `${cli.command} (${cli.version || tr.aiSessions.available})` : tr.aiSessions.notFoundInPath(cli.command)}
              >
                <span className={"dot " + (cli.available ? "on" : "off")} />
                <span>{cli.name}</span>
                {cli.available && cli.version && <span className="mono small muted">{cli.version}</span>}
                {!cli.available && <span className="small muted">{tr.aiSessions.unavailable}</span>}
              </span>
            ))
          ) : (
            <span className="muted small">{loading ? tr.aiSessions.detectingTools : tr.aiSessions.noCliDetected}</span>
          )}
        </div>

        <select
          aria-label={tr.aiSessions.filterSessionsByProject}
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

        <button
          type="button"
          className="ghost"
          disabled={loading}
          onClick={() => {
            setRefreshKey((k) => k + 1);
            void loadAll();
          }}
        >
          <IconRefresh size={14} />
          {tr.common.refresh}
        </button>

        <button
          type="button"
          className="ghost"
          disabled={projects.length === 0}
          title={tr.aiSessions.setUpAutomaticChecksAfterSession}
          onClick={() => setPlaybookModalOpen(true)}
        >
          <IconShield size={14} />
          Playbooks
        </button>

        <button
          type="button"
          className="start"
          disabled={projects.length === 0}
          title={tr.aiSessions.run2AgentsInParallelOn}
          onClick={() => setArenaOpen(true)}
        >
          <IconZap size={14} />
          {tr.aiSessions.arenaMode2x}
        </button>

        <button
          type="button"
          className="primary"
          disabled={projects.length === 0}
          title={projects.length === 0 ? tr.aiSessions.addProjectBeforeStartingSession : undefined}
          onClick={() =>
            setLaunchDraft({
              projectId: projectFilter !== "all" ? Number(projectFilter) : (projects[0]?.id ?? 0),
            })
          }
        >
          <IconPlus size={14} />
          {tr.aiSessions.newWorktreeSession}
        </button>
      </div>

      <div className="row" style={{ justifyContent: "space-between" }}>
        <div className="tabs ai-inbox-tabs" role="tablist" aria-label={tr.aiSessions.filterSessionsByStatus}>
          <button
            type="button"
            role="tab"
            aria-selected={statusFilter === "all"}
            className={statusFilter === "all" ? "active" : ""}
            onClick={() => setStatusFilter("all")}
          >
            {tr.common.all}
            <span className="tab-count">{filterCounts.all}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={statusFilter === "active"}
            className={statusFilter === "active" ? "active" : ""}
            onClick={() => setStatusFilter("active")}
          >
            {tr.aiSessions.active}
            <span className="tab-count">{filterCounts.active}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={statusFilter === "ready"}
            className={
              (statusFilter === "ready" ? "active " : "") +
              (filterCounts.ready > 0 ? "ai-inbox-ready" : "")
            }
            onClick={() => setStatusFilter("ready")}
          >
            {filterCounts.ready > 0 && <span className="dot on" />}
            {tr.aiSessions.readyForReview}
            <span className={filterCounts.ready > 0 ? "pill ok-pill" : "tab-count"}>
              {filterCounts.ready}
            </span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={statusFilter === "done"}
            className={statusFilter === "done" ? "active" : ""}
            onClick={() => setStatusFilter("done")}
          >
            {tr.aiSessions.completed}
            <span className="tab-count">{filterCounts.done}</span>
          </button>
        </div>
      </div>

      {error && (
        <div className="banner danger">
          <IconAlert size={16} />
          <span className="grow">{error}</span>
          <button type="button" className="ghost" onClick={loadAll}>
            {tr.common.tryAgain}
          </button>
        </div>
      )}

      {loading && sessions.length === 0 ? (
        <div className="empty">
          <span className="spinner" />
          <div className="muted">{tr.aiSessions.loadingAiSessions}</div>
        </div>
      ) : visibleSessions.length === 0 ? (
        <div className="empty">
          <IconSparkles size={28} className="muted" />
          <strong>
            {projectSessions.length > 0 ? tr.aiSessions.noSessionsInThisFilter : tr.aiSessions.noWorktreeSessions}
          </strong>
          <p className="muted small">
            {projectSessions.length > 0
              ? tr.aiSessions.changeStatusFilterOrSelectAnother
              : tr.aiSessions.startAiAgentOnIsolatedBranch}
            {projects.length === 0 && <> {tr.start.sessionsNoProject}</>}
          </p>
          {projectSessions.length > 0 && statusFilter !== "all" ? (
            <button type="button" className="ghost" onClick={() => setStatusFilter("all")}>
              {tr.aiSessions.showAll(filterCounts.all)}
            </button>
          ) : (
            projects.length === 0 ? (
              <button type="button" className="primary" onClick={addProject}>
                <IconPlus size={14} />
                {tr.app.addProject}
              </button>
            ) : (
              <button
                type="button"
                className="primary"
                onClick={() =>
                  setLaunchDraft({
                    projectId: projectFilter !== "all" ? Number(projectFilter) : projects[0].id,
                  })
                }
              >
                <IconPlus size={14} />
                {tr.aiSessions.newWorktreeSession}
              </button>
            )
          )}
        </div>
      ) : (
        <div className="ai-sessions-grid">
          {visibleSessions.map((s) => {
            const pty = aiSessionById(s.id);
            const ptyAlive = Boolean(pty && !pty.exited);
            const perm = permissionInfo(s.permission_mode);
            const readyForReview = isSessionReadyForReview(s);
            const canOpenPr = s.worktree_exists && (s.ahead_commits > 0 || s.changed_files > 0);

            let stateLabel = tr.aiSessions.idle;
            let stateClass = "pill";
            if (ptyAlive && pty?.waitingInput) {
              stateLabel = tr.aiSessions.waitingForInput;
              stateClass = "pill badge-warn";
            } else if (ptyAlive) {
              stateLabel = tr.aiSessions.working;
              stateClass = "pill ok-pill";
            } else if (s.status === "merged") {
              stateLabel = tr.aiSessions.merged;
              stateClass = "pill ok-pill";
            } else if (s.status === "done") {
              stateLabel = tr.aiSessions.finished;
              stateClass = "pill";
            }

            return (
              <article
                key={s.id}
                className={
                  "card ai-session-card" +
                  (ptyAlive && pty?.waitingInput ? " partial" : ptyAlive ? " running" : "") +
                  (readyForReview ? " ai-session-ready" : "")
                }
              >
                <div className="row">
                  <div className="row grow" style={{ minWidth: 0 }}>
                    <IconSparkles size={16} />
                    <strong className="card-title ellipsis">{agentLabel(s.agent)}</strong>
                    {s.model && <span className="chip mono small">{s.model}</span>}
                    {s.arena_id && <span className="pill badge-warn">Arena</span>}
                  </div>
                  <span className={stateClass}>
                    {ptyAlive && <span className={"dot " + (pty?.waitingInput ? "partial" : "on")} />}
                    {stateLabel}
                  </span>
                </div>

                <div className="row chips">
                  <span className="tag">
                    <IconFolder size={12} />
                    {s.project_name}
                  </span>
                  <span className={"tag ai-perm-badge perm-" + perm.id} title={perm.hint}>
                    <IconShield size={12} />
                    {perm.badge}
                  </span>
                  {readyForReview && (
                    <span className="pill ok-pill ai-ready-pill" title={tr.aiSessions.thereAreChangesOrCommitsReady}>
                      <span className="dot on" />
                      {tr.aiSessions.readyForReview2}
                    </span>
                  )}
                  <span className="muted small row" style={{ marginLeft: "auto" }}>
                    <IconClock size={12} />
                    {formatTimestamp(s.updated_at || s.created_at)}
                  </span>
                </div>

                <div className="row small mono" title={`${s.base_branch} → ${s.branch}`}>
                  <IconGitBranch size={13} className="muted" />
                  <span className="muted">{s.base_branch}</span>
                  <span className="muted">→</span>
                  <span className="ellipsis">{s.branch}</span>
                </div>

                <div className="row small" title={s.worktree_path}>
                  <span className="mono muted ellipsis grow">{s.worktree_path}</span>
                  {!s.worktree_exists && <span className="pill badge-warn">{tr.aiSessions.worktreeMissing}</span>}
                  <button
                    type="button"
                    className="ghost"
                    title={tr.common.copyWorktreePath}
                    onClick={() => copyPath(s.id, s.worktree_path)}
                  >
                    {copiedId === s.id ? <IconCheck size={13} /> : <IconCopy size={13} />}
                  </button>
                </div>

                {s.prompt && (
                  <p className="muted small ai-session-prompt" title={s.prompt}>
                    {s.prompt}
                  </p>
                )}

                <div className="ai-session-metrics row mono small">
                  <span className="chip">{s.changed_files} {s.changed_files === 1 ? tr.aiSessions.file : tr.aiSessions.files}</span>
                  <span className="chip ai-metric-add">+{s.insertions}</span>
                  <span className="chip ai-metric-del">-{s.deletions}</span>
                  <span className="chip">
                    {s.ahead_commits} {s.ahead_commits === 1 ? "commit" : "commits"}
                  </span>
                </div>

                <div className="card-foot">
                  {ptyAlive ? (
                    <button type="button" className="start" onClick={() => handleFocusLiveTerminal(s)}>
                      <IconTerminal size={14} />
                      {tr.aiSessions.goToTerminal}
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="ghost"
                      disabled={!s.worktree_exists}
                      title={!s.worktree_exists ? tr.aiSessions.worktreeDirectoryNoLongerExists : tr.aiSessions.openNewTerminalInWorktreeFolder}
                      onClick={() => handleReopenTerminal(s)}
                    >
                      <IconTerminal size={14} />
                      {tr.aiSessions.reopenTerminalInWorktree}
                    </button>
                  )}

                  <button
                    type="button"
                    className={readyForReview ? "start" : "ghost"}
                    onClick={() => setReviewState({ session: s, initialTab: "diff" })}
                  >
                    <IconCode size={14} />
                    {tr.aiSessions.reviewDiffMerge}
                  </button>

                  {s.worktree_exists && (
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => setReviewState({ session: s, initialTab: "tests" })}
                    >
                      <IconPlay size={14} />
                      {tr.common.tests}
                    </button>
                  )}

                  {s.worktree_exists && (
                    <button
                      type="button"
                      className="ghost"
                      disabled={playbookRunningId === s.id}
                      title={tr.aiSessions.runPostSessionPlaybookTestsConfigured}
                      onClick={() => void runPlaybookForSession(s, true)}
                    >
                      {playbookRunningId === s.id ? <span className="spinner" /> : <IconShield size={14} />}
                      Playbook
                    </button>
                  )}

                  {s.arena_id && (() => {
                    const pair = sessions.find((other) => other.id !== s.id && other.arena_id === s.arena_id);
                    if (!pair) return null;
                    return (
                      <button
                        type="button"
                        className="start"
                        title={tr.aiSessions.compareThisArenasTwoAgentsSide}
                        onClick={() => setArenaCompare([s, pair])}
                      >
                        <IconZap size={14} />
                        {tr.aiSessions.compareArena}
                      </button>
                    );
                  })()}

                  {s.worktree_exists && (
                    <button
                      type="button"
                      className="ghost"
                      title={tr.aiSessions.reviewThisWorktreesChangesWithAnother}
                      onClick={() => setReviewState({ session: s, initialTab: "cross-review" })}
                    >
                      <IconSparkles size={14} />
                      Cross-Review
                    </button>
                  )}

                  {canOpenPr && (
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => setReviewState({ session: s, initialTab: "pr" })}
                    >
                      <IconPullRequest size={14} />
                      {tr.aiSessions.openPr}
                    </button>
                  )}

                  {onOpenHandoff && (
                    <button type="button" className="ghost" onClick={() => onOpenHandoff(s)}>
                      <IconSparkles size={14} />
                      Handoff
                    </button>
                  )}

                  <button
                    type="button"
                    className="stop"
                    style={{ marginLeft: "auto" }}
                    onClick={() => setCleanupSession(s)}
                  >
                    <IconTrash size={14} />
                    {tr.aiSessions.cleanUpEnd}
                  </button>
                </div>
              </article>
            );
          })}
        </div>
      )}

      <OtherWorktrees projectFilter={projectFilter} refreshKey={refreshKey} onFocusTerminal={onFocusTerminal} />

      {launchDraft && (
        <LaunchSessionModal
          projects={projects}
          cliTools={cliTools}
          initial={launchDraft}
          close={() => setLaunchDraft(null)}
          onLaunched={(ptyKey, projectId) => {
            setLaunchDraft(null);
            loadAll();
            onFocusTerminal(projectId, ptyKey);
          }}
        />
      )}

      {reviewState && (
        <ReviewWorktreeModal
          session={reviewState.session}
          initialTab={reviewState.initialTab}
          close={() => setReviewState(null)}
          onSendFix={(fixPrompt) => void handleSendFixToSession(reviewState.session, fixPrompt)}
          onMerged={() => {
            const openPty = aiSessionById(reviewState.session.id);
            if (openPty) closeSession(openPty);
            setReviewState(null);
            loadAll();
          }}
        />
      )}

      {cleanupSession && (
        <CleanupSessionModal
          session={cleanupSession}
          close={() => setCleanupSession(null)}
          onCleaned={() => {
            setCleanupSession(null);
            loadAll();
          }}
        />
      )}

      {arenaOpen && (
        <LaunchArenaModal
          projects={projects}
          cliTools={cliTools}
          defaultProjectId={projectFilter !== "all" ? Number(projectFilter) : (projects[0]?.id ?? 0)}
          close={() => setArenaOpen(false)}
          onLaunched={(ptyKey, projectId) => {
            setArenaOpen(false);
            loadAll();
            onFocusTerminal(projectId, ptyKey);
          }}
        />
      )}

      {arenaCompare && (
        <ArenaCompareModal
          pair={arenaCompare}
          close={() => setArenaCompare(null)}
          onPickedWinner={() => {
            setArenaCompare(null);
            loadAll();
          }}
        />
      )}

      {playbookModalOpen && (
        <PlaybookConfigModal
          projects={projects}
          defaultProjectId={projectFilter !== "all" ? Number(projectFilter) : (projects[0]?.id ?? 0)}
          close={() => setPlaybookModalOpen(false)}
        />
      )}

      {playbookReport && (
        <div className="overlay" onClick={() => setPlaybookReport(null)}>
          <div className="modal wide" role="dialog" aria-label={tr.aiSessions.playbookResult} onClick={(e) => e.stopPropagation()}>
            <div className="row">
              <IconShield size={18} className={playbookReport.res.ok ? "ok" : "error"} />
              <div className="grow">
                <h2 style={{ margin: 0 }}>Playbook · {playbookReport.session.branch}</h2>
                <div className="muted small">
                  {playbookReport.res.summary} · {formatDurationMs(playbookReport.res.duration_ms)}
                </div>
              </div>
              <button type="button" className="ghost" onClick={() => setPlaybookReport(null)}>
                <IconX size={16} />
              </button>
            </div>
            <pre className="ci-log-pre mono small">{playbookReport.res.output || tr.aiSessions.noOutput}</pre>
            <div className="row end">
              <button type="button" className="primary" onClick={() => setPlaybookReport(null)}>
                {tr.common.close}
              </button>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

function LaunchSessionModal({
  projects,
  cliTools,
  initial,
  close,
  onLaunched,
}: {
  projects: Project[];
  cliTools: AiCliInfo[];
  initial: InitialLaunch;
  close: () => void;
  onLaunched: (ptyKey: number, projectId: number) => void;
}) {
  const initialProject = projects.find((p) => p.id === initial.projectId) ?? projects[0];
  const defaultAgent = cliTools.find((c) => c.available)?.id ?? "claude";

  const [projectId, setProjectId] = useState<number>(initialProject?.id ?? 0);
  const [agent, setAgent] = useState<string>(defaultAgent);
  const [model, setModel] = useState("");
  const [baseBranch, setBaseBranch] = useState(initialProject?.branch || "main");
  const [branch, setBranch] = useState(() => initial.branch || suggestBranchName(initial.prompt));
  const [branchEdited, setBranchEdited] = useState(Boolean(initial.branch));
  const [permissionMode, setPermissionMode] = useState<"plan" | "default" | "auto">("default");
  const [prompt, setPrompt] = useState(initial.prompt ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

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

  function handleProjectChange(nextId: number) {
    setProjectId(nextId);
    const nextProj = projects.find((p) => p.id === nextId);
    if (nextProj?.branch) setBaseBranch(nextProj.branch);
  }

  function handlePromptChange(value: string) {
    setPrompt(value);
    if (!branchEdited) {
      setBranch(suggestBranchName(value));
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!projectId) {
      setError(tr.aiSessions.selectAProject);
      return;
    }
    if (!branch.trim() || !baseBranch.trim()) {
      setError(tr.aiSessions.enterBaseBranchAndNameOf);
      return;
    }
    setBusy(true);
    setError("");
    try {
      const res = await invoke<LaunchSessionResult>("ai_worktree_create_session", {
        projectId,
        agent,
        model: model.trim(),
        branch: branch.trim(),
        baseBranch: baseBranch.trim(),
        prompt: prompt.trim(),
        permissionMode,
        taskId: initial.taskId ?? null,
      });

      const pty = openTerminal({
        projectId: res.session.project_id,
        title: `${agentLabel(res.session.agent)} · ${res.session.branch}`,
        shell: "default",
        cwd: res.session.worktree_path,
        command: res.launch_command || undefined,
        aiSessionId: res.session.id,
        agent: res.session.agent,
      });

      notify(tr.aiSessions.aiSessionStarted, tr.aiSessions.agentOnBranch(agentLabel(res.session.agent), res.session.branch), "success");
      onLaunched(pty.key, res.session.project_id);
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  }

  const selectedPerm = permissionInfo(permissionMode);

  return (
    <div className="overlay" onClick={() => !busy && close()}>
      <form
        className="modal wide"
        role="dialog"
        aria-label={tr.aiSessions.newAiSessionInWorktree}
        onClick={(e) => e.stopPropagation()}
        onSubmit={submit}
      >
        <div className="row">
          <IconSparkles size={18} />
          <h2 className="grow">{tr.aiSessions.newIsolatedWorktreeSession}</h2>
          <button type="button" className="ghost" disabled={busy} aria-label={tr.common.close} onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        {error && (
          <div className="banner danger">
            <IconAlert size={15} />
            <span>{error}</span>
          </div>
        )}

        <div className="row" style={{ alignItems: "stretch" }}>
          <label className="grow">
            {tr.common.project}
            <select value={projectId} disabled={busy} onChange={(e) => handleProjectChange(Number(e.target.value))}>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>

          <label className="grow">
            {tr.aiSessions.agent}
            <select value={agent} disabled={busy} onChange={(e) => setAgent(e.target.value)}>
              {AGENTS.map((a) => {
                const info = cliTools.find((c) => c.id === a.id);
                const suffix = info ? (info.available ? ` (${info.version || tr.aiSessions.available})` : tr.aiSessions.notFound) : "";
                return (
                  <option key={a.id} value={a.id}>
                    {a.label}
                    {suffix}
                  </option>
                );
              })}
            </select>
          </label>
        </div>

        <div className="row" style={{ alignItems: "stretch" }}>
          <label className="grow">
            {tr.common.baseBranch}
            <input
              type="text"
              className="mono"
              value={baseBranch}
              disabled={busy}
              onChange={(e) => setBaseBranch(e.target.value)}
              placeholder="main"
            />
          </label>

          <label className="grow">
            {tr.common.newBranch}
            <input
              type="text"
              className="mono"
              value={branch}
              disabled={busy}
              onChange={(e) => {
                setBranchEdited(true);
                setBranch(e.target.value);
              }}
              placeholder={tr.aiSessions.aiFeatMyTask}
            />
          </label>

          <label className="grow">
            {tr.aiSessions.modelOptional}
            <input
              type="text"
              value={model}
              disabled={busy}
              onChange={(e) => setModel(e.target.value)}
              placeholder={tr.aiSessions.cliDefault}
            />
          </label>
        </div>

        <label>
          {tr.aiSessions.permissionMode}
          <div className="row">
            {PERMISSION_MODES.map((m) => (
              <button
                key={m.id}
                type="button"
                disabled={busy}
                className={"pick" + (permissionMode === m.id ? " active" : "")}
                onClick={() => setPermissionMode(m.id)}
              >
                {m.label}
              </button>
            ))}
          </div>
          {selectedPerm.hint && <span className="muted small">{selectedPerm.hint}</span>}
        </label>

        <label>
          {tr.aiSessions.taskInitialPrompt}
          <textarea
            rows={4}
            value={prompt}
            disabled={busy}
            onChange={(e) => handlePromptChange(e.target.value)}
            placeholder={tr.aiSessions.describeWhatAgentShouldBuildOr}
          />
        </label>

        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="submit" className="primary" disabled={busy}>
            {busy ? <span className="spinner" /> : <IconTerminal size={14} />}
            {busy ? tr.aiSessions.creatingWorktree : tr.aiSessions.createWorktreeAndStart}
          </button>
        </div>
      </form>
    </div>
  );
}

function pickDifferentProvider(agent: string, providers: SettingsView["providers"]): string {
  const origin = agent.toLowerCase();
  const preferred =
    origin === "claude"
      ? ["codex-cli", "openai", "gemini", "cursor-cli"]
      : origin === "codex"
        ? ["claude-cli", "anthropic", "gemini", "cursor-cli"]
        : origin === "gemini"
          ? ["claude-cli", "codex-cli", "anthropic", "openai"]
          : ["claude-cli", "codex-cli", "gemini", "openai"];
  for (const id of preferred) {
    if (providers.some((p) => p.id === id)) return id;
  }
  return providers[0]?.id ?? "codex-cli";
}

function ReviewWorktreeModal({
  session,
  initialTab,
  close,
  onSendFix,
  onMerged,
}: {
  session: AiSessionView;
  initialTab: ReviewModalTab;
  close: () => void;
  onSendFix: (fixPrompt: string) => void;
  onMerged: () => void;
}) {
  const [activeTab, setActiveTab] = useState<ReviewModalTab>(initialTab);

  // Aba 1: Diff & Commits
  const [review, setReview] = useState<WorktreeReview | null>(null);
  const [loading, setLoading] = useState(true);
  const [merging, setMerging] = useState(false);
  const [error, setError] = useState("");
  const [removeWorktree, setRemoveWorktree] = useState(false);
  const [selectedFile, setSelectedFile] = useState<string | null>(null);

  // Aba 2: Testes no Worktree
  const [frameworks, setFrameworks] = useState<TestFramework[]>([]);
  const [frameworksLoaded, setFrameworksLoaded] = useState(false);
  const [loadingFrameworks, setLoadingFrameworks] = useState(false);
  const [frameworkError, setFrameworkError] = useState("");
  const [selectedFrameworkId, setSelectedFrameworkId] = useState("");
  const [testFilter, setTestFilter] = useState("");
  const [runningTests, setRunningTests] = useState(false);
  const [runningMode, setRunningMode] = useState<"full" | "changed" | null>(null);
  const [testRunError, setTestRunError] = useState("");
  const [testResult, setTestResult] = useState<TestRunOutput | null>(null);
  const [caseStatusFilter, setCaseStatusFilter] = useState<TestCaseStatusFilter>("all");
  const [expandedCases, setExpandedCases] = useState<Record<number, boolean>>({});
  const [consoleOpen, setConsoleOpen] = useState(false);
  const [copiedOutput, setCopiedOutput] = useState(false);

  // Aba 3: Cross-AI Review
  const [crSettings, setCrSettings] = useState<SettingsView | null>(null);
  const [crSkills, setCrSkills] = useState<SkillView[]>([]);
  const [crProvider, setCrProvider] = useState("");
  const [crModel, setCrModel] = useState("");
  const [crSkillId, setCrSkillId] = useState("");
  const [crRunning, setCrRunning] = useState(false);
  const [crError, setCrError] = useState("");
  const [crResult, setCrResult] = useState<WorktreeCrossReview | null>(null);

  // Aba 4: Abrir PR / MR
  const [prTitle, setPrTitle] = useState(() => derivePrTitle(session));
  const [prBody, setPrBody] = useState(() => buildPrBody(session, []));
  const [prBodyEdited, setPrBodyEdited] = useState(false);
  const [pushFirst, setPushFirst] = useState(true);
  const [prDraft, setPrDraft] = useState(false);
  const [creatingPr, setCreatingPr] = useState(false);
  const [prError, setPrError] = useState("");
  const [createdPr, setCreatedPr] = useState<CreatedPull | null>(null);

  const modalBusy = merging || runningTests || creatingPr || crRunning;

  useEffect(() => {
    setActiveTab(initialTab);
  }, [initialTab, session.id]);

  const loadDiff = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const data = await invoke<WorktreeReview>("ai_session_diff", { id: session.id });
      setReview(data);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [session.id]);

  useEffect(() => {
    void loadDiff();
  }, [loadDiff]);

  useEffect(() => {
    if (review && !prBodyEdited) {
      setPrBody(buildPrBody(session, review.commits));
    }
  }, [review, session, prBodyEdited]);

  const loadFrameworks = useCallback(async () => {
    if (!session.worktree_exists) {
      setFrameworks([]);
      setFrameworksLoaded(true);
      setFrameworkError(tr.aiSessions.worktreeDirectoryNoLongerExistsOn);
      return;
    }
    setLoadingFrameworks(true);
    setFrameworkError("");
    try {
      const detected = await invoke<TestFramework[]>("ai_session_test_frameworks", { id: session.id });
      setFrameworks(detected);
      setSelectedFrameworkId((prev) =>
        detected.some((fw) => fw.id === prev) ? prev : (detected[0]?.id ?? ""),
      );
    } catch (e) {
      setFrameworks([]);
      setSelectedFrameworkId("");
      setFrameworkError(String(e));
    } finally {
      setFrameworksLoaded(true);
      setLoadingFrameworks(false);
    }
  }, [session.id, session.worktree_exists]);

  useEffect(() => {
    if (activeTab === "tests" && !frameworksLoaded && !loadingFrameworks) {
      void loadFrameworks();
    }
  }, [activeTab, frameworksLoaded, loadingFrameworks, loadFrameworks]);

  useEffect(() => {
    let active = true;
    invoke<WorktreeCrossReview | null>("ai_session_cross_review_get", { id: session.id })
      .then((res) => {
        if (active && res) setCrResult(res);
      })
      .catch(() => {});
    invoke<SettingsView>("ai_settings")
      .then((view) => {
        if (!active) return;
        setCrSettings(view);
        setCrProvider((prev) => prev || pickDifferentProvider(session.agent, view.providers));
      })
      .catch(() => {});
    invoke<SkillView[]>("ai_skills_list", { projectId: session.project_id })
      .then((list) => {
        if (!active) return;
        setCrSkills(list);
        const defaultWt = list.find((s) => s.kind === "worktree_review");
        if (defaultWt) setCrSkillId((prev) => prev || defaultWt.id);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [session.id, session.agent, session.project_id]);

  async function handleRunCrossReview() {
    if (!crProvider || crRunning) return;
    setCrRunning(true);
    setCrError("");
    try {
      const res = await invoke<WorktreeCrossReview>("ai_session_cross_review", {
        id: session.id,
        reviewerProvider: crProvider,
        reviewerModel: crModel.trim(),
        reviewerEffort: null,
        skillId: crSkillId || null,
      });
      setCrResult(res);
    } catch (err) {
      setCrError(String(err));
    } finally {
      setCrRunning(false);
    }
  }

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !modalBusy) {
        e.preventDefault();
        close();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [modalBusy, close]);

  const diffSections = useMemo(() => {
    if (!review?.diff) return [];
    return splitGitDiffByFile(review.diff).map((sec) => ({
      ...sec,
      parsed: parseDiff(sec.text, sec.path),
    }));
  }, [review?.diff]);

  const filteredSections = useMemo(() => {
    if (!selectedFile) return diffSections;
    return diffSections.filter((s) => s.path === selectedFile);
  }, [diffSections, selectedFile]);

  const selectedFramework = useMemo(
    () => frameworks.find((fw) => fw.id === selectedFrameworkId) ?? frameworks[0] ?? null,
    [frameworks, selectedFrameworkId],
  );

  const testCaseCounts = useMemo(() => {
    if (!testResult) return { total: 0, passed: 0, failed: 0, skipped: 0 };
    let passed = 0;
    let failed = 0;
    let skipped = 0;
    for (const c of testResult.cases) {
      const norm = normalizeTestStatus(c.status);
      if (norm === "passed") passed++;
      else if (norm === "failed") failed++;
      else skipped++;
    }
    return { total: testResult.cases.length, passed, failed, skipped };
  }, [testResult]);

  const filteredTestCases = useMemo(() => {
    if (!testResult) return [];
    return testResult.cases
      .map((item, idx) => ({ item, idx }))
      .filter(({ item }) => {
        if (caseStatusFilter === "all") return true;
        return normalizeTestStatus(item.status) === caseStatusFilter;
      });
  }, [testResult, caseStatusFilter]);

  async function handleMerge() {
    setMerging(true);
    setError("");
    try {
      const msg = await invoke<string>("ai_session_merge", { id: session.id, removeWorktree });
      notify(tr.aiSessions.branchMerged, msg || tr.aiSessions.mergedInto(session.branch, session.base_branch), "success");
      onMerged();
    } catch (e) {
      setError(String(e));
      setMerging(false);
    }
  }

  async function handleRunTests(changedOnly: boolean) {
    if (!selectedFramework || runningTests) return;
    setRunningTests(true);
    setRunningMode(changedOnly ? "changed" : "full");
    setTestRunError("");
    setExpandedCases({});
    try {
      const output = await invoke<TestRunOutput>("ai_session_run_tests", {
        id: session.id,
        framework: selectedFramework.id,
        changedOnly,
        filter: testFilter.trim() ? testFilter.trim() : null,
      });
      setTestResult(output);
      const hasFailedCases = output.cases.some((c) => normalizeTestStatus(c.status) === "failed");
      setCaseStatusFilter(hasFailedCases ? "failed" : "all");
      setConsoleOpen(output.cases.length === 0);
    } catch (e) {
      setTestRunError(String(e));
    } finally {
      setRunningTests(false);
      setRunningMode(null);
    }
  }

  async function handleCopyOutput(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedOutput(true);
      window.setTimeout(() => setCopiedOutput(false), 1800);
    } catch {
      // Clipboard indisponível no ambiente
    }
  }

  function toggleTestCaseMessage(index: number, isFailed: boolean) {
    setExpandedCases((prev) => {
      const current = prev[index] ?? isFailed;
      return { ...prev, [index]: !current };
    });
  }

  const [prBlocked, setPrBlocked] = useState(false);
  async function handleCreatePr(e: React.FormEvent) {
    e.preventDefault();
    if (!prTitle.trim() || creatingPr) return;
    setCreatingPr(true);
    setPrError("");
    try {
      const pr = await invoke<CreatedPull>("ai_session_create_pr", {
        id: session.id,
        title: prTitle.trim(),
        body: prBody,
        draft: prDraft,
        pushFirst,
      });
      setCreatedPr(pr);
      notify(tr.aiSessions.prCreated(pr.number), pr.title, "success");
    } catch (err) {
      setPrError(String(err));
    } finally {
      setCreatingPr(false);
    }
  }

  const baseBranch = review?.base_branch ?? session.base_branch;

  return (
    <div className="overlay" onClick={() => !modalBusy && close()}>
      <div
        className="modal wide ai-review-modal"
        role="dialog"
        aria-label={tr.aiSessions.reviewWorktree(session.branch)}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="row">
          <IconGitBranch size={18} />
          <div className="grow" style={{ minWidth: 0 }}>
            <h2>{tr.aiSessions.reviewWorktree2}</h2>
            <div className="muted small mono ellipsis">
              {session.project_name} · {baseBranch} ← {session.branch}
            </div>
          </div>
          {activeTab === "diff" && (
            <button
              type="button"
              className="ghost"
              title={tr.aiSessions.refreshDiffAndCommits}
              disabled={loading || modalBusy}
              onClick={loadDiff}
            >
              <IconRefresh size={14} />
            </button>
          )}
          {activeTab === "tests" && (
            <button
              type="button"
              className="ghost"
              title={tr.aiSessions.detectTestFrameworksAgain}
              disabled={loadingFrameworks || modalBusy}
              onClick={loadFrameworks}
            >
              <IconRefresh size={14} />
            </button>
          )}
          <button type="button" className="ghost" disabled={modalBusy} aria-label={tr.common.close} onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        <div className="tabs ai-review-tabs" role="tablist" aria-label={tr.aiSessions.worktreeReviewTabs}>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "diff"}
            className={activeTab === "diff" ? "active" : ""}
            onClick={() => setActiveTab("diff")}
          >
            <IconCode size={14} />
            {tr.aiSessions.diffCommits}
            {review && <span className="tab-count">{review.files.length}</span>}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "tests"}
            className={activeTab === "tests" ? "active" : ""}
            onClick={() => setActiveTab("tests")}
          >
            <IconPlay size={14} />
            {tr.aiSessions.worktreeTests}
            {testResult && (
              <span className={testResult.ok ? "pill ok-pill" : "pill err-pill"}>
                {testResult.passed}/{testResult.passed + testResult.failed}
              </span>
            )}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "cross-review"}
            className={activeTab === "cross-review" ? "active" : ""}
            onClick={() => setActiveTab("cross-review")}
          >
            <IconSparkles size={14} />
            {tr.aiSessions.crossAiReview}
            {crResult && (
              <span className={crResult.review.findings.length === 0 ? "pill ok-pill" : "pill badge-warn"}>
                {crResult.review.findings.length}
              </span>
            )}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "pr"}
            className={activeTab === "pr" ? "active" : ""}
            onClick={() => setActiveTab("pr")}
          >
            <IconPullRequest size={14} />
            {tr.aiSessions.openPrMr}
          </button>
        </div>

        {activeTab === "diff" && (
          <>
            {error && (
              <div className="banner danger">
                <IconAlert size={15} />
                <span>{error}</span>
              </div>
            )}

            {loading ? (
              <div className="empty">
                <span className="spinner" />
                <div className="muted">{tr.aiSessions.computingWorktreesCommitsAndDiff}</div>
              </div>
            ) : review ? (
              <div className="ai-review-body">
                <div className="section-block">
                  <div className="row">
                    <strong>Commits ({review.commits.length})</strong>
                  </div>
                  {review.commits.length === 0 ? (
                    <div className="muted small">
                      {tr.aiSessions.noCommitsAheadOfYetChecking(baseBranch)}
                    </div>
                  ) : (
                    <div className="list">
                      {review.commits.map((c) => (
                        <div key={c.hash} className="service small">
                          <span className="chip mono">{c.hash.slice(0, 7)}</span>
                          <span className="grow">{c.subject}</span>
                          <span className="muted">{c.author}</span>
                          <span className="muted mono">{c.date}</span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                <div className="section-block">
                  <div className="row">
                    <strong>{tr.aiSessions.changedFiles(review.files.length)}</strong>
                    {selectedFile && (
                      <button type="button" className="pick" onClick={() => setSelectedFile(null)}>
                        {tr.aiSessions.showAll2}
                      </button>
                    )}
                  </div>
                  {review.files.length === 0 ? (
                    <div className="muted small">{tr.aiSessions.noChangedFilesFound}</div>
                  ) : (
                    <div className="row chips">
                      {review.files.map((f) => (
                        <button
                          key={f.path}
                          type="button"
                          className={"pick mono" + (selectedFile === f.path ? " active" : "")}
                          onClick={() => setSelectedFile((cur) => (cur === f.path ? null : f.path))}
                        >
                          <span className="muted">{f.code}</span> {f.path}
                        </button>
                      ))}
                    </div>
                  )}
                </div>

                <div className="section-block">
                  <strong>{tr.aiSessions.fullDiff}</strong>
                  {!review.diff.trim() ? (
                    <div className="muted small">{tr.aiSessions.noTextDifferencesFound}</div>
                  ) : filteredSections.length > 0 ? (
                    <div className="code-view wrap-lines ai-review-diff">
                      {filteredSections.map((sec) => (
                        <div key={sec.path} className="ai-review-file-diff">
                          <div className="tag mono">{sec.path}</div>
                          {sec.parsed.hunks.length > 0 || sec.parsed.note ? (
                            <DiffView parsed={sec.parsed} split={false} />
                          ) : (
                            <pre className="diff-raw mono">{sec.text}</pre>
                          )}
                        </div>
                      ))}
                    </div>
                  ) : (
                    <pre className="diff-raw mono">{review.diff}</pre>
                  )}
                </div>
              </div>
            ) : null}

            <div className="row" style={{ flexWrap: "wrap" }}>
              <label className="check grow">
                <input
                  type="checkbox"
                  checked={removeWorktree}
                  disabled={merging}
                  onChange={(e) => setRemoveWorktree(e.target.checked)}
                />
                {tr.aiSessions.removeWorktreeAfterMerging}
              </label>
              <button type="button" className="ghost" disabled={modalBusy} onClick={close}>
                {tr.common.close}
              </button>
              <button
                type="button"
                className="primary"
                disabled={loading || merging || session.status === "merged"}
                onClick={handleMerge}
              >
                {merging ? <span className="spinner" /> : <IconCheck size={14} />}
                {merging ? tr.aiSessions.merging : tr.aiSessions.mergeInto(baseBranch)}
              </button>
            </div>
          </>
        )}

        {activeTab === "tests" && (
          <>
            <div className="ai-review-body">
              {frameworkError && (
                <div className="banner danger" role="alert">
                  <IconAlert size={15} />
                  <pre className="grow">{frameworkError}</pre>
                </div>
              )}

              {loadingFrameworks ? (
                <div className="empty">
                  <span className="spinner" />
                  <div className="muted">{tr.aiSessions.detectingTestFrameworksInWorktree}</div>
                </div>
              ) : frameworks.length === 0 ? (
                <div className="empty">
                  <IconTerminal size={24} className="muted" />
                  <strong>{tr.aiSessions.noTestFrameworkDetected}</strong>
                  <p className="muted small">
                    {tr.aiSessions.checkThatWorktreeHasPhpunitPest}
                  </p>
                  {session.worktree_exists && (
                    <button type="button" className="ghost" onClick={loadFrameworks}>
                      <IconRefresh size={14} />
                      {tr.common.detectAgain}
                    </button>
                  )}
                </div>
              ) : (
                <>
                  <div className="toolbar-card test-controls-bar">
                    <div className="row wrap grow" style={{ width: "100%" }}>
                      <label className="row" style={{ gap: 6 }}>
                        <span className="small muted">Framework:</span>
                        <select
                          aria-label={tr.aiSessions.selectTestFramework}
                          value={selectedFramework?.id ?? ""}
                          disabled={runningTests}
                          onChange={(e) => setSelectedFrameworkId(e.target.value)}
                        >
                          {frameworks.map((fw) => (
                            <option key={fw.id} value={fw.id}>
                              {fw.label}
                              {fw.via_container ? " (Container)" : ""}
                            </option>
                          ))}
                        </select>
                      </label>

                      <div className="row grow test-filter-input">
                        <IconSearch size={14} className="muted" />
                        <input
                          type="text"
                          className="grow"
                          value={testFilter}
                          disabled={runningTests}
                          onChange={(e) => setTestFilter(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter" && !runningTests) {
                              e.preventDefault();
                              void handleRunTests(false);
                            }
                          }}
                          aria-label={tr.aiSessions.optionalTestFilter}
                          placeholder={tr.common.filterByFileOrTestName}
                        />
                        {testFilter && (
                          <button
                            type="button"
                            className="ghost icon-btn"
                            disabled={runningTests}
                            aria-label={tr.common.clearFilter}
                            onClick={() => setTestFilter("")}
                          >
                            <IconX size={13} />
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="row wrap" style={{ width: "100%", justifyContent: "space-between" }}>
                      {selectedFramework && (
                        <div className="row wrap small muted test-command-preview">
                          <code className="mono">{selectedFramework.command}</code>
                          {selectedFramework.via_container && (
                            <span className="tag" title={tr.common.runsInsideDockerSailContainer}>
                              <IconBox size={11} />
                              Container
                            </span>
                          )}
                        </div>
                      )}

                      <div className="row wrap">
                        <button
                          type="button"
                          className="primary"
                          disabled={runningTests || !selectedFramework}
                          onClick={() => void handleRunTests(false)}
                        >
                          {runningTests && runningMode === "full" ? (
                            <span className="spinner" />
                          ) : (
                            <IconPlay size={14} />
                          )}
                          {runningTests && runningMode === "full"
                            ? tr.common.runningSuite
                            : tr.aiSessions.runSuiteInWorktree}
                        </button>

                        <button
                          type="button"
                          className="start"
                          disabled={runningTests || !selectedFramework}
                          onClick={() => void handleRunTests(true)}
                          title={tr.aiSessions.runsOnlyTestsRelatedToFiles}
                        >
                          {runningTests && runningMode === "changed" ? (
                            <span className="spinner" />
                          ) : (
                            <IconZap size={14} />
                          )}
                          {runningTests && runningMode === "changed"
                            ? tr.common.runningModified
                            : tr.aiSessions.runModifiedOnly}
                        </button>
                      </div>
                    </div>
                  </div>

                  {runningTests && (
                    <div className="banner info" role="status">
                      <div className="grow">
                        {tr.common.runningTests(selectedFramework?.label)}
                        {runningMode === "changed" ? tr.aiSessions.modifiedFilesOnly : ""} {tr.aiSessions.inTheWorktree}
                        <progress />
                      </div>
                    </div>
                  )}

                  {testRunError && (
                    <div className="banner danger" role="alert">
                      <IconAlert size={15} />
                      <pre className="grow">{testRunError}</pre>
                    </div>
                  )}

                  {testResult && (
                    <div className="test-results-stack">
                      <div className="test-summary-grid">
                        <div className={`stat-card test-summary-card ${testResult.ok ? "is-ok" : "is-fail"}`}>
                          <div className="stat-top">
                            <span>Status</span>
                            {testResult.ok ? (
                              <IconCheck size={14} className="ok" />
                            ) : (
                              <IconX size={14} className="error" />
                            )}
                          </div>
                          <div className={`stat-val ${testResult.ok ? "ok" : "error"}`}>
                            {testResult.ok ? tr.common.passed : tr.common.failed}
                          </div>
                          <div className="stat-sub">
                            {testResult.changed_only ? tr.aiSessions.modifiedOnly : tr.common.fullSuite}
                          </div>
                        </div>

                        <div className="stat-card test-summary-card">
                          <div className="stat-top">
                            <span>{tr.common.passed2}</span>
                            <IconCheck size={14} className="ok" />
                          </div>
                          <div className="stat-val ok">{testResult.passed}</div>
                          <div className="stat-sub">{tr.aiSessions.passing}</div>
                        </div>

                        <div className="stat-card test-summary-card">
                          <div className="stat-top">
                            <span>{tr.common.failed2}</span>
                            <IconAlert size={14} className={testResult.failed > 0 ? "error" : "muted"} />
                          </div>
                          <div className={`stat-val ${testResult.failed > 0 ? "error" : ""}`}>
                            {testResult.failed}
                          </div>
                          <div className="stat-sub">{tr.common.withError}</div>
                        </div>

                        <div className="stat-card test-summary-card">
                          <div className="stat-top">
                            <span>{tr.common.skipped2}</span>
                          </div>
                          <div className="stat-val muted">{testResult.skipped}</div>
                          <div className="stat-sub">{tr.aiSessions.skipped}</div>
                        </div>

                        <div className="stat-card test-summary-card">
                          <div className="stat-top">
                            <span>{tr.common.duration}</span>
                            <IconClock size={14} className="muted" />
                          </div>
                          <div className="stat-val">{formatDurationMs(testResult.duration_ms)}</div>
                          <div className="stat-sub mono ellipsis" title={testResult.command}>
                            {testResult.command}
                          </div>
                        </div>
                      </div>

                      <div className="card test-cases-card">
                        <div className="row wrap">
                          <strong className="grow">{tr.common.testCases(testResult.cases.length)}</strong>
                          <div className="row wrap chips">
                            <button
                              type="button"
                              className={"pick" + (caseStatusFilter === "failed" ? " active" : "")}
                              onClick={() => setCaseStatusFilter("failed")}
                            >
                              {tr.common.failed3(testCaseCounts.failed)}
                            </button>
                            <button
                              type="button"
                              className={"pick" + (caseStatusFilter === "all" ? " active" : "")}
                              onClick={() => setCaseStatusFilter("all")}
                            >
                              {tr.common.all2(testCaseCounts.total)}
                            </button>
                            <button
                              type="button"
                              className={"pick" + (caseStatusFilter === "passed" ? " active" : "")}
                              onClick={() => setCaseStatusFilter("passed")}
                            >
                              {tr.common.passed3(testCaseCounts.passed)}
                            </button>
                            <button
                              type="button"
                              className={"pick" + (caseStatusFilter === "skipped" ? " active" : "")}
                              onClick={() => setCaseStatusFilter("skipped")}
                            >
                              {tr.common.skipped3(testCaseCounts.skipped)}
                            </button>
                          </div>
                        </div>

                        {testResult.cases.length === 0 ? (
                          <div className="small muted">
                            {tr.aiSessions.noIndividualCasesCouldBeExtracted}
                          </div>
                        ) : filteredTestCases.length === 0 ? (
                          <div className="small muted">
                            {tr.aiSessions.noCasesMatchSelectedFilter}
                          </div>
                        ) : (
                          <div className="test-cases-list">
                            {filteredTestCases.map(({ item, idx }) => {
                              const norm = normalizeTestStatus(item.status);
                              const isFailed = norm === "failed";
                              const hasMessage = Boolean(item.message && item.message.trim());
                              const isExpanded = expandedCases[idx] ?? isFailed;

                              return (
                                <div key={`${idx}-${item.name}`} className={`test-case-row test-case-${norm}`}>
                                  <div className="row wrap test-case-header">
                                    <span
                                      className={`pill ${
                                        norm === "passed"
                                          ? "ok-pill"
                                          : norm === "failed"
                                            ? "err-pill"
                                            : "stale"
                                      }`}
                                    >
                                      {norm === "passed" && <IconCheck size={12} />}
                                      {norm === "failed" && <IconX size={12} />}
                                      {testStatusLabel(item.status)}
                                    </span>

                                    <span className="mono grow test-case-name">{item.name}</span>

                                    <span className="small muted mono">
                                      {formatDurationMs(item.duration_ms)}
                                    </span>

                                    {hasMessage && (
                                      <button
                                        type="button"
                                        className="ghost small"
                                        onClick={() => toggleTestCaseMessage(idx, isFailed)}
                                      >
                                        <IconChevronRight
                                          size={13}
                                          className={isExpanded ? "rotated-90" : ""}
                                        />
                                        {isExpanded ? tr.common.hideDetails : tr.common.viewDetails}
                                      </button>
                                    )}
                                  </div>

                                  {hasMessage && isExpanded && (
                                    <pre className="mono test-case-message">{item.message}</pre>
                                  )}
                                </div>
                              );
                            })}
                          </div>
                        )}
                      </div>

                      <div className="card test-console-card">
                        <div className="row wrap">
                          <button
                            type="button"
                            className="ghost grow test-console-toggle"
                            onClick={() => setConsoleOpen((v) => !v)}
                            aria-expanded={consoleOpen}
                          >
                            <IconChevronRight size={14} className={consoleOpen ? "rotated-90" : ""} />
                            <IconTerminal size={14} />
                            <span>{tr.aiSessions.rawOutput}</span>
                            <span className="small muted mono">
                              ({testResult.output ? tr.common.lines(testResult.output.split("\n").length) : tr.common.empty})
                            </span>
                          </button>

                          {testResult.output && (
                            <button
                              type="button"
                              className="ghost"
                              onClick={() => void handleCopyOutput(testResult.output)}
                            >
                              {copiedOutput ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
                              {copiedOutput ? tr.common.copied2 : tr.common.copyOutput}
                            </button>
                          )}
                        </div>

                        {consoleOpen && (
                          <pre className="mono test-console-output">
                            {testResult.output || tr.common.commandProducedNoOutput}
                          </pre>
                        )}
                      </div>
                    </div>
                  )}
                </>
              )}
            </div>

            <div className="row end">
              <button type="button" className="ghost" disabled={modalBusy} onClick={close}>
                {tr.common.close}
              </button>
            </div>
          </>
        )}

        {activeTab === "cross-review" && (
          <>
            <div className="ai-review-body">
              <div className="toolbar-card wrap">
                <span className="small muted">
                  {tr.aiSessions.authorReviewer(agentLabel(session.agent))}
                </span>
                <select
                  aria-label={tr.aiSessions.crossAiReviewerProvider}
                  value={crProvider}
                  disabled={crRunning}
                  onChange={(e) => {
                    setCrProvider(e.target.value);
                    setCrModel("");
                  }}
                >
                  {(crSettings?.providers ?? []).map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))}
                </select>
                <input
                  list="cr-models-list"
                  className="mono small"
                  style={{ width: 170 }}
                  value={crModel}
                  disabled={crRunning}
                  onChange={(e) => setCrModel(e.target.value)}
                  placeholder={tr.common.defaultModel}
                />
                <datalist id="cr-models-list">
                  {(crSettings?.providers.find((p) => p.id === crProvider)?.models ?? []).map((m) => (
                    <option key={m} value={m} />
                  ))}
                </datalist>

                <select
                  aria-label={tr.aiSessions.crossAiReviewSkill}
                  value={crSkillId}
                  disabled={crRunning}
                  onChange={(e) => setCrSkillId(e.target.value)}
                >
                  {crSkills
                    .filter((s) => s.kind === "worktree_review" || s.kind === "review" || !s.is_builtin)
                    .map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.name}
                      </option>
                    ))}
                </select>

                <button
                  type="button"
                  className="primary"
                  disabled={crRunning || !session.worktree_exists || !crProvider}
                  onClick={() => void handleRunCrossReview()}
                >
                  {crRunning ? <span className="spinner" /> : <IconSparkles size={14} />}
                  {crRunning ? tr.aiSessions.reviewingWorktree : crResult ? tr.aiSessions.reviewAgain : tr.aiSessions.runCrossReview}
                </button>
              </div>

              {crError && (
                <div className="banner danger" role="alert">
                  <IconAlert size={15} />
                  <pre className="grow">{crError}</pre>
                </div>
              )}

              {!crResult && !crRunning && !crError && (
                <div className="empty">
                  <IconSparkles size={24} className="ok" />
                  <strong>{tr.aiSessions.independentCrossReview}</strong>
                  <p className="muted small">
                    {tr.aiSessions.chooseAnotherAiProviderToAudit}
                  </p>
                </div>
              )}

              {crResult && (
                <div className="stack">
                  <div className="panel stack">
                    <div className="row">
                      <strong>{tr.aiSessions.overallAssessment}</strong>
                      <span className="tag mono">
                        {crResult.reviewer_provider}
                        {crResult.reviewer_model ? ` · ${crResult.reviewer_model}` : ""}
                      </span>
                      <span className="grow" />
                      <span className="muted small">{formatTimestamp(crResult.created_at)}</span>
                    </div>
                    {crResult.review.summary ? (
                      <p className="wrap" style={{ margin: 0 }}>{crResult.review.summary}</p>
                    ) : (
                      <p className="muted small" style={{ margin: 0 }}>{tr.aiSessions.noSummaryAssessmentWasReturned}</p>
                    )}
                  </div>

                  {crResult.review.findings.length === 0 && crResult.review.unparsed.length === 0 ? (
                    <div className="banner success">
                      <IconCheck size={16} />
                      <span>{tr.aiSessions.noRelevantProblemsFoundInThis}</span>
                    </div>
                  ) : (
                    <div className="list">
                      {crResult.review.findings.map((f, idx) => {
                        const sev = f.severity as Severity;
                        const label = SEVERITY_NAMES[sev] ?? f.severity;
                        const pill =
                          f.severity === "urgente" || f.severity === "alto"
                            ? "pill err-pill"
                            : f.severity === "medio"
                              ? "pill badge-warn"
                              : "pill";
                        return (
                          <div key={idx} className="panel stack" style={{ padding: 12 }}>
                            <div className="row wrap">
                              <span className={pill}>{label}</span>
                              <strong className="grow">{f.title}</strong>
                              {f.file && (
                                <span className="chip mono small">
                                  {f.file}
                                  {f.line != null ? `:${f.line}` : ""}
                                </span>
                              )}
                            </div>
                            <div className="small wrap">{f.description}</div>
                            {f.suggestion && (
                              <pre className="mono small ci-log-pre" style={{ maxHeight: 160 }}>
                                {f.suggestion}
                              </pre>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  )}

                  {crResult.review.unparsed.length > 0 && (
                    <pre className="mono small ci-log-pre">{crResult.review.unparsed.join("\n\n")}</pre>
                  )}
                </div>
              )}
            </div>

            <div className="row end">
              {crResult?.fix_prompt && (
                <button
                  type="button"
                  className="start"
                  disabled={modalBusy}
                  onClick={() => onSendFix(crResult.fix_prompt)}
                >
                  <IconTerminal size={14} />
                  {tr.aiSessions.sendFixesToAgentsTerminal}
                </button>
              )}
              <button type="button" className="ghost" disabled={modalBusy} onClick={close}>
                {tr.common.close}
              </button>
            </div>
          </>
        )}

        {activeTab === "pr" && (
          <form className="ai-review-body ai-pr-form" onSubmit={handleCreatePr}>
            <div className="toolbar-card">
              <IconGitBranch size={15} className="ok" />
              <span className="small muted">{tr.aiSessions.sourceAndTarget}</span>
              <span className="chip mono">{session.branch}</span>
              <span className="muted">→</span>
              <span className="chip mono">{baseBranch}</span>
              <span className="grow" />
              {review && (
                <span className="small muted mono">
                  {review.commits.length} {review.commits.length === 1 ? "commit" : "commits"} ·{" "}
                  {review.files.length} {review.files.length === 1 ? tr.aiSessions.file : tr.aiSessions.files}
                </span>
              )}
            </div>

            {!session.worktree_exists && pushFirst && (
              <div className="banner warning">
                <IconAlert size={15} />
                <span className="small">
                  {tr.aiSessions.worktreeDoesNotExistOnDisk}
                </span>
              </div>
            )}

            {prError && (
              <div className="banner danger" role="alert">
                <IconAlert size={15} />
                <pre className="grow">{prError}</pre>
              </div>
            )}

            {createdPr && (
              <div className="banner success" role="status">
                <IconCheck size={16} />
                <div className="grow">
                  <div>
                    <strong>
                      #{createdPr.number} · {createdPr.title}
                    </strong>{" "}
                    {createdPr.draft && <span className="pill">{tr.common.draft}</span>}
                  </div>
                  <div className="small mono muted">{createdPr.url}</div>
                </div>
                <button
                  type="button"
                  className="start"
                  onClick={() => void openUrl(createdPr.url)}
                >
                  <IconExternalLink size={14} />
                  {tr.aiSessions.openInBrowser}
                </button>
              </div>
            )}

            <label>
              {tr.aiSessions.pullRequestMrTitle}
              <input
                type="text"
                value={prTitle}
                disabled={creatingPr}
                required
                onChange={(e) => setPrTitle(e.target.value)}
                placeholder={tr.aiSessions.conciseSummaryOfChanges}
              />
            </label>

            <label>
              {tr.common.descriptionMarkdown}
              <textarea
                rows={8}
                value={prBody}
                disabled={creatingPr}
                onChange={(e) => {
                  setPrBodyEdited(true);
                  setPrBody(e.target.value);
                }}
                placeholder={tr.aiSessions.describeChangesContextAndHowTo}
              />
            </label>

            {!createdPr && <PreReview projectId={session.project_id} branch={session.branch} base={baseBranch} onBlock={setPrBlocked} />}

            <div className="row wrap" style={{ gap: 16 }}>
              <label className="check">
                <input
                  type="checkbox"
                  checked={pushFirst}
                  disabled={creatingPr}
                  onChange={(e) => setPushFirst(e.target.checked)}
                />
                {tr.aiSessions.pushBranchBeforeCreating}
              </label>

              <label className="check">
                <input
                  type="checkbox"
                  checked={prDraft}
                  disabled={creatingPr}
                  onChange={(e) => setPrDraft(e.target.checked)}
                />
                {tr.aiSessions.createAsDraft}
              </label>
            </div>

            <div className="row end" style={{ marginTop: "auto" }}>
              <button type="button" className="ghost" disabled={modalBusy} onClick={close}>
                {tr.common.close}
              </button>
              <button
                type="submit"
                className="primary"
                disabled={creatingPr || (prBlocked && !prDraft) || !prTitle.trim() || session.branch === baseBranch}
              >
                {creatingPr ? <span className="spinner" /> : <IconPullRequest size={14} />}
                {creatingPr ? tr.aiSessions.creatingPrMr : tr.aiSessions.createPullRequestMr}
              </button>
            </div>
          </form>
        )}
      </div>
    </div>
  );
}

function CleanupSessionModal({
  session,
  close,
  onCleaned,
}: {
  session: AiSessionView;
  close: () => void;
  onCleaned: () => void;
}) {
  const [removeWorktree, setRemoveWorktree] = useState(session.worktree_exists);
  const [deleteBranch, setDeleteBranch] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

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

  async function confirm() {
    setBusy(true);
    setError("");
    try {
      const pty = aiSessionById(session.id);
      if (pty) closeSession(pty);
      await invoke("ai_session_cleanup", {
        id: session.id,
        removeWorktree,
        deleteBranch,
      });
      notify(tr.aiSessions.sessionEnded, `${agentLabel(session.agent)} (${session.branch})`, "info");
      onCleaned();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  return (
    <div className="overlay" onClick={() => !busy && close()}>
      <div
        className="modal"
        role="alertdialog"
        aria-label={tr.aiSessions.cleanUpOrEndAiSession}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="row">
          <IconTrash size={18} />
          <h2 className="grow">{tr.aiSessions.cleanUpEndSession}</h2>
          <button type="button" className="ghost" disabled={busy} aria-label={tr.common.close} onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        <p className="muted small" style={{ margin: 0 }}>
          {tr.aiSessions.endsSessionOnBranchAndCloses(agentLabel(session.agent), session.branch)}
        </p>

        {error && (
          <div className="banner danger">
            <IconAlert size={15} />
            <span>{error}</span>
          </div>
        )}

        <label className="check">
          <input
            type="checkbox"
            checked={removeWorktree}
            disabled={busy || !session.worktree_exists}
            onChange={(e) => setRemoveWorktree(e.target.checked)}
          />
          {tr.aiSessions.removeWorktree}{session.worktree_exists ? tr.aiSessions.isolatedFolderOnDisk : tr.aiSessions.alreadyMissing})
        </label>

        <label className="check">
          <input
            type="checkbox"
            checked={deleteBranch}
            disabled={busy}
            onChange={(e) => setDeleteBranch(e.target.checked)}
          />
          {tr.aiSessions.deleteBranch(session.branch)}
        </label>

        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="button" className="stop" disabled={busy} onClick={confirm}>
            {busy ? <span className="spinner" /> : <IconTrash size={14} />}
            {busy ? tr.common.cleaningUp : tr.aiSessions.confirmCleanup}
          </button>
        </div>
      </div>
    </div>
  );
}

function LaunchArenaModal({
  projects,
  cliTools,
  defaultProjectId,
  close,
  onLaunched,
}: {
  projects: Project[];
  cliTools: AiCliInfo[];
  defaultProjectId: number;
  close: () => void;
  onLaunched: (ptyKey: number, projectId: number) => void;
}) {
  const avail = cliTools.filter((c) => c.available);
  const [projectId, setProjectId] = useState(defaultProjectId || projects[0]?.id || 0);
  const [baseBranch, setBaseBranch] = useState(() => projects.find((p) => p.id === (defaultProjectId || projects[0]?.id))?.branch || "main");
  const [agentA, setAgentA] = useState(avail[0]?.id ?? "claude");
  const [modelA, setModelA] = useState("");
  const [agentB, setAgentB] = useState(avail[1]?.id ?? avail[0]?.id ?? "codex");
  const [modelB, setModelB] = useState("");
  const [permissionMode, setPermissionMode] = useState<"plan" | "default" | "auto">("default");
  const [prompt, setPrompt] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!projectId || !prompt.trim() || busy) return;
    setBusy(true);
    setError("");
    try {
      const res = await invoke<ArenaLaunchResult>("ai_arena_launch", {
        projectId,
        baseBranch: baseBranch.trim() || "main",
        prompt,
        permissionMode,
        agentA,
        modelA,
        agentB,
        modelB,
      });
      const proj = projects.find((p) => p.id === projectId);
      const shellKind = proj?.env === "WSL" ? "wsl" : "default";
      const ptyA = openTerminal({
        projectId,
        title: `Arena A: ${agentLabel(res.session_a.session.agent)}`,
        shell: shellKind,
        cwd: res.session_a.session.worktree_path,
        command: res.session_a.launch_command,
        aiSessionId: res.session_a.session.id,
        agent: res.session_a.session.agent,
      });
      openTerminal({
        projectId,
        title: `Arena B: ${agentLabel(res.session_b.session.agent)}`,
        shell: shellKind,
        cwd: res.session_b.session.worktree_path,
        command: res.session_b.launch_command,
        aiSessionId: res.session_b.session.id,
        agent: res.session_b.session.agent,
      });
      notify(tr.aiSessions.arenaModeStarted, tr.aiSessions.n2ParallelWorktreesCreatedFor(proj?.name ?? tr.aiSessions.theProject), "success");
      onLaunched(ptyA.key, projectId);
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  }

  return (
    <div className="overlay" onClick={() => !busy && close()}>
      <form className="modal wide" onSubmit={submit} onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.key === "Escape" && !busy && close()}>
        <div className="row">
          <IconZap size={18} className="ok" />
          <h2 className="grow">{tr.aiSessions.arenaModeCompare2AgentsIn}</h2>
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            <IconX size={16} />
          </button>
        </div>
        <p className="muted small" style={{ margin: 0 }}>
          {tr.aiSessions.createsTwoIndependentGitWorktreesFrom}
        </p>

        {error && (
          <div className="banner danger">
            <IconAlert size={15} />
            <span>{error}</span>
          </div>
        )}

        <div className="row" style={{ gap: 10 }}>
          <label className="grow">
            {tr.common.project}
            <select
              value={projectId}
              disabled={busy}
              onChange={(e) => {
                const pid = Number(e.target.value);
                setProjectId(pid);
                const next = projects.find((p) => p.id === pid);
                if (next?.branch) setBaseBranch(next.branch);
              }}
            >
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          <label className="grow">
            {tr.common.baseBranch}
            <input className="mono" value={baseBranch} disabled={busy} onChange={(e) => setBaseBranch(e.target.value)} />
          </label>
        </div>

        <div className="arena-competitors">
          <div className="panel stack" style={{ padding: 10 }}>
            <strong className="small ok">{tr.aiSessions.competitorA}</strong>
            <select value={agentA} disabled={busy} onChange={(e) => setAgentA(e.target.value)}>
              {AGENTS.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.label}
                </option>
              ))}
            </select>
            <input className="mono small" value={modelA} disabled={busy} onChange={(e) => setModelA(e.target.value)} placeholder={tr.aiSessions.modelOptional} />
          </div>
          <div className="panel stack" style={{ padding: 10 }}>
            <strong className="small ok">{tr.aiSessions.competitorB}</strong>
            <select value={agentB} disabled={busy} onChange={(e) => setAgentB(e.target.value)}>
              {AGENTS.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.label}
                </option>
              ))}
            </select>
            <input className="mono small" value={modelB} disabled={busy} onChange={(e) => setModelB(e.target.value)} placeholder={tr.aiSessions.modelOptional} />
          </div>
        </div>

        <div className="row wrap">
          {PERMISSION_MODES.map((m) => (
            <button
              key={m.id}
              type="button"
              disabled={busy}
              className={"pick" + (permissionMode === m.id ? " active" : "")}
              onClick={() => setPermissionMode(m.id)}
            >
              {m.label}
            </button>
          ))}
        </div>

        <label>
          {tr.aiSessions.sharedTaskPrompt}
          <textarea
            required
            rows={4}
            value={prompt}
            disabled={busy}
            onChange={(e) => setPrompt(e.target.value)}
            placeholder={tr.aiSessions.describeFeatureOrFixTwoAgents}
          />
        </label>

        <div className="row end">
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="submit" className="primary" disabled={busy || !prompt.trim()}>
            {busy ? <span className="spinner" /> : <IconZap size={14} />}
            {busy ? tr.aiSessions.creatingWorktrees : tr.aiSessions.launchArena2Worktrees}
          </button>
        </div>
      </form>
    </div>
  );
}

function ArenaCompareModal({
  pair,
  close,
  onPickedWinner,
}: {
  pair: [AiSessionView, AiSessionView];
  close: () => void;
  onPickedWinner: () => void;
}) {
  const [a, b] = pair;
  const [diffA, setDiffA] = useState<WorktreeReview | null>(null);
  const [diffB, setDiffB] = useState<WorktreeReview | null>(null);
  const [loading, setLoading] = useState(true);
  const [picking, setPicking] = useState<string | null>(null);
  const [deleteLoserBranch, setDeleteLoserBranch] = useState(true);
  const [error, setError] = useState("");

  useEffect(() => {
    setLoading(true);
    Promise.all([
      invoke<WorktreeReview>("ai_session_diff", { id: a.id }).catch(() => null),
      invoke<WorktreeReview>("ai_session_diff", { id: b.id }).catch(() => null),
    ]).then(([da, db]) => {
      setDiffA(da);
      setDiffB(db);
      setLoading(false);
    });
  }, [a.id, b.id]);

  async function pick(winner: AiSessionView, loser: AiSessionView) {
    setPicking(winner.id);
    setError("");
    try {
      await invoke<string>("ai_arena_pick_winner", {
        winnerId: winner.id,
        loserId: loser.id,
        deleteLoserBranch,
      });
      const p1 = aiSessionById(winner.id);
      const p2 = aiSessionById(loser.id);
      if (p1) closeSession(p1);
      if (p2) closeSession(p2);
      notify(tr.aiSessions.winnerMerged, tr.aiSessions.mergedInto2({ agentLabel: agentLabel(winner.agent), branch: winner.branch, base_branch: winner.base_branch }), "success");
      onPickedWinner();
    } catch (e) {
      setError(String(e));
      setPicking(null);
    }
  }

  return (
    <div className="overlay" onClick={() => !picking && close()}>
      <div className="modal wide" role="dialog" aria-label={tr.aiSessions.compareArena} onClick={(e) => e.stopPropagation()}>
        <div className="row">
          <IconZap size={18} className="ok" />
          <div className="grow">
            <h2 style={{ margin: 0 }}>{tr.aiSessions.sideBySideComparisonArena}</h2>
            <div className="muted small">{a.project_name} · Base: {a.base_branch}</div>
          </div>
          <button type="button" className="ghost" disabled={Boolean(picking)} onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        {error && (
          <div className="banner danger">
            <IconAlert size={15} />
            <pre className="grow">{error}</pre>
          </div>
        )}

        <label className="check">
          <input
            type="checkbox"
            checked={deleteLoserBranch}
            disabled={Boolean(picking)}
            onChange={(e) => setDeleteLoserBranch(e.target.checked)}
          />
          {tr.aiSessions.alsoDeleteDiscardedCompetitorsBranch}
        </label>

        {loading ? (
          <div className="empty">
            <span className="spinner" />
            <span className="muted">{tr.aiSessions.loadingDiffsForBothWorktrees}</span>
          </div>
        ) : (
          <div className="arena-compare-grid">
            {[
              { s: a, other: b, d: diffA },
              { s: b, other: a, d: diffB },
            ].map(({ s, other, d }) => (
              <div key={s.id} className="panel stack" style={{ padding: 12 }}>
                <div className="row wrap">
                  <strong className="grow">{agentLabel(s.agent)} {s.model ? `(${s.model})` : ""}</strong>
                  <span className="chip mono small">{tr.aiSessions.files2({ changed_files: s.changed_files, insertions: s.insertions, deletions: s.deletions })}</span>
                </div>
                <div className="mono small muted">{s.branch}</div>
                <div className="muted small">
                  {tr.aiSessions.commitsFiles(d?.commits.length ?? s.ahead_commits, d?.files.map((f) => f.path).join(", ") || "—")}
                </div>
                <pre className="ci-log-pre mono small" style={{ maxHeight: 280 }}>
                  {d?.diff?.trim() || tr.aiSessions.noCommittedOrLocalChangesYet}
                </pre>
                <button
                  type="button"
                  className="primary"
                  disabled={Boolean(picking) || !s.worktree_exists}
                  onClick={() => void pick(s, other)}
                >
                  {picking === s.id ? <span className="spinner" /> : <IconCheck size={14} />}
                  {picking === s.id ? tr.aiSessions.merging : tr.aiSessions.pickAndDiscard(agentLabel(s.agent), agentLabel(other.agent))}
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

function PlaybookConfigModal({
  projects,
  defaultProjectId,
  close,
}: {
  projects: Project[];
  defaultProjectId: number;
  close: () => void;
}) {
  const [projectId, setProjectId] = useState(defaultProjectId || projects[0]?.id || 0);
  const [enabled, setEnabled] = useState(false);
  const [runTests, setRunTests] = useState(true);
  const [customCommand, setCustomCommand] = useState("");
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!projectId) return;
    setLoading(true);
    invoke<ProjectPlaybook>("ai_playbook_get", { projectId })
      .then((pb) => {
        setEnabled(pb.enabled);
        setRunTests(pb.run_tests);
        setCustomCommand(pb.custom_command);
      })
      .catch((e) => setError(String(e)))
      .finally(() => setLoading(false));
  }, [projectId]);

  async function save(e: React.FormEvent) {
    e.preventDefault();
    if (!projectId || saving) return;
    setSaving(true);
    setError("");
    try {
      await invoke("ai_playbook_save", {
        projectId,
        enabled,
        runTests,
        customCommand,
      });
      notify(tr.aiSessions.playbookSaved, tr.aiSessions.postSessionRuleUpdated, "success");
      close();
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="overlay" onClick={() => !saving && close()}>
      <form className="modal" onSubmit={save} onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.key === "Escape" && !saving && close()}>
        <div className="row">
          <IconShield size={18} className="ok" />
          <h2 className="grow">{tr.aiSessions.postSessionPlaybook}</h2>
          <button type="button" className="ghost" disabled={saving} onClick={close}>
            <IconX size={16} />
          </button>
        </div>
        <p className="muted small" style={{ margin: 0 }}>
          {tr.aiSessions.definesChecksThatRunAutomaticallyIn}
        </p>

        {error && <div className="banner danger small">{error}</div>}

        <label>
          {tr.common.project}
          <select value={projectId} disabled={saving} onChange={(e) => setProjectId(Number(e.target.value))}>
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </label>

        {loading ? (
          <div className="muted small">{tr.aiSessions.loadingSettings}</div>
        ) : (
          <>
            <label className="check">
              <input type="checkbox" checked={enabled} disabled={saving} onChange={(e) => setEnabled(e.target.checked)} />
              {tr.aiSessions.runAutomaticallyWhenAgentSessionFinishes}
            </label>
            <label className="check">
              <input type="checkbox" checked={runTests} disabled={saving} onChange={(e) => setRunTests(e.target.checked)} />
              {tr.aiSessions.detectAndRunTestSuiteIn}
            </label>
            <label>
              {tr.aiSessions.extraCommandLintTypecheckBuild}
              <input
                className="mono"
                value={customCommand}
                disabled={saving}
                onChange={(e) => setCustomCommand(e.target.value)}
                placeholder={tr.aiSessions.eGNpmRunLintNpm}
              />
            </label>
          </>
        )}

        <div className="row end">
          <button type="button" className="ghost" disabled={saving} onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="submit" className="primary" disabled={saving || loading}>
            <IconCheck size={14} />
            {tr.aiSessions.savePlaybook}
          </button>
        </div>
      </form>
    </div>
  );
}
