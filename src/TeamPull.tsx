// Um PR da equipe: o código com os comentários na linha, o que foi pedido e o review que a pessoa
// monta. Nada vai para o GitHub/GitLab sem a prévia e o clique em enviar.
import { openUrl } from "@tauri-apps/plugin-opener";
import { ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { PullFile, SEVERITY_NAMES } from "./ai";
import type { InitialLaunch } from "./AiSessionsTab";
import type { Project } from "./api";
import { parseDiff } from "./diff";
import DiffView from "./DiffView";
import { IconAlert, IconArrowLeft, IconCheck, IconCode, IconEdit, IconExternalLink, IconEye, IconSparkles, IconTrash, IconX } from "./Icons";
import Markdown from "./Markdown";
import { notify } from "./notifications";
import type { OrgProps } from "./OrgPeople";
import type { Local, TeamProject } from "./org";
import { ago } from "./PullRequests";
import { cancelJob, canReview, canSetStandards, Detail, dismissJob, Draft, DraftItem, policyOf, reviewKey, startReview, teamApi, Thread, useJob, Verdict } from "./team";
import { signalName } from "./TeamQueue";
import { RuleDialog, RuleDraft } from "./TeamRules";
import { locale, tr } from "./i18n";

type Tab = "files" | "asked" | "mine" | "about";
type Props = OrgProps & {
  project: TeamProject;
  number: number;
  projects: Project[];
  local: Local[];
  startWithAi: (launch: InitialLaunch) => void;
  openSettings: () => void;
  close: (changed: boolean) => void;
};
const BADGE: Record<string, string> = { added: "A", removed: "D", renamed: "R", copied: "R" };
const newId = () => `me-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
const verdictName = (v: Verdict) => ({ comment: tr.team.verdictComment, approve: tr.team.verdictApprove, changes: tr.team.verdictChanges })[v];

export default function TeamPull(props: Props) {
  const { project, number, status, view, local, projects } = props;
  const [data, setData] = useState<Detail | null>(null);
  const [error, setError] = useState("");
  const [tab, setTab] = useState<Tab>("files");
  const [draft, setDraft] = useState<Draft>({ items: [], body: "", head_sha: "", ai_at: 0 });
  const [target, setTarget] = useState<{ path: string; line: number | null } | null>(null);
  const [writing, setWriting] = useState<string | null>(null);
  const [rule, setRule] = useState<RuleDraft | null>(null);
  const [sending, setSending] = useState(false);
  const [changed, setChanged] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const job = useJob(reviewKey(project.id, number));

  // Rascunho: guardado a cada pausa e ao sair.
  const pending = useRef<{ timer: number; draft: Draft } | null>(null);
  const flush = useCallback(async () => {
    if (!pending.current) return;
    window.clearTimeout(pending.current.timer);
    const { draft } = pending.current;
    pending.current = null;
    await teamApi.saveDraft(project.id, number, draft).catch((e) => setError(String(e)));
  }, [project.id, number]);
  useEffect(() => () => void flush(), [flush]);
  const change = useCallback((next: Draft) => {
    setDraft(next);
    if (pending.current) window.clearTimeout(pending.current.timer);
    pending.current = { draft: next, timer: window.setTimeout(() => void flush(), 600) };
  }, [flush]);

  const first = useRef(true);
  const load = useCallback(async () => {
    setError("");
    try {
      await flush();
      const got = await teamApi.pull(project.id, number);
      setData(got);
      // O que foi escrito durante a leitura vale mais que o lido.
      let next = pending.current?.draft ?? got.draft;
      // Propostas novas da IA trocam as anteriores que ninguém aceitou.
      if (got.ai && got.ai.at > next.ai_at) {
        next = { ...next, ai_at: got.ai.at, head_sha: next.head_sha || got.ai.head_sha, items: [...next.items.filter((i) => !i.proposed), ...got.ai.items] };
        change(next);
      } else setDraft(next);
      if (first.current) {
        first.current = false;
        const mine = got.pull.author.toLowerCase() === got.me.toLowerCase();
        if (mine && got.talk.threads.some((t) => t.resolved === false)) setTab("asked");
        else if (next.items.length) setTab("mine");
      }
    } catch (e) {
      setError(String(e));
    }
  }, [project.id, number, flush, change]);
  const running = !!job?.running;
  useEffect(() => {
    if (!running) void load();
  }, [load, running]);
  useEffect(() => root.current?.focus(), []);

  const pull = data?.pull;
  const author = !!data && data.pull.author.toLowerCase() === data.me.toLowerCase();
  const policy = policyOf(view, project.id);
  const here = local.find((l) => l.project === project.id);
  const folder = here?.linked ?? here?.matches[0] ?? null;
  const branchHere = projects.find((p) => p.id === folder)?.branch;
  const threads = data?.talk.threads ?? [];
  const open = threads.filter((t) => t.resolved === false);
  const accepted = draft.items.filter((i) => !i.proposed);
  const proposed = draft.items.filter((i) => i.proposed);
  const claim = view.review?.claims.find((c) => c.project_id === project.id && c.number === number);
  const claimer = claim && view.members.find((m) => m.user_id === claim.user_id)?.name;
  const pre = view.review?.pre_reviews.find((p) => p.project_id === project.id && p.branch === pull?.head);
  const canRule = !!view.review && canSetStandards(status, view, project.id);

  const update = (id: string, patch: Partial<DraftItem>) => change({ ...draft, items: draft.items.map((i) => (i.id === id ? { ...i, ...patch } : i)) });
  const remove = (id: string) => change({ ...draft, items: draft.items.filter((i) => i.id !== id) });
  function add(path: string, line: number) {
    const item: DraftItem = { id: newId(), path, line, body: "", severity: null, proposed: false };
    change({ ...draft, head_sha: draft.items.length ? draft.head_sha : pull!.head_sha, items: [...draft.items, item] });
    setWriting(item.id);
  }
  const makeRule = canRule ? (body: string, source: string) => setRule({ id: null, project: project.id, body: body.slice(0, 600), source: source || null, active: true }) : undefined;
  const goTo = (path: string, line: number | null) => {
    setTarget({ path, line });
    setTab("files");
  };
  const openAt = folder === null ? undefined : (path: string, line: number | null) => {
    teamApi.openAt(folder, path, line ?? 1).catch((e) => notify(tr.team.openEditor, String(e), "danger"));
  };
  async function claimIt() {
    const mine = claim?.user_id === status.user_id;
    if (claim && !mine && !window.confirm(tr.team.takeOver(claimer ?? "?"))) return;
    const error = await props.attempt(mine ? { kind: "release_review", project: project.id, number } : { kind: "claim_review", project: project.id, number, take: !!claim });
    setError(error);
  }

  const card = (item: DraftItem, place: boolean) => (
    <ItemCard
      key={item.id}
      item={item}
      place={place}
      editing={writing === item.id}
      edit={(on) => setWriting(on ? item.id : null)}
      save={(body) => { setWriting(null); if (body.trim()) update(item.id, { body, proposed: false }); else remove(item.id); }}
      accept={() => update(item.id, { proposed: false })}
      remove={() => remove(item.id)}
      goTo={item.line !== null ? () => goTo(item.path, item.line) : undefined}
      rule={makeRule && (() => makeRule(item.body, ""))}
    />
  );
  const thread = (t: Thread, place: boolean) => (
    <ThreadCard key={t.id} thread={t} place={place} project={project.id} number={number} forge={data!.forge} reload={() => { setChanged(true); void load(); }} goTo={goTo} openAt={openAt} rule={makeRule} />
  );
  const close = () => { void flush(); props.close(changed); };

  return (
    <div
      className="viewer pr-view"
      role="dialog"
      aria-label={`${project.name} #${number}`}
      tabIndex={-1}
      ref={root}
      onKeyDown={(e) => e.key === "Escape" && !(e.target as HTMLElement).closest("textarea, input, select, .overlay") && close()}
    >
      <header>
        <button type="button" onClick={close} title={tr.pulls.backEsc}><IconArrowLeft size={14} />{tr.team.queue}</button>
        <div className="grow">
          <div className="pr-title"><strong>{pull?.title ?? tr.common.loading}</strong> <span className="muted mono">#{number}</span></div>
          {pull && (
            <div className="muted small wrap">
              {project.name} · {pull.author} · <span className="mono">{pull.head}</span> → <span className="mono">{pull.base}</span> · <b className="plus">+{pull.additions ?? 0}</b> <b className="minus">−{pull.deletions ?? 0}</b>
              {claim && <> · {claim.user_id === status.user_id ? tr.team.youReviewing : tr.team.reviewing(claimer ?? "?")} ({ago(claim.since)})</>}
            </div>
          )}
        </div>
        {pull && data && (
          <>
            <button type="button" onClick={() => void openUrl(pull.url)}><IconExternalLink size={14} />{data.forge}</button>
            {!author && view.review && canReview(status, view, project.id) && (
              <button type="button" disabled={props.busy} title={tr.team.claimTitle} className={claim?.user_id === status.user_id ? "toggled" : ""} onClick={() => void claimIt()}>
                <IconEye size={14} />{claim?.user_id === status.user_id ? tr.team.release : tr.team.claim}
              </button>
            )}
            {!author && (
              <button type="button" className={tab === "mine" ? "" : "primary"} disabled={running} title={tr.team.aiTitle} onClick={() => { setTab("mine"); void startReview(project.id, number); }}>
                <IconSparkles size={14} />{data.ai ? tr.team.aiAgain : tr.team.aiPropose}
              </button>
            )}
          </>
        )}
      </header>

      <div className="tabs" role="tablist">
        {([
          ["files", tr.common.changes(data?.files.length ?? "…"), 0],
          ["asked", tr.team.tabAsked, open.length],
          ["mine", tr.team.tabMine, draft.items.length],
          ["about", tr.team.tabAbout, 0],
        ] as [Tab, string, number][]).map(([id, label, count]) => (
          <button key={id} type="button" role="tab" aria-selected={tab === id} className={tab === id ? "active" : ""} onClick={() => setTab(id)}>
            {label}{count > 0 && <span className="tab-count">{count}</span>}
          </button>
        ))}
      </div>

      {error && <div role="alert" className="banner danger"><span className="grow wrap">{error}</span><button type="button" onClick={() => void load()}>{tr.common.tryAgain2}</button></div>}
      {job && (job.error ? (
        <div role="alert" className="banner danger">
          <span className="grow wrap">{job.error}</span>
          <button type="button" onClick={() => { close(); props.openSettings(); }}>{tr.common.aiIntegrations}</button>
          <button type="button" onClick={() => dismissJob(reviewKey(project.id, number))}>{tr.common.close}</button>
        </div>
      ) : (
        <div className="banner working" role="status">
          <span className="spinner" />
          <span className="grow wrap"><b>{job.stage}</b>{job.chars > 0 && <span className="muted">{tr.pulls.charactersReceived(job.chars.toLocaleString(locale()))}</span>}</span>
          <span className="muted small">{tr.pulls.youCanCloseThisScreenWork}</span>
          <button type="button" onClick={() => cancelJob(reviewKey(project.id, number))}>{tr.common.cancel}</button>
          <span className="progress" />
        </div>
      ))}
      {pull && accepted.length > 0 && draft.head_sha && draft.head_sha !== pull.head_sha && (
        <div className="banner warning">
          <IconAlert size={15} />
          <span className="grow wrap">{tr.team.draftOld}</span>
          <button type="button" onClick={() => change({ ...draft, head_sha: pull.head_sha })}>{tr.team.draftChecked}</button>
        </div>
      )}
      {!data && !error && <div className="empty muted pr-empty">{tr.pulls.downloadingThePullRequest}</div>}

      {data && tab === "files" && (
        <Files data={data} project={project.id} number={number} target={target} items={draft.items} card={card} thread={thread} add={add} />
      )}

      {data && tab === "asked" && (
        <Asked
          data={data}
          author={author}
          folder={folder}
          otherBranch={folder !== null && branchHere && branchHere !== data.pull.head ? branchHere : ""}
          thread={thread}
          fix={async (ids) => {
            try {
              const prompt = await teamApi.fixPrompt(project.id, number, ids);
              close();
              props.startWithAi({ projectId: folder!, branch: data.pull.head, prompt });
            } catch (e) {
              setError(String(e));
            }
          }}
        />
      )}

      {data && tab === "mine" && (
        <div className="pr-body">
          {proposed.length === 0 && accepted.length === 0 && !running && (
            <div className="empty">
              <p><strong>{tr.team.mineEmpty}</strong></p>
              <p className="muted small">{author ? tr.team.mineEmptyAuthor : tr.team.mineEmptyText}</p>
            </div>
          )}
          {data.ai && (
            <section className="card">
              <div className="row between">
                <strong className="card-title">{tr.team.aiSummary}</strong>
                <span className="muted small">{data.ai.provider}{data.ai.model && ` · ${data.ai.model}`} · {ago(new Date(data.ai.at * 1000).toISOString())}</span>
              </div>
              {data.ai.head_sha !== data.pull.head_sha && <div className="banner warning small">{tr.pulls.prReceivedCommitsAfterThisReview}</div>}
              {data.ai.summary && <Markdown text={data.ai.summary} />}
              {data.ai.unparsed.map((text, i) => <div key={i}><div className="warn small">{tr.pulls.modelDidNotAnswerInRequested}</div><Markdown text={text} /></div>)}
              {data.ai.skipped.length > 0 && <details className="small muted"><summary>{tr.pulls.filesLeftOutOfAnalysis(data.ai.skipped.length)}</summary>{data.ai.skipped.map((s) => <div key={s} className="mono wrap">{s}</div>)}</details>}
              {data.ai.summary && !draft.body.trim() && <div className="row end"><button type="button" onClick={() => change({ ...draft, body: data.ai!.summary })}>{tr.team.useSummary}</button></div>}
            </section>
          )}
          {proposed.length > 0 && (
            <section className="team-section">
              <div className="row between">
                <h3>{tr.team.proposals} <span className="tab-count">{proposed.length}</span></h3>
                <div className="row">
                  <button type="button" onClick={() => change({ ...draft, items: draft.items.map((i) => ({ ...i, proposed: false })) })}>{tr.team.acceptAll}</button>
                  <button type="button" className="ghost" onClick={() => change({ ...draft, items: accepted })}>{tr.team.discardAll}</button>
                </div>
              </div>
              <p className="muted small org-p">{tr.team.proposalsText}</p>
              {proposed.map((i) => card(i, true))}
            </section>
          )}
          {accepted.length > 0 && (
            <section className="team-section">
              <h3>{tr.team.toSend} <span className="tab-count">{accepted.length}</span></h3>
              {accepted.map((i) => card(i, true))}
            </section>
          )}
          <section className="card">
            <label>
              <strong className="card-title">{tr.team.general}</strong>
              <textarea rows={5} value={draft.body} placeholder={tr.team.generalPlaceholder} onChange={(e) => change({ ...draft, body: e.target.value })} />
            </label>
            <div className="row between">
              <span className="muted small grow">{proposed.length > 0 ? tr.team.notAccepted(proposed.length) : tr.team.nothingYet}</span>
              <button type="button" className="primary" onClick={() => setSending(true)}>{tr.team.seePreview}</button>
            </div>
          </section>
        </div>
      )}

      {data && tab === "about" && (
        <div className="pr-body">
          {data.signals.length > 0 && (
            <section className="card">
              <strong className="card-title">{tr.team.signals}</strong>
              <div className="team-tags">{data.signals.map((s) => <span key={s} className="tag warn">{signalName(s)}</span>)}</div>
              <p className="muted small org-p">{tr.team.signalsText}</p>
            </section>
          )}
          {view.review && policy.pre_review !== "off" && (
            <section className="card">
              <strong className="card-title">{tr.team.preTitle}</strong>
              {!pre && <p className="muted small org-p">{tr.team.preNoneText}</p>}
              {pre && (
                <>
                  <p className="small org-p">
                    {pre.head_sha === data.pull.head_sha ? tr.team.preOn(ago(pre.at)) : tr.team.preOnOld(ago(pre.at))} {tr.team.preCounts(pre.open_counts.urgente, pre.open_counts.alto, pre.open_counts.medio, pre.open_counts.baixo)}
                  </p>
                  {pre.dismissed.length > 0 && <h4 className="team-h4">{tr.team.dismissedTitle}</h4>}
                  <ul className="team-plain">
                    {pre.dismissed.map((d, i) => (
                      <li key={i}>
                        <span className={"pill sev " + d.severity}>{SEVERITY_NAMES[d.severity]}</span> <b>{d.title}</b>
                        {d.file && <span className="mono small muted"> {d.file}{d.line ? `:${d.line}` : ""}</span>}
                        <div className="small">{d.reason}</div>
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </section>
          )}
          <section className="card">
            <strong className="card-title">{tr.team.history}</strong>
            {data.talk.opinions.filter((o) => o.verdict !== "comment" || o.body.trim()).length === 0 && <p className="muted small org-p">{tr.team.historyEmpty}</p>}
            <ul className="team-plain">
              {data.talk.opinions.filter((o) => o.verdict !== "comment" || o.body.trim()).map((o, i) => (
                <li key={i}>
                  <b>{o.author}</b> <span className={"tag" + (o.verdict === "changes" ? " team-bad" : o.verdict === "approve" ? " team-asked" : "")}>{{ approve: tr.team.didApprove, changes: tr.team.didAsk, comment: tr.team.didComment }[o.verdict]}</span>
                  {o.at && <span className="muted small"> {ago(o.at)}</span>}
                  {o.body.trim() && <Markdown text={o.body} />}
                </li>
              ))}
            </ul>
          </section>
          <section className="card">
            <strong className="card-title">{tr.pulls.prDescription}</strong>
            {data.pull.body.trim() ? <Markdown text={data.pull.body} /> : <p className="muted small org-p">{tr.team.noDescription}</p>}
          </section>
        </div>
      )}

      {sending && data && (
        <SendDialog
          data={data}
          accepted={accepted}
          skipped={proposed.length}
          body={draft.body}
          author={author}
          allowed={canReview(status, view, project.id)}
          project={project}
          close={(sent) => {
            setSending(false);
            if (sent) {
              // O que não foi enviado eram propostas: o rascunho recomeça.
              pending.current = null;
              setDraft({ items: [], body: "", head_sha: "", ai_at: 0 });
              setChanged(true);
              void load();
            }
          }}
        />
      )}
      {rule && <RuleDialog {...props} draft={rule} close={(saved) => { setRule(null); if (saved) notify(tr.team.ruleSaved, tr.team.ruleSavedText, "success"); }} />}
    </div>
  );
}

/** Um comentário que ainda não foi enviado: da pessoa, ou proposto pela IA. */
function ItemCard(p: { item: DraftItem; place: boolean; editing: boolean; edit: (on: boolean) => void; save: (body: string) => void; accept: () => void; remove: () => void; goTo?: () => void; rule?: () => void }) {
  const { item } = p;
  const [text, setText] = useState(item.body);
  useEffect(() => setText(item.body), [item.body, p.editing]);
  const cancel = () => (item.body ? p.edit(false) : p.remove());
  return (
    <article className={"team-item " + (item.proposed ? "is-proposed" : "is-mine")}>
      <div className="row">
        <span className="tag">{item.proposed ? tr.team.fromAi : tr.team.notSent}</span>
        {item.severity && item.proposed && <span className={"pill sev " + item.severity}>{SEVERITY_NAMES[item.severity]}</span>}
        <span className="grow wrap small mono muted">
          {p.place && (p.goTo ? <button type="button" className="link mono small" onClick={p.goTo}>{item.path}:{item.line} →</button> : item.path || tr.team.noFile)}
        </span>
      </div>
      {p.editing ? (
        <>
          <textarea
            autoFocus
            rows={4}
            value={text}
            aria-label={tr.team.comment}
            placeholder={tr.team.commentPlaceholder}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") { e.stopPropagation(); cancel(); }
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && text.trim()) p.save(text);
            }}
          />
          <div className="row end">
            <button type="button" className="ghost" onClick={cancel}>{tr.common.cancel}</button>
            <button type="button" className="primary" disabled={!text.trim()} onClick={() => p.save(text)}>{tr.team.keep}</button>
          </div>
        </>
      ) : (
        <>
          <Markdown text={item.body} />
          {item.line === null && item.path && <span className="muted small">{tr.team.goesToGeneral}</span>}
          <div className="row">
            {item.proposed && <button type="button" className="team-accept" onClick={p.accept}><IconCheck size={13} />{tr.team.accept}</button>}
            <button type="button" className="ghost" onClick={() => p.edit(true)}><IconEdit size={13} />{tr.common.edit}</button>
            <button type="button" className="ghost" onClick={p.remove}>{item.proposed ? <IconX size={13} /> : <IconTrash size={13} />}{item.proposed ? tr.team.discard : tr.common.remove}</button>
            {p.rule && !item.proposed && <button type="button" className="ghost" onClick={p.rule}>{tr.team.makeRule}</button>}
          </div>
        </>
      )}
    </article>
  );
}

/** Uma conversa que já está no GitHub/GitLab. */
function ThreadCard(p: {
  thread: Thread;
  place: boolean;
  project: string;
  number: number;
  forge: string;
  reload: () => void;
  goTo: (path: string, line: number | null) => void;
  openAt?: (path: string, line: number | null) => void;
  rule?: (body: string, source: string) => void;
}) {
  const { thread: t } = p;
  const [answer, setAnswer] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [open, setOpen] = useState(t.resolved !== true);

  async function send(body: string, resolve: boolean | null) {
    setBusy(true);
    setError("");
    try {
      await teamApi.reply(p.project, p.number, t.id, body, resolve);
      setAnswer(null);
      p.reload();
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }
  const place = t.path && `${t.path}${t.line ? `:${t.line}` : ""}`;
  return (
    <article className={"team-item" + (t.resolved ? " is-done" : "")}>
      <div className="row">
        <span className="tag">{t.resolved === null ? tr.team.generalComment : t.resolved ? tr.team.resolved : tr.team.openThread}</span>
        {t.outdated && !t.resolved && <span className="tag" title={tr.team.outdatedTitle}>{tr.team.outdated}</span>}
        <span className="grow wrap">
          {p.place && place && (t.old_side ? <span className="mono small muted">{place} ({tr.team.oldSide})</span> : <button type="button" className="link mono small" onClick={() => p.goTo(t.path!, t.line)}>{place} →</button>)}
        </span>
        {t.resolved && <button type="button" className="ghost" onClick={() => setOpen(!open)}>{open ? tr.team.hide : tr.team.show}</button>}
        {t.url && <button type="button" className="ghost" title={tr.team.openIn(p.forge)} aria-label={tr.team.openIn(p.forge)} onClick={() => void openUrl(t.url)}><IconExternalLink size={13} /></button>}
      </div>
      {open && t.notes.map((n, i) => (
        <div key={i} className="team-note">
          <span className="small"><b>{n.author}</b> <span className="muted">{n.at && ago(n.at)}</span></span>
          <Markdown text={n.body} />
        </div>
      ))}
      {error && <div className="banner danger small"><span className="grow wrap">{error}</span></div>}
      {open && (answer === null ? (
        <div className="row">
          {t.path && p.openAt && !t.old_side && <button type="button" className="ghost" onClick={() => p.openAt!(t.path!, t.line)}><IconCode size={13} />{tr.team.openEditor}</button>}
          {t.resolved !== null && <button type="button" className="ghost" disabled={busy} onClick={() => setAnswer("")}>{tr.team.reply}</button>}
          {t.resolved !== null && <button type="button" className="ghost" disabled={busy} onClick={() => void send("", !t.resolved)}><IconCheck size={13} />{t.resolved ? tr.team.reopen : tr.team.resolve}</button>}
          {p.rule && <button type="button" className="ghost" onClick={() => p.rule!(t.notes[0].body, t.url)}>{tr.team.makeRule}</button>}
        </div>
      ) : (
        <>
          <textarea autoFocus rows={3} value={answer} aria-label={tr.team.reply} onChange={(e) => setAnswer(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); setAnswer(null); } }} />
          <div className="row end">
            <span className="muted small grow">{tr.team.replyGoes(p.forge)}</span>
            <button type="button" className="ghost" disabled={busy} onClick={() => setAnswer(null)}>{tr.common.cancel}</button>
            {!t.resolved && <button type="button" disabled={busy || !answer.trim()} onClick={() => void send(answer, true)}>{tr.team.replyResolve}</button>}
            <button type="button" className="primary" disabled={busy || !answer.trim()} onClick={() => void send(answer, null)}>{tr.team.reply}</button>
          </div>
        </>
      ))}
    </article>
  );
}

/** O checklist de quem fez o PR: cada comentário em aberto é um item. */
function Asked({ data, author, folder, otherBranch, thread, fix }: { data: Detail; author: boolean; folder: number | null; otherBranch: string; thread: (t: Thread, place: boolean) => ReactNode; fix: (ids: string[]) => Promise<void> }) {
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const { threads } = data.talk;
  const open = threads.filter((t) => t.resolved === false);
  const done = threads.filter((t) => t.resolved);
  const loose = threads.filter((t) => t.resolved === null);
  const chosen = open.filter((t) => picked.has(t.id));
  const flip = (id: string) => {
    const next = new Set(picked);
    if (!next.delete(id)) next.add(id);
    setPicked(next);
  };
  const general = data.talk.opinions.filter((o) => o.verdict === "changes" && o.body.trim()).slice(-1)[0];

  return (
    <div className="pr-body">
      {!threads.length && !general && (
        <div className="empty"><IconCheck size={26} className="ok" /><p>{tr.team.askedEmpty}</p></div>
      )}
      {general && (
        <section className="card">
          <strong className="card-title">{tr.team.askedBy(general.author)} <span className="muted small">{general.at && ago(general.at)}</span></strong>
          <Markdown text={general.body} />
        </section>
      )}
      {open.length > 0 && (
        <>
          <div className="row task-bar">
            <label className="check">
              <input type="checkbox" checked={chosen.length === open.length} onChange={() => setPicked(chosen.length === open.length ? new Set() : new Set(open.map((t) => t.id)))} />
              {tr.pulls.selectAll}
            </label>
            <span className="grow small muted">{folder === null ? tr.team.fixNoFolder : otherBranch ? tr.team.otherBranch(otherBranch) : tr.pulls.selected(chosen.length)}</span>
            <button type="button" className={author ? "primary" : ""} disabled={!chosen.length || folder === null || busy} title={tr.team.fixTitle} onClick={async () => { setBusy(true); await fix(chosen.map((t) => t.id)); setBusy(false); }}>
              <IconSparkles size={14} />{tr.team.fixWithAi(chosen.length)}
            </button>
          </div>
          {open.map((t) => (
            <div key={t.id} className="team-check">
              <input type="checkbox" checked={picked.has(t.id)} aria-label={tr.pulls.select(t.path ?? "")} onChange={() => flip(t.id)} />
              {thread(t, true)}
            </div>
          ))}
        </>
      )}
      {!open.length && done.length > 0 && <div className="banner success small">{tr.team.allResolved}</div>}
      {loose.length > 0 && <section className="team-section"><h3>{tr.team.looseTitle}</h3>{loose.map((t) => thread(t, false))}</section>}
      {done.length > 0 && <section className="team-section"><h3>{tr.team.resolvedTitle} <span className="tab-count">{done.length}</span></h3>{done.map((t) => thread(t, true))}</section>}
    </div>
  );
}

function Files(p: {
  data: Detail;
  project: string;
  number: number;
  target: { path: string; line: number | null } | null;
  items: DraftItem[];
  card: (item: DraftItem, place: boolean) => ReactNode;
  thread: (t: Thread, place: boolean) => ReactNode;
  add: (path: string, line: number) => void;
}) {
  const { data, target } = p;
  const { last, pull } = data;
  const [fresh, setFresh] = useState<{ files: PullFile[]; rewritten: boolean } | null>(null);
  const [onlyNew, setOnlyNew] = useState(false);
  const [failed, setFailed] = useState("");
  const [path, setPath] = useState(target?.path ?? data.files[0]?.filename ?? "");
  const [split, setSplit] = useState(() => (localStorage.getItem("diff.split") ?? String(window.innerWidth >= 1100)) === "true");
  const [wrap, setWrap] = useState(() => localStorage.getItem("diff.wrap") !== "false");
  const body = useRef<HTMLDivElement>(null);
  const again = !!last && last.sha !== pull.head_sha;

  // Outro commit no topo: a comparação anterior não serve mais.
  useEffect(() => {
    setFresh(null);
    setOnlyNew(false);
  }, [last?.sha, pull.head_sha]);

  async function sinceLast() {
    setOnlyNew(true);
    if (fresh || !last) return;
    setFailed("");
    try {
      setFresh(await teamApi.since(p.project, p.number, last.sha));
    } catch (e) {
      setFailed(String(e));
      setOnlyNew(false);
    }
  }
  const files = onlyNew && fresh && !fresh.rewritten ? fresh.files : data.files;
  const file = files.find((f) => f.filename === path) ?? files[0];
  const parsed = useMemo(() => (file?.patch ? parseDiff(file.patch, file.filename) : null), [file]);
  // Só dá para comentar no que está no diff inteiro do PR: é onde o serviço aceita.
  const allowed = useMemo(() => {
    const full = data.files.find((f) => f.filename === file?.filename);
    return new Set(full?.patch ? parseDiff(full.patch, full.filename).hunks.flatMap((h) => h.lines.map((l) => l.new)) : []);
  }, [data.files, file?.filename]);

  useEffect(() => {
    if (!target) return;
    setOnlyNew(false);
    setPath(target.path);
  }, [target]);
  useEffect(() => {
    const box = body.current;
    if (!box) return;
    const note = target?.path === file?.filename ? box.querySelector<HTMLElement>(`[data-line="${target?.line}"]`) : null;
    box.scrollTo({ top: note ? Math.max(0, note.offsetTop - 120) : 0 });
  }, [file, target, split]);

  const visible = new Set(parsed?.hunks.flatMap((h) => h.lines.map((l) => l.new)));
  const notes = new Map<number, ReactNode[]>();
  const top: ReactNode[] = [];
  const put = (line: number | null, node: ReactNode) => {
    if (line !== null && visible.has(line)) notes.set(line, [...(notes.get(line) ?? []), node]);
    else top.push(node);
  };
  const threads = data.talk.threads.filter((t) => t.path === file?.filename);
  threads.filter((t) => !t.outdated && !t.old_side).forEach((t) => put(t.line, p.thread(t, false)));
  // Conversas de linhas removidas ou de versões antigas: no topo, enquanto estão abertas.
  threads.filter((t) => (t.outdated || t.old_side) && t.resolved === false).forEach((t) => top.push(p.thread(t, true)));
  p.items.filter((i) => i.path === file?.filename).forEach((i) => put(i.line, p.card(i, false)));

  const toggle = (key: string, value: boolean, set: (v: boolean) => void) => {
    localStorage.setItem(key, String(value));
    set(value);
  };
  const folders = new Map<string, PullFile[]>();
  for (const f of files) {
    const folder = f.filename.slice(0, f.filename.lastIndexOf("/") + 1);
    folders.set(folder, [...(folders.get(folder) ?? []), f]);
  }

  return (
    <div className="pr-files">
      <aside>
        {again && (
          <div className="segmented team-since" role="group" aria-label={tr.team.whatToShow}>
            <button type="button" className={onlyNew ? "" : "active"} aria-pressed={!onlyNew} onClick={() => setOnlyNew(false)}>{tr.team.everything}</button>
            <button type="button" className={onlyNew ? "active" : ""} aria-pressed={onlyNew} title={tr.team.sinceTitle(last.at ? ago(last.at) : "")} onClick={() => void sinceLast()}>{tr.team.sinceLast}</button>
          </div>
        )}
        <div className="tree">
          {[...folders].map(([folder, list]) => (
            <div key={folder}>
              {folder && <div className="folder mono muted">{folder}</div>}
              {list.map((f) => {
                const code = BADGE[f.status] ?? "M";
                const count = data.talk.threads.filter((t) => t.path === f.filename && t.resolved === false).length + p.items.filter((i) => i.path === f.filename).length;
                return (
                  <div key={f.filename} className={"entry" + (f === file ? " active" : "")}>
                    <button type="button" title={f.filename} onClick={() => setPath(f.filename)}>
                      <span className={"badge " + code}>{code}</span>
                      <span className="name grow">{f.filename.slice(folder.length)}</span>
                      {count > 0 && <span className="pill" title={tr.team.commentsHere}>{count}</span>}
                      <span className="stat mono"><b className="plus">+{f.additions}</b> <b className="minus">−{f.deletions}</b></span>
                    </button>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      </aside>
      <section>
        <div className="row pr-toolbar">
          <div className="mono wrap grow">{file?.previous_filename && <span className="muted">{file.previous_filename} → </span>}{file?.filename}</div>
          <div className="segmented" role="group" aria-label={tr.common.layout}>
            <button type="button" className={split ? "active" : ""} onClick={() => toggle("diff.split", true, setSplit)}>{tr.common.sideBySide}</button>
            <button type="button" className={split ? "" : "active"} onClick={() => toggle("diff.split", false, setSplit)}>{tr.common.unified}</button>
          </div>
          <label className="check small"><input type="checkbox" checked={wrap} onChange={(e) => toggle("diff.wrap", e.target.checked, setWrap)} />{tr.common.wrapLines}</label>
        </div>
        <div className={"code-view" + (split ? " split" : "") + (wrap ? " wrap-lines" : "")} ref={body}>
          {failed && <div className="banner danger small"><span className="grow wrap">{failed}</span></div>}
          {onlyNew && !fresh && !failed && <div className="note"><span className="spinner" /> {tr.team.comparing}</div>}
          {onlyNew && fresh?.rewritten && <div className="banner warning small">{tr.team.rewritten}</div>}
          {onlyNew && fresh && !fresh.rewritten && !fresh.files.length && <div className="note">{tr.team.nothingNew}</div>}
          {parsed && !onlyNew && !p.items.length && !data.talk.threads.length && <p className="muted small team-hint">{tr.team.howToComment}</p>}
          {top.map((node, i) => <div key={i} className="team-top">{node}</div>)}
          {parsed && <DiffView key={file.filename} parsed={parsed} split={split} notes={notes} onComment={(line) => (allowed.has(line) ? p.add(file.filename, line) : notify(tr.team.comment, tr.team.lineOutside))} />}
          {file && !file.patch && <div className="empty muted">{file.status === "renamed" && !file.additions && !file.deletions ? tr.pulls.fileRenamedNoContentChanges : tr.pulls.platformDoesNotShowThisFiles}</div>}
        </div>
      </section>
    </div>
  );
}

/** A prévia: exatamente o que vai ser publicado, com o veredito. Só daqui sai alguma coisa. */
function SendDialog({ data, accepted, skipped, body, author, allowed, project, close }: { data: Detail; accepted: DraftItem[]; skipped: number; body: string; author: boolean; allowed: boolean; project: TeamProject; close: (sent: boolean) => void }) {
  const lines = accepted.filter((i) => i.line !== null);
  const loose = accepted.filter((i) => i.line === null);
  const composed = [body.trim(), ...loose.map((i) => (i.path ? `**\`${i.path}\`**\n\n${i.body}` : i.body))].filter(Boolean).join("\n\n");
  const [text, setText] = useState(composed);
  const canDecide = allowed && !author;
  const [verdict, setVerdict] = useState<Verdict | null>(canDecide ? null : "comment");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [sent, setSent] = useState<{ url: string | null; warning: string | null } | null>(null);
  const needsText = verdict !== null && verdict !== "approve" && !text.trim();
  const open = data.talk.threads.filter((t) => t.resolved === false).length;

  async function send() {
    if (!verdict) return;
    setBusy(true);
    setError("");
    try {
      setSent(await teamApi.send({ project: project.id, number: data.pull.number, headSha: data.pull.head_sha, verdict, body: text, notes: lines.map((i) => ({ path: i.path, line: i.line!, body: i.body })) }));
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }
  const help: Record<Verdict, string> = { comment: tr.team.verdictCommentText, approve: tr.team.verdictApproveText, changes: tr.team.verdictChangesText };

  return (
    <div className="overlay">
      <div className="modal wide team-send" role="dialog" aria-modal="true" aria-label={tr.team.sendTitle} onKeyDown={(e) => { if (e.key === "Escape" && !busy) { e.stopPropagation(); close(!!sent); } }}>
        <h2>{sent ? tr.team.sentTitle : tr.team.sendTitle}</h2>
        {sent ? (
          <>
            <div className={"banner " + (sent.warning ? "warning" : "success")}>{sent.warning ?? tr.team.sentText(data.forge)}</div>
            <div className="row end">
              {sent.url && <button type="button" onClick={() => void openUrl(sent.url!)}><IconExternalLink size={14} />{tr.team.openIn(data.forge)}</button>}
              <button type="button" className="primary" onClick={() => close(true)}>{tr.common.close}</button>
            </div>
          </>
        ) : (
          <>
            <p className="muted small org-p">{tr.team.sendText(data.forge, `${project.repo_key.split("/").slice(1).join("/")} #${data.pull.number}`, data.me)}</p>
            <div className="team-preview">
              <label>
                {tr.team.general}
                <textarea rows={Math.min(8, Math.max(3, text.split("\n").length + 1))} disabled={busy} value={text} placeholder={tr.team.generalPlaceholder} onChange={(e) => setText(e.target.value)} />
              </label>
              {lines.length > 0 && <h4 className="team-h4">{tr.team.onLines(lines.length)}</h4>}
              {lines.map((i) => (
                <div key={i.id} className="team-item is-mine">
                  <span className="mono small muted wrap">{i.path}:{i.line}</span>
                  <Markdown text={i.body} />
                </div>
              ))}
              {skipped > 0 && <p className="muted small org-p">{tr.team.notAccepted(skipped)}</p>}
            </div>
            <fieldset className="team-verdict" disabled={busy}>
              <legend>{tr.team.verdict}</legend>
              {(canDecide ? (["comment", "changes", "approve"] as const) : (["comment"] as const)).map((v) => (
                <label key={v} className={"team-choice is-" + v + (verdict === v ? " on" : "")}>
                  <input type="radio" name="verdict" checked={verdict === v} onChange={() => setVerdict(v)} />
                  <span><b>{verdictName(v)}</b><span className="muted small">{help[v]}</span></span>
                </label>
              ))}
              {!canDecide && <p className="muted small org-p">{author ? tr.team.ownPull : tr.team.onlyLeads}</p>}
              {verdict === "approve" && open > 0 && <p className="warn small org-p">{tr.team.approveWithOpen(open)}</p>}
            </fieldset>
            {error && <div className="banner danger small" role="alert"><span className="grow wrap">{error}</span></div>}
            <div className="row end">
              {needsText && <span className="warn small grow">{tr.team.needsText}</span>}
              <button type="button" className="ghost" disabled={busy} onClick={() => close(false)}>{tr.team.keepWriting}</button>
              <button type="button" className="primary" disabled={busy || !verdict || needsText} onClick={() => void send()}>
                {busy ? tr.pulls.posting : verdict ? tr.team.sendAs(verdictName(verdict)) : tr.team.chooseVerdict}
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
