// Rotinas agendadas: a lista, uma rotina com o histórico e um resultado. Rodar e respeitar os limites
// é com o Rust.
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import type { InitialLaunch } from "./AiSessionsTab";
import type { Project } from "./api";
import Empty from "./Empty";
import { IconAlert, IconArrowLeft, IconCalendar, IconCheck, IconEdit, IconPlay, IconPlus, IconSettings, IconSparkles, IconStop, IconTasks, IconTrash } from "./Icons";
import Markdown from "./Markdown";
import { notify } from "./notifications";
import RoutineForm from "./RoutineForm";
import { daysText, duration, nextText, onRoutinesChange, routinesApi, statusText, toTime, usage, type RoutineItem, type RoutineLimits, type RoutinePage, type RoutineResult, type RoutineRun } from "./routines";
import { ago } from "./servers";
import { locale, tr } from "./i18n";

type Props = {
  projects: Project[];
  addProject: () => void;
  startWork: (launch: InitialLaunch) => void;
  tasksChanged: () => Promise<unknown> | void;
  /** O resultado a abrir direto. */
  run?: number;
};
type View = { at: "list" } | { at: "form"; edit?: number } | { at: "routine"; id: number } | { at: "result"; run: number; from?: number };

const full = (secs: number) => new Date(secs * 1000).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" });
const working = (r: RoutineRun) => r.status === "waiting" || r.status === "running";

function Status({ run }: { run: RoutineRun }) {
  const tone = run.status === "failed" ? "err-new" : run.attention && !run.dismissed && !run.task_id ? "warn" : run.status === "blocked" || run.status === "interrupted" ? "warn" : "";
  return (
    <span className={`tag ${tone}`}>
      {run.status === "running" && <span className="spinner" />}
      {statusText(run)}
    </span>
  );
}

const summaryOf = (r: RoutineRun) => r.summary || (r.status === "interrupted" ? tr.routines.interruptedText : r.status === "canceled" ? tr.routines.canceledText : "");

function Problem({ text }: { text: string }) {
  return text ? <div role="alert" className="banner danger"><IconAlert size={16} /><span className="grow">{text}</span></div> : null;
}

export default function RoutinesScreen(props: Props) {
  const [view, setView] = useState<View>(props.run ? { at: "result", run: props.run } : { at: "list" });
  const [page, setPage] = useState<RoutinePage | null>(null);
  const [error, setError] = useState("");
  /** De onde se saiu: o foco volta para lá. */
  const from = useRef("");

  const load = useCallback(
    () =>
      routinesApi.list().then(
        (p) => {
          setPage(p);
          setError("");
        },
        (e) => setError(String(e)),
      ),
    [],
  );
  useEffect(() => {
    void load();
    // "Hoje", "amanhã" e o teto do dia mudam sozinhos.
    const timer = window.setInterval(() => void load(), 30_000);
    const off = onRoutinesChange(() => void load());
    return () => {
      window.clearInterval(timer);
      off();
    };
  }, [load]);
  useEffect(() => {
    if (from.current && view.at === "list") document.getElementById(from.current)?.focus();
  }, [view]);

  const go = (next: View, focus = "") => {
    from.current = focus;
    setView(next);
  };
  /** Devolve se deu certo. */
  async function act(work: Promise<unknown>) {
    setError("");
    let ok = true;
    await work.catch((e) => {
      ok = false;
      setError(String(e));
    });
    if (ok) await load();
    return ok;
  }

  if (view.at === "result") {
    const { run, from: back } = view;
    return <Result {...props} run={run} close={() => (back ? go({ at: "routine", id: back }, `run-${run}`) : go({ at: "list" }))} />;
  }
  if (!page) return error ? <Problem text={error} /> : <div className="row muted small"><span className="spinner" /><span>{tr.app.loadingScreen}</span></div>;
  if (view.at === "form") {
    const edit = page.items.find((r) => r.id === view.edit);
    return (
      <RoutineForm
        key={view.edit ?? "new"}
        projects={props.projects}
        addProject={props.addProject}
        edit={edit}
        fallback={page.fallback}
        close={(saved) => {
          if (saved) void load();
          go(edit ? { at: "routine", id: edit.id } : { at: "list" });
        }}
      />
    );
  }
  const current = view.at === "routine" ? page.items.find((r) => r.id === view.id) : undefined;
  if (current)
    return (
      <Routine
        r={current}
        page={page}
        error={error}
        act={act}
        focus={from.current}
        back={() => go({ at: "list" }, `rt-${current.id}`)}
        edit={() => go({ at: "form", edit: current.id })}
        open={(run) => go({ at: "result", run, from: current.id })}
      />
    );

  return (
    <div className="stack err">
      {page.items.length > 0 && (
        <div className="row err-bar">
          <Limits page={page} act={act} />
          <span className="grow" />
          <button type="button" className="primary" onClick={() => go({ at: "form" })}><IconPlus size={14} />{tr.routines.create}</button>
        </div>
      )}
      <Problem text={error} />
      {page.items.length === 0 ? (
        <Empty icon={<IconCalendar size={30} />} title={tr.routines.emptyTitle} text={<>{tr.routines.emptyText}<br /><br />{tr.routines.howItRuns}</>}>
          <button type="button" className="primary" onClick={() => go({ at: "form" })}><IconPlus size={14} />{tr.routines.create}</button>
        </Empty>
      ) : (
        <>
          <ul className="team-list">
            {page.items.map((r) => (
              <li key={r.id} className="rt-row">
                <button type="button" id={`rt-${r.id}`} className="team-row rt-open" aria-label={tr.routines.openRoutine(r.name)} onClick={() => go({ at: "routine", id: r.id })}>
                  <span className="row err-title"><b>{r.name}</b>{r.active ? <span className="tag"><span className="spinner" />{tr.routines.status(r.last.some((x) => x.status === "running") ? "running" : "waiting")}</span> : null}</span>
                  <Last r={r} />
                  <span className="muted small rt-meta">
                    <span title={projectNames(r, props.projects)}>{r.projects.length === 0 ? tr.routines.noProjectLeft : r.projects.length === 1 ? projectNames(r, props.projects) : tr.routines.projectCount(r.projects.length)}</span>
                    <span>{daysText(r.days)}, {toTime(r.at)}</span>
                    <span className={r.paused ? "warn-text" : ""}>{r.paused ? tr.routines.paused : r.enabled ? tr.routines.next(nextText(r, page.weekday)) : tr.routines.off}</span>
                  </span>
                </button>
                <span className="rt-actions">
                  <RunButton r={r} act={act} small />
                  <Switch r={r} act={act} />
                </span>
              </li>
            ))}
          </ul>
          <p className="muted small rt-note">{tr.routines.howItRuns}</p>
        </>
      )}
    </div>
  );
}

const projectNames = (r: RoutineItem, projects: Project[]) => r.projects.map((id) => projects.find((p) => p.id === id)?.name ?? "?").join(", ");

type Act = (work: Promise<unknown>) => Promise<boolean>;

/** O último resultado: o pior aparece primeiro, para uma falha não ficar escondida atrás de um acerto. */
function Last({ r }: { r: RoutineItem }) {
  if (!r.last.length) return <span className="muted small">{tr.routines.never}</span>;
  const rank = (x: RoutineRun) => (x.status === "failed" ? 0 : x.attention ? 1 : x.status === "blocked" || x.status === "interrupted" ? 2 : 3);
  const done = r.last.filter((x) => !working(x)).sort((a, b) => rank(a) - rank(b));
  if (!done.length) return null;
  return (
    <span className="rt-last">
      {done.slice(0, 3).map((x) => (
        <span key={x.id} className="row small">
          <Status run={x} />
          <span className="rt-sum">{done.length > 1 && <b>{x.project}: </b>}{summaryOf(x)}</span>
          {x.ended_at && <span className="muted rt-ago" title={full(x.ended_at)}>{ago(x.ended_at)}</span>}
        </span>
      ))}
      {done.length > 3 && <span className="muted small">+{done.length - 3}</span>}
    </span>
  );
}

function Switch({ r, act }: { r: RoutineItem; act: Act }) {
  const [busy, setBusy] = useState(false);
  const label = r.enabled ? tr.routines.turnOff(r.name) : tr.routines.turnOn(r.name);
  return (
    <button
      type="button"
      role="switch"
      className="sk-switch"
      aria-checked={r.enabled}
      aria-label={r.name}
      title={label}
      disabled={busy}
      onClick={async () => {
        setBusy(true);
        await act(routinesApi.toggle(r.id, !r.enabled));
        setBusy(false);
      }}
    >
      <span />
    </button>
  );
}

function RunButton({ r, act, small }: { r: RoutineItem; act: Act; small?: boolean }) {
  const [busy, setBusy] = useState(false);
  const text = r.active ? tr.routines.stop : tr.routines.runNow;
  return (
    <button
      type="button"
      className={small ? "icon-btn" : ""}
      title={text}
      aria-label={small ? `${text}: ${r.name}` : undefined}
      disabled={busy || (!r.active && r.projects.length === 0)}
      onClick={async () => {
        setBusy(true);
        await act(r.active ? routinesApi.cancel(r.id) : routinesApi.run(r.id));
        setBusy(false);
      }}
    >
      {r.active ? <IconStop size={14} /> : <IconPlay size={14} />}
      {!small && text}
    </button>
  );
}

function Limits({ page, act }: { page: RoutinePage; act: Act }) {
  const [draft, setDraft] = useState<RoutineLimits | null>(null);
  const [busy, setBusy] = useState(false);
  const { ai_per_day: max } = page.limits;
  if (!draft)
    return (
      <div className="row rt-limits">
        <span className={page.used_today >= max ? "warn-text" : ""}>{tr.routines.aiToday(page.used_today, max)}</span>
        <span className="muted">{tr.routines.aiLeft(Math.max(0, max - page.used_today))}</span>
        <button type="button" className="ghost" onClick={() => setDraft(page.limits)}><IconSettings size={14} />{tr.routines.limits}</button>
      </div>
    );
  async function save(e: FormEvent) {
    e.preventDefault();
    if (!draft) return;
    setBusy(true);
    if (await act(routinesApi.limits(draft))) setDraft(null);
    setBusy(false);
  }
  const field = (key: keyof RoutineLimits, min: number, top: number) => (
    <input type="number" required min={min} max={top} autoFocus={key === "ai_per_day"} value={Number.isNaN(draft[key]) ? "" : draft[key]} onChange={(e) => setDraft({ ...draft, [key]: e.target.valueAsNumber })} />
  );
  return (
    <form className="card rt-limits-form" onSubmit={save} onKeyDown={(e) => e.key === "Escape" && setDraft(null)}>
      <p className="muted small">{tr.routines.limitsHint}</p>
      <label>{tr.routines.perDay}{field("ai_per_day", 0, 50)}<span className="muted small">{tr.routines.perDayHint}</span></label>
      <label>{tr.routines.minutes}{field("minutes", 1, 20)}</label>
      <div className="row">
        <button type="submit" className="primary" disabled={busy}>{tr.routines.save}</button>
        <button type="button" onClick={() => setDraft(null)}>{tr.routines.cancel}</button>
      </div>
    </form>
  );
}

function Routine({ r, page, error, act, focus, back, edit, open }: { r: RoutineItem; page: RoutinePage; error: string; act: Act; focus: string; back: () => void; edit: () => void; open: (run: number) => void }) {
  const [runs, setRuns] = useState<RoutineRun[] | null>(null);
  const [failed, setFailed] = useState("");
  const top = useRef<HTMLButtonElement>(null);
  const load = useCallback(() => void routinesApi.history(r.id).then(setRuns, (e) => setFailed(String(e))), [r.id]);
  useEffect(() => {
    load();
    return onRoutinesChange(load);
  }, [load]);
  // Quem voltou de um resultado cai na linha dele, assim que o histórico chega.
  const placed = useRef(false);
  const ready = runs !== null;
  useEffect(() => {
    if (placed.current || (focus && !ready)) return;
    placed.current = true;
    ((focus && document.getElementById(focus)) || top.current)?.focus();
  }, [focus, ready]);

  return (
    <div className="stack err">
      <div className="row"><button type="button" className="ghost" ref={top} onClick={back}><IconArrowLeft size={14} />{tr.routines.back}</button></div>
      <Problem text={error || failed} />
      <header className="err-head">
        <div className="row err-title"><h2>{r.name}</h2><Switch r={r} act={act} /></div>
        <p className="muted err-intro">{r.kind === "free" ? r.prompt : tr.routines.kindText(r.kind)}</p>
        <div className="muted small rt-meta">
          <span>{daysText(r.days)}, {toTime(r.at)}</span>
          {!r.paused && <span>{r.enabled ? tr.routines.next(nextText(r, page.weekday)) : tr.routines.off}</span>}
        </div>
      </header>
      {r.paused && <div className="banner warning"><IconAlert size={16} /><span className="grow">{tr.routines.pausedText}</span></div>}
      <div className="row err-actions">
        <RunButton r={r} act={act} />
        <button type="button" onClick={edit}><IconEdit size={14} />{tr.routines.edit}</button>
        <button type="button" className="ghost danger" onClick={() => window.confirm(tr.routines.removeConfirm(r.name)) && void act(routinesApi.remove(r.id)).then((ok) => ok && back())}><IconTrash size={14} />{tr.routines.remove}</button>
      </div>
      <section className="stack">
        <h3>{tr.routines.history}</h3>
        {!runs ? (
          !failed && <div className="row muted small"><span className="spinner" /><span>{tr.app.loadingScreen}</span></div>
        ) : runs.length === 0 ? (
          <p className="muted">{tr.routines.noHistory}</p>
        ) : (
          <ul className="team-list">
            {runs.map((x) => (
              <li key={x.id}>
                <button type="button" id={`run-${x.id}`} className="team-row rt-run" onClick={() => open(x.id)}>
                  <span className="row err-title"><b>{x.project}</b><Status run={x} />{x.dismissed ? <span className="muted small">{tr.routines.dismissed}</span> : x.task_id ? <span className="muted small">{tr.routines.hasTask}</span> : null}</span>
                  {summaryOf(x) && <span className="err-message small">{summaryOf(x)}</span>}
                  <Facts run={x} />
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

function Facts({ run }: { run: RoutineRun }) {
  const took = duration(run);
  const spent = usage(run);
  return (
    <span className="muted small rt-meta">
      <span>{full(run.started_at ?? run.queued_at)}</span>
      {took && <span>{tr.routines.took(took)}</span>}
      {spent && <span>{spent}</span>}
      {run.manual && <span>{tr.routines.manual}</span>}
    </span>
  );
}

function Result({ run, close, startWork, tasksChanged }: Props & { run: number; close: () => void }) {
  const [r, setR] = useState<RoutineResult | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const back = useRef<HTMLButtonElement>(null);
  const load = useCallback(() => routinesApi.result(run).then(setR, (e) => setError(String(e))), [run]);
  useEffect(() => {
    void load();
    back.current?.focus();
    return onRoutinesChange(() => void load());
  }, [load]);

  async function act(work: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }
  const top = <div className="row"><button type="button" className="ghost" ref={back} onClick={close}><IconArrowLeft size={14} />{tr.routines.back}</button></div>;
  if (!r) return <div className="stack err">{top}{error ? <Problem text={error} /> : <div className="row muted small"><span className="spinner" /><span>{tr.app.loadingScreen}</span></div>}</div>;

  const fix = () =>
    act(async () => {
      const prompt = await routinesApi.fixPrompt(r.id);
      startWork({ projectId: r.project_id, prompt, branch: `fix/${tr.routines.kindName(r.kind).normalize("NFD").toLowerCase().replace(/[\u0300-\u036f]/g, "").replace(/[^a-z0-9]+/g, "-")}-${r.id}`, routine: true });
    });
  const usable = r.status !== "failed" && !working(r) && !!(r.answer || r.facts) && r.kind !== "week";
  const canTask = !working(r) && !!(r.answer || r.facts);
  return (
    <div className="stack err">
      {top}
      <Problem text={error} />
      <header className="err-head">
        <div className="row err-title"><h2>{r.routine}</h2><Status run={r} /></div>
        <p className="err-full">{r.project}{summaryOf(r) && `: ${summaryOf(r)}`}</p>
        <Facts run={r} />
      </header>
      {canTask && (
        <div className="row err-actions">
          {usable && <button type="button" className={r.attention ? "primary" : ""} disabled={busy} onClick={() => void fix()}><IconSparkles size={14} />{tr.routines.fix}</button>}
          {r.task_id ? (
            <span className="row muted small"><IconCheck size={14} />{tr.routines.hasTask}</span>
          ) : (
            <button type="button" disabled={busy} onClick={() => void act(async () => {
              await routinesApi.task(r.id);
              await Promise.all([load(), tasksChanged()]);
              notify(tr.routines.taskCreated, r.routine, "success");
            })}><IconTasks size={14} />{tr.routines.createTask}</button>
          )}
          {r.attention && !r.dismissed && !r.task_id && <button type="button" className="ghost" disabled={busy} onClick={() => void act(() => routinesApi.dismiss(r.id).then(load))}>{tr.routines.dismiss}</button>}
          {r.dismissed && <span className="muted small">{tr.routines.dismissed}</span>}
        </div>
      )}
      {r.answer && (
        <section className="rt-text">
          <h3>{tr.routines.analysis}</h3>
          <p className="muted small">{tr.routines.aiWarning}</p>
          <Markdown text={r.answer} />
        </section>
      )}
      {r.facts && (
        <section className="rt-text">
          <h3>{tr.routines.data}</h3>
          <Markdown text={r.facts} />
        </section>
      )}
    </div>
  );
}
