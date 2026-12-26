// A conversa de um trabalho, por cima da tela em que a pessoa está, com o que falta decidir ao lado.
import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { AiSessionView, ReviewModalTab } from "./AiSessionsTab";
import { api } from "./api";
import CommitDialog from "./CommitDialog";
import { draftOf, keepDraft } from "./harness";
import { IconAlert, IconCheck, IconPlay, IconPullRequest, IconRotateCcw, IconSparkles, IconStop, IconTerminal, IconX } from "./Icons";
import { type FixSource, refreshPulls, stageOf, workApi } from "./job";
import Markdown from "./Markdown";
import { notify } from "./notifications";
import ShipDialog from "./ShipDialog";
import { talkApi, talkInTerminal, talkState, type WorkTalkView } from "./talk";
import TaskKeep, { hasTask } from "./TaskKeep";
import { aiSessionById, closeSession, focusAiSession, getVersion, select, subscribe, trySession } from "./terminals";
import TryDialog from "./TryDialog";
import { decimal, tr } from "./i18n";

const ReviewWorktreeModal = lazy(() => import("./AiSessionsTab").then((m) => ({ default: m.ReviewWorktreeModal })));

const SHOWN = 12;
const elapsed = (seconds: number) => `${Math.floor(Math.max(0, seconds) / 60)}:${String(Math.floor(Math.max(0, seconds) % 60)).padStart(2, "0")}`;

export default function WorkTalk({ id, close, openWork, goTerminals }: {
  id: string;
  close: () => void;
  openWork: (s: AiSessionView) => void;
  goTerminals: (project: number) => void;
}) {
  const draft = `work.${id}`;
  const [view, setView] = useState<WorkTalkView | null>(null);
  const [work, setWork] = useState<AiSessionView | null>(null);
  const [files, setFiles] = useState<string[]>([]);
  const [text, setText] = useState(() => draftOf(draft));
  const [busy, setBusy] = useState(false);
  const [canceling, setCanceling] = useState(false);
  /** A janela aberta por cima desta. */
  const [over, setOver] = useState<"" | "commit" | "ship" | "try" | "keep" | ReviewModalTab>("");
  const [output, setOutput] = useState(false);
  const [error, setError] = useState("");
  const [, tick] = useState(0);
  const field = useRef<HTMLTextAreaElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const terminals = useSyncExternalStore(subscribe, getVersion);

  const load = useCallback(() => talkApi.view(id).then(setView, (e) => setError(String(e))), [id]);
  const loadWork = useCallback(async () => {
    try {
      const s = await talkApi.work(id);
      setWork(s);
      setFiles(s?.changed_files ? (await workApi.files(id)).files : []);
    } catch (e) {
      setError(String(e));
    }
  }, [id]);
  useEffect(() => void load(), [load, terminals]);

  const status = view?.talk.status;
  const running = status === "running" || status === "checking";
  useEffect(() => {
    if (!running) return setCanceling(false);
    const timer = window.setInterval(() => {
      tick((v) => v + 1);
      void load();
    }, 1000);
    return () => window.clearInterval(timer);
  }, [running, load]);
  // O que está na pasta muda quando a IA para, ou enquanto a pessoa estava fora.
  useEffect(() => {
    void loadWork();
    const read = () => void loadWork();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [loadWork, status, view?.talk.updated_at]);

  useLayoutEffect(() => {
    const el = scroll.current;
    if (el && following.current) el.scrollTop = el.scrollHeight;
  }, [view]);
  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key !== "Escape" || over || e.defaultPrevented) return;
      e.preventDefault();
      close();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close, over]);

  const type = (value: string) => {
    setText(value);
    keepDraft(draft, value);
  };
  async function act(job: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try {
      await job();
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
    if (await act(() => talkApi.send(id, text))) type("");
  }
  /** O pedido vai para o campo: a pessoa lê antes de enviar. */
  async function askFix(source: FixSource) {
    const request = await workApi.fixText(id, source).catch((e) => void setError(String(e)));
    if (!request) return;
    type(text.trim() ? `${text.trimEnd()}\n\n${request}` : request);
    field.current?.focus();
  }
  async function finish(s: AiSessionView) {
    if (await act(() => api.moveTask(s.task_id!, 3, null))) {
      notify(tr.workTalk.approved, s.work.task_title ?? "", "success");
      close();
    }
  }

  const talk = view?.talk;
  const pty = aiSessionById(id);
  const inTerminal = !running && !!pty && !pty.exited;
  const stopped = !inTerminal && (status === "failed" || status === "canceled" || status === "interrupted");
  const last = [...(view?.messages ?? [])].reverse().find((m) => m.role === "person");
  const unsent = talk?.pending && last?.text !== talk.pending.trim() ? talk.pending : "";
  const why = talk && !running && !inTerminal && work ? tr.job.why[stageOf(work).why] : "";
  const w = work?.work;
  const pull = w?.pull?.state === "open";
  const inPlace = !!work && work.branch === work.base_branch;
  const canFinish = !!work && !running && !inTerminal && hasTask(work) && !w?.task_done;
  const changed = !!work && work.ahead_commits + work.changed_files > 0;
  const canShip = changed && !inPlace && w?.pull?.state !== "merged" && (!pull || w!.unsent > 0 || work!.changed_files > 0);
  const settled = talk?.status === "done" && !talk.why;
  const back = () => {
    setOver("");
    void load();
    void loadWork();
  };
  const label = tr.workTalk.title;

  return (
    <div className="overlay" onClick={close}>
      <div className="modal wt" role="dialog" aria-modal="true" aria-label={label} onClick={(e) => e.stopPropagation()}>
        <div className="hn-talk-head">
          <IconSparkles size={17} />
          <h2 className="grow">{w?.title ?? label}</h2>
          {talk && <span className={"wt-state is-" + (inTerminal ? "running" : talk.status)}>{inTerminal ? tr.workTalk.state.working : talkState(talk)}</span>}
          {talk && talk.cost > 0 && <span className="small muted" title={tr.harness.costHint}>{tr.harness.cost(decimal(talk.cost, 2))}</span>}
          <button type="button" className="ghost" aria-label={tr.common.close} onClick={close}><IconX size={16} /></button>
        </div>
        {!view ? (error ? <div role="alert" className="error">{error}</div> : <div className="row muted small"><span className="spinner" />{tr.common.loading}</div>) : (
          <div className="hn hn-split">
            <section className="hn-chat" aria-label={label}>
              <div
                className="hn-messages"
                ref={scroll}
                onScroll={(e) => {
                  const el = e.currentTarget;
                  following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
                }}
              >
                {view.messages.map((m, i) => (
                  <div key={i} className={`hn-msg is-${m.role === "ai" ? "ai" : "person"}`}>
                    <span className="small muted">{m.role === "ai" ? tr.harness.claude : tr.harness.you}</span>
                    {m.role === "ai" ? <Markdown text={m.text} /> : <p>{m.text}</p>}
                  </div>
                ))}
                {unsent && (
                  <div className="hn-msg is-person">
                    <span className="small muted">{tr.harness.you}{!running && ` · ${tr.harness.unanswered}`}</span>
                    <p>{unsent}</p>
                  </div>
                )}
                {status === "running" && view.activity?.text && (
                  <div className="hn-msg is-ai">
                    <span className="small muted">{tr.harness.claude}</span>
                    <Markdown text={view.activity.text} />
                  </div>
                )}
              </div>
              <div className="hn-foot">
                {running && (
                  <div className="hn-activity">
                    <span className="spinner" />
                    <span className="grow" role="status">{status === "checking" ? tr.workTalk.testing(view.activity?.target ?? "") : view.activity?.tool ? tr.harness.using(view.activity.tool, view.activity.target) : tr.harness.thinking}</span>
                    <span className="mono small muted">{view.activity && elapsed(Date.now() / 1000 - view.activity.started_at)}</span>
                    <button
                      type="button"
                      disabled={canceling}
                      onClick={() => {
                        setCanceling(true);
                        talkApi.cancel(id).catch((e) => {
                          setCanceling(false);
                          setError(String(e));
                        });
                      }}
                    >
                      <IconStop size={13} />
                      {canceling ? tr.harness.canceling : tr.common.cancel}
                    </button>
                  </div>
                )}
                {inTerminal && (
                  <div className="banner info small">
                    <span className="grow">{tr.workTalk.inTerminal}</span>
                    <button type="button" onClick={() => { focusAiSession(id); goTerminals(pty.projectId); }}>{tr.harness.showTerminal}</button>
                  </div>
                )}
                {!running && why && (
                  <div role="status" className={"banner small " + (stopped || talk!.status === "waiting" || talk!.why === "confirm" ? "warning" : "success")}>
                    {talk!.status === "done" && talk!.why !== "confirm" ? <IconCheck size={15} /> : <IconAlert size={15} />}
                    <div className="grow">
                      <strong>{talk!.status === "done" && !talk!.why ? tr.job.why.talk_done : why}</strong>
                      {talk!.error && talk!.why !== "tests" && <div className="wrap">{talk!.error}</div>}
                      {stopped && talk!.why === "moved" && <div>{tr.job.why.talk_moved}</div>}
                    </div>
                    {stopped && talk!.why !== "tests" && (
                      <button type="button" disabled={busy} onClick={() => void act(() => talkApi.retry(id))}>
                        <IconRotateCcw size={14} />
                        {talk!.pending ? tr.workTalk.retry : tr.workTalk.continue}
                      </button>
                    )}
                    {talk!.why === "tests" && view.history && <button type="button" disabled={busy} onClick={() => void askFix("tests")}>{tr.workTalk.askFix}</button>}
                    {talk!.why === "confirm" && <button type="button" className="primary" onClick={() => setOver("commit")}>{tr.workTalk.commit}</button>}
                  </div>
                )}
                {!view.history && !running && !unsent && <div className="banner warning small">{tr.workTalk.gone}</div>}
                {error && <div role="alert" className="error small wrap">{error}</div>}
                {view.history && !running && !inTerminal && (
                  <>
                    <textarea
                      ref={field}
                      className="hn-field"
                      rows={3}
                      aria-label={tr.workTalk.placeholder}
                      placeholder={tr.workTalk.placeholder}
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
                      {work && (
                        <button type="button" className="ghost" disabled={busy} onClick={() => void act(() => talkInTerminal(work)).then((ok) => ok && goTerminals(work.project_id))}>
                          <IconTerminal size={14} />
                          {tr.harness.openTerminal}
                        </button>
                      )}
                      <span className="grow" />
                      <span className="small muted">{tr.harness.sendHint}</span>
                      <button type="button" className="primary" disabled={busy || !text.trim()} onClick={() => void send()}>{tr.harness.send}</button>
                    </div>
                  </>
                )}
              </div>
            </section>

            <section className="hn-side wt-side" aria-label={tr.job.changes}>
              {talk!.summary && (
                <div>
                  <h3>{tr.workTalk.summary}</h3>
                  <Markdown text={talk!.summary} />
                </div>
              )}
              {work && (
                <div>
                  <h3>{tr.workTalk.files}</h3>
                  {files.length ? (
                    <ul className="hn-files mono small">
                      {files.slice(0, SHOWN).map((f) => <li key={f}>{f}</li>)}
                      {files.length > SHOWN && <li className="muted">{tr.workTalk.moreFiles(files.length - SHOWN)}</li>}
                    </ul>
                  ) : <p className="small muted">{tr.workTalk.noFiles}</p>}
                  {changed && <button type="button" className="ghost" onClick={() => setOver("diff")}>{tr.workTalk.changes}</button>}
                  {work.ahead_commits > 0 && !pull && <p className="small muted">{tr.workTalk.commits(work.ahead_commits, work.branch)}</p>}
                </div>
              )}
              {w?.check && (
                <div>
                  <h3>{tr.workTalk.tests}</h3>
                  <p className="small">{tr.job.mark[w.tests]} · <span className="mono">{w.check.label}</span></p>
                  {w.check.output && <button type="button" className="ghost" aria-expanded={output} onClick={() => setOutput(!output)}>{tr.job.output}</button>}
                  {output && <pre className="ci-log-pre mono small">{w.check.output}</pre>}
                </div>
              )}
              {work && !running && hasTask(work) && (talk!.summary || changed || w!.pull) && (
                <div>
                  <h3>{tr.taskResult.keep}</h3>
                  <TaskKeep session={work} changed={() => void loadWork()} opened={(open) => setOver(open ? "keep" : "")} />
                </div>
              )}
              {work && !running && (
                <div className="wt-end">
                  <h3>{tr.workTalk.next}</h3>
                  {changed && !inTerminal && (
                    <div className="wt-pair">
                      <button type="button" onClick={() => setOver("try")}><IconPlay size={13} />{tr.job.tryOut}</button>
                      <button type="button" onClick={() => setOver("cross-review")}>{tr.job.next.review}</button>
                    </div>
                  )}
                  {canShip && !inTerminal && <button type="button" className={settled ? "primary" : ""} onClick={() => setOver("ship")}><IconPullRequest size={14} />{pull ? tr.job.sendTitle(w!.pull!.number) : tr.job.shipTitle}</button>}
                  {canFinish && (
                    <button type="button" className={!pull && !canShip && settled ? "primary" : ""} disabled={busy} onClick={() => void finish(work)}>
                      <IconCheck size={14} />
                      {pull ? tr.workTalk.approveNow : tr.workTalk.approve}
                    </button>
                  )}
                  {canFinish && (
                    <p className="small muted">
                      {pull ? tr.workTalk.waitsMerge : files.length ? tr.workTalk.uncommitted : !inPlace && work.ahead_commits > 0 ? tr.workTalk.onlyBranch(work.branch) : ""}
                    </p>
                  )}
                  {w?.task_done && <p className="small muted">{tr.workTalk.taskDone}</p>}
                  <button type="button" className="ghost" title={tr.workTalk.openWorkHint} onClick={() => openWork(work)}>{tr.workTalk.openWork}</button>
                </div>
              )}
            </section>
          </div>
        )}
      </div>
      {over && over !== "keep" && work && (
        <div onClick={(e) => e.stopPropagation()}>
          {over === "commit" ? (
            <CommitDialog session={work} close={() => setOver("")} done={back} />
          ) : over === "ship" ? (
            <ShipDialog session={work} close={back} changed={() => void loadWork()} sent={() => { back(); void refreshPulls([id], 0).then(loadWork, () => {}); }} />
          ) : over === "try" ? (
            <TryDialog
              session={work}
              close={back}
              showTerminal={() => {
                const terminal = trySession(id);
                if (terminal) select(terminal);
                goTerminals(work.project_id);
              }}
              saved={(ask) => { back(); if (ask) void askFix("trial"); }}
            />
          ) : (
            <Suspense fallback={null}>
              <ReviewWorktreeModal
                session={work}
                initialTab={over}
                close={back}
                onSendFix={(source) => { back(); void askFix(source); }}
                onMerged={() => {
                  const open = aiSessionById(id);
                  if (open) closeSession(open);
                  back();
                }}
              />
            </Suspense>
          )}
        </div>
      )}
    </div>
  );
}
