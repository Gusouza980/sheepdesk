import { invoke } from "@tauri-apps/api/core";
import OtherWorktrees from "./OtherWorktrees";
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
    label: "Somente leitura / Plano",
    badge: "Somente leitura",
    hint: "Analisa e propõe alterações sem aplicar edições destrutivas automaticamente.",
  },
  {
    id: "default",
    label: "Padrão com confirmações",
    badge: "Padrão",
    hint: "Solicita aprovação antes de executar comandos ou edições sensíveis.",
  },
  {
    id: "auto",
    label: "Autônomo no worktree isolado",
    badge: "Autônomo",
    hint: "Executa com autonomia total dentro da branch e worktree isolados.",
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
  if (!ts) return "agora";
  const ms = ts < 1_000_000_000_000 ? ts * 1000 : ts;
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 60) return "agora";
  if (diffSec < 3600) return `há ${Math.floor(diffSec / 60)} min`;
  if (diffSec < 86400) return `há ${Math.floor(diffSec / 3600)} h`;
  return new Date(ms).toLocaleDateString("pt-BR");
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
  if (seconds < 60) return `${seconds.toFixed(2).replace(".", ",")} s`;
  const mins = Math.floor(seconds / 60);
  const rem = (seconds % 60).toFixed(1).replace(".", ",");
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
  if (norm === "passed") return "Passou";
  if (norm === "failed") return "Falhou";
  return "Ignorado";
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
    parts.push("## Resumo", session.prompt.trim());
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
        res.ok ? `Playbook OK · ${s.branch}` : `Playbook falhou · ${s.branch}`,
        res.summary,
        res.ok ? "success" : "danger",
      );
      if (showModal || !res.ok) {
        setPlaybookReport({ session: s, res });
      }
    } catch (e) {
      notify("Erro ao rodar Playbook", String(e), "danger");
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
        notify("Correções enviadas", `Feedback do Cross-Review enviado ao terminal de ${agentLabel(s.agent)}.`, "success");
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
      notify("Prompt copiado e terminal reaberto", "Cole o prompt (Ctrl+Shift+V) no terminal do worktree para aplicar as correções.", "info");
    } else {
      notify("Prompt de correção copiado", "O feedback do Cross-Review foi copiado para a área de transferência.", "info");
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
                title={cli.available ? `${cli.command} (${cli.version || "disponível"})` : `${cli.command} não encontrado no PATH`}
              >
                <span className={"dot " + (cli.available ? "on" : "off")} />
                <span>{cli.name}</span>
                {cli.available && cli.version && <span className="mono small muted">{cli.version}</span>}
                {!cli.available && <span className="small muted">(indisponível)</span>}
              </span>
            ))
          ) : (
            <span className="muted small">{loading ? "Detectando ferramentas..." : "Nenhum CLI detectado"}</span>
          )}
        </div>

        <select
          aria-label="Filtrar sessões por projeto"
          value={projectFilter}
          onChange={(e) => setProjectFilter(e.target.value)}
        >
          <option value="all">Todos os projetos</option>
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
          Atualizar
        </button>

        <button
          type="button"
          className="ghost"
          disabled={projects.length === 0}
          title="Configurar verificações automáticas após encerrar uma sessão"
          onClick={() => setPlaybookModalOpen(true)}
        >
          <IconShield size={14} />
          Playbooks
        </button>

        <button
          type="button"
          className="start"
          disabled={projects.length === 0}
          title="Executar 2 agentes em paralelo com a mesma tarefa e comparar o vencedor"
          onClick={() => setArenaOpen(true)}
        >
          <IconZap size={14} />
          Modo Arena (2x)
        </button>

        <button
          type="button"
          className="primary"
          disabled={projects.length === 0}
          title={projects.length === 0 ? "Adicione um projeto antes de iniciar uma sessão" : undefined}
          onClick={() =>
            setLaunchDraft({
              projectId: projectFilter !== "all" ? Number(projectFilter) : (projects[0]?.id ?? 0),
            })
          }
        >
          <IconPlus size={14} />
          Nova sessão em worktree
        </button>
      </div>

      <div className="row" style={{ justifyContent: "space-between" }}>
        <div className="tabs ai-inbox-tabs" role="tablist" aria-label="Filtrar sessões por estado">
          <button
            type="button"
            role="tab"
            aria-selected={statusFilter === "all"}
            className={statusFilter === "all" ? "active" : ""}
            onClick={() => setStatusFilter("all")}
          >
            Todas
            <span className="tab-count">{filterCounts.all}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={statusFilter === "active"}
            className={statusFilter === "active" ? "active" : ""}
            onClick={() => setStatusFilter("active")}
          >
            Ativas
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
            Prontas para revisão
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
            Concluídas
            <span className="tab-count">{filterCounts.done}</span>
          </button>
        </div>
      </div>

      {error && (
        <div className="banner danger">
          <IconAlert size={16} />
          <span className="grow">{error}</span>
          <button type="button" className="ghost" onClick={loadAll}>
            Tentar novamente
          </button>
        </div>
      )}

      {loading && sessions.length === 0 ? (
        <div className="empty">
          <span className="spinner" />
          <div className="muted">Carregando sessões de IA...</div>
        </div>
      ) : visibleSessions.length === 0 ? (
        <div className="empty">
          <IconSparkles size={28} className="muted" />
          <strong>
            {projectSessions.length > 0 ? "Nenhuma sessão neste filtro" : "Nenhuma sessão em worktree"}
          </strong>
          <p className="muted small">
            {projectSessions.length > 0
              ? "Altere o filtro de estado ou selecione outro projeto para visualizar as sessões."
              : "Inicie um agente de IA em uma branch e worktree isolados para trabalhar em paralelo sem sujar o workspace principal."}
          </p>
          {projectSessions.length > 0 && statusFilter !== "all" ? (
            <button type="button" className="ghost" onClick={() => setStatusFilter("all")}>
              Mostrar todas ({filterCounts.all})
            </button>
          ) : (
            projects.length > 0 && (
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
                Nova sessão em worktree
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

            let stateLabel = "Ociosa";
            let stateClass = "pill";
            if (ptyAlive && pty?.waitingInput) {
              stateLabel = "Aguardando input";
              stateClass = "pill badge-warn";
            } else if (ptyAlive) {
              stateLabel = "Trabalhando";
              stateClass = "pill ok-pill";
            } else if (s.status === "merged") {
              stateLabel = "Mesclada";
              stateClass = "pill ok-pill";
            } else if (s.status === "done") {
              stateLabel = "Finalizada";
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
                    <span className="pill ok-pill ai-ready-pill" title="Há alterações ou commits prontos para revisão">
                      <span className="dot on" />
                      Pronta para revisão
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
                  {!s.worktree_exists && <span className="pill badge-warn">Worktree ausente</span>}
                  <button
                    type="button"
                    className="ghost"
                    title="Copiar caminho do worktree"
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
                  <span className="chip">{s.changed_files} {s.changed_files === 1 ? "arquivo" : "arquivos"}</span>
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
                      Ir para terminal
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="ghost"
                      disabled={!s.worktree_exists}
                      title={!s.worktree_exists ? "O diretório do worktree não existe mais" : "Abrir novo terminal na pasta do worktree"}
                      onClick={() => handleReopenTerminal(s)}
                    >
                      <IconTerminal size={14} />
                      Reabrir terminal no worktree
                    </button>
                  )}

                  <button
                    type="button"
                    className={readyForReview ? "start" : "ghost"}
                    onClick={() => setReviewState({ session: s, initialTab: "diff" })}
                  >
                    <IconCode size={14} />
                    Revisar Diff / Merge
                  </button>

                  {s.worktree_exists && (
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => setReviewState({ session: s, initialTab: "tests" })}
                    >
                      <IconPlay size={14} />
                      Testes
                    </button>
                  )}

                  {s.worktree_exists && (
                    <button
                      type="button"
                      className="ghost"
                      disabled={playbookRunningId === s.id}
                      title="Executar playbook pós-sessão (testes / comando configurado)"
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
                        title="Comparar os dois agentes desta Arena lado a lado e escolher vencedor"
                        onClick={() => setArenaCompare([s, pair])}
                      >
                        <IconZap size={14} />
                        Comparar Arena
                      </button>
                    );
                  })()}

                  {s.worktree_exists && (
                    <button
                      type="button"
                      className="ghost"
                      title="Revisar alterações deste worktree usando outra IA"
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
                      Abrir PR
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
                    Limpar / Encerrar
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
          <div className="modal wide" role="dialog" aria-label="Resultado do Playbook" onClick={(e) => e.stopPropagation()}>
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
            <pre className="ci-log-pre mono small">{playbookReport.res.output || "(Sem saída)"}</pre>
            <div className="row end">
              <button type="button" className="primary" onClick={() => setPlaybookReport(null)}>
                Fechar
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
      setError("Selecione um projeto.");
      return;
    }
    if (!branch.trim() || !baseBranch.trim()) {
      setError("Informe a branch base e o nome da nova branch.");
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

      notify("Sessão de IA iniciada", `${agentLabel(res.session.agent)} em ${res.session.branch}`, "success");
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
        aria-label="Nova sessão de IA em worktree"
        onClick={(e) => e.stopPropagation()}
        onSubmit={submit}
      >
        <div className="row">
          <IconSparkles size={18} />
          <h2 className="grow">Nova sessão em worktree isolado</h2>
          <button type="button" className="ghost" disabled={busy} aria-label="Fechar" onClick={close}>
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
            Projeto
            <select value={projectId} disabled={busy} onChange={(e) => handleProjectChange(Number(e.target.value))}>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>

          <label className="grow">
            Agente
            <select value={agent} disabled={busy} onChange={(e) => setAgent(e.target.value)}>
              {AGENTS.map((a) => {
                const info = cliTools.find((c) => c.id === a.id);
                const suffix = info ? (info.available ? ` (${info.version || "disponível"})` : " (não encontrado)") : "";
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
            Branch base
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
            Nova branch
            <input
              type="text"
              className="mono"
              value={branch}
              disabled={busy}
              onChange={(e) => {
                setBranchEdited(true);
                setBranch(e.target.value);
              }}
              placeholder="ai/feat-minha-tarefa"
            />
          </label>

          <label className="grow">
            Modelo (opcional)
            <input
              type="text"
              value={model}
              disabled={busy}
              onChange={(e) => setModel(e.target.value)}
              placeholder="Padrão do CLI"
            />
          </label>
        </div>

        <label>
          Modo de permissão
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
          Tarefa / Prompt inicial
          <textarea
            rows={4}
            value={prompt}
            disabled={busy}
            onChange={(e) => handlePromptChange(e.target.value)}
            placeholder="Descreva o que o agente deve implementar ou investigar neste worktree..."
          />
        </label>

        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            Cancelar
          </button>
          <button type="submit" className="primary" disabled={busy}>
            {busy ? <span className="spinner" /> : <IconTerminal size={14} />}
            {busy ? "Criando worktree..." : "Criar worktree e iniciar"}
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
      setFrameworkError("O diretório do worktree não existe mais no disco.");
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
      notify("Branch mesclada", msg || `${session.branch} mesclada em ${session.base_branch}`, "success");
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
      notify(`PR/MR #${pr.number} criado`, pr.title, "success");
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
        aria-label={`Revisar worktree ${session.branch}`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="row">
          <IconGitBranch size={18} />
          <div className="grow" style={{ minWidth: 0 }}>
            <h2>Revisar Worktree</h2>
            <div className="muted small mono ellipsis">
              {session.project_name} · {baseBranch} ← {session.branch}
            </div>
          </div>
          {activeTab === "diff" && (
            <button
              type="button"
              className="ghost"
              title="Atualizar diff e commits"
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
              title="Redetectar frameworks de teste"
              disabled={loadingFrameworks || modalBusy}
              onClick={loadFrameworks}
            >
              <IconRefresh size={14} />
            </button>
          )}
          <button type="button" className="ghost" disabled={modalBusy} aria-label="Fechar" onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        <div className="tabs ai-review-tabs" role="tablist" aria-label="Abas de revisão do worktree">
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "diff"}
            className={activeTab === "diff" ? "active" : ""}
            onClick={() => setActiveTab("diff")}
          >
            <IconCode size={14} />
            Diff & Commits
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
            Testes no Worktree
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
            Revisão Cross-AI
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
            Abrir PR / MR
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
                <div className="muted">Calculando commits e diff do worktree...</div>
              </div>
            ) : review ? (
              <div className="ai-review-body">
                <div className="section-block">
                  <div className="row">
                    <strong>Commits ({review.commits.length})</strong>
                  </div>
                  {review.commits.length === 0 ? (
                    <div className="muted small">
                      Nenhum commit à frente de {baseBranch} ainda (verificando alterações locais).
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
                    <strong>Arquivos alterados ({review.files.length})</strong>
                    {selectedFile && (
                      <button type="button" className="pick" onClick={() => setSelectedFile(null)}>
                        Mostrar todos
                      </button>
                    )}
                  </div>
                  {review.files.length === 0 ? (
                    <div className="muted small">Nenhum arquivo alterado encontrado.</div>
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
                  <strong>Diff completo</strong>
                  {!review.diff.trim() ? (
                    <div className="muted small">Nenhuma diferença textual encontrada.</div>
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
                Remover worktree após o merge
              </label>
              <button type="button" className="ghost" disabled={modalBusy} onClick={close}>
                Fechar
              </button>
              <button
                type="button"
                className="primary"
                disabled={loading || merging || session.status === "merged"}
                onClick={handleMerge}
              >
                {merging ? <span className="spinner" /> : <IconCheck size={14} />}
                {merging ? "Mesclando..." : `Mesclar em ${baseBranch}`}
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
                  <div className="muted">Detectando frameworks de teste no worktree...</div>
                </div>
              ) : frameworks.length === 0 ? (
                <div className="empty">
                  <IconTerminal size={24} className="muted" />
                  <strong>Nenhum framework de testes detectado</strong>
                  <p className="muted small">
                    Verifique se o worktree possui PHPUnit, Pest, Vitest, Jest, Playwright, Pytest, Cargo ou Go test configurado.
                  </p>
                  {session.worktree_exists && (
                    <button type="button" className="ghost" onClick={loadFrameworks}>
                      <IconRefresh size={14} />
                      Detectar novamente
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
                          aria-label="Selecionar framework de testes"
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
                          aria-label="Filtro de testes opcional"
                          placeholder="Filtrar por arquivo ou nome do teste (opcional)..."
                        />
                        {testFilter && (
                          <button
                            type="button"
                            className="ghost icon-btn"
                            disabled={runningTests}
                            aria-label="Limpar filtro"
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
                            <span className="tag" title="Executa dentro do container Docker / Sail">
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
                            ? "Executando suíte..."
                            : "Rodar suíte no worktree"}
                        </button>

                        <button
                          type="button"
                          className="start"
                          disabled={runningTests || !selectedFramework}
                          onClick={() => void handleRunTests(true)}
                          title="Executa apenas os testes relacionados aos arquivos modificados no worktree"
                        >
                          {runningTests && runningMode === "changed" ? (
                            <span className="spinner" />
                          ) : (
                            <IconZap size={14} />
                          )}
                          {runningTests && runningMode === "changed"
                            ? "Executando modificados..."
                            : "Rodar só modificados"}
                        </button>
                      </div>
                    </div>
                  </div>

                  {runningTests && (
                    <div className="banner info" role="status">
                      <div className="grow">
                        Executando testes ({selectedFramework?.label})
                        {runningMode === "changed" ? " — apenas arquivos modificados" : ""} no worktree...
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
                            {testResult.ok ? "Passou" : "Falhou"}
                          </div>
                          <div className="stat-sub">
                            {testResult.changed_only ? "Só modificados" : "Suíte completa"}
                          </div>
                        </div>

                        <div className="stat-card test-summary-card">
                          <div className="stat-top">
                            <span>Passaram</span>
                            <IconCheck size={14} className="ok" />
                          </div>
                          <div className="stat-val ok">{testResult.passed}</div>
                          <div className="stat-sub">aprovados</div>
                        </div>

                        <div className="stat-card test-summary-card">
                          <div className="stat-top">
                            <span>Falharam</span>
                            <IconAlert size={14} className={testResult.failed > 0 ? "error" : "muted"} />
                          </div>
                          <div className={`stat-val ${testResult.failed > 0 ? "error" : ""}`}>
                            {testResult.failed}
                          </div>
                          <div className="stat-sub">com erro</div>
                        </div>

                        <div className="stat-card test-summary-card">
                          <div className="stat-top">
                            <span>Ignorados</span>
                          </div>
                          <div className="stat-val muted">{testResult.skipped}</div>
                          <div className="stat-sub">pulados</div>
                        </div>

                        <div className="stat-card test-summary-card">
                          <div className="stat-top">
                            <span>Duração</span>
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
                          <strong className="grow">Casos de teste ({testResult.cases.length})</strong>
                          <div className="row wrap chips">
                            <button
                              type="button"
                              className={"pick" + (caseStatusFilter === "failed" ? " active" : "")}
                              onClick={() => setCaseStatusFilter("failed")}
                            >
                              Falharam ({testCaseCounts.failed})
                            </button>
                            <button
                              type="button"
                              className={"pick" + (caseStatusFilter === "all" ? " active" : "")}
                              onClick={() => setCaseStatusFilter("all")}
                            >
                              Todos ({testCaseCounts.total})
                            </button>
                            <button
                              type="button"
                              className={"pick" + (caseStatusFilter === "passed" ? " active" : "")}
                              onClick={() => setCaseStatusFilter("passed")}
                            >
                              Passaram ({testCaseCounts.passed})
                            </button>
                            <button
                              type="button"
                              className={"pick" + (caseStatusFilter === "skipped" ? " active" : "")}
                              onClick={() => setCaseStatusFilter("skipped")}
                            >
                              Ignorados ({testCaseCounts.skipped})
                            </button>
                          </div>
                        </div>

                        {testResult.cases.length === 0 ? (
                          <div className="small muted">
                            Nenhum caso individual foi extraído da saída. Confira a saída bruta abaixo.
                          </div>
                        ) : filteredTestCases.length === 0 ? (
                          <div className="small muted">
                            Nenhum caso corresponde ao filtro selecionado.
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
                                        {isExpanded ? "Ocultar detalhe" : "Ver detalhe"}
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
                            <span>Saída bruta</span>
                            <span className="small muted mono">
                              ({testResult.output ? `${testResult.output.split("\n").length} linhas` : "vazio"})
                            </span>
                          </button>

                          {testResult.output && (
                            <button
                              type="button"
                              className="ghost"
                              onClick={() => void handleCopyOutput(testResult.output)}
                            >
                              {copiedOutput ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
                              {copiedOutput ? "Copiado!" : "Copiar saída"}
                            </button>
                          )}
                        </div>

                        {consoleOpen && (
                          <pre className="mono test-console-output">
                            {testResult.output || "(Nenhuma saída produzida pelo comando.)"}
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
                Fechar
              </button>
            </div>
          </>
        )}

        {activeTab === "cross-review" && (
          <>
            <div className="ai-review-body">
              <div className="toolbar-card wrap">
                <span className="small muted">
                  Autor: <b className="mono">{agentLabel(session.agent)}</b> → Revisor:
                </span>
                <select
                  aria-label="Provedor revisor Cross-AI"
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
                  placeholder="Modelo padrão"
                />
                <datalist id="cr-models-list">
                  {(crSettings?.providers.find((p) => p.id === crProvider)?.models ?? []).map((m) => (
                    <option key={m} value={m} />
                  ))}
                </datalist>

                <select
                  aria-label="Skill de revisão Cross-AI"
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
                  {crRunning ? "Revisando worktree..." : crResult ? "Revisar novamente" : "Executar Cross-Review"}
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
                  <strong>Revisão cruzada independente</strong>
                  <p className="muted small">
                    Escolha outro provedor de IA para auditar bugs, segurança e edge cases nas alterações feitas neste worktree antes do merge ou PR.
                  </p>
                </div>
              )}

              {crResult && (
                <div className="stack">
                  <div className="panel stack">
                    <div className="row">
                      <strong>Parecer geral</strong>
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
                      <p className="muted small" style={{ margin: 0 }}>Sem parecer resumido retornado.</p>
                    )}
                  </div>

                  {crResult.review.findings.length === 0 && crResult.review.unparsed.length === 0 ? (
                    <div className="banner success">
                      <IconCheck size={16} />
                      <span>Nenhum problema relevante apontado nesta revisão!</span>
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
                  Enviar correções ao terminal do agente
                </button>
              )}
              <button type="button" className="ghost" disabled={modalBusy} onClick={close}>
                Fechar
              </button>
            </div>
          </>
        )}

        {activeTab === "pr" && (
          <form className="ai-review-body ai-pr-form" onSubmit={handleCreatePr}>
            <div className="toolbar-card">
              <IconGitBranch size={15} className="ok" />
              <span className="small muted">Origem e destino:</span>
              <span className="chip mono">{session.branch}</span>
              <span className="muted">→</span>
              <span className="chip mono">{baseBranch}</span>
              <span className="grow" />
              {review && (
                <span className="small muted mono">
                  {review.commits.length} {review.commits.length === 1 ? "commit" : "commits"} ·{" "}
                  {review.files.length} {review.files.length === 1 ? "arquivo" : "arquivos"}
                </span>
              )}
            </div>

            {!session.worktree_exists && pushFirst && (
              <div className="banner warning">
                <IconAlert size={15} />
                <span className="small">
                  O worktree não existe no disco. Desmarque o push automático se a branch já estiver no remoto.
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
                    {createdPr.draft && <span className="pill">Rascunho</span>}
                  </div>
                  <div className="small mono muted">{createdPr.url}</div>
                </div>
                <button
                  type="button"
                  className="start"
                  onClick={() => void openUrl(createdPr.url)}
                >
                  <IconExternalLink size={14} />
                  Abrir no navegador
                </button>
              </div>
            )}

            <label>
              Título do Pull Request / MR
              <input
                type="text"
                value={prTitle}
                disabled={creatingPr}
                required
                onChange={(e) => setPrTitle(e.target.value)}
                placeholder="Resumo objetivo das alterações"
              />
            </label>

            <label>
              Descrição (Markdown)
              <textarea
                rows={8}
                value={prBody}
                disabled={creatingPr}
                onChange={(e) => {
                  setPrBodyEdited(true);
                  setPrBody(e.target.value);
                }}
                placeholder="Descreva as alterações, contexto e como validar..."
              />
            </label>

            <div className="row wrap" style={{ gap: 16 }}>
              <label className="check">
                <input
                  type="checkbox"
                  checked={pushFirst}
                  disabled={creatingPr}
                  onChange={(e) => setPushFirst(e.target.checked)}
                />
                Fazer push da branch antes de criar
              </label>

              <label className="check">
                <input
                  type="checkbox"
                  checked={prDraft}
                  disabled={creatingPr}
                  onChange={(e) => setPrDraft(e.target.checked)}
                />
                Criar como rascunho (draft)
              </label>
            </div>

            <div className="row end" style={{ marginTop: "auto" }}>
              <button type="button" className="ghost" disabled={modalBusy} onClick={close}>
                Fechar
              </button>
              <button
                type="submit"
                className="primary"
                disabled={creatingPr || !prTitle.trim() || session.branch === baseBranch}
              >
                {creatingPr ? <span className="spinner" /> : <IconPullRequest size={14} />}
                {creatingPr ? "Criando PR / MR..." : "Criar Pull Request / MR"}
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
      notify("Sessão encerrada", `${agentLabel(session.agent)} (${session.branch})`, "info");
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
        aria-label="Limpar ou encerrar sessão de IA"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="row">
          <IconTrash size={18} />
          <h2 className="grow">Limpar / Encerrar sessão</h2>
          <button type="button" className="ghost" disabled={busy} aria-label="Fechar" onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        <p className="muted small" style={{ margin: 0 }}>
          Encerra a sessão de <strong>{agentLabel(session.agent)}</strong> na branch{" "}
          <code className="mono">{session.branch}</code> e fecha o terminal associado, se aberto.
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
          Remover worktree ({session.worktree_exists ? "pasta isolada no disco" : "já ausente"})
        </label>

        <label className="check">
          <input
            type="checkbox"
            checked={deleteBranch}
            disabled={busy}
            onChange={(e) => setDeleteBranch(e.target.checked)}
          />
          Excluir branch <code className="mono">{session.branch}</code>
        </label>

        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            Cancelar
          </button>
          <button type="button" className="stop" disabled={busy} onClick={confirm}>
            {busy ? <span className="spinner" /> : <IconTrash size={14} />}
            {busy ? "Limpando..." : "Confirmar limpeza"}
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
      notify("Modo Arena iniciado", `2 worktrees paralelos criados para ${proj?.name ?? "o projeto"}.`, "success");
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
          <h2 className="grow">Modo Arena — Comparar 2 Agentes em Paralelo</h2>
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            <IconX size={16} />
          </button>
        </div>
        <p className="muted small" style={{ margin: 0 }}>
          Cria dois git worktrees independentes partindo da mesma branch e executa a mesma tarefa com dois agentes (ou modelos) simultaneamente.
        </p>

        {error && (
          <div className="banner danger">
            <IconAlert size={15} />
            <span>{error}</span>
          </div>
        )}

        <div className="row" style={{ gap: 10 }}>
          <label className="grow">
            Projeto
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
            Branch base
            <input className="mono" value={baseBranch} disabled={busy} onChange={(e) => setBaseBranch(e.target.value)} />
          </label>
        </div>

        <div className="arena-competitors">
          <div className="panel stack" style={{ padding: 10 }}>
            <strong className="small ok">Competidor A</strong>
            <select value={agentA} disabled={busy} onChange={(e) => setAgentA(e.target.value)}>
              {AGENTS.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.label}
                </option>
              ))}
            </select>
            <input className="mono small" value={modelA} disabled={busy} onChange={(e) => setModelA(e.target.value)} placeholder="Modelo (opcional)" />
          </div>
          <div className="panel stack" style={{ padding: 10 }}>
            <strong className="small ok">Competidor B</strong>
            <select value={agentB} disabled={busy} onChange={(e) => setAgentB(e.target.value)}>
              {AGENTS.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.label}
                </option>
              ))}
            </select>
            <input className="mono small" value={modelB} disabled={busy} onChange={(e) => setModelB(e.target.value)} placeholder="Modelo (opcional)" />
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
          Tarefa / Prompt compartilhado
          <textarea
            required
            rows={4}
            value={prompt}
            disabled={busy}
            onChange={(e) => setPrompt(e.target.value)}
            placeholder="Descreva a implementação ou correção que os dois agentes vão disputar..."
          />
        </label>

        <div className="row end">
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            Cancelar
          </button>
          <button type="submit" className="primary" disabled={busy || !prompt.trim()}>
            {busy ? <span className="spinner" /> : <IconZap size={14} />}
            {busy ? "Criando worktrees..." : "Lançar Arena (2 worktrees)"}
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
      notify("Vencedor integrado", `${agentLabel(winner.agent)} (${winner.branch}) mesclado em ${winner.base_branch}.`, "success");
      onPickedWinner();
    } catch (e) {
      setError(String(e));
      setPicking(null);
    }
  }

  return (
    <div className="overlay" onClick={() => !picking && close()}>
      <div className="modal wide" role="dialog" aria-label="Comparar Arena" onClick={(e) => e.stopPropagation()}>
        <div className="row">
          <IconZap size={18} className="ok" />
          <div className="grow">
            <h2 style={{ margin: 0 }}>Comparação Lado a Lado — Arena</h2>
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
          Remover também a branch do competidor descartado
        </label>

        {loading ? (
          <div className="empty">
            <span className="spinner" />
            <span className="muted">Carregando diffs dos dois worktrees...</span>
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
                  <span className="chip mono small">{s.changed_files} arq · +{s.insertions} -{s.deletions}</span>
                </div>
                <div className="mono small muted">{s.branch}</div>
                <div className="muted small">
                  Commits: {d?.commits.length ?? s.ahead_commits} · Arquivos: {d?.files.map((f) => f.path).join(", ") || "—"}
                </div>
                <pre className="ci-log-pre mono small" style={{ maxHeight: 280 }}>
                  {d?.diff?.trim() || "(Sem alterações commitadas ou locais ainda)"}
                </pre>
                <button
                  type="button"
                  className="primary"
                  disabled={Boolean(picking) || !s.worktree_exists}
                  onClick={() => void pick(s, other)}
                >
                  {picking === s.id ? <span className="spinner" /> : <IconCheck size={14} />}
                  {picking === s.id ? "Mesclando..." : `Escolher ${agentLabel(s.agent)} e descartar ${agentLabel(other.agent)}`}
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
      notify("Playbook salvo", "Regra pós-sessão atualizada.", "success");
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
          <h2 className="grow">Playbook Pós-Sessão</h2>
          <button type="button" className="ghost" disabled={saving} onClick={close}>
            <IconX size={16} />
          </button>
        </div>
        <p className="muted small" style={{ margin: 0 }}>
          Define verificações executadas automaticamente no worktree quando o agente encerrar o terminal (ou sob demanda pelo botão Playbook).
        </p>

        {error && <div className="banner danger small">{error}</div>}

        <label>
          Projeto
          <select value={projectId} disabled={saving} onChange={(e) => setProjectId(Number(e.target.value))}>
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </label>

        {loading ? (
          <div className="muted small">Carregando configuração...</div>
        ) : (
          <>
            <label className="check">
              <input type="checkbox" checked={enabled} disabled={saving} onChange={(e) => setEnabled(e.target.checked)} />
              Executar automaticamente quando a sessão do agente finalizar
            </label>
            <label className="check">
              <input type="checkbox" checked={runTests} disabled={saving} onChange={(e) => setRunTests(e.target.checked)} />
              Detectar e rodar suíte de testes no worktree
            </label>
            <label>
              Comando adicional (lint, typecheck, build)
              <input
                className="mono"
                value={customCommand}
                disabled={saving}
                onChange={(e) => setCustomCommand(e.target.value)}
                placeholder="ex.: npm run lint && npm run build"
              />
            </label>
          </>
        )}

        <div className="row end">
          <button type="button" className="ghost" disabled={saving} onClick={close}>
            Cancelar
          </button>
          <button type="submit" className="primary" disabled={saving || loading}>
            <IconCheck size={14} />
            Salvar Playbook
          </button>
        </div>
      </form>
    </div>
  );
}
