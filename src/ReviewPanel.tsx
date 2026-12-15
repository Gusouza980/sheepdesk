import { useEffect, useState } from "react";
import { Finding, Severity, SEVERITIES, SEVERITY_NAMES, Stored } from "./ai";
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
};

export const meta = (s: Stored) =>
  `${s.provider}${s.model ? ` · ${s.model}` : ""} · ${new Date(s.created_at * 1000).toLocaleString("pt-BR", { dateStyle: "short", timeStyle: "short" })}`;

export default function ReviewPanel(props: Props) {
  const review = props.stored?.review;
  const [hidden, setHidden] = useState<Set<Severity>>(new Set());
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);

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
  const available = shown.filter((f) => !f.task_id);
  const chosen = available.filter((f) => selected.has(f.index));
  const allChosen = available.length > 0 && chosen.length === available.length;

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
              disabled={!available.length}
              onChange={() => setSelected(allChosen ? new Set() : new Set(available.map((f) => f.index)))}
            />
            Selecionar todos
          </label>
          <span className={"grow small " + (message ? (message.error ? "error" : "ok") : "muted")}>
            {message?.text ?? `${chosen.length} selecionado(s)`}
          </span>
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
              disabled={!!f.task_id}
              checked={!!f.task_id || selected.has(f.index)}
              onChange={() => setSelected(flip(selected, f.index))}
            />
            <span className={"pill sev " + f.severity}>{SEVERITY_NAMES[f.severity]}</span>
            <strong className="grow wrap">{f.title}</strong>
            {f.task_id && <span className="pill ok-pill">✓ tarefa criada</span>}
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
    </div>
  );
}
