// Projeto > Planejamento > Execução: o ralph com tela. Antes, durante e depois de rodar as fases de um plano.
import { useCallback, useEffect, useRef, useState } from "react";
import { IconAlert, IconArrowLeft, IconCheck } from "./Icons";
import { SURFACE, harnessApi, onRunChanged, type Run, type RunBefore, type RunLive, type RunPhase, type RunStop, type RunView } from "./harness";
import { formatTokens, formatUsd } from "./usageFormat";
import { tr } from "./i18n";

const ago = (from: number, to: number) => {
  const s = Math.max(0, to - from);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h ? `${h}h ${m}min` : m ? `${m}min ${s % 60}s` : `${s}s`;
};
const seconds = () => Math.floor(Date.now() / 1000);

/** A fase ainda espera uma aprovação, pelo que dá para saber. */
const holds = (p: RunPhase) => !!p.stop && p.status !== "done" && (!p.stop.file || p.stop.missing);

/** A fase que segurou a execução (ou onde ela parou como o plano manda). Sem o arquivo no plano, só o motivo do ralph diz se foi por isto. */
function heldBy({ run, phases }: RunView): RunPhase | undefined {
  if (run.status === "failed") {
    const stuck = phases.find((p) => p.num >= run.first && p.status !== "done");
    return stuck?.stop && (stuck.stop.file ? stuck.stop.missing : /sem alterar nenhum arquivo/.test(run.reason)) ? stuck : undefined;
  }
  const next = run.status === "done" && run.last > 0 ? phases.find((p) => p.num > run.last) : undefined;
  return next && holds(next) ? next : undefined;
}

function StopText({ stop }: { stop: RunStop }) {
  return (
    <div className="hn-stop small">
      <blockquote className="wrap">{stop.text}</blockquote>
      {stop.missing && <p className="wrap">{tr.harnessRun.stopFile} <code>{stop.file}</code></p>}
      <p>{tr.harnessRun.stopHow}</p>
    </div>
  );
}

export default function HarnessRun({ project, path, title, ready, back, changed, goGit, goSetup, openWork }: {
  project: number;
  path: string;
  title: string;
  /** O bc-harness está baixado e intacto. */
  ready: boolean;
  back: () => void;
  changed: () => void;
  goGit: () => void;
  goSetup: () => void;
  openWork: (id: string) => void;
}) {
  const [picked, setPicked] = useState<number | null>(null);
  const [view, setView] = useState<RunView | null | undefined>(undefined);
  const [before, setBefore] = useState<RunBefore | null>(null);
  const [error, setError] = useState("");
  const turn = useRef(0);

  const load = useCallback(async () => {
    const mine = ++turn.current;
    try {
      const v = await harnessApi.run(project, path, picked);
      const b = v?.live ? null : await harnessApi.runBefore(project, path);
      if (mine !== turn.current) return;
      setView(v);
      setBefore(b);
      setError("");
    } catch (e) {
      if (mine === turn.current) setError(String(e));
    }
  }, [project, path, picked]);
  useEffect(() => {
    void load();
    return onRunChanged(project, () => void load());
  }, [project, load]);
  const live = !!view?.live;
  useEffect(() => {
    if (!live) return;
    const timer = setInterval(() => void load(), 1000);
    return () => clearInterval(timer);
  }, [live, load]);

  const reload = () => {
    setPicked(null);
    changed();
    void load();
  };
  const audit = path === SURFACE;
  const old = !!picked && picked !== view?.history[0]?.id;

  return (
    <>
      <div className="hn-talk-head">
        <button type="button" className="ghost" onClick={back}>
          <IconArrowLeft size={14} />
          {path.startsWith(".spec/security/") ? tr.harnessSecurity.runBack : tr.harnessRun.back}
        </button>
        <h2>{audit ? title : tr.harnessRun.title(title)}</h2>
      </div>
      {error && <div role="alert" className="error small wrap">{error}</div>}
      {view === undefined && !error && <div className="row muted small hn-pad"><span className="spinner" />{tr.harnessRun.loading}</div>}
      {view?.live && <Going project={project} audit={audit} view={view} live={view.live} />}
      {view && !view.live && <Result view={view} audit={audit} seeProblems={back} done={reload} goGit={goGit} openWork={openWork} />}
      {before && !live && !old && audit && <AuditForm key={`${view?.run.id}.${view?.run.status}`} project={project} before={before} last={view ?? null} ready={ready} started={reload} recheck={() => void load()} goGit={goGit} goSetup={goSetup} />}
      {before && !live && !old && !audit && !view?.left.length && <Form key={`${view?.run.id}.${view?.run.status}`} project={project} path={path} before={before} last={view ?? null} ready={ready} started={reload} recheck={() => void load()} goGit={goGit} goSetup={goSetup} />}
      <Phases list={view && (live || old) ? view.phases : before?.phases ?? view?.phases ?? []} view={view ?? null} audit={audit} />
      {view && (
        <details className="hn-block hn-log" open={live || undefined}>
          <summary>{tr.harnessRun.log}</summary>
          <Log text={view.log} />
        </details>
      )}
      {view && view.history.length > 1 && !live && (
        <section className="hn-block">
          <div className="hn-block-head"><h2>{tr.harnessRun.history}</h2></div>
          {view.history.map((r) => (
            <div key={r.id} className="hn-row">
              <div className="grow">
                <strong>{(audit ? tr.harnessSecurity : tr.harnessRun).range(r.first, r.last)}</strong>
                <div className="small muted">{new Date(r.started_at * 1000).toLocaleString()}{r.ended_at ? `, ${ago(r.started_at, r.ended_at)}` : ""}, {r.engine === "codex" ? "Codex" : "Claude"}{r.model && ` ${r.model}`}, {r.branch}</div>
                <Spent run={r} />
              </div>
              <span className={`tag hn-run-${r.status}`}>{tr.harnessRun.status(r.status)}</span>
              <button type="button" disabled={view.run.id === r.id} onClick={() => setPicked(r.id)}>{tr.harnessRun.see}</button>
            </div>
          ))}
        </section>
      )}
    </>
  );
}

function Log({ text }: { text: string }) {
  const box = useRef<HTMLPreElement>(null);
  const stick = useRef(true);
  useEffect(() => {
    if (box.current && stick.current) box.current.scrollTop = box.current.scrollHeight;
  }, [text]);
  return (
    <pre ref={box} tabIndex={0} onScroll={(e) => (stick.current = e.currentTarget.scrollHeight - e.currentTarget.scrollTop - e.currentTarget.clientHeight < 40)}>
      {text || tr.harnessRun.logEmpty}
    </pre>
  );
}

/** O que está acontecendo, em palavras do app: o ralph só escreve em português. */
function doing(live: RunLive, phases: RunPhase[], audit: boolean) {
  if (!live.status) return audit ? tr.harnessSecurity.raising : tr.harnessRun.opening;
  if (live.status === "waiting") return tr.harnessRun.waiting(/\d.*$/.exec(live.activity)?.[0] ?? "");
  const gates = phases.find((p) => p.num === live.phase)?.gates ?? [];
  if (gates[2] === "run") return audit ? tr.harnessSecurity.attacking : tr.harnessRun.testing;
  if (gates[3] === "run") return audit ? tr.harnessSecurity.judging : tr.harnessRun.verifying;
  const [, tool, what] = /^(bash|Edit|Write|NotebookEdit): (.*)$/.exec(live.activity) ?? [];
  if (tool) return tr.harness.using(tool === "bash" ? "Bash" : tool, what);
  if (/^lendo/.test(live.activity)) return tr.harnessRun.reading;
  return tr.harnessRun.working;
}

function Going({ project, audit, view, live }: { project: number; audit: boolean; view: RunView; live: RunLive }) {
  const [asking, setAsking] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState("");
  const held = view.phases.find((p) => p.num === live.phase && p.stop?.missing)?.stop;
  return (
    <section className={`hn-block hn-going${live.status === "waiting" ? " is-waiting" : ""}`}>
      <div className="hn-block-head">
        <span className="spinner" />
        <div className="grow">
          <h2>{live.phase ? (audit ? tr.harnessSecurity.partOf : tr.harnessRun.phaseOf)(live.phase, view.phases.length) : tr.harnessRun.starting}</h2>
          <p className="small muted wrap" role="status">{stopping ? tr.harnessRun.stopping : doing(live, view.phases, audit)}</p>
        </div>
        <span className="small muted">
          {live.cycle > 1 && `${tr.harnessRun.cycle(live.cycle, live.cycles)}, `}
          {ago(view.run.started_at, seconds())}
        </span>
        {!asking && <button type="button" disabled={stopping} onClick={() => setAsking(true)}>{tr.harnessRun.stop}</button>}
      </div>
      {error && <div role="alert" className="error small wrap">{error}</div>}
      {asking && (
        <div className="hn-begin">
          <p className="small">{audit ? tr.harnessSecurity.stopText : tr.harnessRun.stopText}</p>
          <div className="hn-send">
            <button
              type="button"
              className="danger-text"
              onClick={() => {
                setAsking(false);
                setStopping(true);
                harnessApi.runStop(project).catch((e) => {
                  setStopping(false);
                  setError(String(e));
                });
              }}
            >
              {tr.harnessRun.stopNow}
            </button>
            <button type="button" onClick={() => setAsking(false)}>{tr.harnessRun.keepGoing}</button>
          </div>
        </div>
      )}
      {held && (
        <div className="banner warning hn-held" role="status">
          <strong>{tr.harnessRun.heldLive}</strong>
          <StopText stop={held} />
        </div>
      )}
      {live.cycle > 1 && live.last_error && <p className="small muted wrap hn-none">{tr.harnessRun.lastError(live.last_error)}</p>}
      <p className="small muted hn-none">{audit ? tr.harnessSecurity.dontTouch : tr.harnessRun.dontTouch}{view.run.engine === "codex" && ` ${tr.harnessRun.codexNote}`}</p>
    </section>
  );
}

function Result({ view, audit, seeProblems, done, goGit, openWork }: { view: RunView; audit: boolean; seeProblems: () => void; done: () => void; goGit: () => void; openWork: (id: string) => void }) {
  const { run } = view;
  // A auditoria não escreve no projeto: o que mudou nele não é dela.
  const [left, commits] = audit ? [[], []] : [view.left, view.commits];
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const good = run.status === "done";
  const held = audit ? undefined : heldBy(view);
  async function leave(keep: boolean) {
    setBusy(true);
    setError("");
    try {
      await harnessApi.runLeft(run.id, keep, left);
      done();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      setAsking(false);
    }
  }
  return (
    <section className="hn-block">
      <div className="hn-block-head">
        <span className={`hn-number is-${good ? "ready" : "bad"}`} aria-hidden="true">{good ? <IconCheck size={13} /> : <IconAlert size={13} />}</span>
        <div className="grow">
          <h2>{held && !good ? tr.harnessRun.heldTitle(held.num) : (audit ? tr.harnessSecurity : tr.harnessRun).result(run.status)}</h2>
          <p className="small muted">{(audit ? tr.harnessSecurity : tr.harnessRun).range(run.first, run.last)}, {run.ended_at ? ago(run.started_at, run.ended_at) : ""}, {run.branch}</p>
          <Spent run={run} />
        </div>
        {audit && <button type="button" className={good ? "primary" : ""} onClick={seeProblems}>{tr.harnessSecurity.seeProblems}</button>}
        {commits.length > 0 && <button type="button" onClick={goGit}>{tr.harnessRun.openGit}</button>}
        {view.work && commits.length > 0 && !left.length && <button type="button" className={good ? "primary" : ""} onClick={() => openWork(run.work)}>{tr.harnessRun.openWork}</button>}
      </div>
      {held?.stop && (
        <div className="banner warning hn-held">
          {good ? <strong>{tr.harnessRun.stopNext(held.num)}</strong> : <p className="small">{tr.harnessRun.heldText}</p>}
          <StopText stop={held.stop} />
        </div>
      )}
      {run.reason && !held && <pre className="hn-reason">{run.reason}</pre>}
      {commits.length > 0 && (
        <ul className="hn-commits small">
          {commits.map((c) => <li key={c.hash}><code>{c.hash}</code> {c.subject}</li>)}
        </ul>
      )}
      {error && <div role="alert" className="error small wrap">{error}</div>}
      {left.length > 0 && (
        <div className="hn-begin">
          <strong>{tr.harnessRun.leftTitle(left.length)}</strong>
          <p className="small muted">{tr.harnessRun.leftText}</p>
          <Files list={left} />
          {asking && <p className="small">{tr.harnessRun.shelveText}</p>}
          <div className="hn-send">
            {asking ? (
              <>
                <button type="button" className="danger-text" disabled={busy} onClick={() => void leave(false)}>{tr.harnessRun.shelveNow}</button>
                <button type="button" disabled={busy} onClick={() => setAsking(false)}>{tr.common.cancel}</button>
              </>
            ) : (
              <>
                <button type="button" onClick={goGit}>{tr.harnessRun.seeDiff}</button>
                <button type="button" disabled={busy} onClick={() => void leave(true)}>{tr.harnessRun.keep}</button>
                <button type="button" disabled={busy} onClick={() => setAsking(true)}>{tr.harnessRun.shelve}</button>
              </>
            )}
          </div>
        </div>
      )}
    </section>
  );
}

function Spent({ run }: { run: Run }) {
  if (!run.tokens) return null;
  return <p className="small muted" title={tr.harnessRun.spentHint}>{tr.harnessRun.spent(formatTokens(run.tokens), formatUsd(run.cost ?? 0))}</p>;
}

function Files({ list }: { list: string[] }) {
  return <ul className="hn-files small">{list.map((f) => <li key={f}><code>{f}</code></li>)}</ul>;
}

function Phases({ list, view, audit }: { list: RunPhase[]; view: RunView | null; audit: boolean }) {
  if (!list.length) return null;
  const live = view?.live;
  // Depois de uma falha, a primeira que não ficou pronta é onde parou.
  const stuck = !live && view?.run.status === "failed" ? list.find((p) => p.num >= view.run.first && p.status !== "done")?.num : undefined;
  return (
    <section className="hn-block">
      <div className="hn-block-head"><h2>{(audit ? tr.harnessSecurity : tr.harnessRun).phases(list.filter((p) => p.status === "done").length, list.length)}</h2></div>
      {list.map((p) => {
        const now = p.status === "running";
        const state = p.num === stuck ? "failed" : p.status;
        return (
          <div key={p.num} className="hn-row hn-phase">
            <span className={`hn-number is-${state === "done" ? "ready" : state === "failed" ? "bad" : state}`} aria-hidden="true">{state === "done" ? <IconCheck size={13} /> : now && live ? <span className="spinner" /> : p.num}</span>
            <div className="grow">
              <strong>{p.title}</strong>
              {holds(p) && <span className="tag hn-needs">{tr.harnessRun.needsYou}</span>}
              <details open={now || undefined}>
                <summary className="small muted">{(audit ? tr.harnessSecurity.items : tr.harnessRun.tasks)(p.tasks.filter((t) => t.status === "done" || t.status === "finding").length, p.tasks.length)}</summary>
                <ul className="hn-tasks small">
                  {p.tasks.map((t, i) => (
                    <li key={i} className={`is-${t.status}`}>
                      <span className="hn-task-icon" aria-hidden="true">{t.status === "done" ? <IconCheck size={12} /> : t.status === "running" ? <span className="spinner" /> : t.status === "incomplete" || t.status === "finding" ? <IconAlert size={12} /> : <span className="dot none" />}</span>
                      <span>{t.title}<span className="sr-only"> ({t.status === "finding" ? tr.harnessSecurity.itemFinding : tr.harnessRun.taskState(t.status)})</span></span>
                    </li>
                  ))}
                </ul>
              </details>
              {now && live && (
                <div className="hn-gates small">
                  {p.gates.map((g, i) => <span key={i} className={`tag is-${g}`}>{(audit ? tr.harnessSecurity : tr.harnessRun).gate(i)}: {tr.harnessRun.gateState(g)}</span>)}
                </div>
              )}
            </div>
            <span className={`tag hn-phase-${state}`}>{tr.harnessRun.phaseState(state)}</span>
          </div>
        );
      })}
    </section>
  );
}

function Form({ project, path, before, last, ready, started, recheck, goGit, goSetup }: {
  project: number;
  path: string;
  before: RunBefore;
  last: RunView | null;
  ready: boolean;
  started: () => void;
  recheck: () => void;
  goGit: () => void;
  goSetup: () => void;
}) {
  const next = before.phases.find((p) => p.status !== "done");
  const [first, setFirst] = useState(next?.num ?? 0);
  const [span, setSpan] = useState<"one" | "stop" | "all">("one");
  const [approved, setApproved] = useState(false);
  const [engine, setEngine] = useState(() => (last && before.engines.includes(last.run.engine) ? last.run.engine : before.engines[0] ?? "claude"));
  const [model, setModel] = useState(last?.run.model ?? "");
  const [test, setTest] = useState(last?.run.test_cmd || before.test_cmd);
  const [other, setOther] = useState(before.needs_branch);
  const [branch, setBranch] = useState(before.suggested);
  const [accepted, setAccepted] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const blocked = !ready ? "setup" : before.outside ? "outside" : before.other_files.length ? "files" : !before.engines.length ? "engine" : "";
  const useBranch = other || before.needs_branch;
  // A fase escolhida que espera, e a próxima parada depois dela.
  const own = before.phases.find((p) => p.num === first && holds(p))?.stop ?? null;
  const ahead = before.phases.find((p) => p.num > first && holds(p));
  const until = ahead ? before.phases[before.phases.indexOf(ahead) - 1].num : 0;
  const far = span === "stop" && until <= first ? "one" : span;

  async function start() {
    setBusy(true);
    setError("");
    try {
      await harnessApi.runStart(project, path, { engine, model: engine === "claude" ? model : "", first, all: far === "all", until: far === "stop" ? until : 0, test_cmd: test, branch: useBranch ? branch : "", commit_plan: before.plan_files.length > 0, accepted });
      started();
    } catch (e) {
      setError(String(e));
      setBusy(false);
      recheck();
    }
  }

  async function commit() {
    setBusy(true);
    setError("");
    await harnessApi.firstCommit(project, before.plan_files).catch((e) => setError(String(e)));
    setBusy(false);
    recheck();
  }

  if (blocked)
    return (
      <section className="hn-block">
        <div className="hn-block-head">
          <div className="grow">
            <h2>{tr.harnessRun.blocked(blocked)}</h2>
            <p className="small muted">{tr.harnessRun.blockedText(blocked)}</p>
          </div>
          {blocked === "files" ? <button type="button" className="primary" onClick={goGit}>{tr.harnessRun.openGit}</button> : blocked !== "outside" && <button type="button" className="primary" onClick={goSetup}>{tr.harness.openSetup}</button>}
          <button type="button" onClick={recheck}>{tr.harness.checkAgain}</button>
        </div>
        {blocked === "files" && <div className="hn-none"><Files list={before.other_files} /></div>}
      </section>
    );

  if (before.no_commits) {
    const own = before.plan_files.length > 0;
    return (
      <section className="hn-block">
        <div className="hn-block-head">
          <div className="grow">
            <h2>{tr.harnessRun.firstCommit}</h2>
            <p className="small muted">{own ? tr.harnessRun.firstCommitText(before.branch) : tr.harnessRun.firstCommitGit}</p>
          </div>
          {own ? (
            <button type="button" className="primary" disabled={busy} onClick={() => void commit()}>
              {busy && <span className="spinner" />}
              {tr.harnessRun.makeFirstCommit}
            </button>
          ) : (
            <>
              <button type="button" className="primary" onClick={goGit}>{tr.harnessRun.openGit}</button>
              <button type="button" onClick={recheck}>{tr.harness.checkAgain}</button>
            </>
          )}
        </div>
        {error && <div role="alert" className="error small wrap">{error}</div>}
        {own && <div className="hn-none"><Files list={before.plan_files} /></div>}
      </section>
    );
  }

  return (
    <section className="hn-block">
      <div className="hn-block-head">
        <div className="grow">
          <h2>{next ? tr.harnessRun.formTitle : tr.harnessRun.allDone}</h2>
          <p className="small muted">{next ? tr.harnessRun.formText : tr.harnessRun.allDoneText}</p>
        </div>
      </div>
      <form
        className="hn-begin hn-form"
        onSubmit={(e) => {
          e.preventDefault();
          void start();
        }}
      >
        <div className="hn-grid">
          <label>
            <span>{tr.harnessRun.from}</span>
            <select value={first} onChange={(e) => { setFirst(Number(e.target.value)); setApproved(false); }}>
              {!next && <option value={0}>{tr.harnessRun.choose}</option>}
              {before.phases.map((p) => <option key={p.num} value={p.num}>{p.num}. {p.title}{p.status === "done" ? ` (${tr.harnessRun.phaseState("done")})` : ""}</option>)}
            </select>
          </label>
          <label>
            <span>{tr.harnessRun.howMany}</span>
            <select value={far} onChange={(e) => setSpan(e.target.value as typeof span)}>
              <option value="one">{tr.harnessRun.onlyOne}</option>
              {until > first && <option value="stop">{tr.harnessRun.untilStop(until)}</option>}
              <option value="all">{tr.harnessRun.untilEnd}</option>
            </select>
          </label>
          <label>
            <span>{tr.harnessRun.engine}</span>
            <select value={engine} onChange={(e) => setEngine(e.target.value)}>
              {before.engines.map((e) => <option key={e} value={e}>{e === "codex" ? "OpenAI Codex" : "Claude Code"}</option>)}
            </select>
          </label>
          {engine === "claude" && (
            <label>
              <span>{tr.harnessRun.model}</span>
              <select value={model} onChange={(e) => setModel(e.target.value)}>
                <option value="">{tr.harnessRun.modelDefault}</option>
                <option value="opus">Opus</option>
                <option value="sonnet">Sonnet</option>
                <option value="haiku">Haiku</option>
              </select>
            </label>
          )}
        </div>
        {own && (
          <div className="banner warning hn-held">
            <strong>{tr.harnessRun.stopOwn(first)}</strong>
            {/* O resultado logo acima já traz o texto. */}
            {(!last || heldBy(last)?.num !== first) && <StopText stop={own} />}
            <label className="check small">
              <input type="checkbox" checked={approved} onChange={(e) => setApproved(e.target.checked)} />
              <span>{own.missing ? tr.harnessRun.runAnyway : tr.harnessRun.approved}</span>
            </label>
            {own.missing && <button type="button" onClick={recheck}>{tr.harness.checkAgain}</button>}
          </div>
        )}
        {far === "all" && ahead?.stop && (
          <div className="banner warning hn-held">
            <strong>{tr.harnessRun.stopAhead(ahead.num)}</strong>
            <StopText stop={ahead.stop} />
            <button type="button" onClick={() => setSpan("stop")}>{until > first ? tr.harnessRun.stopThere(until) : tr.harnessRun.onlyPhase(first)}</button>
          </div>
        )}
        <label>
          <span>{tr.harnessRun.test}</span>
          <input type="text" className="mono" value={test} onChange={(e) => setTest(e.target.value)} spellCheck={false} />
        </label>
        <p className="small muted">{!test.trim() ? (before.test_cmd ? tr.harnessRun.testDetected(before.test_cmd) : tr.harnessRun.testNone) : tr.harnessRun.testText}{before.sail && ` ${tr.harnessRun.sail}`}</p>
        {!before.needs_branch && (
          <label className="check">
            <input type="checkbox" checked={other} onChange={(e) => setOther(e.target.checked)} />
            <span>{tr.harnessRun.otherBranch(before.branch)}</span>
          </label>
        )}
        {useBranch && (
          <>
            <label>
              <span>{tr.harnessRun.branch}</span>
              <input type="text" className="mono" value={branch} onChange={(e) => setBranch(e.target.value)} spellCheck={false} />
            </label>
            <p className="small muted">{before.needs_branch && `${tr.harnessRun.needsBranch(before.branch)} `}{branch === before.suggested && before.exists ? tr.harnessRun.branchExists : tr.harnessRun.branchText}</p>
          </>
        )}
        {before.plan_files.length > 0 && (
          <div>
            <p className="small">{tr.harnessRun.planCommit}</p>
            <Files list={before.plan_files} />
          </div>
        )}
        {before.issue && <p className="small">{tr.harnessRun.fromIssue(before.issue.number)}</p>}
        <div className="banner warning small hn-accept">
          <label className="check">
            <input type="checkbox" checked={accepted} onChange={(e) => setAccepted(e.target.checked)} />
            <span>{tr.harnessRun.accept}</span>
          </label>
        </div>
        {error && <div role="alert" className="error small wrap">{error}</div>}
        <div className="hn-send">
          <button type="submit" className="primary" disabled={busy || !accepted || !first || (!!own && !approved) || (useBranch && !branch.trim())}>
            {busy && <span className="spinner" />}
            {busy ? tr.harnessRun.preparing : far === "all" ? tr.harnessRun.startAll(first) : far === "stop" ? tr.harnessRun.startUntil(first, until) : tr.harnessRun.startOne(first)}
          </button>
        </div>
      </form>
    </section>
  );
}

/** Auditar é mais simples que executar: não há branch, commit nem teste, e o código não muda. */
function AuditForm({ project, before, last, ready, started, recheck, goGit, goSetup }: {
  project: number;
  before: RunBefore;
  last: RunView | null;
  ready: boolean;
  started: () => void;
  recheck: () => void;
  goGit: () => void;
  goSetup: () => void;
}) {
  const s = tr.harnessSecurity;
  const next = before.phases.find((p) => p.status !== "done");
  const [one, setOne] = useState(false);
  const [part, setPart] = useState(next?.num ?? before.phases[0]?.num ?? 0);
  const [full, setFull] = useState(false);
  const [engine, setEngine] = useState(() => (last && before.engines.includes(last.run.engine) ? last.run.engine : before.engines[0] ?? "claude"));
  const [model, setModel] = useState(last?.run.model ?? "");
  const [accepted, setAccepted] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const blocked = !ready ? "setup" : before.outside ? "outside" : before.other_files.length ? "files" : !before.engines.length ? "engine" : "";

  async function start() {
    setBusy(true);
    setError("");
    try {
      const first = one ? part : before.phases[0].num;
      await harnessApi.runStart(project, SURFACE, { engine, model: engine === "claude" ? model : "", first, all: !one, test_cmd: "", branch: "", commit_plan: false, full, accepted });
      started();
    } catch (e) {
      setError(String(e));
      setBusy(false);
      recheck();
    }
  }

  if (blocked)
    return (
      <section className="hn-block">
        <div className="hn-block-head">
          <div className="grow">
            <h2>{tr.harnessRun.blocked(blocked)}</h2>
            <p className="small muted">{blocked === "files" ? s.dirty : tr.harnessRun.blockedText(blocked)}</p>
          </div>
          {blocked === "files" ? <button type="button" className="primary" onClick={goGit}>{tr.harnessRun.openGit}</button> : blocked !== "outside" && <button type="button" className="primary" onClick={goSetup}>{tr.harness.openSetup}</button>}
          <button type="button" onClick={recheck}>{tr.harness.checkAgain}</button>
        </div>
        {blocked === "files" && <div className="hn-none"><Files list={before.other_files} /></div>}
      </section>
    );

  return (
    <section className="hn-block">
      <div className="hn-block-head">
        <div className="grow">
          <h2>{s.formTitle}</h2>
          <p className="small muted">{next ? s.formText : s.allText}</p>
        </div>
      </div>
      <form className="hn-begin hn-form" onSubmit={(e) => { e.preventDefault(); void start(); }}>
        <div className="hn-grid">
          <label>
            <span>{s.scope}</span>
            <select value={one ? "one" : "all"} onChange={(e) => setOne(e.target.value === "one")}>
              <option value="all">{s.scopeAll}</option>
              <option value="one">{s.scopeOne}</option>
            </select>
          </label>
          {one && (
            <label>
              <span>{s.part}</span>
              <select value={part} onChange={(e) => setPart(Number(e.target.value))}>
                {before.phases.map((p) => <option key={p.num} value={p.num}>{p.num}. {p.title}{p.status === "done" ? ` (${tr.harnessRun.phaseState("done")})` : ""}</option>)}
              </select>
            </label>
          )}
          <label>
            <span>{tr.harnessRun.engine}</span>
            <select value={engine} onChange={(e) => setEngine(e.target.value)}>
              {before.engines.map((e) => <option key={e} value={e}>{e === "codex" ? "OpenAI Codex" : "Claude Code"}</option>)}
            </select>
          </label>
          {engine === "claude" && (
            <label>
              <span>{tr.harnessRun.model}</span>
              <select value={model} onChange={(e) => setModel(e.target.value)}>
                <option value="">{tr.harnessRun.modelDefault}</option>
                <option value="opus">Opus</option>
                <option value="sonnet">Sonnet</option>
                <option value="haiku">Haiku</option>
              </select>
            </label>
          )}
        </div>
        {before.phases.some((p) => p.status === "done") && (
          <label className="check">
            <input type="checkbox" checked={full} onChange={(e) => setFull(e.target.checked)} />
            <span>{s.full}</span>
          </label>
        )}
        {engine === "claude" && <p className="small muted">{s.mayRefuse}</p>}
        <div className="banner warning small hn-accept">
          <label className="check">
            <input type="checkbox" checked={accepted} onChange={(e) => setAccepted(e.target.checked)} />
            <span>{s.accept}</span>
          </label>
        </div>
        {error && <div role="alert" className="error small wrap">{error}</div>}
        <div className="hn-send">
          <button type="submit" className="primary" disabled={busy || !accepted || !before.phases.length}>
            {busy && <span className="spinner" />}
            {busy ? tr.harnessRun.preparing : s.start}
          </button>
        </div>
      </form>
    </section>
  );
}
