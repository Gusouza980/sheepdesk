// Conferir a fila antes de começar: o pedido, a branch e o fim de cada tarefa, e os limites de gasto.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { Project, Task } from "./api";
import { IconAlert, IconSparkles, IconX } from "./Icons";
import { taskLaunch, workApi } from "./job";
import ModelSelect from "./ModelSelect";
import { MOST, type NewItem, queueApi } from "./queue";
import { slugify, suggestBranchName } from "./sessionInfo";
import { type FlowInfo, keptFlow } from "./TaskFlow";
import { keepLimits, keptLimits, LimitFields, readLimits } from "./TaskQueue";
import { decimal, tr } from "./i18n";

const GB = 1024 ** 3;

type Draft = { task: Task; on: boolean; prompt: string; branch: string; base: string; model: string; tests: boolean; command: string; commit: boolean; installs: boolean };

export default function QueueSetup({ tasks, projects, adding, close, started }: { tasks: Task[]; projects: Project[]; /** Já há uma fila aberta. */ adding: boolean; close: () => void; started: () => void }) {
  const [drafts, setDrafts] = useState<Draft[] | null>(null);
  const [infos, setInfos] = useState<Map<number, FlowInfo>>(new Map());
  const [problems, setProblems] = useState<Map<number, string>>(new Map());
  const [limits, setLimits] = useState(keptLimits);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  // As tarefas são as de quando a janela abriu: se mudarem no meio, o Rust recusa e a pessoa confere de novo.
  useEffect(() => {
    let on = true;
    (async () => {
      const ids = [...new Set(tasks.map((t) => t.project_id))];
      const read = new Map(await Promise.all(ids.map(async (id) => [id, await invoke<FlowInfo>("ai_flow_info", { projectId: id })] as const)));
      const made = await Promise.all(tasks.map(async (task): Promise<Draft> => {
        const { about, issue } = taskLaunch(task);
        const kept = keptFlow(task.project_id);
        const info = read.get(task.project_id)!;
        return {
          task,
          on: !issue,
          prompt: await workApi.prompt(task.project_id, about!.title, about!.body, issue ?? null, task.id),
          branch: issue ? `feat/${issue.number}-${slugify(issue.title)}` : suggestBranchName(task.title),
          base: projects.find((p) => p.id === task.project_id)?.branch || info.main || "main",
          model: kept.agent && kept.agent !== "claude" ? "" : kept.model ?? "",
          tests: kept.tests ?? false,
          command: kept.test_cmd ?? info.test_cmd,
          commit: kept.commit ?? true,
          installs: !!info.registries.length && (kept.installs ?? false),
        };
      }));
      if (!on) return;
      setInfos(read);
      setDrafts(made);
    })().catch((e) => on && setError(String(e)));
    return () => void (on = false);
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || busy) return;
      e.preventDefault();
      close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy, close]);

  const change = (id: number, edit: Partial<Draft>) => {
    setDrafts((all) => all && all.map((d) => (d.task.id === id ? { ...d, ...edit } : d)));
    setProblems((old) => new Map([...old].filter(([task]) => task !== id)));
  };
  const chosen = drafts?.filter((d) => d.on) ?? [];
  const read = readLimits(limits);
  const unsupported = [...infos.values()].some((i) => !i.talk);
  // Cada tarefa é uma cópia do projeto, e as dependências instaladas também.
  const free = chosen.map((d) => infos.get(d.task.project_id)?.free).filter((n): n is number => typeof n === "number");
  const tight = free.length && Math.min(...free) < 5 * GB ? Math.min(...free) : null;
  const ready = !!read && !unsupported && chosen.length > 0 && chosen.length <= MOST && chosen.every((d) => d.prompt.trim() && d.branch.trim() && d.base.trim() && (!d.tests || d.command.trim()));

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!ready) return;
    setBusy(true);
    setError("");
    try {
      const items = chosen.map((d): NewItem => {
        const kept = keptFlow(d.task.project_id);
        return {
          project_id: d.task.project_id, task_id: d.task.id, title: d.task.title, notes: d.task.notes, model: d.model, prompt: d.prompt.trim(), branch: d.branch.trim(), base: d.base.trim(),
          flow: { place: "worktree", accept_main: false, accept_full: false, timer: kept.timer ?? true, advance: kept.advance ?? true, talk: true, tests: d.tests, test_cmd: d.command.trim(), commit: d.commit, installs: d.installs },
        };
      });
      const found = await queueApi.add(items, read);
      if (found.length) {
        setProblems(new Map(found.map((p) => [p.task_id, p.text])));
        setBusy(false);
        return;
      }
      keepLimits(limits);
      started();
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  }

  return (
    <div className="overlay" onClick={() => !busy && close()}>
      <form className="modal wide flow-modal" role="dialog" aria-modal="true" aria-label={tr.taskQueue.checkTitle} onClick={(e) => e.stopPropagation()} onSubmit={submit}>
        <div className="row">
          <IconSparkles size={18} />
          <h2 className="grow">{tr.taskQueue.checkTitle}</h2>
          <button type="button" className="ghost" disabled={busy} aria-label={tr.common.close} onClick={close}><IconX size={16} /></button>
        </div>
        <p className="small muted">{tr.taskQueue.checkText}</p>
        {error && <div className="banner danger small" role="alert"><IconAlert size={15} /><span className="wrap">{error}</span></div>}
        {unsupported && <div className="banner danger small" role="alert"><IconAlert size={15} /><span>{tr.taskFlow.talkUnsupported}</span></div>}
        {!drafts && !error && <div className="row muted small"><span className="spinner" />{tr.common.loading}</div>}
        {drafts && (
          <ol className="q-list">
            {drafts.map((d) => {
              const info = infos.get(d.task.project_id);
              const problem = problems.get(d.task.id);
              const notes = [d.task.issue ? tr.taskQueue.issue : !d.task.notes.trim() && tr.taskQueue.vague, !d.tests && tr.taskQueue.noTests].filter((n): n is string => !!n);
              return (
                <li key={d.task.id} className={"q-draft" + (d.on ? "" : " is-off")}>
                  <label className="check">
                    <input type="checkbox" aria-label={`${tr.taskQueue.include}: ${d.task.title}`} checked={d.on} disabled={busy} onChange={(e) => change(d.task.id, { on: e.target.checked })} />
                    <span className="wrap"><strong>{d.task.title}</strong> <span className="small muted">{projects.find((p) => p.id === d.task.project_id)?.name}</span></span>
                  </label>
                  {problem && <div className="error small wrap" role="alert">{problem}</div>}
                  {notes.map((n) => <div key={n} className={"small wrap " + (n === tr.taskQueue.issue ? "q-warn" : "muted")}>{n}</div>)}
                  <details open={problem ? true : undefined}>
                    <summary>{tr.taskQueue.edit}</summary>
                    <div className="q-fields">
                      <label>{tr.taskFlow.request}<textarea rows={7} value={d.prompt} disabled={busy} onChange={(e) => change(d.task.id, { prompt: e.target.value })} /></label>
                      <div className="row q-names">
                        <label className="grow">{tr.common.newBranch}<input type="text" className="mono" value={d.branch} disabled={busy} onChange={(e) => change(d.task.id, { branch: e.target.value })} /></label>
                        <label className="grow">{tr.common.baseBranch}<input type="text" className="mono" value={d.base} disabled={busy} onChange={(e) => change(d.task.id, { base: e.target.value })} /></label>
                        <label className="grow">{tr.aiSessions.model}<ModelSelect agent="claude" value={d.model} change={(model) => change(d.task.id, { model })} disabled={busy} /></label>
                      </div>
                      <label className="check"><input type="checkbox" checked={d.tests} disabled={busy} onChange={(e) => change(d.task.id, { tests: e.target.checked })} />{tr.taskFlow.runTests}</label>
                      {d.tests && (
                        <>
                          <input type="text" className="mono" aria-label={tr.taskFlow.testCommand} placeholder="npm test" value={d.command} disabled={busy} onChange={(e) => change(d.task.id, { command: e.target.value })} />
                          <span className="muted small">{tr.taskFlow.testsWarn} {tr.taskFlow.testsWorktree}{info?.sail && ` ${tr.taskFlow.testsSail}`}</span>
                        </>
                      )}
                      <label className="check"><input type="checkbox" checked={d.commit} disabled={busy} onChange={(e) => change(d.task.id, { commit: e.target.checked })} />{tr.taskFlow.commit}</label>
                      {!!info?.registries.length && <label className="check"><input type="checkbox" checked={d.installs} disabled={busy} onChange={(e) => change(d.task.id, { installs: e.target.checked })} /><span>{tr.taskFlow.installs} <span className="muted small">{tr.taskFlow.installsHint(info.registries.join(", "))}</span></span></label>}
                    </div>
                  </details>
                </li>
              );
            })}
          </ol>
        )}
        <LimitFields limits={limits} set={setLimits} busy={busy} />
        <div className="flow-steps small">
          <p>{tr.taskQueue.summary(chosen.length, new Set(chosen.map((d) => d.task.project_id)).size)}</p>
          {chosen.length > 1 && <p>{tr.taskQueue.sameFiles}</p>}
          <p>{tr.taskQueue.awake}</p>
          {tight !== null && <p className="q-warn">{tr.taskQueue.disk(decimal(tight / GB, 1))}</p>}
          {chosen.length > MOST && <p className="error">{tr.taskQueue.most(MOST)}</p>}
        </div>
        <div className="row q-end">
          <button type="button" className="ghost" disabled={busy} onClick={close}>{tr.common.cancel}</button>
          <button type="submit" className="primary" disabled={busy || !ready}>{busy ? <span className="spinner" /> : <IconSparkles size={14} />}{adding ? tr.taskQueue.startAdd : tr.taskQueue.start}</button>
        </div>
      </form>
    </div>
  );
}
