// A conversa de uma etapa, ao lado dos documentos que ela escreve.
import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { IconAlert, IconArrowLeft, IconCheck, IconChevronRight, IconRotateCcw, IconStop, IconTerminal } from "./Icons";
import DocPane from "./HarnessDocs";
import Markdown from "./Markdown";
import { draftOf, harnessApi, keepDraft, leaveTalkTerminal, openTalkTerminal, requestName, showTalkTerminal, talkTerminal, type Overview, type Step, type TalkView } from "./harness";
import { getVersion, subscribe } from "./terminals";
import { decimal, tr } from "./i18n";

const POLL = 1000;

const elapsed = (seconds: number) => `${Math.floor(Math.max(0, seconds) / 60)}:${String(Math.floor(Math.max(0, seconds) % 60)).padStart(2, "0")}`;

export default function HarnessTalk({ id, project, overview, refresh, back, goTerminals, next, openRun, dirtyChanged }: {
  id: number;
  project: number;
  overview: Overview;
  refresh: () => void;
  back: () => void;
  goTerminals: () => void;
  next: (step: Step) => void;
  openRun: (path: string, title: string) => void;
  dirtyChanged: (path: string | null) => void;
}) {
  const [view, setView] = useState<TalkView | null>(null);
  const [text, setText] = useState(() => draftOf(id));
  const [busy, setBusy] = useState(false);
  const [canceling, setCanceling] = useState(false);
  const [error, setError] = useState("");
  const [, tick] = useState(0);
  const field = useRef<HTMLTextAreaElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const terminals = useSyncExternalStore(subscribe, getVersion);

  const load = useCallback(() => harnessApi.talk(id).then(setView, (e) => setError(String(e))), [id]);
  useEffect(() => {
    void load();
  }, [load, overview]);

  const status = view?.talk.status;
  const running = status === "running";
  useEffect(() => {
    if (!running) {
      setCanceling(false);
      return;
    }
    let n = 0;
    const timer = window.setInterval(() => {
      tick((v) => v + 1);
      void load();
      // Os documentos aparecem enquanto a IA escreve.
      if (++n % 4 === 0) refresh();
    }, POLL);
    return () => window.clearInterval(timer);
  }, [running, load, refresh]);
  useEffect(() => {
    if (status && status !== "running") refresh();
  }, [status, refresh]);

  // O terminal terminou (ou o app foi reaberto): a conversa volta para cá.
  useEffect(() => {
    if (view?.talk.status === "terminal" && !talkTerminal(view.talk)) leaveTalkTerminal(view.talk).then(() => load(), (e) => setError(String(e)));
  }, [view, terminals, load]);

  // Acompanha o fim, a menos que a pessoa tenha subido para ler.
  useLayoutEffect(() => {
    const el = scroll.current;
    if (el && following.current) el.scrollTop = el.scrollHeight;
  }, [view]);

  const type = (value: string) => {
    setText(value);
    keepDraft(id, value);
  };
  const fill = (value: string) => {
    type(text.trim() ? `${text.trimEnd()}\n${value}` : value);
    field.current?.focus();
  };
  async function act(work: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try {
      await work();
      await load();
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }
  async function send() {
    if (busy || !text.trim()) return;
    following.current = true;
    // Só sai do campo depois de aceita.
    if (await act(() => harnessApi.send(id, text))) type("");
  }

  if (!view) return error ? <div role="alert" className="error">{error}</div> : <div className="row muted small"><span className="spinner" />{tr.harness.loading}</div>;

  const { talk, activity } = view;
  const feature = overview.features.find((f) => f.slug === talk.feature);
  const secure = talk.step === "recon" || talk.step === "triage";
  const docs = talk.step === "plan" ? (feature?.docs ?? []) : secure ? overview.security : overview.project.map((p) => p.doc);
  const own = secure ? overview.security.find((d) => d.name === (talk.step === "recon" ? "SURFACE.md" : "REPORT.md")) : overview.project.find((p) => p.step === talk.step)?.doc;
  const done = talk.step === "plan" ? docs.length > 0 && docs.every((d) => d.state === "ready") : own?.state === "ready";
  // O plano pronto leva à execução das fases dele.
  const phases = talk.step === "plan" ? docs[docs.length - 1] : talk.step === "phases" ? own : undefined;
  const after = overview.project[overview.project.findIndex((p) => p.step === talk.step) + 1];
  const stopped = talk.status === "failed" || talk.status === "canceled" || talk.status === "interrupted";
  const last = [...view.messages].reverse().find((m) => m.role !== "ai");
  // A mensagem que o Claude Code ainda não gravou.
  const unsent = talk.pending && !talk.pending.startsWith("/bc-harness:") && last?.text !== talk.pending.trim() ? talk.pending : "";
  const canAnswer = view.history && !running && talk.status !== "terminal";

  return (
    <div className="hn-talk">
      <div className="hn-talk-head">
        <button type="button" className="ghost" onClick={back}>
          <IconArrowLeft size={14} />
          {secure ? tr.harnessSecurity.back : tr.harness.back}
        </button>
        <h2 className="grow">{talk.step === "plan" ? (feature?.title ?? (requestName(talk) || tr.harness.stepName("plan"))) : tr.harness.stepName(talk.step)}</h2>
        {talk.cost > 0 && <span className="small muted" title={tr.harness.costHint}>{tr.harness.cost(decimal(talk.cost, 2))}</span>}
        {view.history && talk.status !== "terminal" && (
          <button type="button" disabled={running || busy} onClick={() => void act(() => openTalkTerminal(talk)).then((ok) => ok && goTerminals())}>
            <IconTerminal size={14} />
            {tr.harness.openTerminal}
          </button>
        )}
      </div>

      <div className="hn-split">
        <section className="hn-chat" aria-label={tr.harness.continueTalk}>
          <div
            className="hn-messages"
            ref={scroll}
            onScroll={(e) => {
              const el = e.currentTarget;
              following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
            }}
          >
            {view.messages.map((m, i) =>
              m.role === "start" ? (
                <p key={i} className="hn-start small muted">{tr.harness.started}{m.text && `: ${m.text}`}</p>
              ) : (
                <div key={i} className={`hn-msg is-${m.role}`}>
                  <span className="small muted">{m.role === "ai" ? tr.harness.claude : tr.harness.you}</span>
                  {m.role === "ai" ? <Markdown text={m.text} /> : <p>{m.text}</p>}
                </div>
              ),
            )}
            {unsent && (
              <div className="hn-msg is-person">
                <span className="small muted">{tr.harness.you}{!running && ` · ${tr.harness.unanswered}`}</span>
                <p>{unsent}</p>
              </div>
            )}
            {running && activity?.text && (
              <div className="hn-msg is-ai">
                <span className="small muted">{tr.harness.claude}</span>
                <Markdown text={activity.text} />
              </div>
            )}
          </div>

          <div className="hn-foot">
            {running && (
              <div className="hn-activity">
                <span className="spinner" />
                <span className="grow" role="status">{activity?.tool ? tr.harness.using(activity.tool, activity.target) : tr.harness.thinking}</span>
                <span className="mono small muted">{activity && elapsed(Date.now() / 1000 - activity.started_at)}</span>
                <button
                  type="button"
                  disabled={canceling}
                  onClick={() => {
                    setCanceling(true);
                    harnessApi.cancel(id).catch((e) => {
                      setCanceling(false);
                      setError(String(e));
                    });
                  }}
                >
                  <IconStop size={13} />
                  {canceling ? tr.harness.canceling : tr.harness.cancelAnswer}
                </button>
              </div>
            )}
            {talk.status === "terminal" && (
              <div className="banner info small">
                <span className="grow">{tr.harness.inTerminal}</span>
                <button type="button" onClick={() => { showTalkTerminal(talk); goTerminals(); }}>{tr.harness.showTerminal}</button>
                <button type="button" onClick={() => void act(() => leaveTalkTerminal(talk))}>{tr.harness.backToApp}</button>
              </div>
            )}
            {stopped && (
              <div role="alert" className="banner warning small">
                <IconAlert size={15} />
                <div className="grow">
                  <strong>{talk.status === "failed" ? tr.harness.failedTitle : talk.status === "canceled" ? tr.harness.canceledTitle : tr.harness.interruptedTitle}</strong>
                  {talk.error && <div className="wrap">{talk.error}</div>}
                  <div>{tr.harness.keptNote}</div>
                </div>
                {talk.pending && (
                  <button type="button" disabled={busy} onClick={() => void act(() => harnessApi.retry(id))}>
                    <IconRotateCcw size={14} />
                    {tr.harness.retry}
                  </button>
                )}
              </div>
            )}
            {!view.history && talk.status === "waiting" && <div className="banner warning small">{tr.harness.historyGone}</div>}
            {done && !running && !stopped && talk.status !== "terminal" && (
              <div className="banner success small">
                <IconCheck size={15} />
                <span className="grow">{talk.step === "plan" ? tr.harness.planReady : talk.step === "recon" ? tr.harnessSecurity.reconReady : talk.step === "triage" ? tr.harnessSecurity.triageReady : tr.harness.stepReady(tr.harness.stepName(talk.step))}</span>
                {talk.step !== "plan" && !secure && after && after.doc.state !== "ready" && (
                  <button type="button" onClick={() => next(after.step)}>
                    {tr.harness.next(tr.harness.stepName(after.step))}
                    <IconChevronRight size={14} />
                  </button>
                )}
                {secure && <button type="button" className="primary" onClick={back}>{tr.harnessSecurity.back}<IconChevronRight size={14} /></button>}
                {phases && (
                  <button type="button" className="primary" onClick={() => openRun(phases.path, feature?.title ?? tr.harness.projectPlan)}>
                    {overview.runs.some((r) => r.path === phases.path) ? tr.harnessRun.open : tr.harnessRun.runPhases}
                    <IconChevronRight size={14} />
                  </button>
                )}
              </div>
            )}
            {error && <div role="alert" className="error small wrap">{error}</div>}
            {canAnswer && (
              <>
                <textarea
                  ref={field}
                  className="hn-field"
                  rows={3}
                  aria-label={tr.harness.answerLabel}
                  placeholder={tr.harness.answerPlaceholder}
                  value={text}
                  onChange={(e) => type(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                      e.preventDefault();
                      void send();
                    }
                  }}
                />
                <div className="hn-send">
                  {talk.step !== "triage" && <button type="button" title={tr.harness.fillsOnly} onClick={() => fill(tr.harness.acceptAllText)}>{tr.harness.acceptAll}</button>}
                  {talk.step === "plan" && <button type="button" title={tr.harness.fillsOnly} onClick={() => fill(tr.harness.approveText)}>{tr.harness.approve}</button>}
                  <span className="grow" />
                  <span className="small muted">{tr.harness.sendHint}</span>
                  <button type="button" className="primary" disabled={busy || !text.trim()} onClick={() => void send()}>{tr.harness.send}</button>
                </div>
              </>
            )}
          </div>
        </section>
        <section className="hn-side" aria-label={tr.harness.documents}>
          <DocPane
            key={talk.step === "plan" ? talk.feature : talk.step}
            project={project}
            docs={docs}
            initial={own && own.state !== "missing" ? own.path : undefined}
            progress={overview.progress}
            locked={running}
            version={overview}
            saved={refresh}
            dirtyChanged={dirtyChanged}
          />
        </section>
      </div>
    </div>
  );
}
