// Ler e editar um documento do plano.
import { useCallback, useEffect, useState } from "react";
import { IconAlert, IconEdit } from "./Icons";
import Markdown from "./Markdown";
import { docDraftOf, harnessApi, keepDocDraft, type DocContent, type HarnessDoc } from "./harness";
import { tr } from "./i18n";

export function DocTag({ doc }: { doc: HarnessDoc }) {
  const hint = doc.state === "stale" ? tr.harness.staleHint : doc.problems.join("\n");
  return <span className={`tag hn-doc-${doc.state}`} title={hint || undefined}>{tr.harness.docState(doc.state)}</span>;
}

/** `locked`: a IA está mexendo nos documentos. `version` muda quando vale reler. */
export default function DocPane({ project, docs, initial, progress, locked, version, saved, dirtyChanged }: {
  project: number;
  docs: HarnessDoc[];
  initial?: string;
  progress: boolean;
  locked: boolean;
  version: unknown;
  saved: () => void;
  /** O documento com edição não salva, ou nenhum. */
  dirtyChanged?: (path: string | null) => void;
}) {
  const present = docs.filter((d) => d.state !== "missing");
  const [path, setPath] = useState(initial ?? "");
  const doc = present.find((d) => d.path === path) ?? present[present.length - 1];
  const [content, setContent] = useState<DocContent | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [asked, setAsked] = useState<string | null>(null);
  const [warned, setWarned] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const editing = draft !== null;
  const dirty = editing && draft !== content?.text;
  const current = doc?.path;

  useEffect(() => dirtyChanged?.(dirty ? current! : null), [dirty, current, dirtyChanged]);

  const load = useCallback(() => {
    if (!current) return setContent(null);
    let live = true;
    harnessApi.read(project, current).then(
      (c) => {
        if (live) {
          // Sair da tela com uma edição aberta não a perde. Se o arquivo mudou desde então, salvar acusa.
          const kept = docDraftOf(project, current);
          setContent(kept ? { ...c, hash: kept.hash } : c);
          if (kept) setDraft(kept.text);
          setError("");
        }
      },
      (e) => live && setError(String(e)),
    );
    return () => {
      live = false;
    };
  }, [project, current]);

  // Enquanto a pessoa edita, o texto dela não é trocado: ao salvar, o Rust acusa se o arquivo mudou.
  useEffect(() => {
    if (!editing) return load();
  }, [load, version, editing]);

  const go = (next: string) => {
    if (next === current) return;
    if (dirty) return setAsked(next);
    setDraft(null);
    setContent(null);
    setPath(next);
  };

  const edit = (text: string) => {
    setDraft(text);
    if (content) keepDocDraft(project, content.path, text === content.text ? null : { text, hash: content.hash });
  };
  const stop = () => {
    if (content) keepDocDraft(project, content.path, null);
    setDraft(null);
    setWarned(false);
  };

  async function save() {
    if (!content || draft === null || busy) return;
    if (progress && /PHASES\.md$|project-phases\.md$/.test(content.path) && !warned) return setWarned(true);
    setBusy(true);
    setError("");
    try {
      const next = await harnessApi.save(project, content.path, draft, content.hash);
      stop();
      setContent(next);
      saved();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  if (!doc) return <p className="muted hn-pad">{tr.harness.documentsEmpty}</p>;
  return (
    <div className="hn-docs">
      <div className="hn-doc-head">
        <div className="hn-doc-tabs" role="group" aria-label={tr.harness.documents}>
          {present.map((d) => (
            <button key={d.path} type="button" aria-pressed={d === doc} className={d === doc ? "active" : ""} title={d.path} onClick={() => go(d.path)}>
              {tr.harness.docName(d.name)}
            </button>
          ))}
        </div>
        <DocTag doc={doc} />
        {editing ? (
          <>
            <button type="button" onClick={() => (dirty ? setAsked("") : stop())}>{tr.common.cancel}</button>
            <button type="button" className="primary" disabled={!dirty || busy || locked} onClick={() => void save()}>
              {busy ? tr.harness.saving : warned ? tr.harness.saveAnyway : tr.common.save}
            </button>
          </>
        ) : (
          <button type="button" disabled={!content || locked} onClick={() => content && setDraft(content.text)}>
            <IconEdit size={14} />
            {tr.common.edit}
          </button>
        )}
      </div>
      {doc.problems.length > 0 && (
        <div className="banner warning small">
          <IconAlert size={15} />
          <ul className="hn-problems">{doc.problems.map((p) => <li key={p}>{p}</li>)}</ul>
        </div>
      )}
      {warned && <div role="alert" className="banner warning small">{tr.harness.phasesWarning}</div>}
      {asked !== null && (
        <div role="alert" className="banner warning small">
          <span className="grow">{tr.harness.unsaved}</span>
          <button type="button" onClick={() => setAsked(null)}>{tr.harness.keepEditing}</button>
          <button
            type="button"
            className="danger-text"
            onClick={() => {
              stop();
              if (asked) {
                setContent(null);
                setPath(asked);
              }
              setAsked(null);
            }}
          >
            {tr.harness.discard}
          </button>
        </div>
      )}
      {error && <div role="alert" className="error small wrap">{error}</div>}
      {editing ? (
        <textarea className="hn-editor" aria-label={doc.path} spellCheck={false} value={draft} onChange={(e) => edit(e.target.value)} />
      ) : (
        <div className="hn-doc-text">{content && content.path === current ? <Markdown text={content.text.replace(/<!--[\s\S]*?-->/g, "")} /> : <span className="spinner" />}</div>
      )}
    </div>
  );
}
