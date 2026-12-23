// Commit implantado no servidor x commit local: a frase clara e a lista de commits entre os dois
// (lida só no repositório local, sem fetch).
import { useEffect, useState } from "react";
import { IconGitBranch, IconX } from "./Icons";
import { ErrorBox } from "./OnlinePanel";
import { commitPhrase, serversApi, type CommitRange, type CommitView, type Server } from "./servers";
import { locale, tr } from "./i18n";

const short = (sha: string | null) => (sha ? sha.slice(0, 10) : "—");
const day = (s: number) => new Date(s * 1000).toLocaleString(locale(), { day: "2-digit", month: "2-digit", year: "2-digit", hour: "2-digit", minute: "2-digit" });

export function relationBadge(c: CommitView) {
  const cls = c.relation === "mesmo" ? "on" : c.relation === "sem_local" ? "" : "partial";
  const label = {
    mesmo: tr.online.sameCommit,
    atras: tr.online.serverBehindLocal,
    frente: tr.online.serverAheadOfLocal,
    divergiu: tr.online.diverged,
    desconhecido: tr.online.commitUnknownLocally,
    sem_local: tr.online.noComparison,
  }[c.relation];
  return <span className={"status-badge " + cls}>{label}</span>;
}

export function CommitDetails({ server, projectId, commit }: { server: Server; projectId: number | null; commit: CommitView }) {
  const [open, setOpen] = useState(false);
  const differs = commit.relation === "atras" || commit.relation === "frente" || commit.relation === "divergiu";
  return (
    <>
      <div className="row">{relationBadge(commit)}</div>
      <p className={"small " + (commit.relation === "mesmo" ? "" : "warn-text")}>{commitPhrase(commit)}</p>
      <div className="kv small">
        <span className="muted">{tr.common.server}</span>
        <code className="mono" title={commit.remote}>
          {short(commit.remote)}
        </code>
        <span className="muted">Local</span>
        <code className="mono" title={commit.local ?? ""}>
          {short(commit.local)}
        </code>
      </div>
      {commit.note && <p className="small muted">{commit.note}</p>}
      {differs && (
        <div className="row">
          <button type="button" onClick={() => setOpen(true)}>
            <IconGitBranch size={13} />
            {tr.online.viewCommitsBetweenTwo}
          </button>
        </div>
      )}
      {open && <CommitsModal server={server} projectId={projectId} commit={commit} close={() => setOpen(false)} />}
    </>
  );
}

function CommitsModal({ server, projectId, commit, close }: { server: Server; projectId: number | null; commit: CommitView; close: () => void }) {
  const [range, setRange] = useState<CommitRange | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(true);
  useEffect(() => {
    serversApi
      .commitLog(server.id, projectId, commit.remote)
      .then(setRange)
      .catch(setError)
      .finally(() => setLoading(false));
  }, [server.id, projectId, commit.remote]);
  const list = (title: string, items: CommitRange["missing_on_server"], hint: string) => (
    <section className="wizard-section">
      <h3>
        {title} ({items.length})
      </h3>
      <p className="muted small">{hint}</p>
      {items.length ? (
        <div className="commit-list">
          {items.map((c) => (
            <div key={c.sha} className="row small">
              <code className="mono">{c.sha.slice(0, 8)}</code>
              <span className="grow ellipsis" title={c.subject}>
                {c.subject}
              </span>
              <span className="muted">{c.author}</span>
              <span className="muted">{day(c.date)}</span>
            </div>
          ))}
        </div>
      ) : (
        <p className="small muted">{tr.online.none}</p>
      )}
    </section>
  );
  return (
    <div className="overlay" role="dialog" aria-modal="true" aria-label={tr.online.commitsBetweenServerAndLocal} onClick={close}>
      <div className="modal wide" onClick={(e) => e.stopPropagation()}>
        <div className="row">
          <h2 className="grow">{tr.online.commitsBetweenServerAndYourLocal}</h2>
          <button type="button" className="ghost" aria-label={tr.common.close} onClick={close}>
            <IconX size={15} />
          </button>
        </div>
        <p className="muted small">
          {tr.online.readOnlyFromYourLocalRepository(short(commit.remote))}
          <code className="mono">{short(commit.local)}</code>.
        </p>
        {loading && (
          <div className="row muted small">
            <span className="spinner" /> {tr.online.readingTheLocalHistory}
          </div>
        )}
        {error !== null && <ErrorBox error={error} />}
        {range && (
          <>
            {list(tr.online.localNotDeployedToServerYet, range.missing_on_server, tr.online.commitsInYourLocalRepositoryThat)}
            {list(tr.online.serverOnly, range.only_on_server, tr.online.deployedCommitsYourLocalRepositoryDoes)}
            {range.truncated && <p className="small warn-text">{tr.online.manyCommitsShowing200MostRecent}</p>}
          </>
        )}
      </div>
    </div>
  );
}
