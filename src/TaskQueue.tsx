// A fila da IA sobre o quadro: a faixa com o andamento e a janela com cada tarefa.
import { useEffect, useState } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import type { Project } from "./api";
import { IconAlert, IconCheck, IconPause, IconPlay, IconSparkles, IconStop, IconTasks, IconTrash, IconX } from "./Icons";
import { notify } from "./notifications";
import { type Overlap, type Queue, type QueueItem, type QueueLimits, type Quota, counts, LEAST, queueApi, reason, stuck, working } from "./queue";
import { openTalk, talkApi, talkState, useOpenTalk, type WorkTalk } from "./talk";
import { decimal, list, tr } from "./i18n";

const LIMITS = "task-queue:limits";
/** Como estão nos campos. */
export type Limits = { task: string; total: string; minutes: string; quota: number; auto: boolean };
const FIRST: Limits = { task: "2", total: "10", minutes: "60", quota: 90, auto: false };
const QUOTAS = [50, 60, 70, 80, 90, 95, 100];
export function keptLimits(): Limits {
  try {
    const kept = { ...FIRST, ...JSON.parse(localStorage.getItem(LIMITS) ?? "{}") };
    if (readLimits(kept)) return kept;
  } catch {
    // Valores estragados: valem os iniciais.
  }
  return FIRST;
}
export const keepLimits = (l: Limits) => localStorage.setItem(LIMITS, JSON.stringify(l));
/** Aceita vírgula ou ponto. `null`: não serve. */
export function readLimits(l: Limits): QueueLimits | null {
  const [task, total, minutes] = [l.task, l.total, l.minutes].map((v) => Number(v.trim().replace(",", ".") || NaN));
  const ok = task >= LEAST && task <= 100 && total >= task && total <= 1000 && Number.isInteger(minutes) && minutes >= 5 && minutes <= 600 && QUOTAS.includes(l.quota);
  return ok ? { max_task: task, max_total: total, max_minutes: minutes, max_quota: l.quota, auto: !!l.auto } : null;
}

export function LimitFields({ limits, set, busy }: { limits: Limits; set: (l: Limits) => void; busy: boolean }) {
  const [quota, setQuota] = useState<Quota | null>(null);
  useEffect(() => {
    let on = true;
    // Sem a leitura, os limites funcionam do mesmo jeito.
    queueApi.quota().then((q) => on && setQuota(q), () => {});
    return () => void (on = false);
  }, []);
  const used = (quota?.windows ?? []).filter((w) => w.resets_at * 1000 > Date.now()).map((w) => tr.taskQueue.used[w.kind](Math.round(w.percent)));
  return (
    <div className="flow-mode">
      {tr.taskQueue.limits}
      <div className="row q-limits">
        <label>{tr.taskQueue.perTask}<input type="text" inputMode="decimal" value={limits.task} disabled={busy} onChange={(e) => set({ ...limits, task: e.target.value })} /></label>
        <label>{tr.taskQueue.perQueue}<input type="text" inputMode="decimal" value={limits.total} disabled={busy} onChange={(e) => set({ ...limits, total: e.target.value })} /></label>
        <label>{tr.taskQueue.minutes}<input type="text" inputMode="numeric" value={limits.minutes} disabled={busy} onChange={(e) => set({ ...limits, minutes: e.target.value })} /></label>
      </div>
      <span className="muted small">{tr.taskQueue.limitsHint}</span>
      <div className="row q-limits">
        <label>{tr.taskQueue.quota}
          <select value={limits.quota} disabled={busy} onChange={(e) => set({ ...limits, quota: Number(e.target.value) })}>
            {QUOTAS.map((n) => <option key={n} value={n}>{n === 100 ? tr.taskQueue.quotaEnd : tr.taskQueue.quotaAt(n)}</option>)}
          </select>
        </label>
        {used.length > 0 && <span className="muted small q-used">{tr.taskQueue.usedNow(list(used))}</span>}
      </div>
      <label className="check"><input type="checkbox" checked={limits.auto} disabled={busy} onChange={(e) => set({ ...limits, auto: e.target.checked })} /><span>{tr.taskQueue.auto} <span className="muted small">{tr.taskQueue.autoHint}</span></span></label>
      {!readLimits(limits) && <span className="error small" role="alert">{tr.taskQueue.limitsBad}</span>}
    </div>
  );
}

function useActs() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const act = async (job: () => Promise<unknown>) => {
    setBusy(true);
    setError("");
    try {
      await job();
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { busy, error, act };
}

/** Pausar, parar, continuar e encerrar: só o que serve agora. */
function Controls({ queue, busy, act }: { queue: Queue; busy: boolean; act: (job: () => Promise<unknown>) => Promise<boolean> }) {
  const active = queue.items.some(working);
  return (
    <>
      {queue.status === "running" && <button type="button" disabled={busy} title={tr.taskQueue.pauseHint} onClick={() => void act(queueApi.pause)}><IconPause size={13} />{tr.taskQueue.pause}</button>}
      {active && <button type="button" disabled={busy} title={tr.taskQueue.stopHint} onClick={() => void act(queueApi.stop)}><IconStop size={13} />{tr.taskQueue.stop}</button>}
      {queue.status === "paused" && <button type="button" className="primary" disabled={busy} onClick={() => void act(queueApi.resume)}><IconPlay size={13} />{tr.taskQueue.resume}</button>}
      {queue.status !== "running" && !active && <button type="button" className="ghost" disabled={busy} title={tr.taskQueue.closeText} onClick={() => void act(queueApi.close)}>{tr.taskQueue.close}</button>}
    </>
  );
}

function headline(q: Queue) {
  const at = q.items.find(working);
  if (q.status === "done") return tr.taskQueue.ended;
  if (q.status === "closed") return tr.taskQueue.last;
  if (at) return q.status === "paused" ? tr.taskQueue.pausing(at.title) : tr.taskQueue.working(q.items.filter((i) => i.state !== "waiting").length, q.items.length, at.title);
  return q.status === "paused" ? tr.taskQueue.pausedNow : tr.taskQueue.between;
}
const spending = (q: Queue) => tr.taskQueue.cost(decimal(q.cost, 2), decimal(q.max_total, 2));

export function QueueBar({ queue, projects }: { queue: Queue; projects: Project[] }) {
  const [open, setOpen] = useState(false);
  const { busy, error, act } = useActs();
  const why = reason(queue);
  const warn = queue.status === "paused" && queue.why !== "person";
  return (
    <>
      <section className={"q-bar" + (warn ? " is-warn" : "")} aria-label={tr.taskQueue.title}>
        {queue.status === "running" ? <span className="spinner" /> : queue.status === "done" ? <IconCheck size={16} /> : warn ? <IconAlert size={16} /> : <IconPause size={16} />}
        <div className="grow" role="status">
          <strong>{headline(queue)}</strong>
          <div className="small muted">{[why, counts(queue), spending(queue)].filter(Boolean).join(" · ")}</div>
          {error && <div role="alert" className="error small">{error}</div>}
        </div>
        <button type="button" className={queue.status === "done" ? "primary" : ""} onClick={() => setOpen(true)}>{queue.status === "done" ? tr.taskQueue.seeEnd : tr.taskQueue.see}</button>
        <Controls queue={queue} busy={busy} act={act} />
      </section>
      {open && <QueueWindow queue={queue} projects={projects} close={() => setOpen(false)} />}
    </>
  );
}

function stateOf(i: QueueItem): { label: string; tone: string; text: string } {
  if (i.state === "waiting") return { label: tr.taskQueue.waiting, tone: "", text: "" };
  if (i.state === "out") return { label: "", tone: "is-waiting", text: [i.note && tr.taskQueue.out[i.note], i.error].filter(Boolean).join(" ") };
  const talk = { status: i.status, why: i.why } as WorkTalk;
  const text =
    i.state === "left" ? tr.taskQueue.left
    : i.status === "done" && !i.why ? i.summary
    : i.status === "waiting" ? i.summary || tr.job.why.talk_unclear
    : i.status === "failed" ? tr.job.why[i.why === "" || i.why === "moved" ? "talk_failed" : (`talk_${i.why}` as keyof typeof tr.job.why)]
    : i.why === "confirm" ? tr.job.why.talk_confirm
    : "";
  return { label: talkState(talk), tone: `is-${i.status}`, text };
}

const fields = (q: Queue): Limits => ({ task: decimal(q.max_task, 2), total: decimal(q.max_total, 2), minutes: String(q.max_minutes), quota: q.max_quota, auto: q.auto });

function spell(seconds: number) {
  const minutes = Math.round(seconds / 60);
  return seconds < 60 ? `${seconds} s` : minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, "0")}`;
}

/** Na ordem em que a pessoa precisa olhar. */
const GROUPS = ["working", "you", "ready", "failed", "waiting", "out"] as const;
type Group = (typeof GROUPS)[number];
function groupOf(i: QueueItem): Group {
  if (i.state === "waiting" || i.state === "out") return i.state;
  if (working(i)) return "working";
  return i.status === "done" && !i.why ? "ready" : ["waiting", "terminal", "done"].includes(i.status) ? "you" : "failed";
}

type Acts = ReturnType<typeof useActs>;

/** Responder sem sair do resumo. */
function Reply({ item: i, busy, act }: { item: QueueItem } & Pick<Acts, "busy" | "act">) {
  const [text, setText] = useState("");
  const send = () => void act(() => talkApi.send(i.session_id!, text)).then((ok) => ok && setText(""));
  return (
    <div className="q-reply">
      <textarea
        rows={2}
        aria-label={`${tr.workTalk.placeholder}: ${i.title}`}
        placeholder={tr.workTalk.placeholder}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Enter" || !(e.ctrlKey || e.metaKey) || busy || !text.trim()) return;
          e.preventDefault();
          send();
        }}
      />
      <button type="button" disabled={busy || !text.trim()} onClick={send}>{tr.harness.send}</button>
    </div>
  );
}

/** Os testes, o PR e o que a pessoa já decidiu, quando o trabalho ainda existe. */
function facts(w: AiSessionView | undefined) {
  if (!w) return "";
  const { check, tests, pull, task_done } = w.work;
  return [
    check && `${tr.workTalk.tests}: ${tr.job.mark[tests].toLowerCase()}`,
    pull && `PR #${pull.number}: ${tr.job.pullState[pull.state as keyof typeof tr.job.pullState]?.toLowerCase() ?? pull.state}`,
    task_done && tr.taskQueue.approved,
  ].filter(Boolean).join(" · ");
}

export function QueueWindow({ queue, projects, close }: { queue: Queue; projects: Project[]; close: () => void }) {
  const { busy, error, act } = useActs();
  const talking = useOpenTalk();
  const [limits, setLimits] = useState<Limits>(() => fields(queue));
  // O app também muda os limites: continuar perto do fim da cota libera a sobra.
  useEffect(() => setLimits(fields(queue)), [queue.max_task, queue.max_total, queue.max_quota, queue.max_minutes, queue.auto]);
  const [works, setWorks] = useState<Map<string, AiSessionView>>(new Map());
  const [shared, setShared] = useState<Overlap[]>([]);
  /** Resumos que a pessoa desmarcou. */
  const [skip, setSkip] = useState<number[]>([]);
  const read = readLimits(limits);
  const changed = !!read && (Object.keys(read) as (keyof QueueLimits)[]).some((k) => read[k] !== queue[k]);
  const waiting = queue.items.filter((i) => i.state === "waiting");
  const over = queue.status === "done" || queue.status === "closed";
  const seconds = queue.items.reduce((sum, i) => sum + i.seconds, 0);

  // Ao voltar de uma conversa a pessoa pode ter aprovado, aberto o PR ou limpado o trabalho.
  useEffect(() => {
    if (talking) return;
    let on = true;
    const ids = queue.items.filter((i) => i.talk && !working(i)).map((i) => i.session_id!);
    void Promise.all(ids.map((id) => talkApi.work(id).catch(() => null))).then((all) => on && setWorks(new Map(all.filter((w): w is AiSessionView => !!w).map((w) => [w.id, w]))));
    queueApi.overlaps().then((all) => on && setShared(all), () => {});
    return () => void (on = false);
  }, [queue, talking]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Com uma conversa por cima, a tecla é dela.
      if (e.key !== "Escape" || e.defaultPrevented || talking) return;
      e.preventDefault();
      close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [close, talking]);

  const canKeep = (i: QueueItem) => groupOf(i) === "ready" && i.kept === false && !!i.summary.trim();
  const toKeep = queue.items.filter((i) => canKeep(i) && !skip.includes(i.id)).map((i) => i.id);
  const title = (id: number) => queue.items.find((i) => i.id === id)?.title ?? "";

  return (
    <div className="overlay" onClick={close}>
      <div className="modal wide q-window" role="dialog" aria-modal="true" aria-label={tr.taskQueue.title} onClick={(e) => e.stopPropagation()}>
        <div className="row">
          <IconSparkles size={18} />
          <h2 className="grow">{headline(queue)}</h2>
          <button type="button" className="ghost" aria-label={tr.common.close} onClick={close}><IconX size={16} /></button>
        </div>
        <p className="small muted">{[reason(queue), counts(queue), spending(queue), seconds > 0 && tr.taskQueue.time(spell(seconds))].filter(Boolean).join(" · ")}</p>
        {error && <div role="alert" className="error small wrap">{error}</div>}
        {shared.map((o) => (
          <div key={o.items.join()} className="banner warning small" role="status">
            <IconAlert size={15} />
            <div className="grow wrap">
              <strong>{tr.taskQueue.shared(list(o.items.map((id) => `“${title(id)}”`)))}</strong>
              <div>{tr.taskQueue.sharedText}</div>
              <div className="mono">{o.files.slice(0, 5).join(", ")}{o.files.length > 5 && ` +${o.files.length - 5}`}</div>
            </div>
          </div>
        ))}
        {GROUPS.map((group) => {
          const items = queue.items.filter((i) => groupOf(i) === group);
          return items.length > 0 && (
            <section key={group}>
              <h3 className="q-group">{tr.taskQueue.groups[group]}</h3>
              <ol className="q-list">
                {items.map((i) => {
                  const s = stateOf(i);
                  const at = waiting.indexOf(i);
                  const said = i.talk ? facts(works.get(i.session_id!)) : i.session_id ? tr.taskQueue.cleaned : "";
                  return (
                    <li key={i.id}>
                      <div className="grow">
                        <div className="row">
                          <strong className="wrap">{i.title}</strong>
                          {s.label && group !== "ready" && group !== "waiting" && <span className={"wt-state " + s.tone}>{s.label}</span>}
                        </div>
                        <div className="small muted wrap">{projects.find((p) => p.id === i.project_id)?.name} · <span className="mono">{i.branch}</span>{i.cost > 0 && ` · US$ ${decimal(i.cost, 2)}`}{i.seconds > 0 && ` · ${spell(i.seconds)}`}</div>
                        {said && <div className="small muted wrap">{said}</div>}
                        {s.text && <div className="small wrap q-text">{s.text}</div>}
                        {group === "you" && i.talk && i.status === "waiting" && <Reply item={i} busy={busy} act={act} />}
                        {canKeep(i) && <label className="check small"><input type="checkbox" checked={!skip.includes(i.id)} disabled={busy} onChange={(e) => setSkip((all) => (e.target.checked ? all.filter((id) => id !== i.id) : [...all, i.id]))} />{tr.taskQueue.keepThis}</label>}
                        {group === "ready" && i.kept && <div className="small muted">{tr.taskQueue.keptAlready}</div>}
                      </div>
                      {group === "waiting" && !over && (
                        <>
                          <button type="button" className="ghost" title={tr.taskQueue.up} aria-label={`${tr.taskQueue.up}: ${i.title}`} disabled={busy || at === 0} onClick={() => void act(() => queueApi.move(i.id, true))}>↑</button>
                          <button type="button" className="ghost" title={tr.taskQueue.down} aria-label={`${tr.taskQueue.down}: ${i.title}`} disabled={busy || at === waiting.length - 1} onClick={() => void act(() => queueApi.move(i.id, false))}>↓</button>
                          <button type="button" className="ghost" title={tr.taskQueue.remove} aria-label={`${tr.taskQueue.remove}: ${i.title}`} disabled={busy} onClick={() => void act(() => queueApi.remove(i.id))}><IconTrash size={14} /></button>
                        </>
                      )}
                      {queue.status === "paused" && stuck(i) && <button type="button" className="ghost" disabled={busy} onClick={() => void act(() => queueApi.remove(i.id))}>{tr.taskQueue.giveUp}</button>}
                      {/* A que parou por um problema geral volta com o Continuar da fila. */}
                      {group === "failed" && i.talk && i.why !== "tests" && (over || i.state === "left" || !stuck(i)) && <button type="button" disabled={busy} onClick={() => void act(() => talkApi.retry(i.session_id!))}>{tr.workTalk.retry}</button>}
                      {i.talk && <button type="button" className={group === "ready" ? "primary" : ""} onClick={() => openTalk(i.session_id)}>{group === "ready" ? tr.taskQueue.check : tr.taskQueue.open}</button>}
                    </li>
                  );
                })}
              </ol>
              {group === "ready" && items.some(canKeep) && (
                <button type="button" disabled={busy || !toKeep.length} onClick={() => void act(async () => notify(tr.taskQueue.keptNow(await queueApi.keep(toKeep)), "", "success"))}><IconTasks size={14} />{tr.taskQueue.keep(toKeep.length)}</button>
              )}
            </section>
          );
        })}
        {!over && (
          <>
            <LimitFields limits={limits} set={setLimits} busy={busy} />
            {changed && <div><button type="button" disabled={busy} onClick={() => void act(() => queueApi.limits(read)).then((ok) => ok && keepLimits(limits))}>{tr.taskQueue.saveLimits}</button></div>}
          </>
        )}
        {queue.status !== "closed" && <div className="row q-end"><Controls queue={queue} busy={busy} act={act} /></div>}
      </div>
    </div>
  );
}
