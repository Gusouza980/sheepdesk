// O que falta publicar em cada ambiente, com um changelog para revisar. O SheepDesk não publica nada.
import { openUrl } from "@tauri-apps/plugin-opener";
import { useState } from "react";
import { flowApi, type Deploy, type DeployRow, type Environment, type Method, useLoad } from "./flow";
import { IconAlert, IconCheck, IconCopy, IconEdit, IconPlus, IconTag } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { Failed, NeedsUpdate, ProjectPick, Reload } from "./OrgFlow";
import type { OrgProps } from "./OrgPeople";
import { when } from "./org";
import { canSetStandards } from "./team";
import { tr } from "./i18n";

type Props = OrgProps;
const SHOWN = 10;

export default function OrgDeploys(props: Props) {
  const { view } = props;
  const envs = view.delivery?.environments ?? [];
  const [project, setProject] = useState(() => {
    const last = localStorage.getItem("org-deploy-project");
    return (view.projects.find((p) => p.id === last) ?? view.projects.find((p) => envs.some((e) => e.project_id === p.id)) ?? view.projects[0])?.id ?? "";
  });
  if (!view.delivery) return <NeedsUpdate />;
  if (!project) return <div className="empty"><IconTag size={28} className="muted" /><h2>{tr.team.noProjects}</h2><p className="muted">{tr.team.noProjectsText}</p></div>;
  const pick = (id: string) => { localStorage.setItem("org-deploy-project", id); setProject(id); };
  return <Project key={project} {...props} project={project} pick={pick} envs={envs.filter((e) => e.project_id === project)} />;
}

function Project(props: Props & { project: string; pick: (id: string) => void; envs: Environment[] }) {
  const { view, status, project, pick, envs } = props;
  const lead = canSetStandards(status, view, project);
  const { data, error, loading, load } = useLoad<Deploy[]>(`deploys:${project}:${JSON.stringify(envs)}`, () => (envs.length ? flowApi.deploys(project) : Promise.resolve([])));
  const [edit, setEdit] = useState<Environment | "new" | null>(null);
  return (
    <div className="stack">
      <div className="row between team-bar">
        <p className="muted small org-p lib-help grow">{tr.flow.deployHelp}</p>
        <div className="row">
          <ProjectPick view={view} value={project} set={pick} />
          {envs.length > 0 && <Reload loading={loading} load={load} />}
          {lead && <button type="button" className={envs.length ? "" : "primary"} onClick={() => setEdit("new")}><IconPlus size={14} />{tr.flow.envNew}</button>}
        </div>
      </div>
      <Failed text={error} />
      {envs.length === 0 && <div className="empty"><IconTag size={28} className="muted" /><h2>{tr.flow.envEmpty}</h2><p className="muted">{lead ? tr.flow.envEmptyLead : tr.flow.envEmptyDev}</p></div>}
      {envs.map((e) => <Env key={e.id} {...props} env={e} lead={lead} loading={loading} deploy={data?.find((d) => d.id === e.id)} edit={() => setEdit(e)} />)}
      {edit && <Form {...props} env={edit === "new" ? null : edit} close={() => setEdit(null)} />}
    </div>
  );
}

const methodText = (e: Environment) => (e.method === "tag" ? tr.flow.byTag(e.ref) : e.method === "branch" ? tr.flow.byBranch(e.ref) : tr.flow.byHand);

function Env({ env, deploy: d, lead, loading, edit, busy, attempt }: Props & { env: Environment; deploy?: Deploy; lead: boolean; loading: boolean; edit: () => void }) {
  const [all, setAll] = useState(false);
  const [mark, setMark] = useState<DeployRow | null>(null);
  const [notes, setNotes] = useState(false);
  const [error, setError] = useState("");
  const rows = d?.rows ?? [];
  const known = !!d?.published;
  return (
    <section className="card stack">
      <div className="row between">
        <div className="grow">
          <strong className="card-title">{env.name}</strong>
          <p className="muted small org-p">
            {methodText(env)}
            {known && <> · {tr.flow.live} <span className="mono">{d.published}</span></>}
            {env.published_at && ` · ${tr.flow.markedAt(when(env.published_at))}`}
          </p>
        </div>
        <div className="row">
          {known && rows.length > 0 && <button type="button" onClick={() => setNotes(true)}>{tr.flow.changelog}</button>}
          {lead && <button type="button" className="ghost" onClick={edit}><IconEdit size={13} />{tr.common.edit}</button>}
        </div>
      </div>
      <Failed text={error} />
      {!d && loading && <p className="muted small org-p"><span className="spinner" /> {tr.common.loading}</p>}
      {d?.error && <div className="banner warning small"><IconAlert size={15} /><span className="grow wrap">{d.error}</span></div>}
      {d && !d.error && !known && <p className="small org-p">{env.method === "tag" ? tr.flow.noTag(env.ref) : lead ? tr.flow.noMarkLead : tr.flow.noMark}</p>}
      {d && !d.error && known && rows.length === 0 && <p className="small org-p"><IconCheck size={14} className="ok" /> {tr.flow.nothingLeft(d.source)}</p>}
      {known && rows.length > 0 && <p className="small org-p"><b>{tr.flow.left(rows.length)}</b> {tr.flow.leftFrom(d.source)}</p>}
      {d && d.ahead > 0 && <p className="small org-p lib-warn">{tr.flow.ahead(d.ahead, d.source)}</p>}
      {rows.length > 0 && (known || env.method === "manual") && (
        <ul className="lib-list">
          {(all ? rows : rows.slice(0, SHOWN)).map((r) => (
            <li key={r.sha} className="row between">
              <span className="grow">{r.url ? <button type="button" className="link" onClick={() => void openUrl(r.url)}>{r.title}</button> : r.title} <span className="muted small mono">{r.number ? `#${r.number}` : r.sha.slice(0, 8)}</span>{!r.number && <span className="tag">{tr.flow.noPull}</span>}</span>
              <span className="muted small">{when(r.at)}</span>
              {lead && env.method === "manual" && <button type="button" className="ghost" disabled={busy} onClick={() => setMark(r)}>{tr.flow.markHere}</button>}
            </li>
          ))}
        </ul>
      )}
      {(known || env.method === "manual") && rows.length > SHOWN && <div className="row"><button type="button" className="ghost" onClick={() => setAll(!all)}>{all ? tr.flow.showLess : tr.flow.showMore(rows.length - SHOWN)}</button></div>}
      {d?.more && <p className="muted small org-p">{tr.flow.deployMore}</p>}
      {mark && (
        <Dialog title={tr.flow.markHere} busy={busy} close={() => setMark(null)}>
          <p className="org-p">{tr.flow.markText(env.name, mark.title, known ? rows.length - rows.indexOf(mark) : 0)}</p>
          <p className="muted small org-p">{tr.flow.markOnly}</p>
          <div className="row end">
            <button type="button" disabled={busy} onClick={() => setMark(null)}>{tr.common.cancel}</button>
            <button type="button" className="primary" disabled={busy} onClick={() => void attempt({ kind: "mark_published", environment: env.id, sha: mark.sha }).then((said) => { setMark(null); setError(said); })}>{tr.flow.markDo}</button>
          </div>
        </Dialog>
      )}
      {notes && d && <Changelog env={env} deploy={d} close={() => setNotes(false)} />}
    </section>
  );
}

/** Os títulos por tipo, do jeito que o PR se apresenta. */
function changelog(rows: DeployRow[]) {
  const kinds = { feat: [] as string[], fix: [] as string[], other: [] as string[] };
  for (const r of [...rows].reverse()) {
    const m = /^(\w+)(\([^)]*\))?!?:\s*(.+)$/.exec(r.title);
    const kind = m && /^(feat|feature)$/i.test(m[1]) ? "feat" : m && /^(fix|hotfix|bugfix)$/i.test(m[1]) ? "fix" : "other";
    const text = kind === "other" ? r.title : m![3];
    kinds[kind].push(`- ${text[0]?.toUpperCase() ?? ""}${text.slice(1)}${r.number ? ` (#${r.number})` : ""}`);
  }
  const parts: [string, string[]][] = [[tr.flow.logNew, kinds.feat], [tr.flow.logFixes, kinds.fix], [tr.flow.logOther, kinds.other]];
  return parts.filter(([, l]) => l.length).map(([title, l]) => `## ${title}\n\n${l.join("\n")}`).join("\n\n") + "\n";
}

/** O texto editado fica neste computador até o ambiente mudar do que está no ar. */
function Changelog({ env, deploy, close }: { env: Environment; deploy: Deploy; close: () => void }) {
  const key = `org-changelog:${env.id}`;
  const made = changelog(deploy.rows);
  const head = deploy.rows[0]?.sha ?? "";
  const [saved] = useState<{ from: string; head: string; text: string } | null>(() => {
    try {
      const s = JSON.parse(localStorage.getItem(key) ?? "null");
      return s?.from === deploy.published ? s : null;
    } catch {
      return null;
    }
  });
  const [text, setText] = useState(saved?.text ?? made);
  const [grew, setGrew] = useState(!!saved && saved.head !== head);
  const write = (t: string, at = head) => {
    setText(t);
    if (t === made) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify({ from: deploy.published, head: grew ? saved!.head : at, text: t }));
  };
  return (
    <Dialog title={tr.flow.changelogOf(env.name)} busy={false} close={close}>
      <p className="muted small org-p">{tr.flow.changelogHelp}</p>
      {grew && <div className="banner info small"><span className="grow">{tr.flow.changelogGrew}</span></div>}
      <textarea rows={16} className="mono" aria-label={tr.flow.changelog} value={text} onChange={(e) => write(e.target.value)} />
      <div className="row between">
        <button type="button" className="ghost" disabled={text === made} onClick={() => { if (window.confirm(tr.flow.changelogAgainConfirm)) { setGrew(false); write(made); } }}>{tr.flow.changelogAgain}</button>
        <div className="row">
          <button type="button" onClick={close}>{tr.common.close}</button>
          <button type="button" className="primary" onClick={() => void navigator.clipboard.writeText(text).then(() => notify(tr.flow.copied, "", "success"))}><IconCopy size={13} />{tr.flow.copy}</button>
        </div>
      </div>
    </Dialog>
  );
}

function Form({ project, env, busy, attempt, close }: Props & { project: string; env: Environment | null; close: () => void }) {
  const [f, setF] = useState({ name: env?.name ?? "", method: (env?.method ?? "tag") as Method, ref: env?.ref ?? "", source: env?.source ?? "" });
  const [error, setError] = useState("");
  const done = (said: string) => (said ? setError(said) : close());
  const choices: [Method, string, string][] = [["tag", tr.flow.pickTag, tr.flow.pickTagText], ["branch", tr.flow.pickBranch, tr.flow.pickBranchText], ["manual", tr.flow.pickHand, tr.flow.pickHandText]];
  return (
    <Dialog title={env ? tr.flow.envEdit : tr.flow.envNew} busy={busy} close={close}>
      <form className="stack" onSubmit={(e) => { e.preventDefault(); void attempt({ kind: "save_environment", environment: env?.id ?? null, project, name: f.name, method: f.method, ref: f.method === "manual" ? "" : f.ref, source: f.source }).then(done); }}>
        <label>{tr.common.name}<input required autoFocus maxLength={40} placeholder={tr.flow.envNameHint} value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} /></label>
        <fieldset className="team-verdict">
          <legend>{tr.flow.howKnow}</legend>
          {choices.map(([m, title, text]) => (
            <label key={m} className={"team-choice" + (f.method === m ? " on" : "")}>
              <input type="radio" name="method" checked={f.method === m} onChange={() => setF({ ...f, method: m })} />
              <span><b>{title}</b><span className="muted small">{text}</span></span>
            </label>
          ))}
        </fieldset>
        <div className="work-two">
          {f.method !== "manual" && <label>{f.method === "tag" ? tr.flow.tagName : tr.flow.branchName}<input required className="mono" spellCheck={false} maxLength={200} placeholder={f.method === "tag" ? "v*" : "production"} value={f.ref} onChange={(e) => setF({ ...f, ref: e.target.value })} />{f.method === "tag" && <span className="muted small">{tr.flow.tagHint}</span>}</label>}
          <label>{tr.flow.sourceBranch}<input className="mono" spellCheck={false} maxLength={200} placeholder={tr.flow.sourceDefault} value={f.source} onChange={(e) => setF({ ...f, source: e.target.value })} /><span className="muted small">{tr.flow.sourceHint}</span></label>
        </div>
        {env?.method === "manual" && f.method !== "manual" && env.published_sha && <p className="small org-p lib-warn">{tr.flow.losesMark}</p>}
        <Failed text={error} />
        <div className="row between">
          {env ? <button type="button" className="ghost danger-text" disabled={busy} onClick={() => window.confirm(tr.flow.envDelete(env.name)) && void attempt({ kind: "delete_environment", environment: env.id }).then(done)}>{tr.common.delete}</button> : <span />}
          <div className="row"><button type="button" disabled={busy} onClick={close}>{tr.common.cancel}</button><button type="submit" className="primary" disabled={busy}>{tr.common.save}</button></div>
        </div>
      </form>
    </Dialog>
  );
}
