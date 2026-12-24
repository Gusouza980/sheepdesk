// Ler, publicar, instalar e gravar: tudo passa por uma prévia com os arquivos inteiros.
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { AI_NAME, agentSkills, bytes, joinNames, type AgentSkill, type AiId, type SkillTarget } from "./agentSkills";
import DiffView from "./DiffView";
import { parseDiff } from "./diff";
import { IconAlert } from "./Icons";
import {
  latest, libraryApi, managesScope, scopeName,
  type FileReview, type ItemPlan, type Job, type LibrarySkill, type Place, type PublishPlan, type RulesFile, type RulesPlan, type SkillVersion, type VersionReview,
} from "./library";
import { notify } from "./notifications";
import type { Action, OrgStatus, View } from "./org";
import { tr } from "./i18n";

export function Dialog({ title, busy, close, children }: { title: string; busy: boolean; close: () => void; children: ReactNode }) {
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) close();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [busy, close]);
  return (
    <div className="overlay">
      <div className="modal wide lib-modal" role="dialog" aria-modal="true" aria-label={title}>
        <h2>{title}</h2>
        {children}
      </div>
    </div>
  );
}

const RISKY = ["script", "commands", "binary"];
const lines = (f: FileReview) => (f.diff ?? f.text ?? "").split("\n").length;

/** Todos os arquivos, com o que pode executar primeiro e já aberto. */
export function FileList({ files, note }: { files: FileReview[]; note?: string }) {
  const starts = (f: FileReview) => f.state !== "same" && f.state !== "removed" && (f.path === "SKILL.md" || f.state === "changed" || f.flags.some((x) => RISKY.includes(x))) && lines(f) <= 400;
  const [open, setOpen] = useState(() => new Set(files.filter(starts).map((f) => f.path)));
  const all = open.size === files.length;
  return (
    <div className="lib-files">
      <div className="row between">
        <strong className="small">{tr.library.files(files.length)}{note && <span className="muted"> · {note}</span>}</strong>
        <button type="button" className="ghost" onClick={() => setOpen(new Set(all ? [] : files.map((f) => f.path)))}>{all ? tr.library.closeAll : tr.library.openAll}</button>
      </div>
      {files.map((f) => (
        <details
          key={f.path}
          className={"lib-file" + (f.flags.some((x) => RISKY.includes(x)) ? " is-risky" : "")}
          open={open.has(f.path)}
          onToggle={(e) => {
            const now = e.currentTarget.open;
            setOpen((prev) => {
              if (prev.has(f.path) === now) return prev;
              const next = new Set(prev);
              if (now) next.add(f.path);
              else next.delete(f.path);
              return next;
            });
          }}
        >
          <summary>
            <code>{f.path}</code>
            {f.flags.map((x) => <span key={x} className={"tag " + (x === "script" || x === "commands" ? "warn" : x === "hidden" || x === "binary" ? "team-bad" : "")} title={tr.library[`flagText_${x}`]}>{tr.library[`flag_${x}`]}</span>)}
            <span className="grow" />
            <span className={"small lib-" + f.state}>{tr.library[`stateFile_${f.state}`]}</span>
            <span className="muted small">{bytes(f.size)}</span>
          </summary>
          {open.has(f.path) && <Content file={f} />}
        </details>
      ))}
      <p className="muted small org-p">{tr.library.flagsHelp}</p>
    </div>
  );
}

function Content({ file }: { file: FileReview }) {
  const parsed = useMemo(() => (file.diff ? parseDiff(file.diff, file.path) : null), [file]);
  if (parsed?.hunks.length) return <div className="wrap-lines lib-diff"><DiffView parsed={parsed} split={false} /></div>;
  if (file.text === null) return <p className="muted small org-p lib-text">{tr.library.binaryFile(file.sha256)}</p>;
  return (
    <>
      {file.diff && <p className="muted small org-p lib-text">{file.diff}</p>}
      <pre className="lib-text" tabIndex={0}>{file.text}</pre>
    </>
  );
}

const Problem = ({ text }: { text: string }) => (text ? <div className="banner danger small" role="alert"><span className="wrap">{text}</span></div> : null);

function Check({ on, set, children }: { on: boolean; set: (on: boolean) => void; children: ReactNode }) {
  return (
    <label className="lib-check">
      <input type="checkbox" checked={on} onChange={(e) => set(e.target.checked)} />
      <span>{children}</span>
    </label>
  );
}

const Preparing = () => <p className="muted small org-p"><span className="spinner" /> {tr.library.preparing}</p>;

/** Ler uma versão e, para quem decide, aprovar ou recusar o que foi lido. */
export function ReviewDialog({ skill, version, busy, attempt, close }: { skill: LibrarySkill; version: SkillVersion; busy: boolean; attempt: (action: Action) => Promise<string>; close: () => void }) {
  const [review, setReview] = useState<VersionReview | null>(null);
  const [failed, setFailed] = useState("");
  const [read, setRead] = useState(false);
  const [reason, setReason] = useState("");
  const decides = version.status === "pending" && skill.manages;

  useEffect(() => {
    libraryApi.review(version.id).then(setReview, (e) => setFailed(String(e)));
  }, [version.id]);

  async function decide(approve: boolean) {
    if (!review) return;
    const error = await attempt({ kind: "decide_skill", version: version.id, hash: review.hash, approve, reason });
    setFailed(error);
    if (!error) close();
  }
  return (
    <Dialog title={`${skill.name}, ${tr.library.version(version.number)}`} busy={busy} close={close}>
      {decides && <p className="muted small org-p">{tr.library.waitingYou}</p>}
      {version.changelog && <p className="org-p wrap">{version.changelog}</p>}
      {!review && !failed && <Preparing />}
      {review && <FileList files={review.files} note={review.against ? tr.library.comparedTo(review.against) : undefined} />}
      {decides && review && (
        <>
          {version.runs_code && <Check on={read} set={setRead}>{tr.library.readAll}</Check>}
          <label className="sk-field">
            {tr.library.reasonLabel}
            <input value={reason} maxLength={300} onChange={(e) => setReason(e.target.value)} />
          </label>
        </>
      )}
      <Problem text={failed} />
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={close}>{decides ? tr.common.cancel : tr.common.close}</button>
        {decides && (
          <>
            <button type="button" className="stop" disabled={busy || !review} onClick={() => void decide(false)}>{tr.library.reject}</button>
            <button type="button" className="primary" disabled={busy || !review || (version.runs_code && !read)} onClick={() => void decide(true)}>{tr.library.approve}</button>
          </>
        )}
      </div>
    </Dialog>
  );
}

/** Retirar uma versão: ninguém mais instala, e quem já tem é avisado. */
export function WithdrawDialog({ skill, version, busy, attempt, close }: { skill: LibrarySkill; version: SkillVersion; busy: boolean; attempt: (action: Action) => Promise<string>; close: () => void }) {
  const [reason, setReason] = useState("");
  const [failed, setFailed] = useState("");
  async function withdraw() {
    const error = await attempt({ kind: "withdraw_skill", version: version.id, reason: reason.trim() });
    setFailed(error);
    if (!error) close();
  }
  return (
    <Dialog title={tr.library.withdrawTitle(skill.name, version.number)} busy={busy} close={close}>
      <p className="org-p">{tr.library.withdrawText}</p>
      <label className="sk-field">
        {tr.library.reasonLabel}
        <input autoFocus value={reason} maxLength={300} onChange={(e) => setReason(e.target.value)} />
      </label>
      <Problem text={failed} />
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={close}>{tr.common.cancel}</button>
        <button type="button" className="stop" disabled={busy} onClick={() => void withdraw()}>{tr.library.withdraw}</button>
      </div>
    </Dialog>
  );
}

const REMEMBER = "library-ais";
const NEEDS_OK = ["modified", "other", "link"];
const at = (version: string, root: string) => `${version} ${root}`;

/**
 * Instalar ou atualizar uma ou várias skills. O que já tem lugar definido é atualizado onde está; o
 * resto vai para onde a pessoa escolher.
 */
export function InstallDialog({ jobs, targets, folder, updating, close }: { jobs: Job[]; targets: SkillTarget[]; folder?: number | null; updating?: boolean; close: (changed: boolean) => void }) {
  const choose = jobs.some((j) => !j.roots);
  const places = useMemo(() => [...new Map(targets.map((t) => [t.place, t])).values()], [targets]);
  const [place, setPlace] = useState(() => (places.find((p) => folder != null && p.project_id === folder) ?? places[0])?.place ?? "");
  const [ais, setAis] = useState<AiId[]>(() => {
    const saved = (localStorage.getItem(REMEMBER) ?? "claude").split(",") as AiId[];
    return saved.filter((a) => targets.some((t) => t.ai === a));
  });
  const here = targets.filter((t) => t.place === place);
  const chosen = here.filter((t) => ais.includes(t.ai)).map((t) => t.root_id).join("\n");
  const [plans, setPlans] = useState<ItemPlan[] | null>(null);
  const [failed, setFailed] = useState("");
  const [read, setRead] = useState(false);
  const [replace, setReplace] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [bad, setBad] = useState("");
  // Depois de uma falha parcial a prévia é refeita: o que entrou some da lista.
  const [round, setRound] = useState(0);

  useEffect(() => {
    let live = true;
    setPlans(null);
    setFailed("");
    setRead(false);
    setReplace(new Set());
    const picked = chosen ? chosen.split("\n") : [];
    const open = jobs.filter((j) => !j.roots).map((j) => j.version);
    (async () => {
      const out: ItemPlan[] = [];
      for (const j of jobs) if (j.roots) out.push(...(await libraryApi.installPlan([j.version], j.roots)));
      if (open.length && picked.length) out.push(...(await libraryApi.installPlan(open, picked)));
      return out;
    })().then((p) => live && setPlans(p), (e) => live && setFailed(String(e)));
    return () => {
      live = false;
    };
  }, [jobs, chosen, round]);

  const work = (plans ?? []).flatMap((p) => p.places.filter((x) => x.state !== "same").map((x) => ({ plan: p, place: x })));
  const ready = work.filter(({ plan, place: x }) => !NEEDS_OK.includes(x.state) || replace.has(at(plan.version, x.root_id)));
  const code = work.some(({ plan }) => plan.runs_code);
  const name = (root: string) => {
    const t = targets.find((x) => x.root_id === root);
    return t ? tr.library.installedAt(AI_NAME[t.ai], t.place) : root;
  };

  async function install() {
    setBusy(true);
    setBad("");
    try {
      if (choose) localStorage.setItem(REMEMBER, ais.join(","));
      const results = await libraryApi.install(ready.map(({ plan, place: x }) => ({ version: plan.version, root_id: x.root_id, token: x.token, overwrite: replace.has(at(plan.version, x.root_id)) })));
      const errors = results.filter((r) => r.error);
      const good = new Set(results.filter((r) => !r.error).map((r) => r.version)).size;
      if (good) notify(tr.library.installed(good), tr.library.installedText, "success");
      if (!errors.length) return close(true);
      setDone(done || good > 0);
      setRound(round + 1);
      setBad(errors.map((r) => tr.library.installFailed(r.name, r.error!)).join("\n"));
    } catch (e) {
      setBad(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog title={updating ? tr.library.updateTitle(jobs.length) : tr.library.installTitle(jobs.length)} busy={busy} close={() => close(done)}>
      {choose && (
        <div className="lib-where">
          <label className="sk-field">
            {tr.library.where}
            <select value={place} disabled={busy} onChange={(e) => setPlace(e.target.value)}>
              {places.map((p) => <option key={p.place} value={p.place}>{p.project_id === null ? p.place : tr.library.scopeProject(p.place)}</option>)}
            </select>
          </label>
          <fieldset className="lib-ais" disabled={busy}>
            <legend>{tr.library.whichAis}</legend>
            {here.map((t) => (
              <Check key={t.root_id} on={ais.includes(t.ai)} set={(on) => setAis(on ? [...ais, t.ai] : ais.filter((a) => a !== t.ai))}>{AI_NAME[t.ai]}</Check>
            ))}
          </fieldset>
          {here.some((t) => t.project_id !== null) && <p className="muted small org-p">{tr.library.whereRepo}</p>}
        </div>
      )}
      {choose && !chosen && <p className="muted small org-p">{tr.library.chooseAi}</p>}
      {!plans && !failed && <Preparing />}
      {plans?.map((p, i) => (
        <section key={p.version + i} className="lib-item">
          <div className="row">
            <strong>{p.name}</strong>
            <span className="muted small">{tr.library.version(p.number)}</span>
            {p.runs_code && <span className="tag warn" title={tr.library.runsCodeText}>{tr.library.runsCode}</span>}
            <span className="grow" />
            <code className="muted small" title={p.hash}>{p.hash.slice(0, 12)}</code>
          </div>
          {p.changes.length > 0 && (
            <div className="small">
              <span className="muted">{tr.library.whatChanged}</span>
              {p.changes.map(([n, text]) => <div key={n} className="wrap">{n}: {text}</div>)}
            </div>
          )}
          <ul className="lib-places small">
            {p.places.map((x) => <PlaceRow key={x.root_id} place={x} name={name(x.root_id)} ai={targets.find((t) => t.root_id === x.root_id)?.ai} on={replace.has(at(p.version, x.root_id))} set={(on) => {
              const next = new Set(replace);
              if (on) next.add(at(p.version, x.root_id));
              else next.delete(at(p.version, x.root_id));
              setReplace(next);
            }} />)}
          </ul>
          {p.reviews.filter((r) => p.places.some((x) => x.base === r.base && x.state !== "same")).map((r) => (
            <div key={r.base}>
              {p.reviews.length > 1 && <div className="small muted">{joinNames(p.places.filter((x) => x.base === r.base).map((x) => name(x.root_id)))}</div>}
              <FileList files={r.files} note={r.files.some((f) => f.state !== "added") ? tr.library.comparedToFolder : undefined} />
            </div>
          ))}
        </section>
      ))}
      {plans && plans.length > 0 && !work.length && <p className="org-p small">{tr.library.nothingToDo}</p>}
      {code && <Check on={read} set={setRead}>{tr.library.readAll}</Check>}
      <Problem text={[bad, failed].filter(Boolean).join("\n")} />
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={() => close(done)}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy || !ready.length || (code && !read)} onClick={() => void install()}>
          {busy ? tr.library.installing : updating ? tr.library.update : tr.library.installN(ready.length || 1)}
        </button>
      </div>
    </Dialog>
  );
}

function PlaceRow({ place, name, ai, on, set }: { place: Place; name: string; ai?: AiId; on: boolean; set: (on: boolean) => void }) {
  const others = place.seen_by.filter((a) => a !== ai).map((a) => AI_NAME[a]);
  const warn = NEEDS_OK.includes(place.state);
  return (
    <li>
      <div>
        <strong>{name}</strong> <span className={warn ? "lib-warn" : "muted"}>{warn && <IconAlert size={12} />} {tr.library[`placeState_${place.state}`]}</span>
      </div>
      <code className="muted">{place.path}</code>
      {others.length > 0 && <div className="muted">{tr.library.alsoSeen(joinNames(others))}</div>}
      {warn && <Check on={on} set={set}>{tr.library.overwrite}</Check>}
    </li>
  );
}

/** Publicar uma skill deste computador. Sem `local`, a pessoa escolhe qual. */
export function PublishDialog({ status, view, local, close }: { status: OrgStatus; view: View; local?: AgentSkill; close: (published?: OrgStatus) => void }) {
  const library = view.skills!;
  const [mine, setMine] = useState<AgentSkill[] | null>(local ? [local] : null);
  const [id, setId] = useState(local?.id ?? "");
  const skill = mine?.find((s) => s.id === id);
  const same = library.skills.filter((s) => s.name === skill?.folder && !s.archived);
  const [picked, setPicked] = useState("");
  const to = picked || (same[0] ? `s:${same[0].id}` : "o:");
  const [kind, target] = [to[0], to.slice(2)];
  const existing = kind === "s" ? same.find((s) => s.id === target) : undefined;
  const [plan, setPlan] = useState<PublishPlan | null>(null);
  const [changelog, setChangelog] = useState("");
  const [checked, setChecked] = useState(false);
  const [failed, setFailed] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (local) return;
    agentSkills.inventory().then((i) => setMine(i.skills.filter((s) => (s.origin === "user" || s.origin === "project") && !s.link?.broken && !s.link?.outside)), (e) => setFailed(String(e)));
  }, [local]);

  useEffect(() => {
    if (!id) return;
    let live = true;
    setPlan(null);
    setChecked(false);
    setFailed("");
    libraryApi.publishPlan(id, existing?.id ?? null).then((p) => live && setPlan(p), (e) => live && setFailed(String(e)));
    return () => {
      live = false;
    };
  }, [id, existing?.id]);

  const [team, project] = [kind === "t" ? target : null, kind === "p" ? target : null];
  const manages = existing ? existing.manages : managesScope(status, view, team, project);
  const waits = !!plan && !manages && (library.approval === "always" || (library.approval === "scripts" && plan.runs_code) || (!!existing && existing.created_by !== status.user_id));
  const blocked = !plan || plan.problems.length > 0 || (plan.suspects.length > 0 && !checked);

  async function send() {
    if (!plan) return;
    setBusy(true);
    setFailed("");
    try {
      const done = await libraryApi.publish({ id, skill: existing?.id ?? null, team, project, changelog: changelog.trim(), hash: plan.hash, checked });
      notify(tr.library.published(plan.name, done.number), done.pending ? tr.library.publishedPending : tr.library.publishedText, "success");
      close(done.status);
    } catch (e) {
      setFailed(String(e));
      setBusy(false);
    }
  }

  return (
    <Dialog title={local ? `${tr.library.publishTitle}: ${local.name}` : tr.library.publishTitle} busy={busy} close={() => close()}>
      {!local && !mine && !failed && <p className="muted small org-p"><span className="spinner" /> {tr.library.readingLocal}</p>}
      {!local && mine?.length === 0 && <p className="muted small org-p">{tr.library.noneLocal}</p>}
      {!local && !!mine?.length && (
        <label className="sk-field">
          {tr.library.whichSkill}
          <select value={id} disabled={busy} onChange={(e) => { setId(e.target.value); setPicked(""); }}>
            <option value="" disabled>{tr.library.chooseSkill}</option>
            {mine.map((s) => <option key={s.id} value={s.id}>{s.name} · {s.path}</option>)}
          </select>
        </label>
      )}
      {skill && (
        <>
          <label className="sk-field">
            {tr.library.to}
            <select value={to} disabled={busy} onChange={(e) => setPicked(e.target.value)}>
              {same.map((s) => <option key={s.id} value={`s:${s.id}`}>{tr.library.newVersionOf(s.name, scopeName(view, s))}</option>)}
              <option value="o:">{tr.library.newIn(tr.team.wholeOrg)}</option>
              {view.teams.map((t) => <option key={t.id} value={`t:${t.id}`}>{tr.library.newIn(tr.library.scopeTeam(t.name))}</option>)}
              {view.projects.map((p) => <option key={p.id} value={`p:${p.id}`}>{tr.library.newIn(tr.library.scopeProject(p.name))}</option>)}
            </select>
          </label>
          <label className="sk-field">
            {existing && latest(existing) ? tr.library.changelog : tr.library.changelogFirst}
            <textarea rows={2} maxLength={600} value={changelog} disabled={busy} placeholder={tr.library.changelogPlaceholder} onChange={(e) => setChangelog(e.target.value)} />
          </label>
          {!plan && !failed && <Preparing />}
        </>
      )}
      {plan && (
        <>
          {plan.problems.map((p) => <Problem key={p} text={p} />)}
          {plan.suspects.length > 0 && (
            <div className="banner warning small lib-suspects">
              <strong>{tr.library.suspects}</strong>
              <span>{tr.library.suspectsText}</span>
              <ul>{plan.suspects.map((s) => <li key={`${s.path}:${s.line}`}><code>{s.path}:{s.line}</code> <code className="muted">{s.preview}</code></li>)}</ul>
              <Check on={checked} set={setChecked}>{tr.library.suspectsOk}</Check>
            </div>
          )}
          {plan.left_out.length > 0 && (
            <div className="small">
              <strong>{tr.library.leftOut}</strong>
              <ul className="lib-left">{plan.left_out.map((l) => <li key={l.path}><code>{l.path}</code> <span className="muted">{tr.library[`why_${l.why}`]}</span></li>)}</ul>
            </div>
          )}
          <p className="small org-p">{tr.library.whoSees} {waits ? tr.library.willWait : tr.library.willShow}</p>
          <FileList files={plan.files} note={plan.against ? tr.library.comparedTo(plan.against) : undefined} />
        </>
      )}
      <Problem text={failed} />
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={() => close()}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy || blocked} onClick={() => void send()}>{busy ? tr.library.publishing : tr.library.publishShort}</button>
      </div>
    </Dialog>
  );
}

/** As regras da equipe no arquivo de instruções do repositório, com o diff antes. */
export function RulesFileDialog({ project, file, close }: { project: string; file: RulesFile; close: (changed: boolean) => void }) {
  const [plan, setPlan] = useState<RulesPlan | null>(null);
  const [failed, setFailed] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    libraryApi.rulesPlan(project, file).then(setPlan, (e) => setFailed(String(e)));
  }, [project, file]);
  const parsed = useMemo(() => (plan?.diff ? parseDiff(plan.diff, file) : null), [plan, file]);

  async function write() {
    if (!plan) return;
    setBusy(true);
    try {
      const done = await libraryApi.rulesWrite(project, file, plan.token);
      notify(tr.library.rulesWritten(done.path), tr.library.rulesWrittenText, "success");
      close(true);
    } catch (e) {
      setFailed(String(e));
      setBusy(false);
    }
  }
  return (
    <Dialog title={tr.library.rulesTitle(file)} busy={busy} close={() => close(false)}>
      <p className="muted small org-p">{tr.library.rulesText}</p>
      {plan && <code className="small muted">{plan.path}</code>}
      {parsed && <div className="wrap-lines lib-diff"><DiffView parsed={parsed} split={false} /></div>}
      {plan?.state === "current" && <p className="org-p small">{tr.library.rulesState_current}</p>}
      <Problem text={failed} />
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={() => close(false)}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy || !plan || plan.state === "current"} onClick={() => void write()}>{tr.library.rulesWrite}</button>
      </div>
    </Dialog>
  );
}
