// A Arena: compara o trabalho de duas IAs, mescla o escolhido e descarta o outro.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { AiSessionView, WorktreeReview } from "./AiSessionsTab";
import { LossBox, useLoss } from "./CleanupSession";
import { IconAlert, IconCheck, IconX, IconZap } from "./Icons";
import { notify } from "./notifications";
import { agentLabel } from "./sessionInfo";
import { aiSessionById, closeSession } from "./terminals";
import { tr } from "./i18n";

export default function ArenaCompare({
  pair,
  close,
  onPickedWinner,
}: {
  pair: [AiSessionView, AiSessionView];
  close: () => void;
  onPickedWinner: () => void;
}) {
  const [a, b] = pair;
  const [diffA, setDiffA] = useState<WorktreeReview | null>(null);
  const [diffB, setDiffB] = useState<WorktreeReview | null>(null);
  const [loading, setLoading] = useState(true);
  const [picking, setPicking] = useState<string | null>(null);
  const [deleteLoserBranch, setDeleteLoserBranch] = useState(true);
  const [error, setError] = useState("");
  // Escolher só pergunta; nada é mesclado nem apagado antes da confirmação.
  const [choice, setChoice] = useState<{ winner: AiSessionView; loser: AiSessionView } | null>(null);
  const { loss, accepted, setAccepted, reload } = useLoss(choice?.loser.id ?? null, true, deleteLoserBranch, setError);

  useEffect(() => {
    setLoading(true);
    Promise.all([
      invoke<WorktreeReview>("ai_session_diff", { id: a.id }).catch(() => null),
      invoke<WorktreeReview>("ai_session_diff", { id: b.id }).catch(() => null),
    ]).then(([da, db]) => {
      setDiffA(da);
      setDiffB(db);
      setLoading(false);
    });
  }, [a.id, b.id]);

  async function pick(winner: AiSessionView, loser: AiSessionView) {
    setPicking(winner.id);
    setError("");
    try {
      const said = await invoke<string>("ai_arena_pick_winner", {
        winnerId: winner.id,
        loserId: loser.id,
        deleteLoserBranch,
        accept: loss?.token || null,
      });
      const p1 = aiSessionById(winner.id);
      const p2 = aiSessionById(loser.id);
      if (p1) closeSession(p1);
      if (p2) closeSession(p2);
      notify(tr.aiSessions.winnerMerged, said.trim() || tr.aiSessions.mergedInto2({ agentLabel: agentLabel(winner.agent), branch: winner.branch, base_branch: winner.base_branch }), "success");
      onPickedWinner();
    } catch (e) {
      setError(String(e));
      setPicking(null);
      reload();
    }
  }

  return (
    <div className="overlay" onClick={() => !picking && close()}>
      <div className="modal wide" role="dialog" aria-label={tr.aiSessions.compareArena} onClick={(e) => e.stopPropagation()}>
        <div className="row">
          <IconZap size={18} className="ok" />
          <div className="grow">
            <h2 style={{ margin: 0 }}>{tr.aiSessions.sideBySideComparisonArena}</h2>
            <div className="muted small">{a.project_name} · Base: {a.base_branch}</div>
          </div>
          <button type="button" className="ghost" disabled={Boolean(picking)} onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        {error && (
          <div className="banner danger">
            <IconAlert size={15} />
            <pre className="grow">{error}</pre>
          </div>
        )}

        <label className="check">
          <input
            type="checkbox"
            checked={deleteLoserBranch}
            disabled={Boolean(picking)}
            onChange={(e) => setDeleteLoserBranch(e.target.checked)}
          />
          {tr.aiSessions.alsoDeleteDiscardedCompetitorsBranch}
        </label>

        {choice && (
          <div className="stack panel" style={{ padding: 12 }}>
            <strong>{tr.job.discard(agentLabel(choice.loser.agent))}</strong>
            <LossBox loss={loss} accepted={accepted} setAccepted={setAccepted} busy={Boolean(picking)} failed={!!error} keepsBranch={!deleteLoserBranch} />
            <div className="row end">
              <button type="button" className="ghost" disabled={Boolean(picking)} onClick={() => setChoice(null)}>{tr.common.cancel}</button>
              <button type="button" className="stop" disabled={Boolean(picking) || !loss || (!!loss.token && !accepted)} onClick={() => void pick(choice.winner, choice.loser)}>
                {picking ? <span className="spinner" /> : <IconCheck size={14} />}
                {tr.job.discardDo}
              </button>
            </div>
          </div>
        )}

        {loading ? (
          <div className="empty">
            <span className="spinner" />
            <span className="muted">{tr.aiSessions.loadingDiffsForBothWorktrees}</span>
          </div>
        ) : (
          <div className="arena-compare-grid">
            {[
              { s: a, other: b, d: diffA },
              { s: b, other: a, d: diffB },
            ].map(({ s, other, d }) => (
              <div key={s.id} className="panel stack" style={{ padding: 12 }}>
                <div className="row wrap">
                  <strong className="grow">{agentLabel(s.agent)} {s.model ? `(${s.model})` : ""}</strong>
                  <span className="chip mono small">{tr.aiSessions.files2({ changed_files: s.changed_files, insertions: s.insertions, deletions: s.deletions })}</span>
                </div>
                <div className="mono small muted">{s.branch}</div>
                <div className="muted small">
                  {tr.aiSessions.commitsFiles(d?.commits.length ?? s.ahead_commits, d?.files.map((f) => f.path).join(", ") || "—")}
                </div>
                <pre className="ci-log-pre mono small" style={{ maxHeight: 280 }}>
                  {d?.diff?.trim() || tr.aiSessions.noCommittedOrLocalChangesYet}
                </pre>
                <button
                  type="button"
                  className="primary"
                  disabled={Boolean(picking) || !s.worktree_exists}
                  onClick={() => { setError(""); setChoice({ winner: s, loser: other }); }}
                >
                  {picking === s.id ? <span className="spinner" /> : <IconCheck size={14} />}
                  {picking === s.id ? tr.aiSessions.merging : tr.aiSessions.pickAndDiscard(agentLabel(s.agent), agentLabel(other.agent))}
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
