// Projetos da equipe: o endereço do repositório é compartilhado; a pasta de cada um, não.
import { FormEvent, useCallback, useEffect, useState } from "react";
import type { Project } from "./api";
import { IconAlert, IconCheck, IconDownload, IconEdit, IconPlug, IconPlus, IconTrash, IconUnplug } from "./Icons";
import type { OrgProps } from "./OrgPeople";
import { CloneDialog, CloneProgress, startClone, useCloneJob } from "./Repos";
import { Local, TeamProject, orgApi } from "./org";
import { tr } from "./i18n";

type Props = OrgProps & { projects: Project[]; openProject: (id: number) => void; changed: () => void; onError: (text: string) => void };

export default function OrgProjects(props: Props) {
  const { status, view, role, busy, act, onError } = props;
  const [local, setLocal] = useState<Map<string, Local> | null>(null);
  const [editing, setEditing] = useState<TeamProject | "new" | null>(null);
  const [linking, setLinking] = useState<TeamProject | null>(null);
  const [cloning, setCloning] = useState<TeamProject | null>(null);
  const clone = useCloneJob();

  const reload = useCallback(() => {
    orgApi.local().then((all) => setLocal(new Map(all.map((l) => [l.project, l]))), (e) => onError(String(e)));
  }, [onError]);
  useEffect(reload, [reload, view, props.projects]);

  const leads = new Set(view.teams.filter((t) => t.members.some((m) => m.user_id === status.user_id && m.role === "lead")).map((t) => t.id));
  // O lead de um time mexe no que é só de times dele. O banco confere de novo.
  const edits = (p: TeamProject) => role !== "dev" || (!p.everyone && p.teams.length > 0 && p.teams.every((t) => leads.has(t)));
  const nameHere = (id: number) => props.projects.find((p) => p.id === id)?.name ?? "?";

  async function link(project: string, id: number, force = false) {
    try {
      await orgApi.link(project, id, force);
      reload();
      return true;
    } catch (e) {
      onError(String(e));
      return false;
    }
  }

  return (
    <div className="stack">
      <div className="row between">
        <span className="muted small grow">{tr.org.projectsHelp}</span>
        {(role !== "dev" || leads.size > 0) && (
          <button type="button" className="primary" onClick={() => setEditing("new")}>
            <IconPlus size={14} />
            {tr.org.addProject}
          </button>
        )}
      </div>
      {clone && <CloneProgress job={clone} openProject={props.openProject} />}
      {view.projects.length === 0 && <div className="empty"><p className="muted">{tr.org.projectsEmpty}</p></div>}
      {view.projects.length > 0 && (
        <div className="list">
          {view.projects.map((p) => {
            const here = local?.get(p.id);
            const linked = here?.linked ?? null;
            return (
              <div key={p.id} className="service">
                <div className="grow org-who">
                  <div className="row">
                    <strong>{p.name}</strong>
                    {p.everyone && <span className="chip">{tr.org.everyone}</span>}
                    {!p.everyone && view.teams.filter((t) => p.teams.includes(t.id)).map((t) => <span key={t.id} className="chip">{t.name}</span>)}
                    {!p.everyone && p.teams.length === 0 && <span className="tag warn">{tr.org.onlyManagers}</span>}
                  </div>
                  <div className="muted small mono">{p.repo_key}</div>
                  {here && (
                    <div className="small org-here">
                      {linked === null ? (
                        <span className="muted">{tr.org.notHere}</span>
                      ) : here.differs ? (
                        <span className="danger-text"><IconAlert size={12} /> {tr.org.hereAs(nameHere(linked))}. {tr.org.otherRepo}</span>
                      ) : (
                        <span><IconCheck size={12} /> {tr.org.hereAs(nameHere(linked))}</span>
                      )}
                    </div>
                  )}
                </div>
                {here && linked !== null && (
                  <>
                    <button type="button" className="start" onClick={() => props.openProject(linked)}>{tr.org.openProject}</button>
                    <button type="button" className="ghost icon-btn" title={tr.org.unlink} aria-label={`${tr.org.unlink}: ${p.name}`} onClick={() => void orgApi.unlink(p.id).then(reload, (e) => onError(String(e)))}>
                      <IconUnplug size={14} />
                    </button>
                  </>
                )}
                {here && linked === null && (
                  <>
                    {here.matches.length === 1 ? (
                      <button type="button" className="primary" onClick={() => void link(p.id, here.matches[0])}>
                        <IconPlug size={14} />
                        {tr.org.linkTo(nameHere(here.matches[0]))}
                      </button>
                    ) : (
                      props.projects.length > 0 && (
                        <button type="button" onClick={() => setLinking(p)}>
                          <IconPlug size={14} />
                          {tr.org.linkOther}
                        </button>
                      )
                    )}
                    {here.matches.length === 0 && (
                      <button type="button" className="primary" disabled={clone?.running} onClick={() => setCloning(p)}>
                        <IconDownload size={14} />
                        {tr.org.clone}
                      </button>
                    )}
                  </>
                )}
                {edits(p) && (
                  <>
                    <button type="button" className="ghost icon-btn" title={tr.org.editProject} aria-label={`${tr.org.editProject}: ${p.name}`} onClick={() => setEditing(p)}>
                      <IconEdit size={14} />
                    </button>
                    <button type="button" className="ghost icon-btn" disabled={busy} title={tr.org.deleteProject} aria-label={`${tr.org.deleteProject}: ${p.name}`} onClick={() => window.confirm(tr.org.deleteProjectConfirm(p.name)) && void act({ kind: "delete_project", project: p.id })}>
                      <IconTrash size={14} />
                    </button>
                  </>
                )}
              </div>
            );
          })}
        </div>
      )}

      {editing && <ProjectDialog {...props} project={editing === "new" ? null : editing} leads={leads} close={() => setEditing(null)} />}
      {linking && (
        <LinkDialog
          project={linking}
          projects={props.projects}
          matches={local?.get(linking.id)?.matches ?? []}
          close={() => setLinking(null)}
          link={async (id, force) => (await link(linking.id, id, force)) && setLinking(null)}
        />
      )}
      {cloning && (
        <CloneDialog
          address={cloning.clone_url}
          repo={{ owner: cloning.repo_key.split("/").slice(1, -1).join("/"), name: cloning.repo_key.split("/").pop()! }}
          projects={props.projects}
          close={() => setCloning(null)}
          confirm={(request) => {
            const project = cloning.id;
            setCloning(null);
            void startClone({ ...request, url: cloning.clone_url }, (done) => {
              // Clonado daqui: já fica ligado.
              const ready = done.project === null ? Promise.resolve() : orgApi.link(project, done.project, true);
              void ready.catch(() => {}).then(() => {
                props.changed();
                reload();
              });
            });
          }}
        />
      )}
    </div>
  );
}

export function LinkDialog({ project, projects, matches, close, link }: { project: TeamProject; projects: Project[]; matches: number[]; close: () => void; link: (id: number, force: boolean) => void }) {
  const [id, setId] = useState(matches[0] ?? projects[0].id);
  const same = matches.includes(id);
  return (
    <div className="overlay">
      <form className="modal" role="dialog" aria-modal="true" onKeyDown={(e) => e.key === "Escape" && close()} onSubmit={(e) => { e.preventDefault(); link(id, !same); }}>
        <h2>{tr.org.linkTitle(project.name)}</h2>
        <p className="muted small">{tr.org.linkText}</p>
        <label>
          {tr.org.localProject}
          <select autoFocus value={id} onChange={(e) => setId(Number(e.target.value))}>
            {projects.map((p) => <option key={p.id} value={p.id}>{p.name} ({p.path})</option>)}
          </select>
        </label>
        {!same && <div className="banner warning small">{tr.org.notThisRepo(project.repo_key)}</div>}
        <div className="row end">
          <button type="button" onClick={close}>{tr.common.cancel}</button>
          <button type="submit" className="primary">{same ? tr.org.linkOther : tr.org.linkAnyway}</button>
        </div>
      </form>
    </div>
  );
}

function ProjectDialog({ project, leads, view, role, busy, projects, act, close }: Props & { project: TeamProject | null; leads: Set<string>; close: () => void }) {
  const manager = role !== "dev";
  const choices = view.teams.filter((t) => manager || leads.has(t.id));
  const [name, setName] = useState(project?.name ?? "");
  const [address, setAddress] = useState(project?.clone_url ?? "");
  const [everyone, setEveryone] = useState(project ? project.everyone : manager);
  const [teams, setTeams] = useState<string[]>(project?.teams ?? (choices.length === 1 ? [choices[0].id] : []));
  const [from, setFrom] = useState("");
  const [note, setNote] = useState("");

  async function fill(id: string) {
    setFrom(id);
    setNote("");
    if (!id) return;
    try {
      const repo = await orgApi.repoOf(Number(id));
      setAddress(repo.address);
      setName(repo.name);
      if (repo.alias) setNote(tr.org.aliasHint);
    } catch (e) {
      setNote(String(e));
    }
  }
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (await act({ kind: "save_project", project: project?.id ?? null, name, address, everyone, teams: everyone ? [] : teams })) close();
  }

  return (
    <div className="overlay">
      <form className="modal" role="dialog" aria-modal="true" onSubmit={submit} onKeyDown={(e) => e.key === "Escape" && close()}>
        <h2>{project ? tr.org.editProject : tr.org.addProject}</h2>
        {!project && projects.length > 0 && (
          <label>
            {tr.org.fillFrom}
            <select autoFocus value={from} onChange={(e) => void fill(e.target.value)}>
              <option value="">{tr.org.typeAddress}</option>
              {projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
        )}
        {note && <div className="banner warning small">{note}</div>}
        <label>
          {tr.org.repoAddress}
          <input required className="mono" value={address} onChange={(e) => setAddress(e.target.value)} placeholder="https://gitlab.example.com/group/project.git" spellCheck={false} autoComplete="off" />
          <span className="muted small">{tr.org.repoAddressHint}</span>
        </label>
        <label>
          {tr.org.projectName}
          <input maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        <fieldset className="org-visibility">
          <legend>{tr.org.whoSees}</legend>
          {manager && (
            <label className="check">
              <input type="radio" checked={everyone} onChange={() => setEveryone(true)} />
              {tr.org.seesEveryone}
            </label>
          )}
          <label className="check">
            <input type="radio" checked={!everyone} onChange={() => setEveryone(false)} />
            {tr.org.seesTeams}
          </label>
          {!everyone && (
            <div className="org-visibility-teams">
              {choices.map((t) => (
                <label key={t.id} className="check">
                  <input type="checkbox" checked={teams.includes(t.id)} onChange={(e) => setTeams(e.target.checked ? [...teams, t.id] : teams.filter((x) => x !== t.id))} />
                  {t.name}
                </label>
              ))}
              {choices.length === 0 && <span className="muted small">{tr.org.teamsEmpty}</span>}
              <span className="muted small">{tr.org.seesTeamsHint}</span>
            </div>
          )}
        </fieldset>
        <div className="row end">
          <button type="button" onClick={close}>{tr.common.cancel}</button>
          <button type="submit" className="primary" disabled={busy || (!manager && teams.length === 0)}>{busy ? tr.common.saving : tr.common.save}</button>
        </div>
      </form>
    </div>
  );
}
