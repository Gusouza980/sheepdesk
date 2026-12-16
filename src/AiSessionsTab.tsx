import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { Project } from "./api";
import { parseDiff } from "./diff";
import DiffView from "./DiffView";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconCode,
  IconCopy,
  IconCpu,
  IconFolder,
  IconGitBranch,
  IconPlus,
  IconRefresh,
  IconShield,
  IconSparkles,
  IconTerminal,
  IconTrash,
  IconX,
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

export default function AiSessionsTab({
  projects,
  initialLaunch,
  onConsumeInitialLaunch,
  onFocusTerminal,
  onOpenHandoff,
}: Props) {
  useSyncExternalStore(subscribe, getVersion);

  const [cliTools, setCliTools] = useState<AiCliInfo[]>([]);
  const [sessions, setSessions] = useState<AiSessionView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [projectFilter, setProjectFilter] = useState<string>("all");
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const [launchDraft, setLaunchDraft] = useState<InitialLaunch | null>(null);
  const [reviewSession, setReviewSession] = useState<AiSessionView | null>(null);
  const [cleanupSession, setCleanupSession] = useState<AiSessionView | null>(null);

  const copyTimer = useRef<number | null>(null);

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

  const visibleSessions = useMemo(() => {
    if (projectFilter === "all") return sessions;
    const pid = Number(projectFilter);
    return sessions.filter((s) => s.project_id === pid);
  }, [sessions, projectFilter]);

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

        <button type="button" className="ghost" disabled={loading} onClick={loadAll}>
          <IconRefresh size={14} />
          Atualizar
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
          <strong>Nenhuma sessão em worktree</strong>
          <p className="muted small">
            Inicie um agente de IA em uma branch e worktree isolados para trabalhar em paralelo sem sujar o workspace principal.
          </p>
          {projects.length > 0 && (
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
          )}
        </div>
      ) : (
        <div className="ai-sessions-grid">
          {visibleSessions.map((s) => {
            const pty = aiSessionById(s.id);
            const ptyAlive = Boolean(pty && !pty.exited);
            const perm = permissionInfo(s.permission_mode);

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
                  (ptyAlive && pty?.waitingInput ? " partial" : ptyAlive ? " running" : "")
                }
              >
                <div className="row">
                  <div className="row grow" style={{ minWidth: 0 }}>
                    <IconSparkles size={16} />
                    <strong className="card-title ellipsis">{agentLabel(s.agent)}</strong>
                    {s.model && <span className="chip mono small">{s.model}</span>}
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

                  <button type="button" className="ghost" onClick={() => setReviewSession(s)}>
                    <IconCode size={14} />
                    Revisar Diff / Merge
                  </button>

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

      {reviewSession && (
        <ReviewWorktreeModal
          session={reviewSession}
          close={() => setReviewSession(null)}
          onMerged={() => {
            const openPty = aiSessionById(reviewSession.id);
            if (openPty) closeSession(openPty);
            setReviewSession(null);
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

function ReviewWorktreeModal({
  session,
  close,
  onMerged,
}: {
  session: AiSessionView;
  close: () => void;
  onMerged: () => void;
}) {
  const [review, setReview] = useState<WorktreeReview | null>(null);
  const [loading, setLoading] = useState(true);
  const [merging, setMerging] = useState(false);
  const [error, setError] = useState("");
  const [removeWorktree, setRemoveWorktree] = useState(false);
  const [selectedFile, setSelectedFile] = useState<string | null>(null);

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
    loadDiff();
  }, [loadDiff]);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !merging) {
        e.preventDefault();
        close();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [merging, close]);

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

  const baseBranch = review?.base_branch ?? session.base_branch;

  return (
    <div className="overlay" onClick={() => !merging && close()}>
      <div
        className="modal wide ai-review-modal"
        role="dialog"
        aria-label={`Revisão do worktree ${session.branch}`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="row">
          <IconGitBranch size={18} />
          <div className="grow" style={{ minWidth: 0 }}>
            <h2>Revisar alterações da sessão</h2>
            <div className="muted small mono ellipsis">
              {session.project_name} · {baseBranch} ← {session.branch}
            </div>
          </div>
          <button type="button" className="ghost" disabled={loading || merging} onClick={loadDiff}>
            <IconRefresh size={14} />
          </button>
          <button type="button" className="ghost" disabled={merging} aria-label="Fechar" onClick={close}>
            <IconX size={16} />
          </button>
        </div>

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
                <div className="muted small">Nenhum commit à frente de {baseBranch} ainda (verificando alterações locais).</div>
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
          <button type="button" className="ghost" disabled={merging} onClick={close}>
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
