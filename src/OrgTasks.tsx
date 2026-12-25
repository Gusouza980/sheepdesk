// As tarefas da equipe: as issues do GitHub/GitLab de todos os projetos, ou o endereço de onde o time as acompanha.
import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useState } from "react";
import { flowApi, type Board, projectName, type Start, type Task, type TaskMode, type TaskPreview, useLoad, useWork } from "./flow";
import { IconAlert, IconCheck, IconExternalLink, IconGitBranch, IconPlus, IconPullRequest, IconSettings, IconSparkles, IconTasks } from "./Icons";
import type { InitialLaunch } from "./AiSessionsTab";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { Failed, NeedsUpdate, NotRead, ProjectPick, Reload } from "./OrgFlow";
import type { OrgProps } from "./OrgPeople";
import { ago } from "./PullRequests";
import { canSetStandards } from "./team";
import { tr } from "./i18n";

type Props = OrgProps & { openProject: (id: number) => void; goJoin: () => void; openSettings: () => void; startWithAi: (launch: InitialLaunch) => void };
type Filter = "all" | "mine" | "free";
const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
const SHOWN = 50;

export default function OrgTasks(props: Props) {
  return props.view.delivery ? <Tasks {...props} /> : <NeedsUpdate />;
}

function Tasks(props: Props) {
  const { view, status, openSettings } = props;
  // A escolha do time muda o que é lido: faz parte da chave.
  const { data, error, loading, load, change } = useLoad(`tasks:${status.org}:${JSON.stringify(view.delivery!.tasks)}:${view.projects.length}`, flowApi.tasks);
  const [only, setOnly] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [search, setSearch] = useState("");
  const [shown, setShown] = useState(SHOWN);
  const [open, setOpen] = useState<{ project: string; number: number } | "new" | null>(null);
  const [settings, setSettings] = useState(false);
  const canSet = canSetStandards(status, view, null) || view.projects.some((p) => canSetStandards(status, view, p.id));

  if (!view.projects.length) return <div className="empty"><IconTasks size={28} className="muted" /><h2>{tr.team.noProjects}</h2><p className="muted">{tr.team.noProjectsText}</p></div>;

  const boards = (data ?? []).filter((b) => view.projects.some((p) => p.id === b.project) && (!only || b.project === only));
  const links = [...new Set(boards.filter((b) => b.mode === "link").map((b) => b.url))];
  const wanted = search.trim().toLowerCase();
  const items = boards
    .flatMap((b) => b.tasks.map((t) => ({ ...t, board: b })))
    .filter((t) => (filter === "all" || (filter === "mine" ? t.board.me && t.assignees.some((a) => same(a, t.board.me)) : t.assignees.length === 0)) && (!wanted || `${t.title} #${t.number} ${t.labels.join(" ")}`.toLowerCase().includes(wanted)))
    .sort((a, b) => b.updated_at.localeCompare(a.updated_at));
  const issues = boards.some((b) => b.mode === "issues");
  const replace = (project: string, number: number, next: Task | null) =>
    data && change(data.map((b) => (b.project !== project ? b : { ...b, tasks: next ? (b.tasks.some((t) => t.number === number) ? b.tasks.map((t) => (t.number === number ? next : t)) : [next, ...b.tasks]) : b.tasks.filter((t) => t.number !== number) })));
  const current = open && open !== "new" ? items.find((t) => t.board.project === open.project && t.number === open.number) ?? data?.find((b) => b.project === open.project)?.tasks.filter((t) => t.number === open.number).map((t) => ({ ...t, board: data.find((b) => b.project === open.project)! }))[0] : null;
  const creatable = (data ?? []).filter((b) => b.mode === "issues" && b.connected);

  return (
    <div className="stack">
      <div className="row between team-bar">
        <div className="row flow-filters">
          {issues && (
            <div className="segmented" role="group" aria-label={tr.flow.show}>
              {(["all", "mine", "free"] as const).map((f) => <button key={f} type="button" aria-pressed={filter === f} className={filter === f ? "active" : ""} onClick={() => setFilter(f)}>{{ all: tr.flow.taskAll, mine: tr.flow.taskMine, free: tr.flow.taskFree }[f]}</button>)}
            </div>
          )}
          <ProjectPick view={view} value={only} set={setOnly} all={tr.team.allProjects} />
          {issues && <input type="search" aria-label={tr.flow.taskSearch} placeholder={tr.flow.taskSearch} value={search} onChange={(e) => setSearch(e.target.value)} />}
        </div>
        <div className="row">
          <Reload loading={loading} load={load} />
          {canSet && <button type="button" aria-expanded={settings} onClick={() => setSettings(!settings)}><IconSettings size={14} />{tr.flow.taskWhere}</button>}
          {creatable.length > 0 && <button type="button" className="primary" onClick={() => setOpen("new")}><IconPlus size={14} />{tr.flow.taskNew}</button>}
        </div>
      </div>
      {settings && <Where {...props} />}
      <Failed text={error} />
      {links.map((url) => (
        <div key={url} className="card row between">
          <div className="grow">
            <strong>{tr.flow.taskElsewhere}</strong>
            <p className="muted small org-p">{boards.filter((b) => b.url === url).map((b) => projectName(view, b.project)).join(", ")} · <span className="mono">{url}</span></p>
          </div>
          <button type="button" onClick={() => void openUrl(url)}><IconExternalLink size={14} />{tr.flow.openOutside}</button>
        </div>
      ))}
      {boards.filter((b) => b.error).map((b) => <NotRead key={b.project} name={projectName(view, b.project)} text={b.error!} openSettings={openSettings} />)}
      {!data && loading && <p className="muted small org-p"><span className="spinner" /> {tr.flow.taskReading}</p>}
      {data && issues && items.length === 0 && boards.some((b) => b.mode === "issues" && !b.error) && (
        <div className="empty"><IconCheck size={28} className="ok" /><p>{filter === "all" && !wanted ? tr.flow.taskEmpty : tr.flow.taskEmptyFilter}</p></div>
      )}
      {items.length > 0 && (
        <ul className="team-list">
          {items.slice(0, shown).map((t) => (
            <li key={`${t.board.project}:${t.number}`}>
              <button type="button" className="team-row" onClick={() => setOpen({ project: t.board.project, number: t.number })}>
                <span className={"team-turn" + (t.assignees.length ? "" : " is-waiting")}>{t.assignees.length ? t.assignees.join(", ") : tr.flow.taskNobody}</span>
                <span className="team-what">
                  <span className="team-title"><b>{t.title}</b> <span className="muted mono">#{t.number}</span></span>
                  <span className="muted small">{projectName(view, t.board.project)}</span>
                  <span className="team-tags">
                    {t.pulls.map((p) => <span key={p.number} className="tag team-asked" title={p.title}><IconPullRequest size={11} /> PR #{p.number}{p.draft && ` (${tr.common.draft})`}</span>)}
                    {t.labels.map((l) => <span key={l} className="tag">{l}</span>)}
                  </span>
                </span>
                <span className="team-when small" title={new Date(t.updated_at).toLocaleString()}>{ago(t.updated_at)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {items.length > shown && <div className="row"><button type="button" onClick={() => setShown(shown + SHOWN)}>{tr.flow.showMore(items.length - shown)}</button></div>}
      {boards.some((b) => b.more) && <p className="muted small org-p">{tr.flow.taskMore}</p>}
      {issues && data && <p className="muted small org-p">{tr.flow.taskSource}</p>}
      {open === "new" && <Compose {...props} boards={creatable} project={creatable.some((b) => b.project === only) ? only : creatable[0].project} close={(p, t) => { setOpen(null); if (p && t) replace(p, t.number, t); }} />}
      {current && <Detail key={`${current.board.project}:${current.number}`} {...props} task={current} board={current.board} close={() => setOpen(null)} replace={(t) => replace(current.board.project, current.number, t)} />}
    </div>
  );
}

/** Onde o time acompanha as tarefas. Quem lidera escolhe; sem escolha, issues. */
function Where({ view, status, busy, attempt }: Props) {
  const [project, setProject] = useState<string | null>(canSetStandards(status, view, null) ? null : view.projects.find((p) => canSetStandards(status, view, p.id))!.id);
  const rows = view.delivery!.tasks;
  const own = rows.find((r) => r.project_id === project);
  const base = rows.find((r) => r.project_id === null);
  const [mode, setMode] = useState<TaskMode | "default">(own?.mode ?? "default");
  const [url, setUrl] = useState(own?.url ?? "");
  const [error, setError] = useState("");
  const pick = (id: string | null) => {
    const o = rows.find((r) => r.project_id === id);
    setProject(id);
    setMode(o?.mode ?? "default");
    setUrl(o?.url ?? "");
    setError("");
  };
  const named = (m?: TaskMode) => (m === "link" ? tr.flow.whereLink : tr.flow.whereIssues);
  const fallback = project === null ? tr.flow.whereIssues : named(base?.mode);
  return (
    <form className="card stack" onSubmit={(e) => { e.preventDefault(); void attempt({ kind: "save_task_settings", project, mode: mode === "default" ? null : mode, url }).then((said) => { setError(said); if (!said) notify(tr.flow.saved, "", "success"); }); }}>
      <strong className="card-title">{tr.flow.taskWhere}</strong>
      <div className="work-two">
        <label>
          {tr.flow.appliesTo}
          <select value={project ?? ""} onChange={(e) => pick(e.target.value || null)}>
            {canSetStandards(status, view, null) && <option value="">{tr.flow.wholeOrg}</option>}
            {view.projects.filter((p) => canSetStandards(status, view, p.id)).map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
        <label>
          {tr.flow.taskPlace}
          <select value={mode} onChange={(e) => setMode(e.target.value as TaskMode | "default")}>
            <option value="default">{tr.flow.whereDefault(fallback)}</option>
            <option value="issues">{tr.flow.whereIssues}</option>
            <option value="link">{tr.flow.whereLink}</option>
          </select>
        </label>
      </div>
      {mode === "link" && <label>{tr.flow.whereUrl}<input required type="url" maxLength={500} pattern="https://.*" placeholder="https://" value={url} onChange={(e) => setUrl(e.target.value)} /><span className="muted small">{tr.flow.whereUrlHint}</span></label>}
      <Failed text={error} />
      <div className="row end"><button type="submit" className="primary" disabled={busy}>{tr.common.save}</button></div>
    </form>
  );
}

function usePeople(project: string) {
  const [people, setPeople] = useState<string[] | null>(null);
  useEffect(() => {
    let live = true;
    setPeople(null);
    flowApi.people(project).then((p) => live && setPeople(p), () => live && setPeople([]));
    return () => { live = false; };
  }, [project]);
  return people;
}

function Compose({ view, boards, project: first, close }: Props & { boards: Board[]; project: string; close: (project?: string, task?: Task) => void }) {
  const [draft, setDraft] = useState({ project: first, title: "", body: "", assignee: "" });
  const [preview, setPreview] = useState<TaskPreview | null>(null);
  const { busy, error, run, setError } = useWork();
  const people = usePeople(draft.project);
  const me = boards.find((b) => b.project === draft.project)?.me ?? "";
  const sent = { ...draft, assignee: draft.assignee || null };
  const leave = () => { if (!(draft.title.trim() || draft.body.trim()) || window.confirm(tr.work.discard)) close(); };
  if (preview)
    return (
      <Dialog title={tr.flow.taskPreview} busy={busy} close={leave}>
        <div className="banner warning small"><IconAlert size={14} /><span className="grow">{tr.flow.taskPreviewWho(preview.repo, preview.forge)}</span></div>
        <p className={"small org-p " + (preview.hidden ? "lib-warn" : "muted")}>{preview.hidden ? tr.work.previewHidden : tr.work.previewClean}</p>
        <Failed text={error} />
        <div className="work-out">
          <div className="muted small">{draft.assignee ? tr.flow.taskFor(draft.assignee) : tr.flow.taskNobody}</div>
          <strong>{preview.title}</strong>
          <div className="work-text">{preview.body}</div>
        </div>
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => { setPreview(null); setError(""); }}>{tr.work.backToEdit}</button>
          <button type="button" className="primary" disabled={busy} onClick={() => void run(async () => {
            const made = await flowApi.createTask(sent, preview.token);
            notify(tr.flow.taskCreated(made.number), made.title, "success");
            close(draft.project, made);
          })}>{busy ? tr.work.sending : tr.flow.taskCreate(preview.forge)}</button>
        </div>
      </Dialog>
    );
  return (
    <Dialog title={tr.flow.taskNew} busy={busy} close={leave}>
      <form className="stack" onSubmit={(e) => { e.preventDefault(); void run(async () => setPreview(await flowApi.previewTask(sent))); }}>
        <div className="work-two">
          <label>
            {tr.common.project}
            <select value={draft.project} onChange={(e) => setDraft({ ...draft, project: e.target.value, assignee: "" })}>
              {boards.map((b) => <option key={b.project} value={b.project}>{projectName(view, b.project)}</option>)}
            </select>
          </label>
          <label>
            {tr.flow.owner}
            <select value={draft.assignee} onChange={(e) => setDraft({ ...draft, assignee: e.target.value })}>
              <option value="">{tr.flow.taskNobody}</option>
              {me && <option value={me}>{tr.flow.me(me)}</option>}
              {(people ?? []).filter((p) => !same(p, me)).map((p) => <option key={p} value={p}>{p}</option>)}
            </select>
          </label>
        </div>
        <label>{tr.common.title}<input required autoFocus maxLength={200} value={draft.title} onChange={(e) => setDraft({ ...draft, title: e.target.value })} /></label>
        <label>{tr.common.description}<textarea rows={8} maxLength={20000} value={draft.body} onChange={(e) => setDraft({ ...draft, body: e.target.value })} /></label>
        <Failed text={error} />
        <div className="row end">
          <button type="button" disabled={busy} onClick={leave}>{tr.common.cancel}</button>
          <button type="submit" className="primary" disabled={busy}>{tr.work.review}</button>
        </div>
      </form>
    </Dialog>
  );
}

function Detail({ view, task: t, board, close, replace, openProject, goJoin, startWithAi }: Props & { task: Task; board: Board; close: () => void; replace: (t: Task | null) => void }) {
  const [to, setTo] = useState("");
  const [ending, setEnding] = useState(false);
  const { busy, error, run } = useWork();
  const people = usePeople(board.project);
  const mine = t.assignees.some((a) => same(a, board.me));
  const assign = (user: string) => run(async () => {
    replace({ ...t, assignees: await flowApi.assign(board.project, t.number, user, t.assignees) });
    setTo("");
  });
  return (
    <Dialog title={`${t.title} #${t.number}`} busy={busy} close={close}>
      <p className="muted small org-p">{projectName(view, board.project)} · {tr.inbox.from(t.author)} · {ago(t.updated_at)}</p>
      <Failed text={error} />
      {t.body && <div className="work-out"><div className="work-text">{t.body}</div></div>}
      {t.pulls.map((p) => (
        <div key={p.number} className="row between">
          <span className="grow small"><IconPullRequest size={13} /> <b>PR #{p.number}</b> {p.title}</span>
          {p.url && <button type="button" className="ghost" onClick={() => void openUrl(p.url)}><IconExternalLink size={13} />{tr.flow.openPull}</button>}
        </div>
      ))}
      <Begin project={board.project} task={t} openProject={openProject} goJoin={goJoin} startWithAi={startWithAi} />
      <section className="stack flow-part">
        <strong className="small">{tr.flow.owner}</strong>
        <div className="row flow-filters">
          <span className="small">{t.assignees.length ? t.assignees.join(", ") : tr.flow.taskNobody}</span>
          {board.connected && !mine && <button type="button" disabled={busy} onClick={() => setTo(board.me)}>{tr.flow.assignMe}</button>}
          {board.connected && people && people.length > 0 && (
            <select aria-label={tr.flow.assignOther} value={to} disabled={busy} onChange={(e) => setTo(e.target.value)}>
              <option value="">{tr.flow.assignOther}</option>
              {board.me && !people.some((p) => same(p, board.me)) && <option value={board.me}>{board.me}</option>}
              {people.filter((p) => t.assignees.length !== 1 || !same(p, t.assignees[0])).map((p) => <option key={p} value={p}>{p}</option>)}
            </select>
          )}
        </div>
        {to && (
          <div className="banner info small">
            <span className="grow">{tr.flow.assignPreview(board.forge, t.assignees.length ? t.assignees.join(", ") : tr.flow.nobody, to)}</span>
            <button type="button" disabled={busy} onClick={() => setTo("")}>{tr.common.cancel}</button>
            <button type="button" className="primary" disabled={busy} onClick={() => void assign(to)}>{tr.flow.assignDo}</button>
          </div>
        )}
        {!board.connected && <p className="muted small org-p">{tr.flow.taskReadOnly}</p>}
      </section>
      {ending && (
        <div className="banner warning small">
          <span className="grow">{tr.flow.closePreview(t.number, board.forge)}</span>
          <button type="button" disabled={busy} onClick={() => setEnding(false)}>{tr.common.cancel}</button>
          <button type="button" className="primary" disabled={busy} onClick={() => void run(async () => { await flowApi.closeTask(board.project, t.number, t.assignees); notify(tr.flow.taskClosed(t.number), t.title, "success"); close(); replace(null); })}>{tr.flow.closeIssue}</button>
        </div>
      )}
      <div className="row between work-foot">
        {board.connected ? <button type="button" className="ghost" disabled={busy || ending} onClick={() => setEnding(true)}>{tr.flow.closeIssue}</button> : <span />}
        <div className="row">
          {t.url && <button type="button" onClick={() => void openUrl(t.url)}><IconExternalLink size={13} />{tr.flow.openOn(board.forge)}</button>}
          <button type="button" disabled={busy} onClick={close}>{tr.common.close}</button>
        </div>
      </div>
    </Dialog>
  );
}

/** Começar: uma branch local a partir da principal. Nunca troca de branch por cima de trabalho sem commit. */
function Begin({ project, task, openProject, goJoin, startWithAi }: { project: string; task: Task } & Pick<Props, "openProject" | "goJoin" | "startWithAi">) {
  const [at, setAt] = useState<Start | null>(null);
  const [branch, setBranch] = useState("");
  const [done, setDone] = useState(false);
  const { busy, error, run } = useWork();
  useEffect(() => {
    void run(async () => {
      const s = await flowApi.place(project, task.number, task.title);
      setAt(s);
      setBranch(s.branch);
    });
  }, [project, task.number, task.title, run]);
  if (at && at.local === null) return <div className="banner info small"><span className="grow">{tr.work.noFolder}</span><button type="button" onClick={goJoin}>{tr.work.goJoin}</button></div>;
  const stuck = at && (at.dirty ? tr.work.placeDirty : at.detached ? tr.flow.startDetached : "");
  return (
    <section className="stack flow-part">
      <strong className="small">{tr.flow.start}</strong>
      <Failed text={error} />
      {!at && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {at && (done || at.current === branch ? (
        <div className="row between"><span className="small"><IconGitBranch size={12} /> {tr.flow.startDone(at.current)}</span><button type="button" onClick={() => openProject(at.local!)}>{tr.work.openProject}</button></div>
      ) : (
        <>
          <div className="row">
            <input className="mono grow" aria-label={tr.work.branch} maxLength={200} spellCheck={false} value={branch} onChange={(e) => setBranch(e.target.value)} />
            <button type="button" className="primary" disabled={busy || !!stuck || !branch.trim()} onClick={() => void run(async () => { setAt(await flowApi.start(project, branch)); setDone(true); })}>
              <IconGitBranch size={13} />{busy ? tr.flow.starting : at.exists && branch === at.branch ? tr.flow.startSwitch : tr.flow.startCreate}
            </button>
          </div>
          <p className="muted small org-p">{tr.flow.startHint(at.name, at.current, at.base)}{stuck && <span className="lib-warn"> {stuck}</span>}</p>
        </>
      ))}
      {at && (
        <div>
          {/* Em outra pasta: a branch em que a pasta principal está não pode ser usada de novo. */}
          <button type="button" onClick={() => startWithAi({ projectId: at.local!, base: at.base || undefined, branch: at.current === branch ? undefined : branch.trim() || undefined, issue: { number: task.number, title: task.title, url: task.url }, about: { title: task.title, body: task.body } })}>
            <IconSparkles size={13} />{tr.job.startWithAi}
          </button>
        </div>
      )}
    </section>
  );
}
