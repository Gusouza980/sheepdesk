// Incidentes e a base de soluções do time.
import { useCallback, useEffect, useState } from "react";
import { flowApi, folderOf, type Incident, type IncidentBody, type IncidentNote, type IncidentTexts, type Investigation, LEVELS, levelName, type NoteKind, peopleOf, projectName, type Solution, useWork } from "./flow";
import { IconAlert, IconCheck, IconPlus, IconSearch } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { Failed, NeedsUpdate, Similar, SolutionText } from "./OrgFlow";
import type { OrgProps } from "./OrgPeople";
import { type Local, type OrgStatus, day, when } from "./org";
import { canSetStandards } from "./team";
import { memberName } from "./work";
import { tr } from "./i18n";

type Props = OrgProps & { local: Local[]; setStatus: (s: OrgStatus) => void };

export default function OrgIncidents(props: Props) {
  return props.view.delivery ? <Incidents {...props} /> : <NeedsUpdate />;
}

function Incidents(props: Props) {
  const { view } = props;
  const [part, setPart] = useState<"list" | "solutions">("list");
  const [open, setOpen] = useState<string | "new" | null>(null);
  const list = view.delivery!.incidents;
  const active = list.filter((i) => !i.closed_at).sort((a, b) => LEVELS.indexOf(a.severity) - LEVELS.indexOf(b.severity) || b.opened_at.localeCompare(a.opened_at));
  const closed = list.filter((i) => i.closed_at).sort((a, b) => b.closed_at!.localeCompare(a.closed_at!));
  return (
    <div className="stack">
      <div className="row between team-bar">
        <div className="segmented" role="group" aria-label={tr.flow.show}>
          {(["list", "solutions"] as const).map((p) => <button key={p} type="button" aria-pressed={part === p} className={part === p ? "active" : ""} onClick={() => setPart(p)}>{p === "list" ? tr.flow.incidentTab : tr.flow.solutionTab}</button>)}
        </div>
        {view.projects.length > 0 && <button type="button" className="primary" onClick={() => setOpen("new")}><IconPlus size={14} />{tr.flow.incidentNew}</button>}
      </div>
      {part === "solutions" ? <Solutions {...props} open={setOpen} /> : (
        <>
          <p className="muted small org-p lib-help">{tr.flow.incidentHelp}</p>
          {active.length === 0 && <div className="empty"><IconCheck size={28} className="ok" /><p>{tr.flow.incidentNone}</p></div>}
          {active.length > 0 && <Rows view={view} list={active} open={setOpen} />}
          {closed.length > 0 && <details className="team-group" open={active.length === 0}><summary><strong>{tr.flow.incidentClosed}</strong> <span className="tab-count">{closed.length}</span></summary><Rows view={view} list={closed} open={setOpen} /></details>}
        </>
      )}
      {open === "new" && <Compose {...props} close={(id) => setOpen(id ?? null)} />}
      {open && open !== "new" && <Detail key={open} {...props} id={open} close={() => setOpen(null)} />}
    </div>
  );
}

function Rows({ view, list, open }: { view: Props["view"]; list: Incident[]; open: (id: string) => void }) {
  return (
    <ul className="team-list">
      {list.map((i) => (
        <li key={i.id}>
          <button type="button" className="team-row" onClick={() => open(i.id)}>
            <span className={"team-turn" + (i.closed_at ? "" : i.severity === "critical" ? " flow-bad" : i.severity === "high" ? " is-changes" : "")}>{levelName(i.severity)}</span>
            <span className="team-what">
              <span className="team-title"><b>{i.title}</b></span>
              <span className="muted small">{[projectName(view, i.project_id), i.environment, i.owner_id ? tr.flow.with(memberName(view, i.owner_id)) : !i.closed_at && tr.flow.noOwner].filter(Boolean).join(" · ")}</span>
            </span>
            <span className="team-when small">{when(i.closed_at ?? i.opened_at)}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

function Solutions({ view, open }: Props & { open: (id: string) => void }) {
  const [text, setText] = useState("");
  const [found, setFound] = useState<Solution[] | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    let live = true;
    const timer = window.setTimeout(() => void flowApi.solutions(text, false).then((s) => { if (live) { setFound(s); setError(""); } }, (e) => live && setError(String(e))), text ? 400 : 0);
    return () => { live = false; window.clearTimeout(timer); };
  }, [text]);
  return (
    <div className="stack">
      <div className="flow-search"><IconSearch size={14} /><textarea rows={2} aria-label={tr.flow.solutionSearch} placeholder={tr.flow.solutionSearch} value={text} onChange={(e) => setText(e.target.value)} /></div>
      <p className="muted small org-p">{tr.flow.solutionHelp}</p>
      <Failed text={error} />
      {!found && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {found?.length === 0 && <div className="empty"><p>{text.trim() ? tr.flow.solutionNotFound : tr.flow.solutionEmpty}</p>{!text.trim() && <p className="muted small">{tr.flow.solutionEmptyText}</p>}</div>}
      {found && found.length > 0 && !text.trim() && <strong className="small">{tr.flow.solutionRecent}</strong>}
      {found?.map((s) => (
        <section key={s.id} className="team-item">
          <div className="row between">
            <span className="grow"><b>{s.title}</b> <span className="muted small">{[projectName(view, s.project_id), s.environment, levelName(s.severity), day(s.closed_at)].filter(Boolean).join(" · ")}</span></span>
            <button type="button" className="ghost" onClick={() => open(s.id)}>{tr.flow.incidentOpen}</button>
          </div>
          <SolutionText of={s} />
        </section>
      ))}
    </div>
  );
}

const EMPTY: IncidentTexts = { title: "", environment: "", severity: "high", owner: null, error: "", cause: "", fix: "" };

/** Título, ambiente, severidade e responsável: iguais ao abrir e ao editar. */
function Fields({ view, project, value: v, set }: { view: Props["view"]; project: string; value: IncidentTexts; set: (t: IncidentTexts) => void }) {
  const envs = [...new Set(view.delivery!.environments.filter((e) => e.project_id === project).map((e) => e.name))];
  return (
    <>
      <label>{tr.common.title}<input required maxLength={120} value={v.title} onChange={(e) => set({ ...v, title: e.target.value })} /></label>
      <label>{tr.flow.environment}<input list="flow-envs" maxLength={40} value={v.environment} onChange={(e) => set({ ...v, environment: e.target.value })} /><datalist id="flow-envs">{envs.map((e) => <option key={e} value={e} />)}</datalist></label>
      <label>{tr.flow.severity}<select value={v.severity} onChange={(e) => set({ ...v, severity: e.target.value as IncidentTexts["severity"] })}>{LEVELS.map((l) => <option key={l} value={l}>{levelName(l)}</option>)}</select></label>
      <label>{tr.flow.owner}<select value={v.owner ?? ""} onChange={(e) => set({ ...v, owner: e.target.value || null })}><option value="">{tr.flow.noOwner}</option>{peopleOf(view, project).map((m) => <option key={m.user_id} value={m.user_id}>{m.name}</option>)}</select></label>
    </>
  );
}

function Compose(props: Props & { close: (id?: string) => void }) {
  const { view, status, local, setStatus, close } = props;
  const [project, setProject] = useState((view.projects.find((p) => folderOf(local, p.id) !== null) ?? view.projects[0]).id);
  const [t, setT] = useState<IncidentTexts>({ ...EMPTY, owner: status.user_id });
  const [preview, setPreview] = useState<Awaited<ReturnType<typeof flowApi.previewIncident>> | null>(null);
  const { busy, error, run, setError } = useWork();
  const leave = () => { if (!(t.title.trim() || t.error.trim()) || window.confirm(tr.work.discard)) close(); };
  if (preview)
    return (
      <Dialog title={tr.flow.incidentPreview} busy={busy} close={leave}>
        <Warn hidden={preview.hidden.length > 0} />
        <Failed text={error} />
        <div className="work-out">
          <div className="muted small">{[projectName(view, project), preview.texts.environment, levelName(preview.texts.severity), preview.texts.owner ? tr.flow.with(memberName(view, preview.texts.owner)) : tr.flow.noOwner].filter(Boolean).join(" · ")}</div>
          <strong>{preview.texts.title}</strong>
          <SolutionText of={preview.texts} />
        </div>
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => { setPreview(null); setError(""); }}>{tr.work.backToEdit}</button>
          <button type="button" className="primary" disabled={busy} onClick={() => void run(async () => { const made = await flowApi.openIncident(project, t, preview.token); setStatus(made.status); close(made.id); })}>{busy ? tr.work.sending : tr.flow.incidentOpenNow}</button>
        </div>
      </Dialog>
    );
  return (
    <Dialog title={tr.flow.incidentNew} busy={busy} close={leave}>
      <form className="stack" onSubmit={(e) => { e.preventDefault(); void run(async () => setPreview(await flowApi.previewIncident(project, t))); }}>
        <div className="work-two">
          <label>{tr.common.project}<select autoFocus value={project} onChange={(e) => { setProject(e.target.value); setT({ ...t, owner: status.user_id }); }}>{view.projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}</select></label>
          <Fields view={view} project={project} value={t} set={setT} />
        </div>
        <label>{tr.flow.errorText}<textarea rows={6} className="mono" maxLength={8000} value={t.error} onChange={(e) => setT({ ...t, error: e.target.value })} /></label>
        <Similar view={view} text={`${t.title}\n${t.error}`} />
        <Failed text={error} />
        <div className="row end"><button type="button" disabled={busy} onClick={leave}>{tr.common.cancel}</button><button type="submit" className="primary" disabled={busy}>{tr.work.review}</button></div>
      </form>
    </Dialog>
  );
}

function Warn({ hidden }: { hidden: boolean }) {
  return (
    <>
      <div className="banner warning small"><IconAlert size={14} /><span className="grow">{tr.flow.incidentWho}</span></div>
      <p className={"small org-p " + (hidden ? "lib-warn" : "muted")}>{hidden ? tr.work.previewHidden : tr.work.previewClean}</p>
    </>
  );
}

function Detail(props: Props & { id: string; close: () => void }) {
  const { view, status, setStatus, id, close } = props;
  const [body, setBody] = useState<IncidentBody | null>(null);
  const [draft, setDraft] = useState<IncidentTexts | null>(null);
  const [cleaned, setCleaned] = useState(false);
  const { busy, error, run, setError } = useWork();
  const read = useCallback(() => flowApi.incident(id).then(setBody, (e) => setError(String(e))), [id, setError]);
  useEffect(() => void read(), [read]);
  const textsOf = (b: IncidentBody): IncidentTexts => ({ title: b.title, environment: b.environment, severity: b.severity, owner: b.owner_id, error: b.error, cause: b.cause, fix: b.fix });
  const dirty = !!body && !!draft && JSON.stringify(draft) !== JSON.stringify(textsOf(body));
  const leave = () => { if (!dirty || window.confirm(tr.work.discard)) close(); };
  const lead = !!body && canSetStandards(status, view, body.project_id);
  const save = () => run(async () => {
    const done = await flowApi.saveIncident(id, body!.updated_at, draft!);
    setCleaned(!done.sent);
    if (!done.sent) return setDraft(done.texts);
    setStatus(done.status!);
    setDraft(null);
    await read();
  });
  const area = (label: string, k: "error" | "cause" | "fix", max: number) => <label>{label}<textarea rows={k === "error" ? 6 : 4} className={k === "error" ? "mono" : ""} maxLength={max} value={draft![k]} onChange={(e) => setDraft({ ...draft!, [k]: e.target.value })} /></label>;
  return (
    <Dialog title={body?.title ?? tr.flow.incidentTab} busy={busy} close={leave}>
      <Failed text={error} />
      {!body && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {body && !draft && (
        <>
          <p className="muted small org-p">{[projectName(view, body.project_id), body.environment, levelName(body.severity), body.owner_id ? tr.flow.with(memberName(view, body.owner_id)) : tr.flow.noOwner, body.closed_at ? tr.flow.closedAt(when(body.closed_at)) : tr.flow.openedAt(when(body.opened_at))].filter(Boolean).join(" · ")}</p>
          {(body.error || body.cause || body.fix) && <div className="work-out"><SolutionText of={body} /></div>}
          {!body.closed_at && !body.fix && <p className="muted small org-p">{tr.flow.needsFix}</p>}
          <div className="row">
            <button type="button" disabled={busy} onClick={() => setDraft(textsOf(body))}>{body.fix || body.closed_at ? tr.common.edit : tr.flow.writeFix}</button>
            {(body.closed_at || body.fix) && <button type="button" className={body.closed_at ? "" : "primary"} disabled={busy} onClick={() => void run(async () => { setStatus(await flowApi.closeIncident(id, !body.closed_at)); await read(); })}>{body.closed_at ? tr.work.reopen : tr.flow.closeIncident}</button>}
          </div>
          <section className="stack flow-part">
            <strong className="small">{tr.flow.timeline}</strong>
            <ul className="work-replies">
              {body.notes.map((n) => (
                <li key={n.id}>
                  <div className="small row between"><span><strong>{n.author_id ? memberName(view, n.author_id) : tr.flow.someoneGone}</strong> {noteName(n.kind)} <span className="muted">{when(n.at)}</span></span>
                    {n.body && (n.author_id === status.user_id || lead) && <button type="button" className="ghost" disabled={busy} onClick={() => window.confirm(tr.flow.noteDelete) && void run(async () => { await flowApi.removeNote(n.id); await read(); })}>{tr.common.delete}</button>}
                  </div>
                  {n.body && <div className={"work-text flow-note" + (n.kind === "log" ? " mono" : "")}>{n.body}</div>}
                </li>
              ))}
            </ul>
          </section>
          {!body.closed_at && <AddNote {...props} project={body.project_id} added={read} />}
        </>
      )}
      {body && draft && (
        <form className="stack" onSubmit={(e) => { e.preventDefault(); void save(); }}>
          <div className="work-two"><Fields view={view} project={body.project_id} value={draft} set={setDraft} /></div>
          {area(tr.flow.errorText, "error", 8000)}
          {area(tr.flow.causeText, "cause", 4000)}
          {area(tr.flow.fixText, "fix", 4000)}
          {cleaned && <p className="small org-p lib-warn" role="alert">{tr.flow.cleaned}</p>}
          <p className="muted small org-p">{tr.flow.incidentWho}</p>
          <div className="row end"><button type="button" disabled={busy} onClick={() => { if (!dirty || window.confirm(tr.work.discard)) { setDraft(null); setCleaned(false); setError(""); } }}>{tr.common.cancel}</button><button type="submit" className="primary" disabled={busy}>{tr.common.save}</button></div>
        </form>
      )}
      {!draft && (
        <div className="row between work-foot">
          {body && (lead || (!body.closed_at && body.created_by === status.user_id)) ? <button type="button" className="ghost danger-text" disabled={busy} onClick={() => window.confirm(tr.flow.incidentDelete) && void run(async () => { setStatus(await flowApi.removeIncident(id)); close(); })}>{tr.common.delete}</button> : <span />}
          <button type="button" disabled={busy} onClick={close}>{tr.common.close}</button>
        </div>
      )}
    </Dialog>
  );
}

const noteName = (k: IncidentNote["kind"]) => ({ opened: tr.flow.didOpen, closed: tr.flow.didClose, reopened: tr.flow.didReopen, note: tr.flow.didNote, log: tr.flow.didLog, investigation: tr.flow.didInvestigate })[k];

function AddNote({ id, project, local, added }: Props & { id: string; project: string; added: () => Promise<void> }) {
  const [kind, setKind] = useState<NoteKind>("note");
  const [text, setText] = useState("");
  const [preview, setPreview] = useState<{ body: string; hidden: boolean; token: string } | null>(null);
  const [past, setPast] = useState<Investigation[] | null>(null);
  const { busy, error, run, setError } = useWork();
  const folder = folderOf(local, project);
  useEffect(() => {
    if (kind === "investigation" && past === null) flowApi.investigations(project).then(setPast, () => setPast([]));
  }, [kind, past, project]);
  if (preview)
    return (
      <section className="stack flow-part">
        <strong className="small">{tr.flow.notePreview}</strong>
        <Warn hidden={preview.hidden} />
        <Failed text={error} />
        <div className="work-out"><div className={"work-text" + (kind === "log" ? " mono" : "")}>{preview.body}</div></div>
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => { setPreview(null); setError(""); }}>{tr.work.backToEdit}</button>
          <button type="button" className="primary" disabled={busy} onClick={() => void run(async () => { await flowApi.addNote(id, kind, text, preview.token); setPreview(null); setText(""); await added(); })}>{tr.flow.noteAdd}</button>
        </div>
      </section>
    );
  return (
    <form className="stack flow-part" onSubmit={(e) => { e.preventDefault(); void run(async () => setPreview(await flowApi.previewNote(id, kind, text))); }}>
      <div className="row between">
        <strong className="small">{tr.flow.noteNew}</strong>
        <div className="segmented" role="group" aria-label={tr.flow.noteNew}>
          {(["note", "log", "investigation"] as const).map((k) => <button key={k} type="button" aria-pressed={kind === k} className={kind === k ? "active" : ""} onClick={() => setKind(k)}>{{ note: tr.flow.noteText, log: tr.flow.noteLog, investigation: tr.flow.noteInvestigation }[k]}</button>)}
        </div>
      </div>
      {kind === "log" && <p className="muted small org-p">{tr.flow.logHint}</p>}
      {kind === "investigation" && (past === null ? <p className="muted small org-p">{tr.common.loading}</p> : past.length === 0 ? <p className="muted small org-p">{folder === null ? tr.flow.noInvestigationFolder : tr.flow.noInvestigation}</p> : (
        <select className="work-pick" aria-label={tr.flow.pickInvestigation} defaultValue="" onChange={(e) => setText(past.find((i) => i.id === e.target.value)?.text ?? "")}>
          <option value="">{tr.flow.pickInvestigation}</option>
          {past.map((i) => <option key={i.id} value={i.id}>{when(i.created_at)} · {i.server} · {i.question.slice(0, 80)}</option>)}
        </select>
      ))}
      <textarea required rows={kind === "note" ? 3 : 7} className={kind === "log" ? "mono" : ""} aria-label={tr.flow.noteNew} value={text} onChange={(e) => setText(e.target.value)} />
      <Failed text={error} />
      <div className="row end"><button type="submit" disabled={busy || !text.trim()}>{tr.work.review}</button></div>
    </form>
  );
}
