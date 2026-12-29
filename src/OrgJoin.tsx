// "Entrar no time": o que falta em cada projeto neste computador. Cada ação é um clique da pessoa.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, type Project } from "./api";
import { Code } from "./ConfigParts";
import ConfigPull from "./ConfigPull";
import { configsApi, type ConfigOverview, type ConfigSummary } from "./configs";
import { IconAlert, IconCheck, IconDownload, IconEye, IconHammer, IconPlay, IconPlug } from "./Icons";
import { kitRows, libraryApi, type Job, type LocalLibrary } from "./library";
import { Dialog, InstallDialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import type { OrgProps } from "./OrgPeople";
import { LinkDialog } from "./OrgProjects";
import { CloneDialog, CloneProgress, startClone, useCloneJob } from "./Repos";
import { orgApi, type Local, type OrgStatus, type TeamProject } from "./org";
import { setupView, useSetupVersion } from "./setup";
import { workApi, type Containers, type EnvFileState, type EnvPlan, type JoinEntry } from "./work";
import { tr } from "./i18n";

type Props = OrgProps & { projects: Project[]; local: Local[]; setStatus: (s: OrgStatus) => void; openProject: (id: number) => void; /** Abre o preparo do ambiente de uma pasta daqui. */ setUp: (id: number) => void; changed: () => void; onError: (text: string) => void; /** O projeto a mostrar aberto ao entrar. */ start?: string };
type Opened =
  | { kind: "clone" | "link" | "containers" | "configs"; project: TeamProject }
  | { kind: "env"; project: TeamProject; file: EnvFileState }
  | { kind: "install"; jobs: Job[]; folder: number | null };

export default function OrgJoin(props: Props) {
  const { view, projects, local, onError } = props;
  const [entries, setEntries] = useState<JoinEntry[] | null>(null);
  const [configs, setConfigs] = useState<ConfigOverview | null>(null);
  const [skills, setSkills] = useState<LocalLibrary | null>(null);
  const [opened, setOpened] = useState<Opened | null>(null);
  const clone = useCloneJob();
  const ready = !!view.work;
  // O preparo roda fora desta tela: o que ele concluiu aparece aqui.
  useSetupVersion();
  const setups = (entries ?? []).map((e) => { const v = e.local === null ? undefined : setupView(e.local); return `${v?.hash}:${v?.run?.status}`; }).join();

  const reload = useCallback(() => {
    if (!ready) return;
    workApi.join().then(setEntries, (e) => onError(String(e)));
    if (view.skills) libraryApi.local().then(setSkills, () => {});
    if (view.configs) configsApi.overview().then(setConfigs, (e) => onError(String(e)));
  }, [ready, view.skills, view.configs, onError]);
  useEffect(reload, [reload, view.work, projects, local, setups]);

  if (!ready) return <div className="banner warning small"><span className="grow">{tr.work.needsUpdate}</span></div>;
  if (view.projects.length === 0) return <div className="empty"><p className="muted">{tr.work.joinEmpty}</p></div>;
  if (!entries) return <div className="muted">{tr.common.loading}</div>;

  const done = () => { setOpened(null); props.changed(); reload(); };
  const mark = (project: string, step: string, on: boolean) => void workApi.mark(project, step, on).then(reload, (e) => onError(String(e)));
  const link = (project: string, id: number, force: boolean) => orgApi.link(project, id, force).then(done, (e) => onError(String(e)));
  const list = view.projects.flatMap((p) => {
    const e = entries.find((x) => x.project === p.id);
    return e ? [{ p, e }] : [];
  });
  const active = list.filter(({ e }) => !e.done.includes("hidden"));
  const skipped = list.filter(({ e }) => e.done.includes("hidden"));

  return (
    <div className="stack">
      <p className="muted small org-p lib-help">{tr.work.joinHelp}</p>
      {clone && <CloneProgress job={clone} openProject={props.openProject} />}
      {active.map(({ p, e }) => (
        <ProjectCard key={p.id} {...props} project={p} entry={e} skills={skills} configs={configs?.projects.find((c) => c.project === p.id)} code={configs?.code ?? ""} vault={configs?.vault ?? ""} reload={reload} cloning={!!clone?.running} open={setOpened} mark={(step, on) => mark(p.id, step, on)} link={(id) => void link(p.id, id, false)} />
      ))}
      {skipped.length > 0 && (
        <details className="work-skipped">
          <summary className="muted small">{tr.work.joinSkipped(skipped.length)}</summary>
          <ul className="lib-list">
            {skipped.map(({ p }) => (
              <li key={p.id} className="row">
                <span className="grow">{p.name}</span>
                <button type="button" className="ghost" onClick={() => mark(p.id, "hidden", false)}>{tr.work.joinBack}</button>
              </li>
            ))}
          </ul>
        </details>
      )}

      {opened?.kind === "clone" && (() => {
        const { project } = opened;
        const address = entries.find((e) => e.project === project.id)?.address ?? "";
        return (
          <CloneDialog
            repo={{ owner: project.repo_key.split("/").slice(1, -1).join("/"), name: project.repo_key.split("/").pop()! }}
            address={address}
            projects={projects}
            close={() => setOpened(null)}
            confirm={(request) => {
              setOpened(null);
              void startClone({ ...request, url: address }, (result) => {
                // Clonado daqui: já fica ligado.
                const linked = result.project === null ? Promise.resolve() : orgApi.link(project.id, result.project, true);
                void linked.catch(() => {}).then(done);
              });
            }}
          />
        );
      })()}
      {opened?.kind === "link" && (
        <LinkDialog project={opened.project} projects={projects} matches={local.find((l) => l.project === opened.project.id)?.matches ?? []} close={() => setOpened(null)} link={(id, force) => void link(opened.project.id, id, force)} />
      )}
      {opened?.kind === "env" && <EnvDialog project={opened.project.id} file={opened.file} close={(changed) => (changed ? done() : setOpened(null))} />}
      {opened?.kind === "configs" && (
        <ConfigPull view={view} project={opened.project.id} close={(changed) => (changed ? done() : setOpened(null))} same={(number) => { mark(opened.project.id, `config:${number}`, true); setOpened(null); }} />
      )}
      {opened?.kind === "containers" && <ContainersDialog project={opened.project} close={(started) => { if (started) mark(opened.project.id, "containers", true); if (started) done(); else setOpened(null); }} />}
      {opened?.kind === "install" && skills && <InstallDialog jobs={opened.jobs} folder={opened.folder} targets={skills.targets} close={(changed) => { setOpened(null); if (changed) reload(); }} />}
    </div>
  );
}

type Step = { id: string; title: string; ok: boolean; body: ReactNode };

function ProjectCard(p: Props & { project: TeamProject; entry: JoinEntry; skills: LocalLibrary | null; configs?: ConfigSummary; code: string; vault: string; reload: () => void; cloning: boolean; open: (o: Opened) => void; mark: (step: string, on: boolean) => void; link: (id: number) => void }) {
  const { project, entry, view, projects } = p;
  const [expanded, setExpanded] = useState<boolean | null>(p.start === project.id ? true : null);
  const card = useRef<HTMLElement>(null);
  useEffect(() => {
    if (p.start === project.id) card.current?.scrollIntoView({ block: "start" });
  }, [p.start, project.id]);
  const here = entry.local !== null && !entry.differs;
  const mine = projects.find((x) => x.id === entry.local);
  const match = p.local.find((l) => l.project === project.id)?.matches.find((id) => id !== entry.local);
  const nameOf = (id: number) => projects.find((x) => x.id === id)?.name ?? "?";
  const rows = useMemo(() => (view.skills && p.skills ? kitRows(view.skills, p.skills.here, project.id, here ? entry.local : null).filter((r) => r.state !== "unavailable") : []), [view.skills, p.skills, project.id, here, entry.local]);
  const todo = rows.filter((r) => r.state !== "ok");
  const marked = (step: string) => entry.done.includes(step);
  const Mark = ({ step }: { step: string }) => (
    <button type="button" className="ghost" onClick={() => p.mark(step, !marked(step))}>{marked(step) ? tr.work.markUndone : tr.work.markDone}</button>
  );

  const steps: Step[] = [{
    id: "folder", title: tr.work.stepFolder, ok: here,
    body: here ? <p className="muted small wrap">{tr.work.stepFolderHere(entry.path)}</p> : (
      <>
        {entry.differs && <p className="small lib-warn">{tr.work.stepFolderOther}</p>}
        {entry.address ? (
          <>
            <p className="muted small">{tr.work.stepFolderText}</p>
            <code className="work-address">{entry.address}</code>
          </>
        ) : <p className="small danger-text">{tr.work.badAddress} {entry.problem}</p>}
        <div className="row work-actions">
          {match !== undefined && <button type="button" className="primary" onClick={() => p.link(match)}><IconPlug size={14} />{tr.work.linkTo(nameOf(match))}</button>}
          {entry.address && <button type="button" className={match === undefined ? "primary" : ""} disabled={p.cloning} onClick={() => p.open({ kind: "clone", project })}><IconDownload size={14} />{tr.work.clone}</button>}
          {projects.length > 0 && <button type="button" className="ghost" onClick={() => p.open({ kind: "link", project })}>{tr.work.linkOther}</button>}
        </div>
      </>
    ),
  }];
  const settings = p.configs;
  if (settings && settings.number > 0) {
    const ok = marked(`config:${settings.number}`);
    steps.push({ id: "configs", title: tr.configs.step, ok, body: <Settings {...p} settings={settings} here={here} ok={ok} older={entry.done.some((d) => d.startsWith("config:"))} mark={<Mark step={`config:${settings.number}`} />} /> });
  }
  if (here && entry.files.length > 0) {
    const ok = entry.files.every((f) => !f.problem && f.missing.length === 0 && f.exists);
    steps.push({
      id: "env", title: tr.work.stepEnv, ok: ok || marked("env"),
      body: (
        <>
          <p className="muted small">{tr.work.stepEnvText}</p>
          <ul className="lib-list">
            {entry.files.map((f) => (
              <li key={f.file} className="row">
                <div className="grow small">
                  <code>{f.file}</code>{" "}
                  <span className={f.problem || f.missing.length || !f.exists ? "lib-warn" : "lib-new"}>
                    {f.problem || [!f.exists && tr.work.envAbsent, f.missing.length > 0 && tr.work.envMissing(f.missing.length)].filter(Boolean).join(", ") || tr.work.envReady}
                  </span>
                </div>
                {!f.problem && (f.missing.length > 0 || !f.exists) && <button type="button" onClick={() => p.open({ kind: "env", project, file: f })}>{tr.work.envFill}</button>}
              </li>
            ))}
          </ul>
          {!ok && <div className="row work-actions"><Mark step="env" /></div>}
        </>
      ),
    });
  }
  // Sem Docker no projeto, o passo não existe. Com uma receita que já sobe os containers, sobraria.
  if (here && entry.docker && !(entry.setup?.containers && !entry.setup.problem)) {
    const up = !!mine?.services.length && mine.services.every((s) => s.state === "running");
    steps.push({
      id: "containers", title: tr.work.stepContainers, ok: up || marked("containers"),
      body: up ? <p className="muted small">{tr.work.containersUp}</p> : (
        <>
          <p className="muted small">{tr.work.stepContainersText}</p>
          <div className="row work-actions">
            <button type="button" onClick={() => p.open({ kind: "containers", project })}><IconEye size={14} />{tr.work.containersSee}</button>
            <Mark step="containers" />
          </div>
        </>
      ),
    });
  }
  const setup = entry.setup;
  if (setup) {
    const live = here && !!setupView(entry.local!)?.live;
    const ok = !setup.problem && (setup.state === "done" || marked(setup.id));
    steps.push({
      id: "setup", title: tr.setup.title, ok,
      body: setup.problem ? <p className="small lib-warn">{setup.problem}</p> : (
        <>
          <p className="muted small">{!here ? tr.setup.joinNeedsFolder : live ? tr.setup.running : setup.state === "done" ? tr.setup.joinDone : setup.state === "started" ? tr.setup.joinStarted : setup.state === "changed" ? tr.setup.joinChanged : tr.setup.joinText(setup.steps)}</p>
          {here && (
            <div className="row work-actions">
              <button type="button" className={ok ? "ghost" : ""} onClick={() => p.setUp(entry.local!)}><IconHammer size={14} />{live ? tr.setup.joinFollow : ok ? tr.setup.joinAgain : setup.state === "started" ? tr.setup.joinContinue : tr.setup.joinSee}</button>
              {setup.state !== "done" && !live && <Mark step={setup.id} />}
            </div>
          )}
        </>
      ),
    });
  }
  if (rows.length > 0) {
    steps.push({
      id: "kit", title: tr.work.stepKit, ok: todo.length === 0 || marked("kit"),
      body: todo.length === 0 ? <p className="muted small">{tr.work.stepKitReady}</p> : (
        <>
          <p className="muted small">{tr.work.stepKitMissing(todo.length)}</p>
          <div className="row work-actions">
            <button type="button" onClick={() => p.open({ kind: "install", folder: here ? entry.local : null, jobs: todo.map((r) => ({ version: r.version.id, roots: r.places.length ? r.places.map((h) => h.root_id) : null })) })}>{tr.work.stepKitInstall}</button>
            <Mark step="kit" />
          </div>
        </>
      ),
    });
  }
  if (entry.steps.length > 0) {
    steps.push({
      id: "first", title: tr.work.stepFirst, ok: entry.steps.every((s) => marked(s.id)),
      body: (
        <ul className="work-todo">
          {entry.steps.map((s, i) => (
            <li key={`${s.id}:${i}`}>
              <label className="check">
                <input type="checkbox" checked={marked(s.id)} onChange={(e) => p.mark(s.id, e.target.checked)} />
                <span>{s.text}</span>
              </label>
            </li>
          ))}
        </ul>
      ),
    });
  }
  const count = steps.filter((s) => s.ok).length;
  const all = count === steps.length;
  const show = expanded ?? !all;

  return (
    <section ref={card} className="card work-project">
      <div className="row between">
        <div className="row">
          <strong className="card-title">{project.name}</strong>
          <span className={"small " + (all ? "lib-new" : "muted")}>{all ? <><IconCheck size={12} /> {tr.work.joinReady}</> : tr.work.joinProgress(count, steps.length)}</span>
        </div>
        <div className="row">
          {here && <button type="button" className="ghost" onClick={() => p.openProject(entry.local!)}>{tr.org.openProject}</button>}
          {!here && <button type="button" className="ghost" onClick={() => p.mark("hidden", true)}>{tr.work.joinSkip}</button>}
          {all && <button type="button" className="ghost" aria-expanded={show} onClick={() => setExpanded(!show)}>{show ? tr.work.joinHide : tr.work.joinShow}</button>}
        </div>
      </div>
      {show && (
        <ol className="org-steps">
          {steps.map((s, i) => (
            <li key={s.id} className={"org-step " + (s.ok ? "is-ok" : "is-todo")}>
              <span className="step-n">{s.ok ? <IconCheck size={13} /> : i + 1}</span>
              <div className="stack grow">
                <strong>{s.title}</strong>
                {s.body}
              </div>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

/** O passo das configurações da equipe: pedir, esperar, gravar. */
function Settings({ view, project, settings, code, vault, here, ok, older, mark, open, reload, setStatus, onError }: Props & { project: TeamProject; settings: ConfigSummary; code: string; vault: string; here: boolean; ok: boolean; older: boolean; mark: ReactNode; open: (o: Opened) => void; reload: () => void }) {
  const [busy, setBusy] = useState(false);
  async function run(work: () => Promise<void>) {
    setBusy(true);
    try {
      await work();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }
  const own = settings.requests.find((r) => r.here);
  const undo = () => run(async () => {
    const left = (await configsApi.undo(project.id)).filter((w) => w.error);
    if (left.length) onError(left.map((w) => tr.configs.undoLeft(w.path, w.error)).join("\n"));
    else notify(tr.configs.undone, undefined, "success");
    reload();
  });
  return (
    <>
      {vault && !ok && <p className="small lib-warn">{vault}</p>}
      {!(vault && settings.mine === "none") && <p className="muted small">
        {ok ? tr.configs.stepDone(settings.number) : settings.mine === "requested" ? tr.configs.stepWaiting(view.members.find((m) => m.user_id === settings.author)?.name ?? "") : [older && tr.configs.stepNew(settings.number), settings.mine === "released" ? tr.configs.stepReady : tr.configs.stepText].filter(Boolean).join(" ")}
      </p>}
      {!ok && settings.mine === "requested" && <><Code code={code} /><p className="muted small">{tr.configs.stepMeanwhile}</p></>}
      {settings.mine === "released" && !here && <p className="muted small">{tr.configs.stepNeedsFolder}</p>}
      <div className="row work-actions">
        {settings.mine === "none" && !vault && <button type="button" disabled={busy} onClick={() => void run(async () => setStatus(await configsApi.request(project.id)))}>{busy ? tr.configs.asking : tr.configs.ask}</button>}
        {settings.mine === "requested" && own && <button type="button" className="ghost" disabled={busy} onClick={() => void run(async () => setStatus(await configsApi.revoke(project.id, own.device)))}>{tr.configs.cancelAsk}</button>}
        {settings.mine === "released" && here && <button type="button" className={ok ? "ghost" : ""} disabled={busy} onClick={() => open({ kind: "configs", project })}><IconEye size={14} />{ok ? tr.configs.openAgain : tr.configs.open}</button>}
        {settings.undo.length > 0 && here && <button type="button" className="ghost" disabled={busy} onClick={() => window.confirm(tr.configs.undoConfirm(settings.undo.join(", "))) && void undo()}>{tr.configs.undo}</button>}
        {mark}
      </div>
    </>
  );
}

export function GitWarning({ file, git }: { file: string; git: EnvFileState["git"] }) {
  if (git !== "exposed" && git !== "tracked") return null;
  return <div className="banner warning small"><IconAlert size={14} /><span className="grow">{git === "exposed" ? tr.work.gitExposed(file) : tr.work.gitTracked(file)}</span></div>;
}

function EnvDialog({ project, file, close }: { project: string; file: EnvFileState; close: (changed: boolean) => void }) {
  const [values, setValues] = useState<Record<string, string>>(() => Object.fromEntries(file.missing.map((m) => [m.name, m.default])));
  const [shown, setShown] = useState(false);
  const [plan, setPlan] = useState<EnvPlan | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const typed = file.missing.map((m) => ({ name: m.name, value: values[m.name] ?? "" })).filter((v) => v.value !== "");

  async function run(work: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
      setPlan(null);
    } finally {
      setBusy(false);
    }
  }
  const mask = (text: string, name: string) => (shown ? text : `${name}=••••••`);

  return (
    <Dialog title={tr.work.fillTitle(file.file)} busy={busy} close={() => close(false)}>
      <p className="muted small org-p">{tr.work.fillText}</p>
      {!file.exists && <p className="muted small org-p">{file.example ? tr.work.fillFrom(file.example) : tr.work.fillNew}</p>}
      <GitWarning file={file.file} git={file.git} />
      {error && <div className="banner danger small" role="alert">{error}</div>}
      <div className="row end"><button type="button" className="ghost" onClick={() => setShown(!shown)}>{shown ? tr.work.hideValues : tr.work.showValues}</button></div>
      {!plan ? (
        <form className="stack work-env" onSubmit={(e) => { e.preventDefault(); void run(async () => setPlan(await workApi.envPlan(project, file.file, typed))); }}>
          {file.missing.map((m, i) => (
            <label key={m.name}>
              <code>{m.name}</code>
              {m.note && <span className="muted small">{m.note}</span>}
              <input autoFocus={i === 0} className="mono" type={shown ? "text" : "password"} autoComplete="off" spellCheck={false} value={values[m.name] ?? ""} onChange={(e) => setValues({ ...values, [m.name]: e.target.value })} />
            </label>
          ))}
          <div className="row end">
            <button type="button" onClick={() => close(false)}>{tr.common.cancel}</button>
            <button type="submit" className="primary" disabled={busy}>{tr.work.seePreview}</button>
          </div>
        </form>
      ) : (
        <>
          <strong className="small">{tr.work.previewLines}: <code>{plan.file}</code></strong>
          {plan.lines.length === 0 && <p className="muted small org-p">{tr.work.previewNothing}</p>}
          {plan.lines.length > 0 && (
            <ul className="lib-list">
              {plan.lines.map((l) => <li key={l.name} className="row"><code className="grow">{mask(l.text, l.name)}</code>{!plan.creates && <span className="muted small">{l.how === "new" ? tr.work.lineNew : tr.work.lineFilled}</span>}</li>)}
            </ul>
          )}
          {plan.kept.length > 0 && <p className="muted small org-p">{tr.work.previewKept(plan.kept.join(", "))}</p>}
          <div className="row end">
            <button type="button" disabled={busy} onClick={() => setPlan(null)}>{tr.common.back}</button>
            <button type="button" className="primary" disabled={busy || (plan.lines.length === 0 && !plan.creates)} onClick={() => void run(async () => {
              await workApi.envWrite(project, file.file, typed, plan.token);
              notify(tr.work.fileWritten(file.file), undefined, "success");
              close(true);
            })}>{busy ? tr.common.saving : tr.work.writeFile}</button>
          </div>
        </>
      )}
    </Dialog>
  );
}

function ContainersDialog({ project, close }: { project: TeamProject; close: (started: boolean) => void }) {
  const [plan, setPlan] = useState<Containers | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    workApi.containers(project.id).then((c) => live && setPlan(c), (e) => live && setError(String(e)));
    return () => { live = false; };
  }, [project.id]);

  async function start(c: Containers) {
    setBusy(true);
    setError("");
    try {
      const conflicts = await api.up(c.local, null);
      if (conflicts.length === 0) return close(true);
      setError(tr.work.runConflict([...new Set(conflicts.map((x) => x.port))].join(", ")));
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }

  return (
    <Dialog title={tr.work.runTitle(project.name)} busy={busy} close={() => close(false)}>
      <div className="banner warning small"><IconAlert size={14} /><span className="grow">{tr.work.runText}</span></div>
      {error && <div className="banner danger small" role="alert"><pre className="wrap">{error}</pre></div>}
      {!plan && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {plan && (
        <>
          <dl className="org-facts small">
            <dt>{tr.work.runWhere}</dt><dd><code>{plan.command}</code></dd>
            <dt>{tr.work.runFolder}</dt><dd><code>{plan.folder}</code></dd>
          </dl>
          <strong className="small">{tr.work.runServices}</strong>
          <ul className="lib-list">
            {plan.services.map((s) => (
              <li key={s.name} className="small"><strong>{s.name}</strong> <span className="muted">{s.image ? <code>{s.image}</code> : tr.work.runBuild}{s.ports.length > 0 && `, ${tr.work.runPorts(s.ports.join(", "))}`}</span></li>
            ))}
          </ul>
          {plan.files.map(([name, text]) => (
            <details key={name} className="lib-file">
              <summary><code>{name}</code></summary>
              <pre className="lib-text">{text}</pre>
            </details>
          ))}
        </>
      )}
      <div className="row end">
        <button type="button" disabled={busy} onClick={() => close(false)}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy || !plan} onClick={() => plan && void start(plan)}><IconPlay size={14} />{busy ? tr.work.running : tr.work.runNow}</button>
      </div>
    </Dialog>
  );
}
