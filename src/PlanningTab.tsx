// Projeto > Planejamento: o bc-harness com tela. Preparar, os planos e a conversa de cada etapa.
import { useCallback, useEffect, useRef, useState } from "react";
import { Command, type Check } from "./Doctor";
import { DocTag } from "./HarnessDocs";
import DocPane from "./HarnessDocs";
import HarnessRun from "./HarnessRun";
import HarnessSecurity from "./HarnessSecurity";
import HarnessTalk from "./HarnessTalk";
import Empty from "./Empty";
import { IconAlert, IconArrowLeft, IconCheck, IconChevronRight, IconDownload, IconPlus, IconRefresh, IconTasks, IconTerminal } from "./Icons";
import { FIXES, SURFACE, draftOf, endVisit, harnessApi, keepDocDraft, keepDraft, onHarnessChanged, onRunChanged, requestName, sameOrigin, seedKey, visitOf, type PlanSeed, type HarnessDoc, type Overview, type SetupItem, type Step, type Talk } from "./harness";
import { openTerminal } from "./terminals";
import { tr } from "./i18n";

type Place = { at: "plans" } | { at: "security" } | { at: "setup" } | { at: "talk"; id: number } | { at: "run"; path: string; title: string } | { at: "doc"; docs: HarnessDoc[]; path: string; title: string };

/** Onde cada projeto parou: trocar de aba não perde a conversa aberta. */
const places = new Map<number, Place>();

export default function PlanningTab({ project, goTerminals, goGit, openWork }: { project: number; goTerminals: () => void; goGit: () => void; openWork: (id: string) => void }) {
  const [overview, setOverview] = useState<Overview | null>(null);
  const [place, setPlace] = useState<Place>(() => {
    const visit = visitOf(project);
    return !visit ? places.get(project) ?? { at: "plans" } : "run" in visit ? { at: "run", ...visit.run } : { at: "plans" };
  });
  /** A tarefa ou issue que a pessoa pediu para planejar. */
  const [seed, setSeed] = useState<PlanSeed | null>(() => {
    const visit = visitOf(project);
    return visit && "seed" in visit ? visit.seed : null;
  });
  const [error, setError] = useState("");
  const [starting, setStarting] = useState<Step | null>(seed ? "plan" : null);
  /** O documento com edição não salva. */
  const [dirty, setDirty] = useState<string | null>(null);
  const [leaving, setLeaving] = useState<Place | null>(null);

  const refresh = useCallback(() => {
    harnessApi.overview(project).then(
      (o) => {
        setOverview(o);
        setError("");
      },
      (e) => setError(String(e)),
    );
  }, [project]);
  useEffect(() => {
    if (visitOf(project)) places.set(project, place);
    endVisit(project);
    refresh();
    const offs = [onHarnessChanged(project, refresh), onRunChanged(project, refresh)];
    return () => offs.forEach((off) => off());
  }, [project, refresh]);

  const begin = (step: Step | null) => {
    setSeed(null);
    setStarting(step);
  };
  const jump = (next: Place) => {
    if (dirty) keepDocDraft(project, dirty, null);
    setDirty(null);
    setLeaving(null);
    begin(null);
    places.set(project, next);
    setPlace(next);
    refresh();
  };
  const go = (next: Place) => (dirty ? setLeaving(next) : jump(next));

  if (!overview) return error ? <div role="alert" className="error">{error}</div> : <div className="row muted small hn-pad"><span className="spinner" />{tr.harness.loading}</div>;
  if (overview.unsupported) return <Empty icon={<IconTasks size={22} />} title={tr.harness.unavailable} text={overview.unsupported} />;

  // Conversa, execução e documento da auditoria voltam para Segurança.
  const secure =
    place.at === "talk" ? overview.talks.some((t) => t.id === place.id && (t.step === "recon" || t.step === "triage")) : place.at === "run" ? place.path === SURFACE || place.path === FIXES : place.at === "doc" && place.path.startsWith(".spec/security/");
  const home: Place = { at: secure ? "security" : "plans" };

  const ask = (step: Step) => {
    if (dirty) return setLeaving({ at: "plans" });
    jump({ at: "plans" });
    setStarting(step);
  };

  return (
    <div className="hn">
      {leaving && (
        <div role="alert" className="banner warning small">
          <span className="grow">{tr.harness.unsaved}</span>
          <button type="button" onClick={() => setLeaving(null)}>{tr.harness.keepEditing}</button>
          <button type="button" className="danger-text" onClick={() => jump(leaving)}>{tr.harness.discard}</button>
        </div>
      )}
      {error && <div role="alert" className="error small wrap">{error}</div>}
      {(place.at === "plans" || place.at === "security" || place.at === "setup") && (
        <div className="seg hn-seg" role="group" aria-label={tr.harness.tab}>
          {(["plans", "security", "setup"] as const).map((at) => (
            <button key={at} type="button" aria-pressed={place.at === at} className={place.at === at ? "on" : ""} onClick={() => go({ at })}>
              {at === "plans" ? tr.harness.plans : at === "security" ? tr.harnessSecurity.tab : tr.harness.setup}
            </button>
          ))}
        </div>
      )}
      {place.at === "plans" && <Plans project={project} overview={overview} starting={starting} seed={seed} setStarting={begin} go={go} refresh={refresh} />}
      {place.at === "security" && (
        <HarnessSecurity
          project={project}
          overview={overview}
          openTalk={(id) => go({ at: "talk", id })}
          openRun={(path, title) => go({ at: "run", path, title })}
          openDoc={(docs, path) => go({ at: "doc", docs, path, title: tr.harnessSecurity.title })}
          plan={(about) => {
            jump({ at: "plans" });
            setSeed(about);
            setStarting("plan");
          }}
          goSetup={() => go({ at: "setup" })}
          goTerminals={goTerminals}
        />
      )}
      {place.at === "setup" && <Setup project={project} version={overview.version} changed={refresh} goTerminals={goTerminals} />}
      {place.at === "talk" && (
        <HarnessTalk key={place.id} id={place.id} project={project} overview={overview} refresh={refresh} back={() => go(home)} goTerminals={goTerminals} next={ask} openRun={(path, title) => go({ at: "run", path, title })} dirtyChanged={setDirty} />
      )}
      {place.at === "run" && (
        <HarnessRun key={place.path} project={project} path={place.path} title={place.title} ready={overview.ready} back={() => go(home)} changed={refresh} goGit={goGit} goSetup={() => go({ at: "setup" })} openWork={openWork} />
      )}
      {place.at === "doc" && (
        <>
          <div className="hn-talk-head">
            <button type="button" className="ghost" onClick={() => go(home)}>
              <IconArrowLeft size={14} />
              {secure ? tr.harnessSecurity.back : tr.harness.back}
            </button>
            <h2>{place.title}</h2>
          </div>
          <DocPane
            project={project}
            // Os estados mudam ao salvar: vale o que acabou de ser lido.
            docs={place.docs.map((d) => [...overview.project.map((p) => p.doc), ...overview.features.flatMap((f) => f.docs), ...overview.security].find((x) => x.path === d.path) ?? d)}
            initial={place.path}
            progress={overview.progress}
            locked={overview.talks.some((t) => t.status === "running") || overview.runs.some((r) => r.status === "running")}
            version={overview}
            saved={refresh}
            dirtyChanged={setDirty}
          />
        </>
      )}
    </div>
  );
}

function TalkTag({ talk }: { talk: Talk }) {
  const kind = talk.status === "running" ? "run" : talk.status === "failed" || talk.status === "interrupted" ? "bad" : "";
  return (
    <span className={`tag hn-talk-${kind || "idle"}`}>
      {talk.status === "running" && <span className="spinner" />}
      {tr.harness.talkState(talk.status)}
    </span>
  );
}

/** Um plano desatualizado ainda pode ser executado: é o mesmo que o ralph aceita. */
function RunButton({ doc, overview, open }: { doc: HarnessDoc; overview: Overview; open: (path: string) => void }) {
  const last = overview.runs.find((r) => r.path === doc.path);
  if (!last && (doc.state === "missing" || doc.state === "invalid")) return null;
  return (
    <>
      {last && (
        <span className={`tag hn-run-${last.status}`}>
          {last.status === "running" && <span className="spinner" />}
          {tr.harnessRun.status(last.status)}
        </span>
      )}
      <button type="button" onClick={() => open(doc.path)}>{last ? tr.harnessRun.open : tr.harnessRun.run}</button>
    </>
  );
}

function Plans({ project, overview, starting, seed, setStarting, go, refresh }: {
  project: number;
  overview: Overview;
  starting: Step | null;
  seed: PlanSeed | null;
  setStarting: (step: Step | null) => void;
  go: (place: Place) => void;
  refresh: () => void;
}) {
  const [removing, setRemoving] = useState<number | null>(null);
  const [error, setError] = useState("");
  const { features, talks } = overview;
  const docs = overview.project.map((p) => p.doc);
  // Vêm da mais nova para a mais antiga.
  const talkOf = (step: Step) => talks.find((t) => t.step === step);
  const loose = talks.filter((t) => t.step === "plan" && !features.some((f) => f.slug === t.feature));
  const running = overview.runs.find((r) => r.status === "running");
  const busy = !!running || talks.some((t) => t.status === "running");
  const why = running ? tr.harness.whileRunning : tr.harness.oneAtATime;
  const begun = docs.some((d) => d.state !== "missing") || talks.some((t) => overview.project.some((p) => p.step === t.step));
  const nextStep = overview.project.find((p) => p.doc.state !== "ready");
  const started = (id: number) => go({ at: "talk", id });
  const planned = seed && talks.find((t) => sameOrigin(t, seed));

  return (
    <>
      {!overview.ready && (
        <div className="banner info small">
          <IconDownload size={15} />
          <span className="grow">{tr.harness.notReady}</span>
          <button type="button" className="primary" onClick={() => go({ at: "setup" })}>{tr.harness.openSetup}</button>
        </div>
      )}
      {error && <div role="alert" className="error small wrap">{error}</div>}

      <section className="hn-block">
        <div className="hn-block-head">
          <div className="grow">
            <h2>{tr.harness.improvements}</h2>
            <p className="small muted">{tr.harness.improvementsText}</p>
          </div>
          {starting !== "plan" && (
            <button type="button" className={begun && nextStep ? "" : "primary"} disabled={!overview.ready || busy} title={busy ? why : undefined} onClick={() => setStarting("plan")}>
              <IconPlus size={14} />
              {tr.harness.newImprovement}
            </button>
          )}
        </div>
        {starting === "plan" && seed && planned && (
          <div className="banner warning small hn-exists">
            <IconAlert size={15} />
            <span className="grow">{tr.harness.planExists}</span>
            <button type="button" onClick={() => started(planned.id)}>{tr.harness.openPlan}</button>
          </div>
        )}
        {starting === "plan" && <Begin key={seed ? seedKey(seed) : ""} project={project} step="plan" seed={seed ?? undefined} cancel={() => setStarting(null)} started={started} />}
        {loose.map((t) => (
          <div key={t.id} className="hn-row">
            <div className="grow">
              <strong>{requestName(t) || tr.harness.stepName("plan")}</strong>
              <div className="small muted">{tr.harness.inProgress}</div>
            </div>
            <TalkTag talk={t} />
            <button type="button" onClick={() => started(t.id)}>{tr.harness.continueTalk}</button>
            {t.status !== "running" && t.status !== "terminal" && (
              <button
                type="button"
                className={removing === t.id ? "danger-text" : "ghost"}
                title={tr.harness.removeTalkHint}
                onBlur={() => setRemoving(null)}
                onClick={() => (removing === t.id ? harnessApi.remove(t.id).then(refresh, (e) => setError(String(e))) : setRemoving(t.id))}
              >
                {removing === t.id ? tr.harness.removeTalkConfirm : tr.harness.removeTalk}
              </button>
            )}
          </div>
        ))}
        {features.map((f) => {
          const talk = talks.find((t) => t.feature === f.slug);
          const first = f.docs.find((d) => d.state !== "missing");
          return (
            <div key={f.slug} className="hn-row">
              <div className="grow">
                <strong>{f.title}</strong>
                {talk?.issue && <span className="tag">{tr.job.issue(talk.issue.number)}</span>}
                <div className="hn-row-docs small">
                  {f.docs.map((d) => (
                    <span key={d.path} className="muted">{tr.harness.docName(d.name)} <DocTag doc={d} /></span>
                  ))}
                </div>
              </div>
              {talk && talk.status !== "waiting" && <TalkTag talk={talk} />}
              {first && <button type="button" onClick={() => go({ at: "doc", docs: f.docs, path: f.docs[f.docs.length - 1].state === "missing" ? first.path : f.docs[f.docs.length - 1].path, title: f.title })}>{tr.harness.read}</button>}
              {talk && <button type="button" onClick={() => started(talk.id)}>{tr.harness.continueTalk}</button>}
              <RunButton doc={f.docs[f.docs.length - 1]} overview={overview} open={(path) => go({ at: "run", path, title: f.title })} />
            </div>
          );
        })}
        {!features.length && !loose.length && starting !== "plan" && <p className="muted small hn-none">{tr.harness.noImprovements}</p>}
      </section>

      <section className="hn-block">
        <div className="hn-block-head">
          <div className="grow">
            <h2>{tr.harness.projectPlan}</h2>
            <p className="small muted">{tr.harness.projectPlanText}</p>
          </div>
        </div>
        {overview.project.map(({ step, doc }, i) => {
          const talk = talkOf(step);
          const before = overview.project.slice(0, i).find((p) => p.doc.state === "missing" || p.doc.state === "invalid");
          const isNext = begun && nextStep?.step === step;
          const open = talk && talk.status !== "waiting" ? talk : doc.state !== "ready" && doc.state !== "stale" ? talk : undefined;
          return (
            <div key={step}>
              <div className="hn-row">
                <span className={`hn-number is-${doc.state}`} aria-hidden="true">{doc.state === "ready" ? <IconCheck size={13} /> : i + 1}</span>
                <div className="grow">
                  <strong>{tr.harness.stepName(step)}</strong>
                  {doc.problems.length > 0 && <div className="small muted wrap">{doc.problems.join(" ")}</div>}
                  {doc.state === "stale" && <div className="small muted">{tr.harness.staleHint}</div>}
                </div>
                {doc.state !== "missing" && <DocTag doc={doc} />}
                {talk && talk.status !== "waiting" && <TalkTag talk={talk} />}
                {doc.state !== "missing" && <button type="button" onClick={() => go({ at: "doc", docs, path: doc.path, title: tr.harness.projectPlan })}>{tr.harness.read}</button>}
                {step === "phases" && <RunButton doc={doc} overview={overview} open={(path) => go({ at: "run", path, title: tr.harness.projectPlan })} />}
                {talk && <button type="button" className={open && isNext ? "primary" : ""} onClick={() => started(talk.id)}>{tr.harness.continueTalk}</button>}
                {starting !== step && (
                  <button
                    type="button"
                    className={isNext && !open ? "primary" : talk || doc.state === "ready" ? "ghost" : ""}
                    disabled={!overview.ready || busy || !!before}
                    title={before ? tr.harness.needsBefore(tr.harness.stepName(before.step)) : busy ? why : undefined}
                    onClick={() => setStarting(step)}
                  >
                    {doc.state === "stale" ? tr.harness.update : doc.state === "missing" && !talk ? tr.harness.start : tr.harness.redo}
                    {isNext && !open && <IconChevronRight size={14} />}
                  </button>
                )}
              </div>
              {starting === step && <Begin project={project} step={step} cancel={() => setStarting(null)} started={started} />}
            </div>
          );
        })}
      </section>
    </>
  );
}

function Begin({ project, step, seed, cancel, started }: { project: number; step: Step; seed?: PlanSeed; cancel: () => void; started: (id: number) => void }) {
  const draft = `${project}.${step}${seed ? `.${seedKey(seed)}` : ""}`;
  const [text, setText] = useState(() => draftOf(`new.${draft}`));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const plan = step === "plan";
  // O texto da tarefa ou da issue aparece inteiro, e o que a pessoa já mudou nele continua valendo.
  useEffect(() => {
    if (!seed || text) return;
    let on = true;
    harnessApi.requestText(seed).then((t) => on && setText((old) => old || t), (e) => on && setError(String(e)));
    return () => void (on = false);
  }, []);
  const label = plan ? tr.harness.improvementLabel : step === "description" ? tr.harness.ideaLabel : tr.harness.extraLabel;

  async function start() {
    if (busy || (plan && !text.trim())) return;
    setBusy(true);
    setError("");
    try {
      const id = await harnessApi.start(project, step, text, seed);
      keepDraft(`new.${draft}`, "");
      started(id);
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  return (
    <div className="hn-begin">
      <label>
        <span>{label}</span>
        <textarea
          autoFocus
          className="hn-field"
          rows={seed ? 11 : plan ? 5 : 3}
          placeholder={plan ? tr.harness.improvementPlaceholder : step === "description" ? tr.harness.ideaPlaceholder : undefined}
          value={text}
          onChange={(e) => {
            setText(e.target.value);
            keepDraft(`new.${draft}`, e.target.value);
          }}
        />
      </label>
      {seed?.issue && <p className="small">{tr.harness.fromIssue(seed.issue.number)}</p>}
      <p className="small muted">{plan && `${tr.harness.improvementHint} `}{tr.harness.accountNote}</p>
      {error && <div role="alert" className="error small wrap">{error}</div>}
      <div className="hn-send">
        <button type="button" className="primary" disabled={busy || (plan && !text.trim())} onClick={() => void start()}>
          {busy && <span className="spinner" />}
          {busy ? tr.harness.starting : plan ? tr.harness.plan : tr.harness.startStep(tr.harness.stepName(step))}
        </button>
        <button type="button" disabled={busy} onClick={cancel}>{tr.common.cancel}</button>
      </div>
    </div>
  );
}

function Setup({ project, version, changed, goTerminals }: { project: number; version: string; changed: () => void; goTerminals: () => void }) {
  const [items, setItems] = useState<SetupItem[] | null>(null);
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState("");
  const turn = useRef(0);

  const check = useCallback(async () => {
    const mine = ++turn.current;
    setChecking(true);
    try {
      const list = await harnessApi.setup(project);
      if (mine === turn.current) setItems(list);
    } catch (e) {
      if (mine === turn.current) setError(String(e));
    } finally {
      if (mine === turn.current) setChecking(false);
    }
  }, [project]);
  useEffect(() => {
    void check();
  }, [check]);

  async function install() {
    setInstalling(true);
    setError("");
    try {
      await harnessApi.install();
      changed();
      await check();
    } catch (e) {
      setError(String(e));
    } finally {
      setInstalling(false);
    }
  }

  return (
    <>
      <section className="hn-block">
        <div className="hn-block-head">
          <div className="grow">
            <h2>{tr.harness.setupTitle}</h2>
            <p className="small muted">{tr.harness.setupText}</p>
          </div>
          <button type="button" disabled={checking || installing} onClick={() => { setError(""); void check(); }}>
            <IconRefresh size={14} />
            {checking ? tr.harness.checking : tr.harness.checkAgain}
          </button>
        </div>
        {error && <div role="alert" className="error small wrap">{error}</div>}
        {!items && checking && <div className="row muted small hn-pad"><span className="spinner" />{tr.harness.checking}</div>}
        <ul className="hn-setup">
          {items?.map((i) => (
            <SetupRow key={i.id} name={i.name} check={i.check}>
              {i.id === "plugin" && i.check.state !== "ok" && (
                <button type="button" className="primary" disabled={installing || checking} onClick={() => void install()}>
                  {installing ? <span className="spinner" /> : <IconDownload size={14} />}
                  {installing ? tr.harness.downloading : tr.harness.download(version)}
                </button>
              )}
            </SetupRow>
          ))}
        </ul>
      </section>
      <section className="hn-block">
        <div className="hn-block-head">
          <div className="grow">
            <h2>{tr.harness.alsoClaude}</h2>
            <p className="small muted">{tr.harness.alsoClaudeText}</p>
          </div>
          <button
            type="button"
            onClick={() => {
              openTerminal({ projectId: project, title: "bc-harness", shell: "default", command: "claude plugin marketplace add beerandcodeteam/beer-and-code-harness && claude plugin install bc-harness@beer-and-code" });
              goTerminals();
            }}
          >
            <IconTerminal size={14} />
            {tr.harness.install}
          </button>
        </div>
      </section>
    </>
  );
}

function SetupRow({ name, check, children }: { name: string; check: Check; children: React.ReactNode }) {
  const label = { ok: tr.start.stateOk, optional: tr.start.stateOptional, attention: tr.start.stateAttention }[check.state];
  return (
    <li className={`doctor-row is-${check.state}`}>
      <span className="doctor-icon" aria-hidden="true">
        {check.state === "ok" ? <IconCheck size={15} /> : check.state === "attention" ? <IconAlert size={15} /> : <span className="dot none" />}
      </span>
      <div className="doctor-what">
        <div className="doctor-line">
          <strong>{name}</strong>
          <span className="small muted wrap">{check.text}</span>
          <span className="doctor-state small">{label}</span>
        </div>
        {check.fix && <p className="small">{check.fix}</p>}
        {check.command && <Command text={check.command} />}
        {check.detail && <code className="doctor-detail">{check.detail}</code>}
        {children && <div className="row">{children}</div>}
      </div>
    </li>
  );
}
