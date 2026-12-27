// Começar um trabalho: a IA, a branch e o pedido, que aparece inteiro e pode ser editado.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { AiCliInfo, AiSessionView, InitialLaunch, LaunchSessionResult } from "./AiSessionsTab";
import type { Project } from "./api";
import { IconAlert, IconSparkles, IconTerminal, IconX } from "./Icons";
import { notify } from "./notifications";
import ModelSelect from "./ModelSelect";
import { AGENTS, agentLabel, PERMISSION_MODES, permissionInfo, slugify, suggestBranchName } from "./sessionInfo";
import { openTerminal } from "./terminals";
import { stageOf, workApi } from "./job";
import { openTalk } from "./talk";
import { blockedPlace, EndPicker, type EndSteps, keepFlow, keptFlow, type Place, PlacePicker, Steps, useFlowInfo } from "./TaskFlow";
import { tr } from "./i18n";

export default function LaunchSession({
  projects,
  cliTools,
  initial,
  close,
  openWork,
  onPlan,
  counting,
  onLaunched,
  onTalk,
}: {
  projects: Project[];
  cliTools: AiCliInfo[];
  initial: InitialLaunch;
  close: () => void;
  openWork: (id: string) => void;
  /** Em vez de começar já, dividir a tarefa ou a issue em fases no Planejamento. */
  onPlan?: () => void;
  /** O título de outra tarefa com o cronômetro ligado. */
  counting?: string;
  onLaunched: (ptyKey: number, projectId: number) => void;
  /** Começou com a conversa no app, que já está aberta por cima da tela. */
  onTalk: () => void;
}) {
  const initialProject = projects.find((p) => p.id === initial.projectId) ?? projects[0];
  const { issue, about } = initial;
  /** O pedido fala de um projeto: ele não troca, e o texto ganha mais espaço. */
  const fixed = !!about || initial.errorId != null || !!initial.routine;
  const defaultAgent = cliTools.find((c) => c.available)?.id ?? "claude";
  /** Começa numa tarefa: a pessoa escolhe o fluxo, e o projeto lembra dele. */
  const task = initial.taskId != null;
  const [kept] = useState(() => (task ? keptFlow(initial.projectId) : {}));

  const [projectId, setProjectId] = useState<number>(initialProject?.id ?? 0);
  const [agent, setAgent] = useState<string>(kept.agent ?? defaultAgent);
  const [model, setModel] = useState(kept.model ?? "");
  const [baseBranch, setBaseBranch] = useState(initial.base || initialProject?.branch || "main");
  const [branch, setBranch] = useState(() => initial.branch || (issue ? `feat/${issue.number}-${slugify(issue.title)}` : suggestBranchName(initial.prompt ?? about?.title)));
  const [branchEdited, setBranchEdited] = useState(Boolean(initial.branch || issue || task));
  const [permissionMode, setPermissionMode] = useState<"plan" | "default" | "auto">(issue && kept.mode === "auto" ? "default" : kept.mode ?? "default");
  const [fullAccepted, setFullAccepted] = useState(false);
  // A branch da tarefa já aberta no projeto não cabe em outra pasta.
  const [place, setPlace] = useState<Place>(task && initial.branch && initial.branch === initialProject?.branch ? "current" : kept.place ?? "worktree");
  const [mainAccepted, setMainAccepted] = useState(false);
  const [timer, setTimer] = useState(kept.timer ?? true);
  const [advance, setAdvance] = useState(kept.advance ?? true);
  const [prompt, setPrompt] = useState(initial.prompt ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [existing, setExisting] = useState<AiSessionView[]>([]);

  // O pedido é montado no Rust, que marca o texto de fora e junta as regras da equipe.
  useEffect(() => {
    if (!about) return;
    let on = true;
    workApi.prompt(projectId, about.title, about.body, issue ?? null, initial?.taskId).then((text) => on && setPrompt((old) => old || text), (e) => on && setError(String(e)));
    return () => void (on = false);
  }, []);
  const { info, failed } = useFlowInfo(projectId, task);
  const [ends, setEnds] = useState<Partial<EndSteps>>(() => ({ talk: kept.talk, tests: kept.tests, test_cmd: kept.test_cmd, commit: kept.commit, installs: kept.installs }));
  // Numa pasta separada faltam as dependências: ali os testes só rodam se a pessoa pedir.
  const command = ends.test_cmd ?? info?.test_cmd ?? "";
  const end: EndSteps = {
    talk: task && agent === "claude" && permissionMode === "default" && !!info?.talk && (ends.talk ?? true),
    tests: ends.tests ?? (!!command && place !== "worktree"),
    test_cmd: command,
    commit: ends.commit ?? true,
    installs: !!info?.registries.length && (ends.installs ?? false),
  };
  const here = task && place === "current";
  const usedBranch = here ? info?.branch ?? "" : branch.trim();
  const full = permissionMode === "auto";
  // Trocar de branch lá fora desfaz o aceite: ele era para outra.
  useEffect(() => setMainAccepted(false), [info?.branch, place]);
  const ready = !task || (!!prompt.trim() && (!end.talk || !end.tests || !!command.trim()) && !!usedBranch && !failed && (place === "worktree" || !!info) && !blockedPlace(place, info) && (!here || !info?.shared || mainAccepted));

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
    if (!usedBranch || !baseBranch.trim()) {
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
        branch: usedBranch,
        baseBranch: baseBranch.trim(),
        prompt: prompt.trim(),
        permissionMode,
        taskId: initial.taskId ?? null,
        issue: issue ?? null,
        errorId: initial.errorId ?? null,
        flow: { place: task ? place : "worktree", accept_main: mainAccepted, accept_full: fullAccepted, timer: task && timer, advance: task && advance, ...end },
      });
      if (task) keepFlow(projectId, { place, agent, model: model.trim(), mode: permissionMode, timer, advance, ...end, talk: ends.talk ?? true, tests: ends.tests as boolean, test_cmd: ends.test_cmd as string });
      if (end.talk) {
        openTalk(res.session.id);
        onTalk();
        return;
      }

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

  const request = (
    <label>
      {task ? tr.taskFlow.request : tr.aiSessions.taskInitialPrompt}
      <textarea
        rows={fixed ? 9 : 4}
        value={prompt}
        disabled={busy}
        onChange={(e) => handlePromptChange(e.target.value)}
        placeholder={tr.aiSessions.describeWhatAgentShouldBuildOr}
      />
      {task && <span className="muted small">{tr.taskFlow.requestHint}</span>}
      {issue && <span className="muted small">{tr.job.fromIssue}</span>}
    </label>
  );
  const name = agentLabel(agent);
  const steps = [
    here ? tr.taskFlow.stepCurrent(usedBranch || "…") : tr.taskFlow[place === "branch" ? "stepBranch" : "stepWorktree"](usedBranch || "…", baseBranch.trim() || "…"),
    advance && tr.taskFlow.stepAdvance,
    timer && (end.talk ? tr.taskFlow.stepTimerTalk : tr.taskFlow.stepTimer),
    end.talk ? tr.taskFlow.stepTalk(name) : tr.taskFlow[full ? "stepAiFull" : permissionMode === "plan" ? "stepAiPlan" : "stepAi"](name),
    end.talk && end.tests && tr.taskFlow.stepTests(command.trim() || "…"),
    end.talk && end.commit && tr.taskFlow[place === "worktree" ? "stepCommit" : "stepCommitAsk"],
    end.talk && advance && tr.taskFlow.stepReview,
    end.talk ? (end.commit ? tr.taskFlow.stepNoSend : tr.taskFlow.stepNoCommit) : tr.taskFlow.stepEnd,
  ].filter((x): x is string => !!x);

  return (
    <div className="overlay" onClick={() => !busy && close()}>
      <form
        className={"modal wide" + (task ? " flow-modal" : "")}
        role="dialog"
        aria-label={task ? tr.taskFlow.title : tr.aiSessions.newAiSessionInWorktree}
        onClick={(e) => e.stopPropagation()}
        onSubmit={submit}
      >
        <div className="row">
          <IconSparkles size={18} />
          <h2 className="grow">{task ? tr.taskFlow.title : tr.aiSessions.newIsolatedWorktreeSession}</h2>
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

        {task && request}

        <div className="row" style={{ alignItems: "stretch" }}>
          <label className="grow">
            {tr.common.project}
            <select value={projectId} disabled={busy || fixed || task} onChange={(e) => handleProjectChange(Number(e.target.value))}>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>

          <label className="grow">
            {tr.aiSessions.agent}
            <select value={agent} disabled={busy} onChange={(e) => { setAgent(e.target.value); setModel(""); }}>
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

        {task && <PlacePicker place={place} setPlace={setPlace} info={info} failed={failed} busy={busy} accepted={mainAccepted} setAccepted={setMainAccepted} />}

        <div className="row" style={{ alignItems: "stretch" }}>
          {!here && <>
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
          </>}

          <label className="grow">
            {tr.aiSessions.model}
            <ModelSelect agent={agent} value={model} change={setModel} disabled={busy} />
          </label>
        </div>

        <div className="flow-mode">
          {tr.aiSessions.permissionMode}
          <div className="row">
            {PERMISSION_MODES.filter((m) => m.id !== "auto" || !issue).map((m) => (
              <button
                key={m.id}
                type="button"
                disabled={busy}
                className={"pick" + (permissionMode === m.id ? " active" : "")}
                onClick={() => { setPermissionMode(m.id); setFullAccepted(false); }}
              >
                {m.id === "auto" && task ? tr.taskFlow.fullLabel : m.id === "default" && (end.talk || (task && permissionMode !== "default" && agent === "claude" && info?.talk && ends.talk !== false)) ? tr.taskFlow.protectedLabel : m.label}
              </button>
            ))}
          </div>
          {selectedPerm.hint && <span className="muted small">{full ? tr.taskFlow.fullHint : end.talk ? tr.taskFlow.talkMode : selectedPerm.hint}</span>}
          {issue && <span className="muted small">{tr.taskFlow.issueFull}</span>}
        </div>
        {full && <div className="banner warning small"><label className="check"><input type="checkbox" checked={fullAccepted} disabled={busy} onChange={(e) => setFullAccepted(e.target.checked)} />{tr.taskFlow.acceptFull}</label></div>}

        {!task && request}
        {task && <EndPicker info={info} mode={permissionMode} agent={agent} place={place} busy={busy} end={end} set={(change) => setEnds((old) => ({ ...old, ...change }))} />}

        {task && (
          <>
            <div className="flow-mode">
              {tr.taskFlow.onTask}
              <label className="check"><input type="checkbox" checked={advance} disabled={busy} onChange={(e) => setAdvance(e.target.checked)} />{tr.taskFlow.advance}</label>
              <label className="check"><input type="checkbox" checked={timer} disabled={busy} onChange={(e) => setTimer(e.target.checked)} />{tr.taskFlow.timer}</label>
              {timer && counting && <span className="muted small">{tr.taskFlow.timerSwap(counting)}</span>}
            </div>
            <Steps steps={steps} />
          </>
        )}

        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="submit" className="primary" disabled={busy || !ready || (full && !fullAccepted)}>
            {busy ? <span className="spinner" /> : end.talk ? <IconSparkles size={14} /> : <IconTerminal size={14} />}
            {task ? (busy ? tr.taskFlow.starting : tr.taskFlow.start) : busy ? tr.aiSessions.creatingWorktree : tr.aiSessions.createWorktreeAndStart}
          </button>
        </div>
      </form>
    </div>
  );
}
