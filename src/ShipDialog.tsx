// A confirmação antes de enviar: o que vai, para onde e o que fica de fora. Nada sai antes dela.
import { useCallback, useEffect, useState } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { IconAlert, IconCheck, IconGitBranch, IconPullRequest } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { Failed } from "./OrgFlow";
import PreReview from "./PreReview";
import { hasTask, pullKept } from "./TaskKeep";
import { api } from "./api";
import { type Mark, type Plan, type PullRef, workApi } from "./job";
import { tr } from "./i18n";

function CheckLine({ name, mark, text }: { name: string; mark: Mark; text: string }) {
  return (
    <span className="row small">
      {mark === "ok" ? <IconCheck size={14} className="ok" /> : mark === "none" ? <IconCheck size={14} className="muted" /> : <IconAlert size={14} className={mark === "failed" ? "error" : "warn"} />}
      <strong>{name}</strong> <span className="muted">{text}</span>
    </span>
  );
}

export default function ShipDialog({ session, close, changed, sent }: { session: AiSessionView; close: () => void; changed: () => void; sent: (p: PullRef) => void }) {
  const [plan, setPlan] = useState<Plan | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState<"" | "commit" | "ship">("");
  const [title, setTitle] = useState<string | null>(null);
  const [body, setBody] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [draft, setDraft] = useState(false);
  const [leaveOut, setLeaveOut] = useState(false);
  const [blocked, setBlocked] = useState(false);
  const [keep, setKeep] = useState(() => localStorage.getItem("job.keepPull") !== "no");

  /** Assina os arquivos sem commit que a tela mostra. */
  const [token, setToken] = useState("");

  const load = useCallback(() => workApi.plan(session.id).then(async (p) => {
    if (p.dirty.length) setToken((await workApi.files(session.id)).token);
    setPlan(p);
    setLeaveOut(false);
  }, (e) => setError(String(e))), [session.id]);
  useEffect(() => void load(), [load]);

  async function act(kind: "commit" | "ship", work: () => Promise<void>) {
    setBusy(kind);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
      await load();
    } finally {
      setBusy("");
    }
  }

  const name = plan?.pull ? tr.job.sendTitle(plan.pull.number) : tr.job.shipTitle;
  if (!plan)
    return (
      <Dialog title={name} busy={false} close={close}>
        <Failed text={error} />
        {!error && <p className="muted small row"><span className="spinner" />{tr.common.loading}</p>}
        <div className="row end"><button type="button" className="ghost" onClick={close}>{tr.common.close}</button></div>
      </Dialog>
    );

  // Enquanto não são editados, título e texto acompanham os commits.
  const shownTitle = title ?? plan.title;
  const shownBody = body ?? plan.body;
  const { closes, pull } = plan;
  const closing = !!closes && shownBody.includes(closes);
  const toggle = () => setBody(closing ? shownBody.replace(closes!, "").trimEnd() : `${shownBody.trimEnd()}\n\n${closes}`.trimStart());
  const w = session.work;
  const mayKeep = hasTask(session) && !(pull && pullKept(session));
  const ready = plan.commits.length > 0 && !plan.behind && (!plan.dirty.length || leaveOut) && (pull || (shownTitle.trim() && (draft || !blocked)));

  const ship = () => act("ship", async () => {
    const p = await workApi.ship(session.id, plan.token, leaveOut, shownTitle, shownBody, draft);
    notify(pull ? tr.job.updated(p.number) : tr.job.opened(p.number), p.title, "success");
    // O PR já saiu: não conseguir guardar o link não pode parecer que o envio falhou.
    if (mayKeep && keep) await api.taskResultPull(session.id).catch((e) => notify(tr.taskResult.savePull(p.number), String(e), "danger"));
    sent(p);
  });

  return (
    <Dialog title={name} busy={!!busy} close={close}>
      <div className="job-ship">
        <div className="job-route small">
          <IconGitBranch size={14} />
          <span className="chip mono">{plan.branch}</span>
          <span className="muted">{tr.job.goesTo}</span>
          <span className="chip mono">{plan.base}</span>
          <span className="muted">{plan.place} ({tr.job.remote(plan.remote)})</span>
        </div>
        <Failed text={error} />
        {plan.base_missing && <div className="banner warning small"><IconAlert size={15} /><span className="grow">{tr.job.baseMissing(plan.base)}</span></div>}
        {plan.behind && <div className="banner danger small"><IconAlert size={15} /><span className="grow">{tr.job.behind}</span></div>}

        {plan.dirty.length > 0 && (
          <div className="banner warning job-loss">
            <strong className="row"><IconAlert size={15} />{tr.job.notGoing(plan.dirty.length)}</strong>
            <ul className="job-list mono small">{plan.dirty.map((f) => <li key={f}>{f}</li>)}</ul>
            <span className="small">{tr.job.notGoingText}</span>
            <div className="row job-commit">
              <input className="grow" aria-label={tr.job.commitMessage} placeholder={tr.job.commitMessage} value={message ?? plan.title} disabled={!!busy} onChange={(e) => setMessage(e.target.value)} />
              <button type="button" disabled={!!busy || !(message ?? plan.title).trim()} onClick={() => void act("commit", async () => { await workApi.commit(session.id, message ?? plan.title, token); changed(); await load(); })}>
                {busy === "commit" ? tr.job.committing : tr.job.commitAll}
              </button>
            </div>
            {plan.commits.length > 0 && <label className="check small"><input type="checkbox" checked={leaveOut} disabled={!!busy} onChange={(e) => setLeaveOut(e.target.checked)} />{tr.job.leaveOut}</label>}
          </div>
        )}

        <section>
          <strong className="small">{plan.commits.length ? tr.job.going(plan.commits.length) : tr.job.noCommits}</strong>
          {plan.unsent > 0 && plan.commits.length > 0 && <span className="muted small"> ({tr.job.unsent(plan.unsent)})</span>}
          {plan.commits.length > 0 && <ul className="job-list small">{plan.commits.map((c) => <li key={c.hash}><span className="mono muted">{c.hash}</span> {c.subject}</li>)}</ul>}
        </section>

        <section className="stack job-checks">
          <div className="row small"><strong>{tr.job.checks}</strong><span className="muted">{tr.job.checksHint}</span></div>
          <CheckLine name={tr.job.tests} mark={w.tests} text={tr.job.mark[w.tests]} />
          <CheckLine name={tr.job.trial} mark={w.trial === "missing" ? "none" : w.trial} text={tr.job.trialMark[w.trial]} />
          <CheckLine name={tr.job.review} mark={w.review} text={w.review === "failed" ? tr.job.findings(w.findings) : tr.job.reviewMark[w.review]} />
        </section>
        {!pull && <PreReview projectId={session.project_id} branch={plan.branch} base={plan.base} onBlock={setBlocked} />}

        {!pull && (
          <>
            <label>{tr.job.prTitle}<input value={shownTitle} disabled={!!busy} onChange={(e) => setTitle(e.target.value)} /></label>
            <label>{tr.job.prBody}<textarea rows={6} value={shownBody} disabled={!!busy} onChange={(e) => setBody(e.target.value)} /></label>
            <div className="row wrap">
              {closes && w.issue && <label className="check small"><input type="checkbox" checked={closing} disabled={!!busy} onChange={toggle} />{tr.job.closesIssue(w.issue.number)}</label>}
              <label className="check small"><input type="checkbox" checked={draft} disabled={!!busy} onChange={(e) => setDraft(e.target.checked)} />{tr.job.draft}</label>
            </div>
          </>
        )}
        {mayKeep && <label className="check small"><input type="checkbox" checked={keep} disabled={!!busy} onChange={(e) => { setKeep(e.target.checked); localStorage.setItem("job.keepPull", e.target.checked ? "yes" : "no"); }} />{tr.taskResult.savePullToo}</label>}
      </div>
      <div className="row end">
        <button type="button" className="ghost" disabled={!!busy} onClick={close}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={!!busy || !ready} onClick={() => void ship()}>
          {busy === "ship" ? <span className="spinner" /> : <IconPullRequest size={14} />}
          {busy === "ship" ? tr.job.sending : pull ? tr.job.sendOnly : tr.job.sendAndOpen}
        </button>
      </div>
    </Dialog>
  );
}
