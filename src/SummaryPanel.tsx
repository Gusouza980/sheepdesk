import { useEffect, useState } from "react";
import { ai, Stored } from "./ai";
import { IconCopy, IconSparkles } from "./Icons";
import Markdown from "./Markdown";
import { meta } from "./ReviewPanel";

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
            <strong>{props.running ? "O resumo está sendo escrito." : "Este PR ainda não tem resumo."}</strong>
          </p>
          <p className="muted small">Descrição detalhada do que foi feito e um guia de testes, prontos para publicar no PR.</p>
          {!props.running && (
            <button className="primary" onClick={props.run}>
              <IconSparkles size={14} />
              Gerar resumo
            </button>
          )}
          {props.using && <p className="muted small">Usando {props.using}</p>}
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
    }, mode === "comment" ? "Resumo comentado no PR." : "Resumo colocado na descrição do PR.");
  }

  const external = /!\[|<img|<iframe/i.test(text);

  return (
    <div className="pr-body" hidden={props.hidden}>
      {props.stored.head_sha !== props.head && (
        <div className="banner warning">
          <span className="grow">O PR recebeu commits depois deste resumo.</span>
          <button onClick={props.run}>Gerar de novo</button>
        </div>
      )}

      <div className="row task-bar">
        <div className="segmented">
          <button className={editing ? "" : "active"} onClick={() => setEditing(false)}>
            Visualizar
          </button>
          <button className={editing ? "active" : ""} onClick={() => setEditing(true)}>
            Editar
          </button>
        </div>
        {text !== saved && (
          <button disabled={busy} onClick={() => attempt(save, "Alterações salvas.")}>
            Salvar
          </button>
        )}
        <button onClick={() => navigator.clipboard.writeText(text).then(() => setMessage({ text: "Copiado.", error: false }))}>
          <IconCopy size={14} />
          Copiar
        </button>
        <span className={"grow small " + (message ? (message.error ? "error" : "ok") : "muted")}>
          {message?.text ??
            (props.stored.published_at
              ? `Publicado em ${new Date(props.stored.published_at * 1000).toLocaleString("pt-BR", { dateStyle: "short", timeStyle: "short" })}`
              : meta(props.stored))}
        </span>
        <button disabled={busy || props.running || !text.trim()} onClick={() => setConfirming("comment")}>
          Comentar no PR
        </button>
        <button className="primary" disabled={busy || props.running || !text.trim()} onClick={() => setConfirming("description")}>
          Colocar na descrição
        </button>
      </div>

      {confirming && (
        <div className="banner warning" role="alertdialog">
          <span className="grow">
            {confirming === "comment"
              ? `Publicar este texto como comentário no PR #${props.number}?`
              : `Colocar este texto na descrição do PR #${props.number}? O que o autor escreveu é mantido.`}{" "}
            Ficará visível para quem tem acesso ao repositório.
            {external && <b> Atenção: o texto carrega imagens ou conteúdo de endereços externos.</b>}
          </span>
          <button className="primary" onClick={() => publish(confirming)}>
            Publicar
          </button>
          <button onClick={() => setConfirming(null)}>Cancelar</button>
        </div>
      )}

      {props.stored.skipped.length > 0 && (
        <div className="muted small wrap">Fora da análise: {props.stored.skipped.join(", ")}</div>
      )}

      {editing ? (
        <textarea className="mono summary-editor" aria-label="Texto do resumo" value={text} onChange={(e) => edit(e.target.value)} />
      ) : (
        <section className="card">
          <Markdown text={text} />
        </section>
      )}
    </div>
  );
}
