import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useState } from "react";
import { CommentPosted, CommentPreview, Finding, Severity, SEVERITIES, SEVERITY_NAMES, Stored } from "./ai";
import { IconSparkles } from "./Icons";
import Markdown from "./Markdown";
import { locale, tr } from "./i18n";

type Props = {
  stored: Stored | null;
  head: string;
  using: string;
  running: boolean;
  run: () => void;
  /** Arquivos do PR: só eles ganham o atalho para o diff. */
  files: string[];
  goTo: (finding: Finding) => void;
  createTasks: (indexes: number[]) => Promise<number>;
  commentPreview: (indexes: number[]) => Promise<CommentPreview>;
  postComment: (indexes: number[], body: string, repeat: boolean) => Promise<CommentPosted>;
};

export const meta = (s: Stored) =>
  `${s.provider}${s.model ? ` · ${s.model}` : ""} · ${new Date(s.created_at * 1000).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" })}`;

export default function ReviewPanel(props: Props) {
  const review = props.stored?.review;
  const [hidden, setHidden] = useState<Set<Severity>>(new Set());
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  const [commenting, setCommenting] = useState<number[] | null>(null);

  useEffect(() => {
    setSelected(new Set());
    setMessage(null);
  }, [props.stored?.created_at]);

  if (!props.stored || !review)
    return (
      <div className="pr-body">
        <div className="empty">
          <p>
            <strong>{props.running ? tr.pulls.codeReviewIsInProgress : tr.pulls.thisPrHasNotBeenReviewed}</strong>
          </p>
          <p className="muted small">{tr.pulls.findingsAreGroupedIntoUrgentHigh}</p>
          {!props.running && (
            <button className="primary" onClick={props.run}>
              <IconSparkles size={14} />
              {tr.pulls.runCodeReview}
            </button>
          )}
          {props.using && <p className="muted small">{tr.pulls.using(props.using)}</p>}
        </div>
      </div>
    );

  const findings = review.findings.map((f, index) => ({ ...f, index }));
  const shown = findings.filter((f) => !hidden.has(f.severity));
  // A mesma seleção serve para criar tarefas (só os que ainda não têm) e para comentar no PR.
  const picked = shown.filter((f) => selected.has(f.index));
  const chosen = picked.filter((f) => !f.task_id);
  const allChosen = shown.length > 0 && picked.length === shown.length;

  const flip = <T,>(set: Set<T>, value: T) => {
    const next = new Set(set);
    if (!next.delete(value)) next.add(value);
    return next;
  };

  async function create() {
    setBusy(true);
    setMessage(null);
    try {
      const created = await props.createTasks(chosen.map((f) => f.index));
      setSelected(new Set());
      setMessage({ text: tr.pulls.tasksCreatedInProjectInTo(created), error: false });
    } catch (e) {
      setMessage({ text: String(e), error: true });
    }
    setBusy(false);
  }

  return (
    <div className="pr-body">
      {props.stored.head_sha !== props.head && (
        <div className="banner warning">
          <span className="grow">{tr.pulls.prReceivedCommitsAfterThisReview}</span>
          <button onClick={props.run}>{tr.pulls.reviewAgain}</button>
        </div>
      )}

      <section className="card">
        <div className="severity-cards">
          {SEVERITIES.map((s) => {
            const count = findings.filter((f) => f.severity === s).length;
            return (
              <button
                key={s}
                className={"severity-card " + s + (hidden.has(s) ? " hidden-level" : "") + (count ? "" : " zero")}
                aria-pressed={!hidden.has(s)}
                title={hidden.has(s) ? tr.pulls.showThisLevel : tr.pulls.hideThisLevel}
                onClick={() => setHidden(flip(hidden, s))}
              >
                <b>{count}</b>
                <span>{SEVERITY_NAMES[s]}</span>
              </button>
            );
          })}
        </div>
        {review.summary && <Markdown text={review.summary} />}
        <div className="muted small">{meta(props.stored)}</div>
        {props.stored.skipped.length > 0 && (
          <details className="small">
            <summary className="muted">{tr.pulls.filesLeftOutOfAnalysis(props.stored.skipped.length)}</summary>
            {props.stored.skipped.map((s) => (
              <div key={s} className="mono wrap">
                {s}
              </div>
            ))}
          </details>
        )}
      </section>

      {review.unparsed.map((text, i) => (
        <section key={i} className="card">
          <div className="warn small">
            {tr.pulls.modelDidNotAnswerInRequested}
          </div>
          <Markdown text={text} />
        </section>
      ))}

      {!findings.length && !review.unparsed.length && <div className="empty ok">{tr.pulls.noProblemsFound}</div>}

      {findings.length > 0 && (
        <div className="row task-bar">
          <label className="check">
            <input
              type="checkbox"
              checked={allChosen}
              disabled={!shown.length}
              onChange={() => setSelected(allChosen ? new Set() : new Set(shown.map((f) => f.index)))}
            />
            {tr.pulls.selectAll}
          </label>
          <span className={"grow small " + (message ? (message.error ? "error" : "ok") : "muted")}>
            {message?.text ?? tr.pulls.selected(picked.length)}
          </span>
          <button disabled={!picked.length || busy} onClick={() => setCommenting(picked.map((f) => f.index))}>
            {tr.pulls.commentOnThePr}
          </button>
          <button className="primary" disabled={!chosen.length || busy} onClick={create}>
            {busy ? tr.common.creating : tr.pulls.createTasks(chosen.length)}
          </button>
        </div>
      )}

      {shown.map((f) => (
        <article key={f.index} className={"finding " + f.severity}>
          <div className="row">
            <input
              type="checkbox"
              aria-label={tr.pulls.select(f.title)}
              checked={selected.has(f.index)}
              onChange={() => setSelected(flip(selected, f.index))}
            />
            <span className={"pill sev " + f.severity}>{SEVERITY_NAMES[f.severity]}</span>
            <strong className="grow wrap">{f.title}</strong>
            {f.task_id && <span className="pill ok-pill">{tr.pulls.taskCreated2}</span>}
            {f.commented_at && <span className="pill ok-pill" title={new Date(f.commented_at * 1000).toLocaleString(locale())}>{tr.pulls.commented}</span>}
          </div>
          {f.file &&
            (props.files.includes(f.file) ? (
              <button className="link mono small" title={tr.pulls.viewInDiff} onClick={() => props.goTo(f)}>
                {f.file}
                {f.line !== null && `:${f.line}`} →
              </button>
            ) : (
              <span className="mono small muted">
                {f.file}
                {f.line !== null && `:${f.line}`}
              </span>
            ))}
          <Markdown text={f.description} />
          {f.suggestion && (
            <div className="suggestion">
              <div className="muted small">{tr.pulls.suggestion}</div>
              <Markdown text={f.suggestion} />
            </div>
          )}
        </article>
      ))}

      {commenting && (
        <CommentModal
          indexes={commenting}
          preview={props.commentPreview}
          post={props.postComment}
          close={(posted) => {
            setCommenting(null);
            if (posted) {
              setSelected(new Set());
              setMessage({ text: tr.pulls.commentPostedWithFindings(posted.commented.length), error: false });
            }
          }}
        />
      )}
    </div>
  );
}

/** Prévia editável do comentário. Nada é postado sem o toque em "Comentar no PR". */
function CommentModal(props: {
  indexes: number[];
  preview: (indexes: number[]) => Promise<CommentPreview>;
  post: (indexes: number[], body: string, repeat: boolean) => Promise<CommentPosted>;
  close: (posted: CommentPosted | null) => void;
}) {
  const [draft, setDraft] = useState<CommentPreview | null>(null);
  const [body, setBody] = useState("");
  const [repeat, setRepeat] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [posted, setPosted] = useState<CommentPosted | null>(null);

  useEffect(() => {
    props.preview(props.indexes).then(
      (p) => {
        setDraft(p);
        setBody(p.body);
      },
      (e) => setError(String(e)),
    );
    // A prévia é gerada uma vez, para a escolha feita ao abrir.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const size = [...body.trim()].length;
  const tooBig = !!draft && size > draft.max;
  const needsRepeat = !!draft && draft.already.length > 0 && !repeat;

  async function send() {
    setBusy(true);
    setError("");
    try {
      setPosted(await props.post(props.indexes, body, repeat));
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }

  const close = () => !busy && props.close(posted);
  return (
    <div className="overlay">
      <div className="modal wide" role="dialog" aria-label={tr.pulls.commentOnThePr} onKeyDown={(e) => e.key === "Escape" && close()}>
        <div className="row">
          <h2 className="grow">{tr.pulls.commentOnThePr}</h2>
          <button className="ghost" disabled={busy} onClick={close} aria-label={tr.common.close}>
            ×
          </button>
        </div>
        {posted ? (
          <div className="stack">
            <div className="banner success">{tr.pulls.commentPostedFindingsMarkedAsCommented(posted.commented.length)}</div>
            {posted.url?.startsWith("https://") && (
              <button className="link" onClick={() => void openUrl(posted.url!)}>
                {tr.pulls.openTheComment}
              </button>
            )}
            <div className="row end">
              <button className="primary" onClick={() => props.close(posted)}>
                {tr.common.close}
              </button>
            </div>
          </div>
        ) : (
          <div className="stack">
            {draft && (
              <p className="small">
                {tr.pulls.itGoesToUnderYourName(draft.target)}
              </p>
            )}
            {draft && draft.already.length > 0 && (
              <div className="banner warning small">
                <label className="check">
                  <input type="checkbox" checked={repeat} onChange={(e) => setRepeat(e.target.checked)} />
                  {draft.already.length === 1 ? tr.pulls.n1SelectedFindingWasAlreadyCommented : tr.pulls.selectedFindingsWereAlreadyCommented(draft.already.length)} {tr.pulls.onThisPrCommentAgainAnyway}
                </label>
              </div>
            )}
            {!draft && !error && <span className="muted">{tr.pulls.buildingThePreview}</span>}
            {draft && (
              <textarea
                className="mono comment-preview"
                aria-label={tr.pulls.commentText}
                rows={16}
                value={body}
                disabled={busy}
                onChange={(e) => setBody(e.target.value)}
              />
            )}
            {draft && (
              <div className={"small " + (tooBig ? "error" : "muted")}>
                {tr.pulls.ofCharacters(size.toLocaleString(locale()), draft.max.toLocaleString(locale()))}
              </div>
            )}
            {error && (
              <div className="banner danger small" role="alert">
                {error}
              </div>
            )}
            <div className="row end">
              <button className="ghost" disabled={busy} onClick={close}>
                {tr.common.cancel}
              </button>
              <button className="primary" disabled={!draft || busy || !body.trim() || tooBig || needsRepeat} onClick={send}>
                {busy ? tr.pulls.posting : tr.pulls.commentOnThePr}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
