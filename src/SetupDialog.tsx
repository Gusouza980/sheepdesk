// Preparar ambiente: conferir a receita, aprovar e acompanhar cada passo. Fechar a janela não para o preparo.
import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useRef, useState } from "react";
import type { Project } from "./api";
import { Command } from "./Doctor";
import type { ExplainRequest } from "./Explain";
import { IconAlert, IconCheck, IconEdit, IconExternalLink, IconPlay, IconSparkles, IconStop, IconTerminal, IconX } from "./Icons";
import { when } from "./org";
import SetupEditor from "./SetupEditor";
import { type Action, type Mark, type Need, readLog, setupApi, setupLog, setupView, type Step, type StepView, useSetupVersion, type View } from "./setup";
import { tr } from "./i18n";

const SLOW = 10 * 60;

export default function SetupDialog({ project, close, goTerminals, openTerminal, explain }: { project: Project; close: () => void; goTerminals: () => void; openTerminal: () => void; explain: (request: ExplainRequest) => void }) {
  useSetupVersion();
  const id = project.id;
  const view = setupView(id);
  const [draft, setDraft] = useState<Step[] | null>(null);
  const [note, setNote] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [leaving, setLeaving] = useState<"close" | "back" | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const original = useRef("");

  useEffect(() => {
    setupApi.read(id).catch((e) => setError(String(e)));
    box.current?.focus();
  }, [id]);

  async function work(job: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try {
      await job();
    } catch (e) {
      setError(String(e));
      // O que mudou por fora aparece junto com o aviso.
      void setupApi.read(id).catch(() => {});
    } finally {
      setBusy(false);
    }
  }
  function edit(steps: Step[], text = "", from = steps) {
    original.current = JSON.stringify(from);
    setDraft(steps);
    setNote(text);
    setLeaving(null);
  }
  const suggest = () => work(async () => {
    const found = await setupApi.suggest(id);
    const now = (view?.steps ?? []).map(plain);
    edit(found, found.length ? `${tr.setup.suggested(found.length)}${now.length ? ` ${tr.setup.replaced}` : ""}` : tr.setup.nothingFound, now);
  });
  const dirty = !!draft && JSON.stringify(draft) !== original.current;
  function leave(how: "close" | "back") {
    if (dirty && !leaving) return setLeaving(how);
    setDraft(null);
    setLeaving(null);
    setError("");
    if (how === "close") close();
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && !busy && leave("close")}>
      <div
        className="modal wide setup-modal"
        role="dialog"
        aria-modal="true"
        aria-label={tr.setup.of(project.name)}
        tabIndex={-1}
        ref={box}
        onKeyDown={(e) => {
          if (e.key === "Escape" && !busy) {
            e.stopPropagation();
            leave("close");
          }
        }}
      >
        <div className="row between">
          <div className="setup-head">
            <h2>{tr.setup.of(project.name)}</h2>
            {view && <span className="muted small wrap">{tr.setup.folder(view.folder)}</span>}
          </div>
          <button type="button" className="ghost icon-btn" title={tr.common.close} aria-label={tr.common.closeDialog} disabled={busy} onClick={() => leave("close")}><IconX size={15} /></button>
        </div>
        {error && <div className="banner danger small" role="alert"><IconAlert size={15} /><span className="grow wrap setup-pre">{error}</span></div>}
        {leaving && (
          <div className="banner warning small" role="alert">
            <span className="grow">{tr.setup.discard}</span>
            <button type="button" className="stop" onClick={() => leave(leaving)}>{tr.setup.discardYes}</button>
            <button type="button" autoFocus onClick={() => setLeaving(null)}>{tr.setup.keepEditing}</button>
          </div>
        )}
        {!view && !error && <div className="row muted small"><span className="spinner" /></div>}
        {view && draft && (
          <SetupEditor
            steps={draft}
            set={setDraft}
            view={view}
            note={note}
            busy={busy}
            back={() => leave("back")}
            save={() => void work(async () => {
              await setupApi.save(id, draft);
              setDraft(null);
              setLeaving(null);
            })}
          />
        )}
        {view?.team && !draft && (
          view.team.problem ? <div className="banner warning small"><IconAlert size={15} /><span className="grow">{view.team.problem}</span></div>
            : view.team.same ? <p className="muted small org-p">{tr.setup.fromTeam(view.team.author, when(view.team.at))}</p>
            : (
              <div className="banner info small">
                <span className="grow">{view.team.mine ? tr.setup.teamMine : tr.setup.teamOther(view.team.author, when(view.team.at))}</span>
                {!view.live && <button type="button" disabled={busy} onClick={() => window.confirm(tr.setup.teamUseConfirm) && void work(() => setupApi.useTeam(id))}>{tr.setup.teamUse}</button>}
              </div>
            )
        )}
        {view && !draft && view.steps.length === 0 && (
          <>
            <p className="muted org-p">{tr.setup.empty}</p>
            <div className="row">
              <button type="button" className="primary" disabled={busy} title={tr.setup.suggestHint} onClick={() => void suggest()}><IconSparkles size={14} />{tr.setup.suggest}</button>
              <button type="button" disabled={busy} onClick={() => edit([blank(view)], "", [])}>{tr.setup.blank}</button>
            </div>
          </>
        )}
        {view && !draft && view.steps.length > 0 && (
          <Progress id={id} view={view} busy={busy} work={work} edit={() => edit(view.steps.map(plain))} suggest={() => void suggest()} goTerminals={goTerminals} openTerminal={openTerminal} explain={explain} />
        )}
      </div>
    </div>
  );
}

export const blank = (_: View): Step => ({ kind: "command", name: "", os: "any", command: "", service: null, done_if: "", wipes: false, retry: 0 });
function plain({ destroys: _d, fresh: _f, ...step }: StepView): Step {
  return step;
}

export function what(s: Step) {
  switch (s.kind) {
    case "command": case "keep": return s.command;
    case "containers": return tr.setup.containers;
    case "wait": return tr.setup.waitFor(s);
    case "manual": return s.text;
  }
}

function where(s: Step) {
  if (s.kind === "keep") return s.service ? `${tr.setup.inTerminal}, ${tr.setup.inService(s.service)}` : tr.setup.inTerminal;
  if (s.kind === "command") return s.service ? tr.setup.inService(s.service) : tr.setup.onMachine;
  return s.kind === "containers" ? tr.setup.onMachine : "";
}

/** O que o passo roda e em que condições. */
export function StepAbout({ step: s }: { step: Step }) {
  const more = [where(s), s.kind === "command" && s.done_if && tr.setup.skipIf(s.done_if), s.kind === "command" && s.retry > 0 && tr.setup.retries(s.retry)].filter(Boolean).join(" · ");
  return (
    <>
      {s.kind === "manual" ? <p className="setup-text">{s.text}</p> : <code className="setup-command">{what(s)}</code>}
      {more && <span className="muted small">{more}</span>}
    </>
  );
}

function Icon({ mark, n }: { mark: Mark; n: number }) {
  if (mark === "running") return <span className="spinner" aria-hidden="true" />;
  if (mark === "done" || mark === "already") return <IconCheck size={14} />;
  if (mark === "failed" || mark === "stopped") return <IconAlert size={14} />;
  return <span aria-hidden="true">{n}</span>;
}

type ProgressProps = {
  id: number;
  view: View;
  busy: boolean;
  work: (job: () => Promise<unknown>) => Promise<void>;
  edit: () => void;
  suggest: () => void;
  goTerminals: () => void;
  openTerminal: () => void;
  explain: (request: ExplainRequest) => void;
};

function Progress({ id, view, busy, work, edit, suggest, goTerminals, openTerminal, explain }: ProgressProps) {
  const run = view.run;
  const at = run && run.status !== "done" ? run.at : -1;
  const [open, setOpen] = useState<number | null>(null);
  const [stopping, setStopping] = useState(false);
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    if (!view.live) return setStopping(false);
    const t = window.setInterval(() => setNow(Date.now() / 1000), 5000);
    return () => window.clearInterval(t);
  }, [view.live]);
  const list = useRef<HTMLOListElement>(null);
  useEffect(() => {
    if (at < 0) return;
    setOpen(null);
    list.current?.children[at]?.scrollIntoView({ block: "nearest" });
  }, [at]);
  const act = (action: Action) => work(() => setupApi.run(id, view.hash, action));
  const minutes = view.live && run ? Math.floor((now - run.since) / 60) : 0;
  const url = [...view.steps].reverse().flatMap((s) => (s.kind === "wait" ? [s.url] : []))[0];
  const step = at >= 0 ? view.steps[at] : undefined;

  return (
    <>
      <ol className="setup-steps" ref={list}>
        {view.steps.map((s, i) => {
          const mark = run?.states[i] ?? "todo";
          const current = i === at;
          const hasLog = !!run && ["done", "failed", "stopped", "running"].includes(mark) && s.kind !== "manual" && s.kind !== "keep";
          const shown = hasLog && (open === i || (open === null && current));
          return (
            <li key={i} className={`setup-step is-${mark}${current ? " is-current" : ""}${current && run?.status === "confirm" ? " is-asking" : ""}`} aria-current={current ? "step" : undefined}>
              <span className="setup-mark" title={run ? tr.setup.marks[mark] : undefined}><Icon mark={mark} n={i + 1} /></span>
              <div className="setup-body">
                <div className="row setup-line">
                  <strong>{s.name}</strong>
                  {run && <span className="muted small">{tr.setup.marks[mark]}</span>}
                  {s.destroys && <span className="tag setup-wipes" title={tr.setup.wipesHint}>{tr.setup.wipes}</span>}
                  {view.changed && s.fresh && <span className="tag" title={tr.setup.freshHint}>{tr.setup.fresh}</span>}
                  {s.os !== "any" && <span className="tag">{tr.setup.onlyOn[s.os]}</span>}
                  {hasLog && (
                    <button type="button" className="ghost small setup-log-btn" aria-expanded={shown} onClick={() => { setOpen(shown ? -1 : i); if (!shown) void readLog(id, i).catch(() => {}); }}>
                      {shown ? tr.setup.hideLog : tr.setup.seeLog}
                    </button>
                  )}
                </div>
                <StepAbout step={s} />
                {shown && <Output id={id} step={i} live={mark === "running"} />}
              </div>
            </li>
          );
        })}
      </ol>

      {view.live && minutes * 60 >= SLOW && <div className="banner warning small" role="status">{tr.setup.slow(minutes)}</div>}
      {!view.live && run?.status !== "done" && <Needs id={id} hash={view.hash} at={at} />}
      {!view.approved && !view.live && (
        <div className="banner warning small">
          <IconAlert size={15} />
          <span className="grow"><strong>{view.changed ? tr.setup.changedTitle : tr.setup.approveTitle}</strong><br />{tr.setup.approveText}</span>
        </div>
      )}
      {view.approved && run && !view.live && step && (
        <div className={`banner small ${run.status === "failed" ? "danger" : run.status === "manual" ? "info" : "warning"}`} role="status">
          <span className="grow">
            {run.status === "failed" && <><strong>{tr.setup.failed}</strong><br />{tr.setup.failedText}</>}
            {run.status === "stopped" && <strong>{tr.setup.stopped}</strong>}
            {run.status === "interrupted" && <><strong>{tr.setup.interrupted}</strong><br />{tr.setup.interruptedText}</>}
            {run.status === "manual" && <><strong>{tr.setup.manualTitle}: {step.name}</strong><br />{what(step)}</>}
            {run.status === "confirm" && <><strong>{tr.setup.confirmTitle}</strong><br />{tr.setup.confirmText(what(step))}</>}
          </span>
        </div>
      )}
      {view.approved && run?.status === "done" && (
        <div className="banner success small" role="status"><IconCheck size={15} /><strong className="grow">{run.states.includes("skipped") ? tr.setup.doneWithSkips : tr.setup.done}</strong></div>
      )}

      <div className="row between setup-foot">
        <div className="row">
          {!view.live && <button type="button" className="ghost" disabled={busy} onClick={edit}><IconEdit size={14} />{tr.setup.edit}</button>}
          {!view.live && !run && <button type="button" className="ghost" disabled={busy} title={tr.setup.suggestHint} onClick={suggest}><IconSparkles size={14} />{tr.setup.suggest}</button>}
          {view.live && <span className="muted small">{tr.setup.background}</span>}
        </div>
        <div className="row">
          {view.live && (
            <button type="button" className="stop" disabled={stopping} onClick={() => { setStopping(true); void setupApi.stop(id); }}>
              <IconStop size={14} />{stopping ? tr.setup.stopping : tr.setup.stop}
            </button>
          )}
          {!view.live && !view.approved && (
            <button type="button" className="primary" disabled={busy} onClick={() => void work(async () => { await setupApi.approve(id, view.hash); await setupApi.run(id, view.hash, { do: "start", all: false }); })}>
              <IconPlay size={14} />{tr.setup.approve}
            </button>
          )}
          {!view.live && view.approved && !step && (
            <>
              {view.steps.some((s) => s.kind === "keep") && run && <button type="button" onClick={goTerminals}><IconTerminal size={14} />{tr.setup.terminals}</button>}
              <button type="button" disabled={busy} title={tr.setup.startAllHint} onClick={() => void act({ do: "start", all: true })}>{tr.setup.startAll}</button>
              <button type="button" className={run && url ? "" : "primary"} disabled={busy} onClick={() => void act({ do: "start", all: false })}><IconPlay size={14} />{tr.setup.start}</button>
              {run && url && <button type="button" className="primary" onClick={() => void openUrl(url)}><IconExternalLink size={14} />{tr.setup.open}</button>}
            </>
          )}
          {!view.live && view.approved && step && run && (
            <>
              {run.status === "manual" && <button type="button" onClick={openTerminal}><IconTerminal size={14} />{tr.setup.openTerminal}</button>}
              {run.status === "failed" && (
                <button type="button" title={tr.setup.helpHint} onClick={() => explain({ projectId: id, title: tr.setup.helpTitle(step.name), collect: () => setupApi.helpText(id, view.hash) })}><IconSparkles size={14} />{tr.setup.help}</button>
              )}
              <button type="button" disabled={busy} onClick={() => void act({ do: "skip", step: at })}>{tr.setup.skip}</button>
              {run.status === "manual" ? <button type="button" className="primary" disabled={busy} onClick={() => void act({ do: "done", step: at })}><IconCheck size={14} />{tr.setup.didIt}</button>
                : run.status === "confirm" ? <button type="button" className="stop" disabled={busy} onClick={() => void act({ do: "confirm", step: at })}>{tr.setup.confirm}</button>
                : <button type="button" className="primary" disabled={busy} onClick={() => void act({ do: "resume" })}>{tr.setup.retry}</button>}
            </>
          )}
        </div>
      </div>
    </>
  );
}

/** O que falta neste computador. Avisa antes, mas não impede: um passo anterior pode instalar. Com o preparo
 *  parado, só o que o passo da vez usa. */
function Needs({ id, hash, at }: { id: number; hash: string; at: number }) {
  const [found, setFound] = useState<Need[]>([]);
  const [turn, setTurn] = useState(0);
  const [checking, setChecking] = useState(false);
  // Recolhido, para não tomar o lugar dos comandos que a pessoa precisa ler.
  const [open, setOpen] = useState<boolean | null>(null);
  useEffect(() => {
    let on = true;
    setChecking(true);
    // Sem conseguir conferir, não há o que avisar: o próprio passo diz o que faltou.
    setupApi.needs(id).then((n) => on && setFound(n), () => on && setFound([])).finally(() => on && setChecking(false));
    return () => void (on = false);
  }, [id, hash, turn]);
  const now = at < 0 ? found : found.filter((n) => n.steps.includes(at));
  if (now.length === 0) return null;
  const shown = open ?? at >= 0;
  return (
    <div className="banner warning small setup-needs" role="status">
      <IconAlert size={15} />
      <div className="grow">
        <strong>{tr.setup.needs(now.length)}</strong>{!shown && <> {now.map((n) => n.name).join(", ")}</>}
        {shown && (
          <>
            <ul>
              {now.map((n) => (
                <li key={n.name}>
                  <span><code>{n.name}</code> {at < 0 && <span className="muted">{tr.setup.needsIn(n.steps.map((s) => s + 1))}</span>}</span>
                  <span>{n.text}. {n.fix}{n.link && <> <button type="button" className="link" onClick={() => void openUrl(n.link)}>{tr.setup.needsGuide}</button></>}</span>
                  {n.command && <Command text={n.command} />}
                </li>
              ))}
            </ul>
            {at < 0 && <span className="muted">{tr.setup.needsText}</span>}
          </>
        )}
      </div>
      {shown && <button type="button" disabled={checking} onClick={() => setTurn(turn + 1)}>{checking ? tr.setup.needsChecking : tr.setup.needsAgain}</button>}
      {at < 0 && <button type="button" aria-expanded={shown} onClick={() => setOpen(!shown)}>{shown ? tr.setup.needsHide : tr.setup.needsShow}</button>}
    </div>
  );
}

function Output({ id, step, live }: { id: number; step: number; live: boolean }) {
  useSetupVersion();
  const log = setupLog(id, step);
  const pre = useRef<HTMLPreElement>(null);
  const follow = useRef(true);
  useEffect(() => void readLog(id, step).catch(() => {}), [id, step]);
  useEffect(() => {
    if (follow.current) pre.current?.scrollTo(0, pre.current.scrollHeight);
  });
  return (
    <>
      {!!log?.cut && <span className="muted small">{tr.setup.logCut(log.cut)}</span>}
      {/* Quem subiu para ler não é puxado de volta. */}
      <pre className="compose-job-log setup-log" ref={pre} tabIndex={0} onScroll={(e) => (follow.current = e.currentTarget.scrollHeight - e.currentTarget.scrollTop - e.currentTarget.clientHeight < 24)}>
        {log?.lines.join("\n") || (live ? tr.terminals.noOutputYet : tr.setup.logGone)}
      </pre>
    </>
  );
}
