// Aba "Skills" da organização: a biblioteca, o que está instalado aqui e o kit de cada projeto.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AI_NAME, agentSkills, type TrashItem } from "./agentSkills";
import { IconAlert, IconCheck, IconChevronRight, IconDownload, IconPlus, IconRefresh } from "./Icons";
import {
  kitRows, latest, libraryApi, scopeName, updates,
  type Approval, type Here, type Job, type LibrarySkill, type LocalLibrary, type RulesFile, type RulesPlan, type SkillVersion,
} from "./library";
import { InstallDialog, PublishDialog, ReviewDialog, RulesFileDialog, WithdrawDialog } from "./LibraryDialogs";
import type { OrgProps } from "./OrgPeople";
import type { Local, OrgStatus } from "./org";
import { when } from "./org";
import ProjectStart from "./ProjectStart";
import TeamConfigs from "./TeamConfigs";
import TeamRecipe from "./TeamRecipe";
import { canSetStandards } from "./team";
import { tr } from "./i18n";

type Props = OrgProps & { local: Local[]; setStatus: (s: OrgStatus) => void; /** Abre o preparo do ambiente de uma pasta daqui. */ setUp: (id: number) => void; onError: (text: string) => void; /** A versão a conferir (ou a instalar) ao entrar. */ start?: { version: string; update: boolean }; /** Abre no kit deste projeto. */ kit?: string };
type Opened =
  | { kind: "publish" }
  | { kind: "review"; skill: LibrarySkill; version: SkillVersion }
  | { kind: "withdraw"; skill: LibrarySkill; version: SkillVersion }
  | { kind: "install"; jobs: Job[]; updating?: boolean; folder?: number | null };

export default function Library(props: Props) {
  const { view, busy, onError } = props;
  const [mode, setMode] = useState<"library" | "kit">(props.kit ? "kit" : "library");
  const [here, setHere] = useState<LocalLibrary | null>(null);
  const [opened, setOpened] = useState<Opened | null>(() => {
    const skill = props.start && !props.start.update ? view.skills?.skills.find((s) => s.versions.some((v) => v.id === props.start!.version)) : undefined;
    return skill ? { kind: "review", skill, version: skill.versions.find((v) => v.id === props.start!.version)! } : null;
  });
  const [removed, setRemoved] = useState<TrashItem | null>(null);
  const library = view.skills;

  const reload = useCallback(() => {
    libraryApi.local().then(setHere, (e) => onError(String(e)));
  }, [onError]);
  useEffect(() => {
    if (library) reload();
  }, [library, reload]);

  const folders = useMemo(() => {
    const out = new Map<string, number>();
    for (const l of props.local) {
      const id = l.linked ?? l.matches[0];
      if (id !== undefined) out.set(l.project, id);
    }
    return out;
  }, [props.local]);
  const jobs = useMemo(() => (library && here ? updates(library, here.here, folders) : []), [library, here, folders]);

  // Veio da caixa por uma atualização: abre a prévia dela, uma vez, quando a pasta tiver sido lida.
  const wanted = useRef(props.start?.update ? props.start.version : null);
  useEffect(() => {
    const job = jobs.find((j) => j.version === wanted.current);
    if (!job) return;
    wanted.current = null;
    setOpened({ kind: "install", jobs: [job], updating: true });
  }, [jobs]);

  if (!library) return <div className="banner warning small"><span className="grow">{tr.library.needsUpdate}</span></div>;

  async function remove(h: Here) {
    try {
      setRemoved(await agentSkills.remove(`${h.root_id}|${h.name}`));
      reload();
    } catch (e) {
      onError(String(e));
    }
  }
  async function undo() {
    if (!removed) return;
    try {
      await agentSkills.restore(removed.id);
      setRemoved(null);
      reload();
    } catch (e) {
      onError(String(e));
    }
  }
  const pin = (h: Here, on: boolean) => void libraryApi.pin(h.skill, h.root_id, on).then(setHere, (e) => onError(String(e)));
  const install = (list: Job[], extra: { updating?: boolean; folder?: number | null } = {}) => setOpened({ kind: "install", jobs: list, ...extra });
  const shared = { ...props, here: here?.here ?? [], ready: !!here, install, review: (skill: LibrarySkill, version: SkillVersion) => setOpened({ kind: "review", skill, version }), withdraw: (skill: LibrarySkill, version: SkillVersion) => setOpened({ kind: "withdraw", skill, version }) };

  return (
    <div className="stack">
      <div className="row between">
        <div className="segmented" role="group" aria-label={tr.library.tab}>
          <button type="button" className={mode === "library" ? "active" : ""} aria-pressed={mode === "library"} onClick={() => setMode("library")}>{tr.library.viewLibrary}</button>
          <button type="button" className={mode === "kit" ? "active" : ""} aria-pressed={mode === "kit"} onClick={() => setMode("kit")}>{tr.library.viewKit}</button>
        </div>
        {mode === "library" && (
          <button type="button" className="primary" disabled={busy} onClick={() => setOpened({ kind: "publish" })}>
            <IconPlus size={14} />
            {tr.library.publish}
          </button>
        )}
      </div>
      {jobs.length > 0 && (
        <div className="banner info small">
          <span className="grow">{tr.library.updatesAvailable(jobs.length)}</span>
          <button type="button" onClick={() => install(jobs, { updating: true })}>{tr.library.seeUpdates}</button>
        </div>
      )}
      {removed && (
        <div className="banner info small" role="status">
          <span className="grow">{tr.library.removed(removed.name)}</span>
          <button type="button" onClick={() => void undo()}>{tr.library.undo}</button>
          <button type="button" className="ghost" onClick={() => setRemoved(null)}>{tr.common.close}</button>
        </div>
      )}
      {mode === "library" ? <Shelf {...shared} jobs={jobs} pin={pin} remove={(h) => void remove(h)} /> : <Kit {...shared} folders={folders} />}

      {opened?.kind === "publish" && <PublishDialog status={props.status} view={view} close={(s) => { setOpened(null); if (s) props.setStatus(s); }} />}
      {opened?.kind === "review" && <ReviewDialog skill={opened.skill} version={opened.version} busy={busy} attempt={props.attempt} close={() => setOpened(null)} />}
      {opened?.kind === "withdraw" && <WithdrawDialog skill={opened.skill} version={opened.version} busy={busy} attempt={props.attempt} close={() => setOpened(null)} />}
      {opened?.kind === "install" && here && (
        <InstallDialog jobs={opened.jobs} updating={opened.updating} folder={opened.folder} targets={here.targets} close={(changed) => { setOpened(null); if (changed) reload(); }} />
      )}
    </div>
  );
}

type Shared = Props & {
  here: Here[];
  ready: boolean;
  install: (jobs: Job[], extra?: { updating?: boolean; folder?: number | null }) => void;
  review: (skill: LibrarySkill, version: SkillVersion) => void;
  withdraw: (skill: LibrarySkill, version: SkillVersion) => void;
};

const who = (p: OrgProps, id: string | null) => p.view.members.find((m) => m.user_id === id)?.name ?? tr.library.someone;

function Shelf(p: Shared & { jobs: Job[]; pin: (h: Here, on: boolean) => void; remove: (h: Here) => void }) {
  const library = p.view.skills!;
  const pending = library.skills.flatMap((s) => s.versions.filter((v) => v.status === "pending").map((v) => ({ s, v })));
  const gone = p.here.filter((h) => h.state === "gone");
  // Quem só tem versão pendente ou recusada aparece em cima, não na lista de instaláveis.
  const listed = library.skills.filter((s) => s.archived ? s.manages || s.created_by === p.status.user_id || p.here.some((h) => h.skill === s.id) : true);
  const settings = p.role !== "dev";

  return (
    <>
      <p className="muted small org-p lib-help">{tr.library.help}</p>
      {settings && (
        <div className="lib-approval">
          <label className="sk-field">
            {tr.library.approval}
            <select value={library.approval} disabled={p.busy} onChange={(e) => void p.act({ kind: "save_skill_settings", approval: e.target.value as Approval })}>
              <option value="scripts">{tr.library.approvalScripts}</option>
              <option value="always">{tr.library.approvalAlways}</option>
              <option value="never">{tr.library.approvalNever}</option>
            </select>
          </label>
          <span className="muted small">{tr.library.approvalText}</span>
        </div>
      )}
      {pending.length > 0 && (
        <section className="card">
          <strong className="card-title">{tr.library.waiting}</strong>
          <ul className="lib-list">
            {pending.map(({ s, v }) => (
              <li key={v.id} className="row">
                <div className="grow">
                  <strong>{s.name}</strong> <span className="muted small">{tr.library.version(v.number)} · {scopeName(p.view, s)} · {tr.library.byWhen(who(p, v.author_id), when(v.created_at))}</span>
                  {v.runs_code && <span className="tag warn" title={tr.library.runsCodeText}>{tr.library.runsCode}</span>}
                  <div className="muted small wrap">{v.changelog || v.description}</div>
                  {!s.manages && <div className="muted small">{tr.library.waitingOther}</div>}
                </div>
                <button type="button" className={s.manages ? "primary" : ""} onClick={() => p.review(s, v)}>{s.manages ? tr.library.review : tr.library.seeFiles}</button>
              </li>
            ))}
          </ul>
        </section>
      )}
      {listed.length === 0 && (
        <div className="empty">
          <strong>{tr.library.empty}</strong>
          <p className="muted">{tr.library.emptyText}</p>
        </div>
      )}
      {listed.length > 0 && <div className="list">{listed.map((s) => <SkillRow key={s.id} {...p} skill={s} />)}</div>}
      {gone.length > 0 && (
        <section className="card">
          <strong className="card-title">{tr.library.goneTitle}</strong>
          <p className="muted small org-p">{tr.library.goneText}</p>
          <ul className="lib-list">{gone.map((h) => <HereRow key={h.root_id + h.name} {...p} h={h} withName />)}</ul>
        </section>
      )}
    </>
  );
}

function SkillRow(p: Shared & { skill: LibrarySkill; jobs: Job[]; pin: (h: Here, on: boolean) => void; remove: (h: Here) => void }) {
  const { skill: s, busy, act } = p;
  const [open, setOpen] = useState(false);
  const newest = latest(s);
  const here = p.here.filter((h) => h.skill === s.id && h.state !== "gone");
  const shown = newest ?? s.versions[0];
  const mine = s.created_by === p.status.user_id;

  return (
    <div className="service lib-skill">
      <div className="lib-skill-main">
        <div className="row">
          <strong>{s.name}</strong>
          <span className="chip">{scopeName(p.view, s)}</span>
          {newest && <span className="muted small">{tr.library.version(newest.number)}</span>}
          {newest?.runs_code && <span className="tag warn" title={tr.library.runsCodeText}>{tr.library.runsCode}</span>}
          {s.archived && <span className="tag">{tr.library.archivedTag}</span>}
        </div>
        {shown && <p className="org-p small lib-desc">{shown.description}</p>}
        {here.length > 0 && <ul className="lib-here small">{here.map((h) => <HereRow key={h.root_id} {...p} h={h} skill={s} />)}</ul>}
      </div>
      <div className="row lib-actions">
        <button type="button" className="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
          <IconChevronRight size={13} className={"sk-turn" + (open ? " open" : "")} />
          {tr.library.details}
        </button>
        {newest && !s.archived && p.ready && (
          <button type="button" className={here.length ? "" : "start"} onClick={() => p.install([{ version: newest.id, roots: null }])}>
            <IconDownload size={14} />
            {here.length ? tr.library.installOther : tr.library.install}
          </button>
        )}
      </div>
      {open && (
        <div className="lib-versions">
          <ul className="lib-list small">
            {s.versions.map((v) => (
              <li key={v.id} className="row">
                <div className="grow">
                  <strong>{tr.library.version(v.number)}</strong>{" "}
                  <span className="muted">{tr.library.byWhen(who(p, v.author_id), when(v.created_at))} · {tr.library.files(v.files)}</span>
                  {v.status !== "approved" && <span className="tag">{tr.library[v.status]}</span>}
                  {v.changelog && <div className="wrap">{v.changelog}</div>}
                  {v.reason && <div className="muted wrap">{tr.library.reason(v.reason)}</div>}
                  <code className="muted lib-hash">{v.hash}</code>
                </div>
                {(v.status === "approved" || s.manages || v.author_id === p.status.user_id) && <button type="button" className="ghost" onClick={() => p.review(s, v)}>{tr.library.seeFiles}</button>}
                {v.status === "approved" && !s.archived && v.id !== newest?.id && <button type="button" className="ghost" onClick={() => p.install([{ version: v.id, roots: null }])}>{tr.library.installThis}</button>}
                {(v.status === "approved" || v.status === "pending") && (s.manages || v.author_id === p.status.user_id) && <button type="button" className="ghost" disabled={busy} onClick={() => p.withdraw(s, v)}>{tr.library.withdraw}</button>}
              </li>
            ))}
          </ul>
          {(s.manages || mine) && (
            <div className="row end">
              {s.archived && s.manages && <button type="button" className="stop" disabled={busy} onClick={() => window.confirm(tr.library.deleteConfirm(s.name)) && void act({ kind: "delete_skill", skill: s.id })}>{tr.library.remove2}</button>}
              <button type="button" disabled={busy} onClick={() => (s.archived || window.confirm(tr.library.archiveConfirm(s.name))) && void act({ kind: "archive_skill", skill: s.id, archived: !s.archived })}>
                {s.archived ? tr.library.restore : tr.library.archive}
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** Uma cópia instalada neste computador. */
function HereRow({ h, skill, jobs, install, pin, remove, withName }: { h: Here; skill?: LibrarySkill; jobs: Job[]; withName?: boolean } & Pick<Shared, "install"> & { pin: (h: Here, on: boolean) => void; remove: (h: Here) => void }) {
  const update = jobs.find((j) => j.roots?.includes(h.root_id) && skill?.versions.some((v) => v.id === j.version));
  const to = update && skill?.versions.find((v) => v.id === update.version);
  const withdrawn = skill?.versions.find((v) => v.id === h.version)?.status === "withdrawn";
  const text = { installed: tr.library.stateInstalled(h.number), modified: tr.library.stateModified(h.number), other: tr.library.stateOther, link: tr.library.stateLink, gone: tr.library.stateGone }[h.state];
  return (
    <li className="row" title={h.path}>
      <span className="grow">
        {h.state === "installed" && !withdrawn ? <IconCheck size={12} /> : <IconAlert size={12} />} {withName && <strong>{h.name} </strong>}
        {tr.library.installedAt(AI_NAME[h.ai], h.place)}: <span className={h.state === "installed" ? "" : "lib-warn"}>{text}</span>
        {h.pinned && h.state === "installed" && <span className="muted"> ({tr.library.pinned})</span>}
        {withdrawn && <span className="lib-warn"> · {tr.library.stateWithdrawn}</span>}
        {to && <span className="lib-new"> · {tr.library.stateNew(to.number)}</span>}
      </span>
      {to && <button type="button" className="ghost" onClick={() => install([{ version: to.id, roots: [h.root_id] }], { updating: true })}><IconRefresh size={12} /> {tr.library.update}</button>}
      {h.state === "installed" && <button type="button" className="ghost" title={tr.library.pinText} onClick={() => pin(h, !h.pinned)}>{h.pinned ? tr.library.unpin : tr.library.pin}</button>}
      {h.state !== "other" && <button type="button" className="ghost" onClick={() => remove(h)}>{tr.library.remove}</button>}
    </li>
  );
}

const FILES: RulesFile[] = ["AGENTS.md", "CLAUDE.md"];

function Kit(p: Shared & { folders: Map<string, number> }) {
  const { view, busy, act } = p;
  const library = view.skills!;
  // Primeiro os que a pessoa tem aqui.
  const [project, setProject] = useState(() => view.projects.find((x) => x.id === p.kit)?.id ?? view.projects.find((x) => p.folders.has(x.id))?.id ?? view.projects[0]?.id ?? "");
  const [adding, setAdding] = useState("");
  const [rules, setRules] = useState<Partial<Record<RulesFile, RulesPlan | string>>>({});
  const [file, setFile] = useState<RulesFile | null>(null);
  const current = view.projects.find((x) => x.id === project);
  const folder = p.folders.get(project) ?? null;
  const here = p.local.find((l) => l.project === project);
  // A receita só vai e volta de uma pasta ligada de propósito.
  const linked = here && !here.differs ? here.linked : null;
  const active = view.review?.rules.filter((r) => r.active && (r.project_id === null || r.project_id === project)).length ?? 0;

  const readRules = useCallback(() => {
    setRules({});
    if (!project || folder === null) return;
    for (const f of FILES) {
      libraryApi.rulesPlan(project, f).then((plan) => setRules((r) => ({ ...r, [f]: plan })), (e) => setRules((r) => ({ ...r, [f]: String(e) })));
    }
  }, [project, folder]);
  useEffect(readRules, [readRules, view.review]);

  if (!current) return <div className="empty"><p className="muted">{tr.library.kitNoProjects}</p></div>;
  const rows = kitRows(library, p.here, project, folder);
  const edits = canSetStandards(p.status, view, project);
  const todo = rows.filter((r) => ["missing", "outdated", "changed"].includes(r.state));
  // Quem vê o projeto precisa ver a skill: a do time só serve ao projeto que é só dele.
  const fits = library.skills.filter((s) => !s.archived && latest(s) && !rows.some((r) => r.skill.id === s.id)
    && (!s.project_id || s.project_id === project) && (!s.team_id || (!current.everyone && current.teams.every((t) => t === s.team_id))));
  const jobs: Job[] = todo.map((r) => ({ version: r.version.id, roots: r.places.length ? r.places.map((h) => h.root_id) : null }));

  return (
    <>
      <p className="muted small org-p lib-help">{tr.library.kitHelp}</p>
      <div className="row team-scope">
        <label>
          {tr.library.kitProject}
          <select value={project} onChange={(e) => setProject(e.target.value)}>
            {view.projects.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
          </select>
        </label>
      </div>
      {folder === null && <p className="muted small org-p">{tr.library.kitNoFolder}</p>}
      <section className="card">
        <div className="row between">
          <strong className="card-title">{tr.library.tab}</strong>
          {p.ready && todo.length > 0 && (
            <button type="button" className="primary" onClick={() => p.install(jobs, { folder })}>
              <IconDownload size={14} />
              {tr.library.kitInstall}
            </button>
          )}
        </div>
        {rows.length === 0 && <p className="muted small org-p">{tr.library.kitEmpty}</p>}
        {rows.length > 0 && p.ready && <p className="small org-p">{todo.length ? tr.library.kitMissing(todo.length) : rows.every((r) => r.state === "ok") ? tr.library.kitReady : ""}</p>}
        <ul className="lib-list">
          {rows.map(({ skill, version, state }) => {
            const newest = latest(skill);
            return (
              <li key={skill.id} className="row">
                <div className="grow">
                  <strong>{skill.name}</strong> <span className="muted small">{tr.library.version(version.number)} · {scopeName(view, skill)}</span>
                  {version.runs_code && <span className="tag warn" title={tr.library.runsCodeText}>{tr.library.runsCode}</span>}
                  <div className="muted small wrap">{version.description}</div>
                </div>
                {p.ready && <span className={"small " + (state === "ok" ? "lib-new" : "lib-warn")}>{state === "ok" ? <IconCheck size={12} /> : <IconAlert size={12} />} {tr.library[`kitState_${state}`]}</span>}
                {edits && newest && newest.id !== version.id && <button type="button" className="ghost" disabled={busy} onClick={() => void act({ kind: "set_kit_skill", project, skill: skill.id, version: newest.id })}>{tr.library.kitUse(newest.number)}</button>}
                {edits && <button type="button" className="ghost" disabled={busy} onClick={() => void act({ kind: "set_kit_skill", project, skill: skill.id, version: null })}>{tr.library.kitRemove}</button>}
              </li>
            );
          })}
        </ul>
        {edits && fits.length > 0 && (
          <div className="row">
            <select aria-label={tr.library.kitAdd} value={adding} onChange={(e) => setAdding(e.target.value)}>
              <option value="">{tr.library.kitAddWhich}</option>
              {fits.map((s) => <option key={s.id} value={s.id}>{s.name}, {tr.library.version(latest(s)!.number)} · {scopeName(view, s)}</option>)}
            </select>
            <button type="button" disabled={busy || !fits.some((s) => s.id === adding)} onClick={() => {
              const s = fits.find((x) => x.id === adding);
              if (s) void act({ kind: "set_kit_skill", project, skill: s.id, version: latest(s)!.id }).then((ok) => ok && setAdding(""));
            }}>
              <IconPlus size={14} />
              {tr.library.kitAdd}
            </button>
          </div>
        )}
      </section>
      <section className="card">
        <strong className="card-title">{tr.library.kitRules}</strong>
        <p className="muted small org-p">{tr.library.kitRulesText(active)}</p>
        {folder !== null && (
          <ul className="lib-list">
            {FILES.map((f) => {
              const plan = rules[f];
              const needs = typeof plan === "object" && plan.state !== "current";
              // Sem regras e sem o bloco antigo, não há o que gravar.
              if (!active && (!plan || (typeof plan === "object" && plan.state === "current"))) return null;
              return (
                <li key={f} className="row">
                  <div className="grow"><code>{f}</code> <span className={"small " + (typeof plan === "string" ? "lib-warn" : "muted")}>{typeof plan === "string" ? plan : plan ? tr.library[`rulesState_${plan.state}`] : tr.common.loading}</span></div>
                  {needs && <button type="button" onClick={() => setFile(f)}>{tr.library.rulesPreview}</button>}
                </li>
              );
            })}
          </ul>
        )}
      </section>
      <TeamConfigs key={`configs:${project}`} status={p.status} view={view} edits={edits} project={project} hasFolder={folder !== null} setStatus={p.setStatus} />
      <TeamRecipe key={`recipe:${project}`} view={view} project={project} edits={edits} folder={linked} setStatus={p.setStatus} setUp={p.setUp} />
      <ProjectStart key={project} view={view} project={project} edits={edits} busy={busy} hasFolder={folder !== null} setStatus={p.setStatus} />
      {file && <RulesFileDialog project={project} file={file} close={(changed) => { setFile(null); if (changed) readRules(); }} />}
    </>
  );
}
