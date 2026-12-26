// Limpar um trabalho. O que se perderia aparece antes; a recusa de verdade está no Rust.
import { useCallback, useEffect, useState } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { IconAlert, IconCheck, IconTrash, IconX } from "./Icons";
import { notify } from "./notifications";
import { agentLabel } from "./sessionInfo";
import { aiSessionById, closeSession, trySession } from "./terminals";
import { Loss, workApi } from "./job";
import { tr } from "./i18n";

/** O que se perderia com estas escolhas. Mudar qualquer uma desfaz o aceite. */
export function useLoss(id: string | null, removeWorktree: boolean, deleteBranch: boolean, onError: (e: string) => void) {
  const [loss, setLoss] = useState<Loss | null>(null);
  const [accepted, setAccepted] = useState(false);
  const [turn, setTurn] = useState(0);
  useEffect(() => {
    setLoss(null);
    setAccepted(false);
    if (!id) return;
    let on = true;
    workApi.loss(id, removeWorktree, deleteBranch).then((l) => on && setLoss(l), (e) => on && onError(String(e)));
    return () => void (on = false);
  }, [id, removeWorktree, deleteBranch, turn, onError]);
  return { loss, accepted, setAccepted, reload: useCallback(() => setTurn((n) => n + 1), []) };
}

function Lines({ title, items, total }: { title: string; items: string[]; total: number }) {
  if (!total) return null;
  return (
    <div>
      <strong className="small">{title}</strong>
      <ul className="job-list mono small">
        {items.map((item) => <li key={item}>{item}</li>)}
        {total > items.length && <li className="muted">{tr.job.lossMore(total - items.length)}</li>}
      </ul>
    </div>
  );
}

export function LossBox({ loss, accepted, setAccepted, busy, failed, keepsBranch }: { loss: Loss | null; accepted: boolean; setAccepted: (v: boolean) => void; busy: boolean; failed: boolean; keepsBranch: boolean }) {
  if (!loss) return failed ? null : <p className="muted small row" style={{ margin: 0 }}><span className="spinner" />{tr.job.lossChecking}</p>;
  if (!loss.token) return <p className="muted small row" style={{ margin: 0 }}><IconCheck size={14} className="ok" />{keepsBranch ? tr.job.lossBranch : tr.job.lossNone}</p>;
  return (
    <div className="banner danger job-loss" role="alert">
      <strong className="row"><IconAlert size={15} />{tr.job.lossTitle}</strong>
      {loss.unread && <span className="small">{tr.job.lossUnread(loss.unread)}</span>}
      <Lines title={tr.job.lossFiles(loss.files_total)} items={loss.files} total={loss.files_total} />
      <Lines title={tr.job.lossCommits(loss.commits_total)} items={loss.commits} total={loss.commits_total} />
      <label className="check">
        <input type="checkbox" checked={accepted} disabled={busy} onChange={(e) => setAccepted(e.target.checked)} />
        {tr.job.lossAccept}
      </label>
    </div>
  );
}

export default function CleanupSession({
  session,
  close,
  onCleaned,
}: {
  session: AiSessionView;
  close: () => void;
  onCleaned: () => void;
}) {
  const [removeWorktree, setRemoveWorktree] = useState(session.worktree_exists && !session.in_project);
  const [deleteBranch, setDeleteBranch] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const { loss, accepted, setAccepted, reload } = useLoss(session.id, removeWorktree, deleteBranch, setError);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !busy) {
        e.preventDefault();
        close();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, close]);

  async function confirm() {
    setBusy(true);
    setError("");
    try {
      for (const pty of [aiSessionById(session.id), trySession(session.id)]) if (pty) closeSession(pty);
      await workApi.clean(session.id, removeWorktree, deleteBranch, loss?.token || null);
      notify(tr.aiSessions.sessionEnded, `${agentLabel(session.agent)} (${session.branch})`, "info");
      onCleaned();
    } catch (e) {
      setError(String(e));
      setBusy(false);
      reload();
    }
  }

  return (
    <div className="overlay" onClick={() => !busy && close()}>
      <div
        className="modal"
        role="alertdialog"
        aria-label={tr.aiSessions.cleanUpOrEndAiSession}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="row">
          <IconTrash size={18} />
          <h2 className="grow">{tr.aiSessions.cleanUpEndSession}</h2>
          <button type="button" className="ghost" disabled={busy} aria-label={tr.common.close} onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        <p className="muted small" style={{ margin: 0 }}>
          {tr.aiSessions.endsSessionOnBranchAndCloses(agentLabel(session.agent), session.branch)}
        </p>

        {error && (
          <div className="banner danger">
            <IconAlert size={15} />
            <span className="grow wrap">{error}</span>
          </div>
        )}

        {session.in_project ? <p className="small" style={{ margin: 0 }}>{tr.job.cleanHere}</p> : <label className="check">
          <input
            type="checkbox"
            checked={removeWorktree}
            disabled={busy || !session.worktree_exists}
            onChange={(e) => setRemoveWorktree(e.target.checked)}
          />
          {tr.aiSessions.removeWorktree}{session.worktree_exists ? tr.aiSessions.isolatedFolderOnDisk : tr.aiSessions.alreadyMissing})
        </label>}

        {session.work.borrowed ? <p className="muted small" style={{ margin: 0 }}>{tr.taskFlow.cleanKeeps(session.branch)}</p> : <label className="check">
          <input
            type="checkbox"
            checked={deleteBranch}
            disabled={busy}
            onChange={(e) => setDeleteBranch(e.target.checked)}
          />
          {tr.aiSessions.deleteBranch(session.branch)}
        </label>}

        {(removeWorktree || deleteBranch) && <LossBox loss={loss} accepted={accepted} setAccepted={setAccepted} busy={busy} failed={!!error} keepsBranch={!deleteBranch} />}

        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="button" className="stop" disabled={busy || !loss || (!!loss.token && !accepted)} onClick={confirm}>
            {busy ? <span className="spinner" /> : <IconTrash size={14} />}
            {busy ? tr.common.cleaningUp : tr.aiSessions.confirmCleanup}
          </button>
        </div>
      </div>
    </div>
  );
}
