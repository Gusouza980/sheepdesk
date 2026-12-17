import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useState } from "react";
import { CommentPosted, CommentPreview, Finding, Severity, SEVERITIES, SEVERITY_NAMES, Stored } from "./ai";
import { IconSparkles } from "./Icons";
import Markdown from "./Markdown";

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
  `${s.provider}${s.model ? ` · ${s.model}` : ""} · ${new Date(s.created_at * 1000).toLocaleString("pt-BR", { dateStyle: "short", timeStyle: "short" })}`;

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
            <strong>{props.running ? "O code review está em andamento." : "Este PR ainda não foi revisado."}</strong>
          </p>
          <p className="muted small">Os achados vêm separados em Urgente, Alto, Médio e Baixo, e você escolhe quais viram tarefas.</p>
          {!props.running && (
            <button className="primary" onClick={props.run}>
              <IconSparkles size={14} />
              Fazer code review
            </button>
          )}
          {props.using && <p className="muted small">Usando {props.using}</p>}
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
      setMessage({ text: `${created} tarefa(s) criada(s) no projeto, na coluna “A fazer”.`, error: false });
    } catch (e) {
      setMessage({ text: String(e), error: true });
    }
    setBusy(false);
  }

  return (
    <div className="pr-body">
      {props.stored.head_sha !== props.head && (
        <div className="banner warning">
          <span className="grow">O PR recebeu commits depois deste review.</span>
          <button onClick={props.run}>Revisar de novo</button>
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
                title={hidden.has(s) ? "Mostrar este nível" : "Ocultar este nível"}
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
            <summary className="muted">{props.stored.skipped.length} arquivo(s) fora da análise</summary>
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
            O modelo respondeu fora do formato pedido, então estes apontamentos não viram tarefas. Se você editou a skill, confira se
            ela não pede outro formato.
          </div>
          <Markdown text={text} />
        </section>
      ))}

      {!findings.length && !review.unparsed.length && <div className="empty ok">✓ Nenhum problema encontrado.</div>}

      {findings.length > 0 && (
        <div className="row task-bar">
          <label className="check">
            <input
              type="checkbox"
              checked={allChosen}
              disabled={!shown.length}
              onChange={() => setSelected(allChosen ? new Set() : new Set(shown.map((f) => f.index)))}
            />
            Selecionar todos
          </label>
          <span className={"grow small " + (message ? (message.error ? "error" : "ok") : "muted")}>
            {message?.text ?? `${picked.length} selecionado(s)`}
          </span>
          <button disabled={!picked.length || busy} onClick={() => setCommenting(picked.map((f) => f.index))}>
            Comentar no PR
          </button>
          <button className="primary" disabled={!chosen.length || busy} onClick={create}>
            {busy ? "Criando..." : `Criar ${chosen.length || ""} tarefa(s)`}
          </button>
        </div>
      )}

      {shown.map((f) => (
        <article key={f.index} className={"finding " + f.severity}>
          <div className="row">
            <input
              type="checkbox"
              aria-label={`Selecionar: ${f.title}`}
              checked={selected.has(f.index)}
              onChange={() => setSelected(flip(selected, f.index))}
            />
            <span className={"pill sev " + f.severity}>{SEVERITY_NAMES[f.severity]}</span>
            <strong className="grow wrap">{f.title}</strong>
            {f.task_id && <span className="pill ok-pill">✓ tarefa criada</span>}
            {f.commented_at && <span className="pill ok-pill" title={new Date(f.commented_at * 1000).toLocaleString("pt-BR")}>✓ comentado</span>}
          </div>
          {f.file &&
            (props.files.includes(f.file) ? (
              <button className="link mono small" title="Ver no diff" onClick={() => props.goTo(f)}>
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
              <div className="muted small">Sugestão</div>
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
              setMessage({ text: `Comentário postado com ${posted.commented.length} achado(s).`, error: false });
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
      <div className="modal wide" role="dialog" aria-label="Comentar no PR" onKeyDown={(e) => e.key === "Escape" && close()}>
        <div className="row">
          <h2 className="grow">Comentar no PR</h2>
          <button className="ghost" disabled={busy} onClick={close} aria-label="Fechar">
            ×
          </button>
        </div>
        {posted ? (
          <div className="stack">
            <div className="banner success">Comentário postado. {posted.commented.length} achado(s) marcados como comentados.</div>
            {posted.url?.startsWith("https://") && (
              <button className="link" onClick={() => void openUrl(posted.url!)}>
                Abrir o comentário →
              </button>
            )}
            <div className="row end">
              <button className="primary" onClick={() => props.close(posted)}>
                Fechar
              </button>
            </div>
          </div>
        ) : (
          <div className="stack">
            {draft && (
              <p className="small">
                Vai para o <strong>{draft.target}</strong>, com o seu nome, visível para quem vê o PR. O texto veio de uma IA lendo
                código de terceiros: revise antes de postar.
              </p>
            )}
            {draft && draft.already.length > 0 && (
              <div className="banner warning small">
                <label className="check">
                  <input type="checkbox" checked={repeat} onChange={(e) => setRepeat(e.target.checked)} />
                  {draft.already.length === 1 ? "1 achado escolhido já foi comentado" : `${draft.already.length} achados escolhidos já foram comentados`} neste
                  PR. Comentar de novo mesmo assim.
                </label>
              </div>
            )}
            {!draft && !error && <span className="muted">Montando a prévia...</span>}
            {draft && (
              <textarea
                className="mono comment-preview"
                aria-label="Texto do comentário"
                rows={16}
                value={body}
                disabled={busy}
                onChange={(e) => setBody(e.target.value)}
              />
            )}
            {draft && (
              <div className={"small " + (tooBig ? "error" : "muted")}>
                {size.toLocaleString("pt-BR")} de {draft.max.toLocaleString("pt-BR")} caracteres
              </div>
            )}
            {error && (
              <div className="banner danger small" role="alert">
                {error}
              </div>
            )}
            <div className="row end">
              <button className="ghost" disabled={busy} onClick={close}>
                Cancelar
              </button>
              <button className="primary" disabled={!draft || busy || !body.trim() || tooBig || needsRepeat} onClick={send}>
                {busy ? "Postando..." : "Comentar no PR"}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
