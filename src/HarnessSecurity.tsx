// Projeto > Planejamento > Segurança: a auditoria do bc-harness em cinco passos, e os problemas que ela achou.
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { DocTag } from "./HarnessDocs";
import { IconAlert, IconCheck, IconChevronRight, IconRefresh, IconTerminal } from "./Icons";
import { FIXES, SURFACE, draftOf, harnessApi, keepDraft, openSandboxTerminal, sandboxTerminal, type Cause, type Finding, type HarnessDoc, type Overview, type PlanSeed, type Security, type Step, type Talk } from "./harness";
import { getVersion, select, subscribe } from "./terminals";
import { tr } from "./i18n";

const CHOICES = ["fix", "accept", "false-positive", "investigate"];
const LEVELS = ["critical", "high", "medium", "low", "info"];

export default function HarnessSecurity({ project, overview, openTalk, openRun, openDoc, plan, goSetup, goTerminals }: {
  project: number;
  /** Muda quando uma conversa ou execução anda: é a hora de reler. */
  overview: Overview;
  openTalk: (id: number) => void;
  openRun: (path: string, title: string) => void;
  openDoc: (docs: HarnessDoc[], path: string) => void;
  plan: (seed: PlanSeed) => void;
  goSetup: () => void;
  goTerminals: () => void;
}) {
  const [view, setView] = useState<Security | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useSyncExternalStore(subscribe, getVersion);
  const terminal = sandboxTerminal(project);

  const load = useCallback(() => harnessApi.security(project).then(setView, (e) => setError(String(e))), [project]);
  useEffect(() => void load(), [load, overview]);
  // Quem prepara o ambiente é o terminal: os arquivos mudam sem o app saber.
  const open = !!terminal;
  useEffect(() => {
    void load();
    if (!open) return;
    const timer = window.setInterval(() => void load(), 4000);
    return () => window.clearInterval(timer);
  }, [open, load]);

  async function act(work: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  if (!view) return error ? <div role="alert" className="error">{error}</div> : <div className="row muted small hn-pad"><span className="spinner" />{tr.harnessSecurity.loading}</div>;

  const s = tr.harnessSecurity;
  const [surface, , , , report, fixes] = view.docs;
  const talkOf = (step: Step) => overview.talks.find((t) => t.step === step);
  const running = overview.runs.find((r) => r.status === "running");
  const locked = busy || !overview.ready || !view.protection || !!running || overview.talks.some((t) => t.status === "running");
  const why = running ? tr.harness.whileRunning : overview.talks.some((t) => t.status === "running") ? tr.harness.oneAtATime : undefined;
  const mapped = surface.state === "ready";
  const audited = view.audited.length;
  const undecided = view.causes.filter((c) => !c.decision && !c.resolved).length;
  const next = !mapped ? "recon" : view.sandbox !== "ready" && !audited ? "sandbox" : !audited ? "audit" : view.untriaged || undecided ? "triage" : fixes.state === "ready" ? "fix" : "";
  const start = (step: Step) => act(async () => openTalk(await harnessApi.start(project, step, "")));
  const lastOf = (path: string) => overview.runs.find((r) => r.path === path);

  const talkButtons = (step: "recon" | "triage", ready: boolean, blocked?: string) => {
    const talk = talkOf(step);
    const pending = talk && (talk.status !== "waiting" || !ready);
    return (
      <>
        {talk && <button type="button" className={next === step && pending ? "primary" : ""} onClick={() => openTalk(talk.id)}>{tr.harness.continueTalk}</button>}
        <button type="button" className={next === step && !pending ? "primary" : talk ? "ghost" : ""} disabled={locked || !!blocked} title={blocked ?? why} onClick={() => void start(step)}>
          {talk || ready ? tr.harness.redo : tr.harness.start}
        </button>
      </>
    );
  };
  const runTag = (path: string) => {
    const last = lastOf(path);
    return last && last.status !== "done" && <span className={`tag hn-run-${last.status}`}>{last.status === "running" && <span className="spinner" />}{tr.harnessRun.status(last.status)}</span>;
  };

  return (
    <>
      {!overview.ready && (
        <div className="banner info small">
          <span className="grow">{tr.harness.notReady}</span>
          <button type="button" className="primary" onClick={goSetup}>{tr.harness.openSetup}</button>
        </div>
      )}
      {overview.ready && !view.protection && (
        <div className="banner warning small">
          <IconAlert size={15} />
          <span className="grow">{s.needProtection}</span>
          <button type="button" onClick={goSetup}>{tr.harness.openSetup}</button>
        </div>
      )}
      {error && <div role="alert" className="error small wrap">{error}</div>}

      <section className="hn-block">
        <div className="hn-block-head">
          <div className="grow">
            <h2>{s.title}</h2>
            <p className="small muted">{s.text}</p>
          </div>
          <button type="button" onClick={() => { setError(""); void load(); }}><IconRefresh size={14} />{s.refresh}</button>
        </div>

        <Row n={1} ready={mapped} title={s.recon} text={mapped ? s.mapped(view.items, view.phases) : s.reconText} problems={surface.problems}>
          {surface.state !== "missing" && <DocTag doc={surface} />}
          {surface.state !== "missing" && <button type="button" onClick={() => openDoc(view.docs, surface.path)}>{tr.harness.read}</button>}
          {talkButtons("recon", mapped)}
        </Row>

        <Row n={2} ready={view.sandbox === "ready"} title={s.sandbox} text={s.sandboxHint(view.sandbox) || (view.sandbox === "ready" ? s.sandboxText : `${s.sandboxText} ${s.sandboxHow}`)} problems={view.sandbox_problems} warn={!view.docker ? s.needDocker : ""}>
          {view.sandbox !== "missing" && <span className={`tag hn-doc-${view.sandbox === "ready" ? "ready" : "stale"}`}>{s.sandboxState(view.sandbox)}</span>}
          {terminal ? (
            <button type="button" className="primary" onClick={() => { select(terminal); goTerminals(); }}><IconTerminal size={14} />{s.sandboxShow}</button>
          ) : (
            <button
              type="button"
              className={next === "sandbox" ? "primary" : view.sandbox === "ready" ? "ghost" : ""}
              disabled={busy || !overview.ready || !!running || !mapped || !view.docker}
              title={!mapped ? s.first(s.recon) : why}
              onClick={() => void act(async () => { await openSandboxTerminal(project); goTerminals(); })}
            >
              <IconTerminal size={14} />
              {view.sandbox === "missing" ? s.sandboxOpen : s.sandboxAgain}
            </button>
          )}
        </Row>

        <Row n={3} ready={mapped && audited > 0 && audited === view.phases} title={s.audit} text={audited ? s.audited(audited, view.phases) : s.auditText}>
          {runTag(SURFACE)}
          <button type="button" className={next === "audit" ? "primary" : ""} disabled={!lastOf(SURFACE) && (!mapped || view.sandbox !== "ready")} title={!mapped ? s.first(s.recon) : view.sandbox !== "ready" ? s.first(s.sandbox) : undefined} onClick={() => openRun(SURFACE, s.title)}>{s.auditOpen}</button>
        </Row>

        <Row
          n={4}
          ready={audited > 0 && !view.untriaged && !undecided}
          title={s.triage}
          text={view.untriaged ? s.untriaged(view.untriaged) : undecided ? s.undecided(undecided) : view.causes.length ? s.allDecided : audited && !view.findings.length ? s.nothingFound : s.triageText}
          problems={report.problems}
        >
          {report.state !== "missing" && <button type="button" onClick={() => openDoc(view.docs, report.path)}>{s.readReport}</button>}
          {talkButtons("triage", !!audited && !view.untriaged && !undecided, audited ? undefined : s.first(s.audit))}
        </Row>

        <Row n={5} ready={false} title={s.fix} text={fixes.state === "missing" ? s.fixText : s.fixAgain} problems={fixes.problems}>
          {view.resolved > 0 && <span className="small muted">{s.resolved(view.resolved)}</span>}
          {runTag(FIXES)}
          {fixes.state !== "missing" && <button type="button" onClick={() => openDoc(view.docs, fixes.path)}>{tr.harness.read}</button>}
          <button type="button" className={next === "fix" ? "primary" : ""} disabled={fixes.state !== "ready" && !lastOf(FIXES)} title={fixes.state === "missing" ? s.first(s.triage) : undefined} onClick={() => openRun(FIXES, s.fix)}>{s.fixOpen}</button>
        </Row>
        {mapped && (
          <div className="hn-row">
            <div className="grow">
              <strong>{s.review}</strong>
              <div className="small muted">{s.reviewText}</div>
            </div>
            <button type="button" disabled={!overview.ready || !!running} title={why} onClick={() => plan({ about: { title: s.reviewTitle, body: s.reviewBody } })}>{s.reviewOpen}</button>
          </div>
        )}
      </section>

      {view.causes.length > 0 && <Causes view={view} talk={talkOf("triage")} openTalk={openTalk} openFix={fixes.state === "ready" ? () => openRun(FIXES, s.fix) : undefined} />}
      {view.untriaged > 0 && <Findings list={view.findings.filter((f) => !view.causes.some((c) => c.findings.includes(f.key)))} />}
    </>
  );
}

function Row({ n, ready, title, text, problems, warn, children }: { n: number; ready: boolean; title: string; text: string; problems?: string[]; warn?: string; children: React.ReactNode }) {
  return (
    <div className="hn-row">
      <span className={`hn-number${ready ? " is-ready" : ""}`} aria-hidden="true">{ready ? <IconCheck size={13} /> : n}</span>
      <div className="grow">
        <strong>{title}</strong>
        <div className="small muted">{text}</div>
        {warn && <div className="small hn-warn">{warn}</div>}
        {!!problems?.length && <ul className="hn-problems small hn-warn">{problems.map((p) => <li key={p} className="wrap">{p}</li>)}</ul>}
      </div>
      {children}
    </div>
  );
}

const Level = ({ of }: { of: string }) => <span className={`tag hn-sev-${of}`}>{tr.harnessSecurity.severity(of)}</span>;
const rank = (s: string) => (LEVELS.indexOf(s) + 1 || LEVELS.length + 1);

function Causes({ view, talk, openTalk, openFix }: { view: Security; talk?: Talk; openTalk: (id: number) => void; openFix?: () => void }) {
  const s = tr.harnessSecurity;
  const [picks, setPicks] = useState<Record<string, { choice: string; reason: string }>>({});
  // As decisões passam pela conversa: é o plugin que confere e grava.
  const canAnswer = talk?.status === "waiting";
  const open = view.causes.filter((c) => !c.decision && !c.resolved);
  const chosen = open.filter((c) => picks[c.id]?.choice);
  const missing = chosen.some((c) => needsReason(picks[c.id].choice) && !picks[c.id].reason.trim());

  function take() {
    if (!talk) return;
    const lines = chosen.map((c) => s.answer(c.id, s.choice(picks[c.id].choice), picks[c.id].reason.trim().replace(/\s+/g, " ")));
    const old = draftOf(talk.id).trimEnd();
    keepDraft(talk.id, old ? `${old}\n${lines.join("\n")}` : lines.join("\n"));
    openTalk(talk.id);
  }

  return (
    <section className="hn-block">
      <div className="hn-block-head">
        <div className="grow">
          <h2>{s.problems}</h2>
          <p className="small muted">{s.problemsText}</p>
        </div>
        {chosen.length > 0 && (
          <>
            <span className="small muted">{s.chosen(chosen.length)}</span>
            <button type="button" className="primary" disabled={missing} title={s.takeHint} onClick={take}>{s.take}<IconChevronRight size={14} /></button>
          </>
        )}
      </div>
      {[...view.causes].sort((a, b) => rank(a.severity) - rank(b.severity)).map((c) => (
        <CauseRow key={c.id} cause={c} pick={canAnswer && !c.decision && !c.resolved ? picks[c.id] ?? { choice: "", reason: "" } : undefined} setPick={(p) => setPicks((all) => ({ ...all, [c.id]: p }))} openFix={openFix} />
      ))}
    </section>
  );
}

const needsReason = (choice: string) => choice === "accept" || choice === "false-positive";

function CauseRow({ cause: c, pick, setPick, openFix }: { cause: Cause; pick?: { choice: string; reason: string }; setPick: (p: { choice: string; reason: string }) => void; openFix?: () => void }) {
  const s = tr.harnessSecurity;
  const parts = [[s.cause, c.cause], [s.impact, c.impact], [s.exploit, c.exploit], [s.suggestion, c.fix], [s.reason, c.reason]].filter(([, v]) => v);
  return (
    <div className="hn-row hn-phase">
      <Level of={c.severity} />
      <div className="grow">
        <details>
          <summary><strong>{c.title}</strong></summary>
          <dl className="hn-facts small">
            {parts.map(([k, v]) => <div key={k}><dt className="muted">{k}</dt><dd>{v.replace(/`/g, "")}</dd></div>)}
          </dl>
        </details>
        <div className="small muted">{c.id}, {s.confidence(c.confidence)}, {s.count(c.findings.length)}</div>
        {pick && needsReason(pick.choice) && <input type="text" className="hn-why" aria-label={s.reasonLabel} placeholder={s.reasonLabel} value={pick.reason} onChange={(e) => setPick({ ...pick, reason: e.target.value })} />}
      </div>
      {pick ? (
        <select aria-label={`${s.choose}: ${c.title}`} value={pick.choice} onChange={(e) => setPick({ ...pick, choice: e.target.value })}>
          <option value="">{s.choose}</option>
          {CHOICES.map((k) => <option key={k} value={k}>{s.choice(k)}</option>)}
        </select>
      ) : (
        <span className={`tag${c.resolved ? " hn-doc-ready" : !c.decision ? " hn-doc-stale" : ""}`}>{c.resolved ? s.done : s.decision(c.decision)}</span>
      )}
      {c.phase !== null && !c.resolved && openFix && <button type="button" onClick={openFix}>{s.goFix}</button>}
    </div>
  );
}

function Findings({ list }: { list: Finding[] }) {
  const s = tr.harnessSecurity;
  return (
    <section className="hn-block">
      <div className="hn-block-head">
        <div className="grow">
          <h2>{s.found}</h2>
          <p className="small muted">{s.foundText}</p>
        </div>
      </div>
      {[...list].sort((a, b) => rank(a.severity) - rank(b.severity)).map((f) => (
        <div key={`${f.key}${f.id}`} className="hn-row hn-phase">
          <Level of={f.severity} />
          <div className="grow">
            <strong className="wrap">{f.title}</strong>
            {f.note && <div className="small wrap">{f.note}</div>}
            <div className="small muted">{f.id}, {s.confidence(f.confirmed ? "confirmed" : "suspect")}</div>
          </div>
        </div>
      ))}
    </section>
  );
}
