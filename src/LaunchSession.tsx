// Começar um trabalho: a IA, a branch e o pedido, que aparece inteiro e pode ser editado.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { AiCliInfo, AiSessionView, InitialLaunch, LaunchSessionResult } from "./AiSessionsTab";
import type { Project } from "./api";
import { IconAlert, IconSparkles, IconTerminal, IconX } from "./Icons";
import { notify } from "./notifications";
import { AGENTS, agentLabel, PERMISSION_MODES, permissionInfo, slugify, suggestBranchName } from "./sessionInfo";
import { openTerminal } from "./terminals";
import { stageOf, workApi } from "./job";
import { tr } from "./i18n";

export default function LaunchSession({
  projects,
  cliTools,
  initial,
  close,
  openWork,
  onPlan,
  onLaunched,
}: {
  projects: Project[];
  cliTools: AiCliInfo[];
  initial: InitialLaunch;
  close: () => void;
  openWork: (id: string) => void;
  /** Em vez de começar já, dividir a tarefa ou a issue em fases no Planejamento. */
  onPlan?: () => void;
  onLaunched: (ptyKey: number, projectId: number) => void;
}) {
  const initialProject = projects.find((p) => p.id === initial.projectId) ?? projects[0];
  const { issue, about } = initial;
  /** O pedido fala de um projeto: ele não troca, e o texto ganha mais espaço. */
  const fixed = !!about || initial.errorId != null || !!initial.routine;
  const defaultAgent = cliTools.find((c) => c.available)?.id ?? "claude";

  const [projectId, setProjectId] = useState<number>(initialProject?.id ?? 0);
  const [agent, setAgent] = useState<string>(defaultAgent);
  const [model, setModel] = useState("");
  const [baseBranch, setBaseBranch] = useState(initial.base || initialProject?.branch || "main");
  const [branch, setBranch] = useState(() => initial.branch || (issue ? `feat/${issue.number}-${slugify(issue.title)}` : suggestBranchName(initial.prompt ?? about?.title)));
  const [branchEdited, setBranchEdited] = useState(Boolean(initial.branch || issue));
  const [permissionMode, setPermissionMode] = useState<"plan" | "default" | "auto">("default");
  const [prompt, setPrompt] = useState(initial.prompt ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [existing, setExisting] = useState<AiSessionView[]>([]);

  // O pedido é montado no Rust, que marca o texto de fora e junta as regras da equipe.
  useEffect(() => {
    if (!about) return;
    let on = true;
    workApi.prompt(projectId, about.title, about.body, issue ?? null).then((text) => on && setPrompt((old) => old || text), (e) => on && setError(String(e)));
    return () => void (on = false);
  }, []);
  useEffect(() => {
    if (initial.taskId == null && !issue) return;
    let on = true;
    workApi.find(projectId, initial.taskId ?? null, issue?.number ?? null).then((list) => on && setExisting(list), () => {});
    return () => void (on = false);
  }, [projectId, initial.taskId, issue]);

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
        issue: issue ?? null,
        errorId: initial.errorId ?? null,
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

        {existing[0] && (
          <div className="banner warning">
            <IconAlert size={15} />
            <div className="grow">
              <strong>{tr.job.exists}</strong>
              <div className="small muted">{tr.job.step[stageOf(existing[0]).step]} · <span className="mono">{existing[0].branch}</span></div>
            </div>
            <button type="button" className="primary" disabled={busy} onClick={() => openWork(existing[0].id)}>{tr.job.existsOpen}</button>
          </div>
        )}

        {onPlan && (
          <div className="banner info small">
            <span className="grow">{tr.job.planText}</span>
            <button type="button" disabled={busy} onClick={onPlan}>{tr.job.plan}</button>
          </div>
        )}

        <div className="row" style={{ alignItems: "stretch" }}>
          <label className="grow">
            {tr.common.project}
            <select value={projectId} disabled={busy || fixed} onChange={(e) => handleProjectChange(Number(e.target.value))}>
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
            rows={fixed ? 9 : 4}
            value={prompt}
            disabled={busy}
            onChange={(e) => handlePromptChange(e.target.value)}
            placeholder={tr.aiSessions.describeWhatAgentShouldBuildOr}
          />
          {issue && <span className="muted small">{tr.job.fromIssue}</span>}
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
