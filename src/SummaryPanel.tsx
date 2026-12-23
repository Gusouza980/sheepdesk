import { useEffect, useState } from "react";
import { ai, Stored } from "./ai";
import { IconCopy, IconSparkles } from "./Icons";
import Markdown from "./Markdown";
import { meta } from "./ReviewPanel";
import { locale, tr } from "./i18n";

type Props = {
  projectId: number;
  number: number;
  stored: Stored | null;
  head: string;
  using: string;
  running: boolean;
  run: () => void;
  changed: () => Promise<unknown>;
  published: () => void;
  hidden: boolean;
};

/** Texto ainda não salvo, por PR: sobrevive a trocar de aba ou fechar a tela. */
const drafts = new Map<string, { base: number; text: string }>();

export const hasDraft = (projectId: number, number: number) => drafts.has(`${projectId}:${number}`);

export default function SummaryPanel(props: Props) {
  const saved = props.stored?.markdown ?? "";
  const key = `${props.projectId}:${props.number}`;
  const base = props.stored?.created_at ?? 0;
  const draft = drafts.get(key);
  const [text, setText] = useState(draft && draft.base === base ? draft.text : saved);

  function edit(value: string) {
    setText(value);
    if (value === saved) drafts.delete(key);
    else drafts.set(key, { base, text: value });
  }
  const [editing, setEditing] = useState(false);
  const [confirming, setConfirming] = useState<"comment" | "description" | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);

  useEffect(() => {
    if (!props.stored) return;
    const kept = drafts.get(key);
    // Um resumo novo descarta o rascunho do anterior.
    if (kept && (kept.base !== base || kept.text === saved)) drafts.delete(key);
    setText(drafts.get(key)?.text ?? saved);
    setEditing(false);
    // Uma confirmação aberta não vale para um texto que ainda não foi lido.
    setConfirming(null);
  }, [saved, base]);

  if (!props.stored)
    return (
      <div className="pr-body" hidden={props.hidden}>
        <div className="empty">
          <p>
            <strong>{props.running ? tr.pulls.summaryIsBeingWritten : tr.pulls.thisPrHasNoSummaryYet}</strong>
          </p>
          <p className="muted small">{tr.pulls.detailedDescriptionOfWhatWasDone}</p>
          {!props.running && (
            <button className="primary" onClick={props.run}>
              <IconSparkles size={14} />
              {tr.pulls.generateSummary}
            </button>
          )}
          {props.using && <p className="muted small">{tr.pulls.using(props.using)}</p>}
        </div>
      </div>
    );

  async function attempt(work: () => Promise<unknown>, done: string) {
    setBusy(true);
    setMessage(null);
    try {
      await work();
      setMessage({ text: done, error: false });
    } catch (e) {
      setMessage({ text: String(e), error: true });
    }
    await props.changed();
    setBusy(false);
  }

  const save = () => ai.saveSummary(props.projectId, props.number, text);

  function publish(mode: "comment" | "description") {
    setConfirming(null);
    attempt(async () => {
      // Publica exatamente o que está na tela.
      if (text !== saved) await save();
      await ai.publishSummary(props.projectId, props.number, mode);
      props.published();
    }, mode === "comment" ? tr.pulls.summaryPostedAsCommentOnPr : tr.pulls.summaryAddedToPrDescription);
  }

  const external = /!\[|<img|<iframe/i.test(text);

  return (
    <div className="pr-body" hidden={props.hidden}>
      {props.stored.head_sha !== props.head && (
        <div className="banner warning">
          <span className="grow">{tr.pulls.prReceivedCommitsAfterThisSummary}</span>
          <button onClick={props.run}>{tr.pulls.generateAgain}</button>
        </div>
      )}

      <div className="row task-bar">
        <div className="segmented">
          <button className={editing ? "" : "active"} onClick={() => setEditing(false)}>
            {tr.pulls.preview}
          </button>
          <button className={editing ? "active" : ""} onClick={() => setEditing(true)}>
            {tr.common.edit}
          </button>
        </div>
        {text !== saved && (
          <button disabled={busy} onClick={() => attempt(save, tr.pulls.changesSaved)}>
            {tr.common.save}
          </button>
        )}
        <button onClick={() => navigator.clipboard.writeText(text).then(() => setMessage({ text: tr.pulls.copied, error: false }))}>
          <IconCopy size={14} />
          {tr.common.copy}
        </button>
        <span className={"grow small " + (message ? (message.error ? "error" : "ok") : "muted")}>
          {message?.text ??
            (props.stored.published_at
              ? tr.pulls.published(new Date(props.stored.published_at * 1000).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" }))
              : meta(props.stored))}
        </span>
        <button disabled={busy || props.running || !text.trim()} onClick={() => setConfirming("comment")}>
          {tr.pulls.commentOnThePr}
        </button>
        <button className="primary" disabled={busy || props.running || !text.trim()} onClick={() => setConfirming("description")}>
          {tr.pulls.addToDescription}
        </button>
      </div>

      {confirming && (
        <div className="banner warning" role="alertdialog">
          <span className="grow">
            {confirming === "comment"
              ? tr.pulls.publishThisTextAsCommentOn(props.number)
              : tr.pulls.addThisTextToDescriptionOf(props.number)}{" "}{tr.pulls.itWillBeVisibleToEveryone}
            {external && <b> {tr.pulls.warningTextLoadsImagesOrContent}</b>}
          </span>
          <button className="primary" onClick={() => publish(confirming)}>
            {tr.pulls.publish}
          </button>
          <button onClick={() => setConfirming(null)}>{tr.common.cancel}</button>
        </div>
      )}

      {props.stored.skipped.length > 0 && (
        <div className="muted small wrap">{tr.pulls.leftOutOfAnalysis(props.stored.skipped.join(", "))}</div>
      )}

      {editing ? (
        <textarea className="mono summary-editor" aria-label={tr.pulls.summaryText} value={text} onChange={(e) => edit(e.target.value)} />
      ) : (
        <section className="card">
          <Markdown text={text} />
        </section>
      )}
    </div>
  );
}
