// Preparar tarefas: escolher, acompanhar a leitura e aceitar, uma por uma, o que a IA sugeriu.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import type { Project, Task } from "./api";
import { IconAlert, IconCheck, IconSparkles, IconX } from "./Icons";
import ModelSelect from "./ModelSelect";
import { notifyAway } from "./notifications";
import { MOST } from "./queue";
import { decimal, tr } from "./i18n";

type Part = { title: string; notes: string };
export type PrepItem = {
  task_id: number;
  stale: boolean;
  state: "ready" | "unclear" | "done" | "big" | "duplicate";
  why: string;
  evidence: string[];
  questions: string[];
  notes: string;
  parts: Part[];
  same_as: number | null;
  kept: boolean;
};
type Prep = { running: boolean; done: number; total: number; cost: number; error: string; ids: number[]; items: PrepItem[] };
type Choice = { kind: "describe"; notes: string } | { kind: "done" } | { kind: "split"; parts: Part[] } | { kind: "merge" } | { kind: "dismiss" };

const apply = (id: number, choice: Choice) => invoke<void>("task_prep_apply", { id, choice });

export function usePrep() {
  const [prep, setPrep] = useState<Prep | null>(null);
  const load = useCallback(() => invoke<Prep>("task_prep_view").then(setPrep, () => {}), []);
  useEffect(() => {
    void load();
    const offs = ["task-prep", "tasks-changed"].map((e) => listen(e, () => void load()).catch(() => () => {}));
    return () => offs.forEach((off) => void off.then((f) => f()));
  }, [load]);
  return prep;
}

/** Avisa quando a leitura termina com o app em segundo plano ou em outra tela. */
export function usePrepNotices() {
  const prep = usePrep();
  const [was, setWas] = useState(false);
  useEffect(() => {
    if (!prep) return;
    if (was && !prep.running) notifyAway(tr.taskPrep.finished, prep.error || tr.taskPrep.finishedText, prep.error ? "warn" : "success");
    setWas(prep.running);
  }, [prep]);
}

function Suggestion({ item, task, tasks, projectName }: { item: PrepItem; task: Task; tasks: Task[]; projectName: string }) {
  const [notes, setNotes] = useState(item.notes || task.notes);
  const [answers, setAnswers] = useState<string[]>(item.questions.map(() => ""));
  const [parts, setParts] = useState(item.parts);
  const [sure, setSure] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const other = tasks.find((t) => t.id === item.same_as);

  async function choose(choice: Choice) {
    setBusy(true);
    setError("");
    try {
      await apply(task.id, choice);
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }
  const describe = () => {
    const said = item.questions.map((q, i) => answers[i].trim() && `- ${q} ${answers[i].trim()}`).filter(Boolean);
    return choose({ kind: "describe", notes: said.length ? `${notes.trim()}\n\n${tr.taskPrep.answers}\n${said.join("\n")}` : notes });
  };
  const editPart = (at: number, edit: Partial<Part>) => setParts(parts.map((p, i) => (i === at ? { ...p, ...edit } : p)));
  const describes = item.state === "ready" || item.state === "unclear";

  return (
    <li className="q-draft">
      <div className="row">
        <span className={"tag prep-" + item.state}>{tr.taskPrep.state[item.state]}</span>
        <span className="wrap grow"><strong>{task.title}</strong> <span className="small muted">{projectName}</span></span>
        {item.kept && <span className="ok small"><IconCheck size={12} /> {tr.taskPrep.kept}</span>}
      </div>
      {item.why && <p className="small wrap prep-why">{item.why}</p>}
      {item.stale ? <p className="small q-warn">{tr.taskPrep.stale}</p> : (
        <>
          {item.evidence.length > 0 && <div className="small wrap"><span className="muted">{tr.taskPrep.evidence}:</span> {item.evidence.map((e, i) => <code key={i} className="prep-place">{e}</code>)}</div>}
          {item.state === "duplicate" && other && <p className="small wrap prep-why">{tr.taskPrep.sameAs(other.title)}. {tr.taskPrep.mergeHint}</p>}
          {item.state === "unclear" && item.questions.map((q, i) => (
            <label key={i} className="small prep-ask">{q}<textarea rows={2} aria-label={tr.taskPrep.answer(q)} value={answers[i]} disabled={busy} onChange={(e) => setAnswers(answers.map((a, n) => (n === i ? e.target.value : a)))} /></label>
          ))}
          {item.state === "big" && (
            <>
              <ol className="prep-parts">
                {parts.map((p, i) => (
                  <li key={i}>
                    <div className="row"><input type="text" className="grow" aria-label={tr.taskPrep.partTitle(i + 1)} value={p.title} maxLength={200} disabled={busy} onChange={(e) => editPart(i, { title: e.target.value })} />
                      {parts.length > 2 && <button type="button" className="ghost icon-btn" disabled={busy} title={tr.taskPrep.removePart(i + 1)} aria-label={tr.taskPrep.removePart(i + 1)} onClick={() => setParts(parts.filter((_, n) => n !== i))}><IconX size={13} /></button>}</div>
                    <textarea rows={3} aria-label={tr.taskPrep.partNotes(i + 1)} value={p.notes} disabled={busy} onChange={(e) => editPart(i, { notes: e.target.value })} />
                  </li>
                ))}
              </ol>
              <span className="small muted">{tr.taskPrep.splitHint}</span>
            </>
          )}
          {describes && !item.kept && (
            <details open={item.state === "unclear" ? undefined : true}>
              <summary>{tr.taskPrep.description}</summary>
              <div className="q-fields">
                <textarea rows={6} aria-label={tr.taskPrep.description} value={notes} disabled={busy} onChange={(e) => setNotes(e.target.value)} />
                <div className="small muted">{tr.taskPrep.current}: <span className="prep-now">{task.notes.trim() || tr.taskPrep.noText}</span></div>
              </div>
            </details>
          )}
          {error && <div className="error small wrap" role="alert">{error}</div>}
          {!item.kept && (
            <div className="row">
              {describes && <button type="button" className="primary" disabled={busy || !notes.trim() || (item.state === "unclear" && answers.every((a) => !a.trim()))} onClick={() => void describe()}>{item.state === "unclear" ? tr.taskPrep.useAnswers : tr.taskPrep.useDescription}</button>}
              {item.state === "done" && <button type="button" className="primary" disabled={busy} onClick={() => void choose({ kind: "done" })}>{tr.taskPrep.conclude}</button>}
              {item.state === "big" && <button type="button" className="primary" disabled={busy || parts.some((p) => !p.title.trim())} onClick={() => void choose({ kind: "split", parts })}>{tr.taskPrep.split}</button>}
              {item.state === "duplicate" && <button type="button" className={sure ? "stop" : "primary"} disabled={busy || !other} onBlur={() => setSure(false)} onClick={() => (sure ? void choose({ kind: "merge" }) : setSure(true))}>{sure ? tr.taskPrep.mergeAsk : tr.taskPrep.merge}</button>}
              <button type="button" className="ghost" disabled={busy} onClick={() => void choose({ kind: "dismiss" })}>{tr.taskPrep.dismiss}</button>
            </div>
          )}
        </>
      )}
    </li>
  );
}

/** `queueable`: a tarefa pode ir para a fila agora. */
export default function PrepWindow({ prep, tasks, projects, scope, queueable, toQueue, close }: { prep: Prep; tasks: Task[]; projects: Project[]; scope: number; queueable: (t: Task) => boolean; toQueue: (ids: number[]) => void; close: () => void }) {
  const open = tasks.filter((t) => t.status < 2 && (!scope || t.project_id === scope) && !!projects.find((p) => p.id === t.project_id)?.branch);
  const [choosing, setChoosing] = useState(!prep.running && !prep.items.length && !prep.error);
  const [picked, setPicked] = useState<number[]>(() => open.filter((t) => t.status === 0).slice(0, MOST).map((t) => t.id));
  const [model, setModel] = useState("");
  const [budget, setBudget] = useState("1");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const nameOf = (id: number) => projects.find((p) => p.id === id)?.name ?? "";
  const limit = Number(budget.replace(",", "."));
  const good = limit >= 0.25 && limit <= 50;
  const chosen = picked.filter((id) => open.some((t) => t.id === id));
  const ready = prep.items.filter((i) => i.state === "ready" && !i.stale).map((i) => tasks.find((t) => t.id === i.task_id)).filter((t): t is Task => !!t && queueable(t)).slice(0, MOST);

  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === "Escape" && !busy && close();
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [busy, close]);

  async function start(e: React.FormEvent) {
    e.preventDefault();
    if (!chosen.length || !good) return;
    setBusy(true);
    setError("");
    try {
      await invoke("task_prep_start", { ids: chosen, model, budget: limit });
      setChoosing(false);
    } catch (err) {
      setError(String(err));
    }
    setBusy(false);
  }

  return (
    <div className="overlay" onClick={() => !busy && close()}>
      <form className="modal wide flow-modal" role="dialog" aria-modal="true" aria-label={tr.taskPrep.title} onClick={(e) => e.stopPropagation()} onSubmit={start}>
        <div className="row">
          <IconSparkles size={18} />
          <h2 className="grow">{tr.taskPrep.title}</h2>
          <button type="button" className="ghost" disabled={busy} aria-label={tr.common.close} onClick={close}><IconX size={16} /></button>
        </div>
        {error && <div className="banner danger small" role="alert"><IconAlert size={15} /><span className="wrap">{error}</span></div>}
        {choosing ? (
          <>
            <p className="small muted">{tr.taskPrep.about} {tr.taskPrep.limits}{prep.items.length > 0 && ` ${tr.taskPrep.replaces}`}</p>
            {open.length ? (
              <ol className="q-list prep-pick">
                {open.map((t) => (
                  <li key={t.id}><label className="check"><input type="checkbox" checked={picked.includes(t.id)} disabled={busy || (!picked.includes(t.id) && chosen.length >= MOST)} onChange={(e) => setPicked(e.target.checked ? [...picked, t.id] : picked.filter((id) => id !== t.id))} /><span className="wrap">{t.title} <span className="small muted">{nameOf(t.project_id)}</span></span></label></li>
                ))}
              </ol>
            ) : <p>{tr.taskPrep.none}</p>}
            <div className="row q-names">
              <label className="grow">{tr.aiSessions.model}<ModelSelect agent="claude" value={model} change={setModel} disabled={busy} /></label>
              <label className="grow">{tr.taskPrep.budget}<input type="text" inputMode="decimal" value={budget} disabled={busy} onChange={(e) => setBudget(e.target.value)} /></label>
            </div>
            <span className={"small " + (good ? "muted" : "error")}>{good ? tr.taskPrep.budgetHint : tr.taskPrep.budgetBad}</span>
            <div className="row q-end">
              <span className="small muted grow">{tr.taskPrep.choose(chosen.length, MOST)}</span>
              <button type="button" className="ghost" disabled={busy} onClick={() => (prep.items.length ? setChoosing(false) : close())}>{tr.common.cancel}</button>
              <button type="submit" className="primary" disabled={busy || !chosen.length || !good}>{busy ? <span className="spinner" /> : <IconSparkles size={14} />}{tr.taskPrep.start}</button>
            </div>
          </>
        ) : (
          <>
            {prep.running && (
              <div className="row" role="status">
                <span className="spinner" />
                <div className="grow"><strong>{tr.taskPrep.running(prep.done, prep.total)}</strong><div className="small muted">{tr.taskPrep.runningText}</div></div>
                <button type="button" onClick={() => void invoke("task_prep_cancel")}>{tr.common.cancel}</button>
              </div>
            )}
            {prep.error && <div className="banner danger small" role="alert"><IconAlert size={15} /><span className="wrap prep-now">{prep.error}</span></div>}
            {!prep.running && !prep.error && !prep.items.length && <p className="muted">{tr.taskPrep.empty}</p>}
            {prep.items.length > 0 && (
              <ol className="q-list">
                {prep.items.map((i) => {
                  const task = tasks.find((t) => t.id === i.task_id);
                  return task && <Suggestion key={`${i.task_id}-${i.state}-${i.kept}`} item={i} task={task} tasks={tasks} projectName={nameOf(task.project_id)} />;
                })}
              </ol>
            )}
            {!prep.running && (
              <div className="row q-end">
                <span className="small muted grow">{prep.cost > 0 && tr.taskPrep.spent(decimal(prep.cost, 2))}{ready.length > 0 && ` ${prep.cost > 0 ? "· " : ""}${tr.taskPrep.toQueueHint}`}</span>
                <button type="button" onClick={() => setChoosing(true)}>{tr.taskPrep.again}</button>
                {ready.length > 0 && <button type="button" className="primary" onClick={() => toQueue(ready.map((t) => t.id))}><IconSparkles size={14} />{tr.taskPrep.toQueue(ready.length)}</button>}
              </div>
            )}
          </>
        )}
      </form>
    </div>
  );
}
