// Passar o bastão e pedir ajuda: a caixa de entrada, o envio com prévia e "abrir no ponto".
import { useCallback, useEffect, useState } from "react";
import type { InitialLaunch } from "./AiSessionsTab";
import type { Project } from "./api";
import { IconAlert, IconChevronRight, IconGitBranch, IconPlus, IconSparkles } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { Similar } from "./OrgFlow";
import type { OrgProps } from "./OrgPeople";
import { when, type Local, type OrgStatus, type View } from "./org";
import { memberName, recipient, waiting, workApi, type Conversation, type Handoff, type HandoffBody, type HandoffDraft, type HandoffPreview, type Place } from "./work";
import { tr } from "./i18n";

type Props = OrgProps & {
  projects: Project[];
  local: Local[];
  setStatus: (s: OrgStatus) => void;
  openProject: (id: number) => void;
  startWithAi: (launch: InitialLaunch) => void;
  goJoin: () => void;
  /** A passagem a abrir ao entrar. */
  start?: string;
};
const folderOf = (local: Local[], project: string) => {
  const l = local.find((x) => x.project === project);
  return l?.linked ?? l?.matches[0] ?? null;
};
const kindName = (k: Handoff["kind"]) => (k === "help" ? tr.work.kindHelp : tr.work.kindHandoff);

export default function OrgHandoffs(props: Props) {
  const { view, status } = props;
  const [opened, setOpened] = useState<string | "new" | null>(props.start ?? null);
  if (!view.work) return <div className="banner warning small"><span className="grow">{tr.work.needsUpdate}</span></div>;
  const all = view.work.handoffs;
  const mine = waiting(view, status.user_id);
  const sent = all.filter((h) => !h.closed_at && h.sender_id === status.user_id);
  const closed = all.filter((h) => h.closed_at);
  const current = all.find((h) => h.id === opened);

  return (
    <div className="stack">
      <div className="row between">
        <p className="muted small org-p lib-help grow">{tr.work.handoffHelp} {tr.work.handoffRetention}</p>
        {view.projects.length > 0 && <button type="button" className="primary" onClick={() => setOpened("new")}><IconPlus size={14} />{tr.work.handoffNew}</button>}
      </div>
      {all.length === 0 ? (
        <div className="empty"><p>{tr.work.handoffEmpty}</p><p className="muted small">{tr.work.handoffEmptyText}</p></div>
      ) : (
        <>
          <Group title={tr.work.received} list={mine} empty={tr.work.receivedEmpty} {...props} open={setOpened} />
          {sent.length > 0 && <Group title={tr.work.sent} list={sent} {...props} open={setOpened} />}
          {closed.length > 0 && <Group title={tr.work.closed} list={closed} {...props} open={setOpened} />}
        </>
      )}
      {opened === "new" && <Compose {...props} close={(s) => { setOpened(null); if (s) props.setStatus(s); }} />}
      {current && <Detail key={current.id} {...props} handoff={current} close={() => setOpened(null)} />}
    </div>
  );
}

function Group({ title, list, empty, view, status, open }: { title: string; list: Handoff[]; empty?: string; view: View; status: OrgStatus; open: (id: string) => void }) {
  return (
    <section className="card">
      <strong className="card-title">{title}</strong>
      {list.length === 0 && <p className="muted small org-p">{empty}</p>}
      <ul className="lib-list">
        {list.map((h) => (
          <li key={h.id}>
            <button type="button" className="work-row" onClick={() => open(h.id)}>
              <span className="grow">
                <strong>{h.title}</strong>
                <span className="muted small">
                  {kindName(h.kind)} {h.sender_id === status.user_id ? tr.work.to(recipient(view, h)) : tr.work.from(memberName(view, h.sender_id))}
                  {" · "}{view.projects.find((p) => p.id === h.project_id)?.name ?? "?"}
                  {h.replies > 0 && ` · ${tr.work.repliesCount(h.replies)}`}
                </span>
              </span>
              <span className="muted small">{when(h.created_at)}</span>
              <IconChevronRight size={14} />
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

const TEXTS = ["problem", "error", "tried", "summary"] as const;
const labelOf = (k: (typeof TEXTS)[number]) => ({ problem: tr.work.problem, error: tr.work.errorShown, tried: tr.work.triedShown, summary: tr.work.summary })[k];

/** Só texto: o que veio de outra pessoa não vira link, imagem nem HTML. */
function Texts({ of }: { of: { branch: string } & Record<(typeof TEXTS)[number], string> }) {
  return (
    <dl className="work-facts">
      {of.branch && <><dt>{tr.work.branch}</dt><dd><code>{of.branch}</code></dd></>}
      {TEXTS.filter((k) => of[k]).map((k) => [<dt key={k}>{labelOf(k)}</dt>, <dd key={`${k}-text`} className={"work-text" + (k === "error" ? " mono" : "")}>{of[k]}</dd>])}
    </dl>
  );
}

function Compose({ view, status, projects, local, close }: Props & { close: (s?: OrgStatus) => void }) {
  const start = view.projects.find((p) => folderOf(local, p.id) !== null) ?? view.projects[0];
  const branchOf = (project: string) => projects.find((p) => p.id === folderOf(local, project))?.branch ?? "";
  const [draft, setDraft] = useState<HandoffDraft>({ project: start.id, user: null, team: null, kind: "handoff", title: "", branch: branchOf(start.id), problem: "", error: "", tried: "", summary: "" });
  const [preview, setPreview] = useState<HandoffPreview | null>(null);
  const [talks, setTalks] = useState<Conversation[] | null>(null);
  const [talk, setTalk] = useState("");
  const [busy, setBusy] = useState<"" | "preview" | "send" | "summary">("");
  const [error, setError] = useState("");
  const set = (part: Partial<HandoffDraft>) => setDraft((d) => ({ ...d, ...part }));
  const project = view.projects.find((p) => p.id === draft.project)!;
  // Só quem vê o projeto. O banco confere de novo.
  const teams = view.teams.filter((t) => project.everyone || project.teams.includes(t.id));
  const people = view.members.filter((m) => m.user_id !== status.user_id && (project.everyone || m.role !== "dev" || view.teams.some((t) => project.teams.includes(t.id) && t.members.some((x) => x.user_id === m.user_id))));
  const to = draft.user ? `u:${draft.user}` : draft.team ? `t:${draft.team}` : "";

  useEffect(() => {
    let live = true;
    setTalks(null);
    setTalk("");
    workApi.conversations(draft.project).then((t) => live && setTalks(t), () => live && setTalks([]));
    return () => { live = false; };
  }, [draft.project]);

  async function run(what: typeof busy, work: () => Promise<void>) {
    setBusy(what);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy("");
    }
  }
  // Escape e Cancelar não jogam fora em silêncio o que já foi escrito.
  const leave = () => {
    const wrote = [draft.title, draft.problem, draft.error, draft.tried, draft.summary].some((t) => t.trim());
    if (!wrote || window.confirm(tr.work.discard)) close();
  };
  const area = (k: (typeof TEXTS)[number], rows: number) => (
    <textarea rows={rows} className={k === "error" ? "mono" : ""} value={draft[k]} onChange={(e) => set({ [k]: e.target.value })} />
  );

  if (preview) {
    return (
      <Dialog title={tr.work.previewTitle} busy={busy !== ""} close={leave}>
        <div className="banner warning small"><IconAlert size={14} /><span className="grow">{tr.work.previewOwner}</span></div>
        <p className={"small org-p " + (preview.hidden.length ? "lib-warn" : "muted")}>{preview.hidden.length ? tr.work.previewHidden : tr.work.previewClean}</p>
        {error && <div className="banner danger small" role="alert">{error}</div>}
        <div className="work-out">
          <div className="muted small">{kindName(draft.kind)} · {project.name} · {tr.work.previewWho(draft.user || draft.team ? recipient(view, { to_user: draft.user, to_team: draft.team }) : tr.work.leadsLong)}</div>
          <strong>{preview.title}</strong>
          <Texts of={preview} />
        </div>
        <div className="row end">
          <button type="button" disabled={busy !== ""} onClick={() => setPreview(null)}>{tr.work.backToEdit}</button>
          <button type="button" className="primary" disabled={busy !== ""} onClick={() => void run("send", async () => {
            const next = await workApi.send(draft, preview.token);
            notify(tr.work.sentNote, preview.title, "success");
            close(next);
          })}>{busy === "send" ? tr.work.sending : tr.work.sendNow}</button>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog title={tr.work.handoffNew} busy={busy !== ""} close={leave}>
      <form className="stack" onSubmit={(e) => { e.preventDefault(); void run("preview", async () => setPreview(await workApi.preview(draft))); }}>
        <div className="segmented" role="group" aria-label={tr.work.handoffNew}>
          {(["handoff", "help"] as const).map((k) => <button key={k} type="button" className={draft.kind === k ? "active" : ""} aria-pressed={draft.kind === k} onClick={() => set({ kind: k })}>{k === "help" ? tr.work.kindHelpDo : tr.work.kindHandoffDo}</button>)}
        </div>
        <div className="work-two">
          <label>
            {tr.common.project}
            <select disabled={busy !== ""} value={draft.project} onChange={(e) => set({ project: e.target.value, branch: branchOf(e.target.value), user: null, team: null, summary: "" })}>
              {view.projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
          <label>
            {tr.work.whoReceives}
            <select value={to} onChange={(e) => { const [kind, id] = e.target.value.split(":"); set({ user: kind === "u" ? id : null, team: kind === "t" ? id : null }); }}>
              <option value="">{tr.work.leadsLong}</option>
              {teams.length > 0 && <optgroup label={tr.work.teams}>{teams.map((t) => <option key={t.id} value={`t:${t.id}`}>{t.name}</option>)}</optgroup>}
              {people.length > 0 && <optgroup label={tr.work.people}>{people.map((m) => <option key={m.user_id} value={`u:${m.user_id}`}>{m.name}</option>)}</optgroup>}
            </select>
          </label>
          <label>
            {tr.work.subject}
            <input required autoFocus maxLength={120} value={draft.title} onChange={(e) => set({ title: e.target.value })} />
          </label>
          <label>
            {tr.work.branch}
            <input className="mono" maxLength={250} spellCheck={false} value={draft.branch} onChange={(e) => set({ branch: e.target.value })} />
            <span className="muted small">{tr.work.branchHint}</span>
          </label>
        </div>
        <label>{tr.work.problem}{area("problem", 3)}</label>
        <label>{tr.work.errorText}{area("error", 3)}</label>
        {draft.kind === "help" && <Similar view={view} text={`${draft.title}\n${draft.problem}\n${draft.error}`} />}
        <label>{tr.work.tried}{area("tried", 3)}</label>
        <div className="sk-field">
          <span>{tr.work.summary}</span>
          <span className="muted small">{tr.work.summaryHint}</span>
          {talks && talks.length === 0 && <span className="muted small">{tr.work.summaryNone}</span>}
          {talks && talks.length > 0 && (
            <div className="row">
              <select className="grow work-pick" aria-label={tr.work.summaryPick} value={talk} onChange={(e) => setTalk(e.target.value)}>
                <option value="">{tr.work.summaryPick}...</option>
                {talks.map((t) => <option key={`${t.cli}:${t.id}`} value={`${t.cli}:${t.id}`}>{when(t.updated_at)} · {t.cli} · {t.title}</option>)}
              </select>
              <button type="button" disabled={!talk || busy !== ""} onClick={() => void run("summary", async () => {
                const at = talk.indexOf(":");
                const text = await workApi.summary(draft.project, talk.slice(at + 1), talk.slice(0, at));
                set({ summary: text });
              })}><IconSparkles size={14} />{busy === "summary" ? tr.work.summaryMaking : tr.work.summaryMake}</button>
            </div>
          )}
          {(draft.summary || (talks && talks.length > 0)) && <textarea rows={4} aria-label={tr.work.summary} value={draft.summary} onChange={(e) => set({ summary: e.target.value })} />}
        </div>
        {error && <div className="banner danger small" role="alert">{error}</div>}
        <div className="row end">
          <button type="button" disabled={busy !== ""} onClick={leave}>{tr.common.cancel}</button>
          <button type="submit" className="primary" disabled={busy !== ""}>{tr.work.review}</button>
        </div>
      </form>
    </Dialog>
  );
}

function Detail(props: Props & { handoff: Handoff; close: () => void }) {
  const { view, status, handoff, local, setStatus, close } = props;
  const [body, setBody] = useState<HandoffBody | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [text, setText] = useState("");
  const [note, setNote] = useState("");
  const folder = folderOf(local, handoff.project_id);
  const mine = handoff.sender_id === status.user_id;

  const read = useCallback(() => workApi.read(handoff.id).then(setBody, (e) => setError(String(e))), [handoff.id]);
  useEffect(() => void read(), [read, handoff.replies]);

  async function run(work: () => Promise<void>) {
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
  const reply = () => run(async () => {
    setNote("");
    const done = await workApi.reply(handoff.id, text);
    if (done.status) {
      setText("");
      setStatus(done.status);
      await read();
    } else {
      setText(done.body);
      setNote(tr.work.replyHidden);
    }
  });

  return (
    <Dialog title={handoff.title} busy={busy} close={close}>
      <p className="muted small org-p">
        {kindName(handoff.kind)} {tr.work.from(memberName(view, handoff.sender_id))} {tr.work.to(recipient(view, handoff))} · {view.projects.find((p) => p.id === handoff.project_id)?.name ?? "?"} · {tr.work.opened(when(handoff.created_at))}
      </p>
      {error && <div className="banner danger small" role="alert"><span className="grow wrap">{error}</span></div>}
      {!body && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {body && <div className="work-out"><Texts of={body} /></div>}
      {body && !mine && <Here {...props} folder={folder} busy={busy} run={run} branch={body.branch} />}
      {body && body.replies.length > 0 && (
        <div className="stack">
          <strong className="small">{tr.work.replies}</strong>
          <ul className="work-replies">
            {body.replies.map((r) => <li key={r.id}><div className="small"><strong>{memberName(view, r.author_id)}</strong> <span className="muted">{when(r.at)}</span></div><div className="work-text">{r.body}</div></li>)}
          </ul>
        </div>
      )}
      {body && !handoff.closed_at && (
        <form className="stack" onSubmit={(e) => { e.preventDefault(); void reply(); }}>
          <label>{tr.work.reply}<textarea required rows={3} maxLength={4000} value={text} onChange={(e) => setText(e.target.value)} /></label>
          {note && <p className="small org-p lib-warn" role="alert">{note}</p>}
          <div className="row end"><button type="submit" className="primary" disabled={busy || !text.trim()}>{tr.work.reply}</button></div>
        </form>
      )}
      <div className="row between work-foot">
        <button type="button" className="ghost danger-text" disabled={busy} onClick={() => window.confirm(tr.work.removeConfirm) && void run(async () => { const s = await workApi.remove(handoff.id); close(); setStatus(s); })}>{tr.work.remove}</button>
        <div className="row">
          <button type="button" disabled={busy} onClick={() => void run(async () => setStatus(await workApi.close(handoff.id, !handoff.closed_at)))}>{handoff.closed_at ? tr.work.reopen : tr.work.close}</button>
          <button type="button" disabled={busy} onClick={close}>{tr.common.close}</button>
        </div>
      </div>
    </Dialog>
  );
}

/** A pasta deste computador em relação à branch: mostra, busca e troca, sempre a pedido. */
function Here({ handoff, folder, branch, busy, run, openProject, startWithAi, goJoin }: Props & { handoff: Handoff; folder: number | null; branch: string; busy: boolean; run: (work: () => Promise<void>) => Promise<void> }) {
  const [place, setPlace] = useState<Place | null>(null);
  const [failed, setFailed] = useState("");
  const [fetching, setFetching] = useState(false);
  const look = useCallback(async () => {
    if (folder === null || !branch) return;
    await workApi.place(folder, branch).then((p) => { setPlace(p); setFailed(""); }, (e) => setFailed(String(e)));
  }, [folder, branch]);
  useEffect(() => void look(), [look]);

  if (folder === null) return <div className="banner info small"><span className="grow">{tr.work.noFolder}</span><button type="button" onClick={goJoin}>{tr.work.goJoin}</button></div>;
  const elsewhere = place && place.branch !== "here";
  return (
    <div className="stack work-here">
      {failed && <p className="small org-p danger-text">{failed}</p>}
      {place && (
        <p className="small org-p">
          <IconGitBranch size={12} /> {place.branch === "here" ? tr.work.placeHere : tr.work.placeCurrent(place.current)} {place.branch === "missing" && tr.work.placeMissing}
          {elsewhere && place.dirty && <span className="lib-warn"> {tr.work.placeDirty}</span>}
        </p>
      )}
      <div className="row work-actions">
        <button type="button" onClick={() => openProject(folder)}>{tr.work.openProject}</button>
        {elsewhere && (
          <button type="button" disabled={busy} onClick={() => { setFetching(true); void run(async () => { await workApi.fetch(folder); await look(); }).finally(() => setFetching(false)); }}>{fetching ? tr.work.fetching : tr.work.fetch}</button>
        )}
        {elsewhere && place.branch !== "missing" && (
          <button type="button" className="primary" disabled={busy || place.dirty} onClick={() => void run(async () => setPlace(await workApi.switchTo(folder, branch)))}>{tr.work.switchTo(branch)}</button>
        )}
        <button type="button" className="ghost" disabled={busy} title={tr.work.askAiHint} onClick={() => void run(async () => {
          const prompt = await workApi.prompt(handoff.id);
          startWithAi({ projectId: folder, prompt, branch: `ai/${branch.replace(/[^A-Za-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40).toLowerCase() || "handoff"}` });
        })}><IconSparkles size={14} />{tr.work.askAi}</button>
      </div>
      <p className="muted small org-p">{tr.work.askAiHint}</p>
    </div>
  );
}
