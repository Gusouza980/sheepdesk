import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import {
  AI_NAME,
  ORIGIN_NAME,
  STATUS_NAME,
  agentSkills,
  bytes,
  tokens,
  when,
  type AgentSkill,
  type AiState,
  type FileText,
  type Problem,
  type SkillDetail,
  type TrashItem,
  type Usage,
} from "./agentSkills";
import { IconAlert, IconArrowLeft, IconCheck, IconCopy, IconEdit, IconLock, IconTrash } from "./Icons";
import Markdown from "./Markdown";
import { notify } from "./notifications";

type Props = {
  skill: AgentSkill;
  /** Muda a cada releitura do inventário: o conteúdo é relido junto. */
  stamp: number;
  usage: Usage[] | null;
  byId: Map<string, AgentSkill>;
  dirty: RefObject<boolean>;
  back: () => void;
  pick: (id: string) => void;
  reload: () => Promise<void>;
  share: () => void;
  onRemoved: (item: TrashItem) => void;
};

/** Só estas IAs deixam registro de uso que o app sabe ler. */
const RECORDS_USE = { claude: true, codex: true, cursor: false, gemini: false };

function lastUse(state: AiState, skill: AgentSkill, usage: Usage[] | null) {
  if (!usage) return "lendo o último uso...";
  const found = usage.find((u) => u.skill === skill.id && u.ai === state.ai);
  if (found) return `usada ${when(found.last)}${found.count > 1 ? ` · ${found.count} vezes` : ""}`;
  return RECORDS_USE[state.ai] ? "uso não registrado" : "esta IA não registra o uso";
}

export default function AgentSkillDetail({ skill, stamp, usage, byId, dirty, back, pick, reload, share, onRemoved }: Props) {
  const [detail, setDetail] = useState<SkillDetail | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  const [view, setView] = useState<"read" | "raw" | "files">("read");
  const [file, setFile] = useState<{ path: string; data?: FileText; error?: string } | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const [removing, setRemoving] = useState(false);
  const opened = useRef("");

  // Quem edita não perde o texto numa releitura; a revisão antiga faz o salvar recusar se mudou.
  const editing = draft != null;
  const readable = !skill.link?.broken && !skill.link?.outside;

  useEffect(() => {
    if (editing || !readable) return;
    let live = true;
    agentSkills.detail(skill.id).then(
      (d) => {
        if (!live) return;
        setDetail(d);
        setError("");
      },
      (e) => {
        if (!live) return;
        setDetail(null);
        setError(String(e));
      },
    );
    return () => {
      live = false;
    };
  }, [skill.id, stamp, editing, readable]);

  useEffect(() => {
    if (draft == null) return;
    const timer = window.setTimeout(() => {
      agentSkills.validate(draft, skill.folder).then(setProblems, () => {});
    }, 250);
    return () => window.clearTimeout(timer);
  }, [draft, skill.folder]);

  const change = useCallback(
    (text: string | null) => {
      setDraft(text);
      dirty.current = text != null && text !== detail?.text.replace(/\r\n/g, "\n");
    },
    [detail, dirty],
  );

  async function run(what: string, work: () => Promise<void>) {
    if (busy) return;
    setBusy(what);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy("");
    }
  }

  const toggle = (a: AiState) =>
    run(a.ai, async () => {
      const enable = a.status === "off";
      const done = await agentSkills.toggle(skill.id, a.ai, enable, a.revision);
      await reload();
      notify(`${skill.name} ${enable ? "ligada" : "desligada"} no ${AI_NAME[a.ai]}`, `Gravado em ${done.path}. Vale para as próximas sessões.`, "success");
    });

  const save = () =>
    run("save", async () => {
      if (draft == null || !detail) return;
      const done = await agentSkills.save(skill.id, draft, detail.revision);
      change(null);
      await reload();
      notify("Skill salva", done.path, "success");
    });

  const remove = () =>
    run("remove", async () => {
      onRemoved(await agentSkills.remove(skill.id));
    });

  function openFile(path: string) {
    opened.current = path;
    setFile({ path });
    agentSkills.file(skill.id, path).then(
      (data) => opened.current === path && setFile({ path, data }),
      (e) => opened.current === path && setFile({ path, error: String(e) }),
    );
  }

  const twins = skill.same_name.map((id) => byId.get(id)).filter((s) => s != null);
  const blocking = problems.some((p) => p.level === "error");

  return (
    <article className="sk-card">
      <button type="button" className="ghost sk-back" onClick={back}>
        <IconArrowLeft size={14} />
        Todas as skills
      </button>

      <header className="sk-head">
        <div className="sk-title">
          <h2>{skill.name}</h2>
          <span className="tag">
            {ORIGIN_NAME[skill.origin]}
            {skill.project_name ? ` ${skill.project_name}` : skill.plugin ? ` ${skill.plugin.name}` : ""}
          </span>
        </div>
        <p>{skill.description || "Sem descrição."}</p>
        <div className="sk-path">
          <code>{skill.path}</code>
          <button
            type="button"
            className="ghost icon-btn"
            title="Copiar caminho"
            aria-label="Copiar caminho"
            onClick={() => navigator.clipboard.writeText(skill.path).then(() => notify("Caminho copiado", skill.path, "info"), () => {})}
          >
            <IconCopy size={13} />
          </button>
        </div>
        {skill.link && (
          <p className="muted small">
            É um link para <code>{skill.link.target}</code>
            {skill.link.broken ? ", que não existe mais." : skill.link.outside ? "." : ". Editar aqui muda a original."}
          </p>
        )}
        {skill.linked_from.length > 0 && !skill.link && (
          <p className="muted small">
            Também aparece por link em <code>{skill.linked_from.join(", ")}</code>.
          </p>
        )}
        <div className="row sk-actions">
          <button type="button" disabled={!!skill.read_only || !detail || editing} title={skill.read_only || undefined} onClick={() => detail && change(detail.text.replace(/\r\n/g, "\n"))}>
            <IconEdit size={14} />
            Editar
          </button>
          <button type="button" disabled={!detail || editing} onClick={share}>
            <IconCopy size={14} />
            Usar em outra IA
          </button>
          {skill.removable && !editing && (
            <button type="button" className="ghost sk-remove" onClick={() => setRemoving(true)}>
              <IconTrash size={14} />
              {skill.link ? "Remover link" : "Remover"}
            </button>
          )}
        </div>
        {skill.read_only && (
          <p className="sk-lock">
            <IconLock size={13} />
            {skill.read_only}
          </p>
        )}
      </header>

      {removing && (
        <div className="banner warning small" role="alertdialog" aria-label="Confirmar remoção">
          <span className="grow">
            {skill.link
              ? "Só o link sai daqui; a pasta original continua onde está."
              : "A pasta inteira vai para a lixeira do SheepDesk, e você pode desfazer."}
            {!skill.link && skill.ais.length > 1 && ` Ela deixa de aparecer em ${skill.ais.map((a) => AI_NAME[a.ai]).join(", ")}.`}
            {!skill.link && skill.linked_from.length > 0 && ` Vai quebrar o link em ${skill.linked_from.join(", ")}.`}
          </span>
          <button type="button" className="stop" disabled={!!busy} onClick={() => void remove()}>
            {busy === "remove" ? <span className="spinner" /> : <IconTrash size={14} />}
            Mover para a lixeira
          </button>
          <button type="button" className="ghost" onClick={() => setRemoving(false)}>
            Cancelar
          </button>
        </div>
      )}

      {error && (
        <div className="banner danger small" role="alert">
          <span>{error}</span>
        </div>
      )}

      {!editing && (
        <section className="sk-sec">
          <h3>Quem enxerga</h3>
          <div className="sk-table">
            {skill.ais.map((a) => (
              <div key={a.ai} className="sk-state">
                <div className="sk-state-top">
                  <strong>{AI_NAME[a.ai]}</strong>
                  <span className={"sk-status " + a.status}>{STATUS_NAME[a.status]}</span>
                  <span className="grow" />
                  {a.can_toggle ? (
                    <button
                      type="button"
                      role="switch"
                      className="sk-switch"
                      aria-checked={a.status !== "off"}
                      aria-label={`${skill.name} no ${AI_NAME[a.ai]}`}
                      title={a.status === "off" ? "Ligar" : "Desligar"}
                      disabled={!!busy}
                      onClick={() => void toggle(a)}
                    >
                      <span />
                    </button>
                  ) : (
                    <span className="muted small">sem botão aqui</span>
                  )}
                </div>
                {a.note && <p>{a.note}</p>}
                <p className="muted">{a.can_toggle ? `Ao ligar ou desligar, o app grava ${a.how}.` : a.how}</p>
                {a.effects.map((e) => (
                  <p key={e} className="muted">
                    {e}
                  </p>
                ))}
                <p className="muted">
                  {a.tokens > 0 ? `Ocupa ${tokens(a.tokens)} em toda conversa` : "Não ocupa espaço nas conversas"} · {lastUse(a, skill, usage)}
                </p>
              </div>
            ))}
            {!skill.ais.length && <p className="muted small sk-state">Nenhuma IA instalada procura skills nesta pasta.</p>}
          </div>
        </section>
      )}

      {!editing && twins.length > 0 && (
        <section className="sk-sec">
          <h3>{skill.divergent ? "Outras versões com este nome" : "Cópias iguais"}</h3>
          <ul className="sk-plain">
            {twins.map((t) => (
              <li key={t.id}>
                <button type="button" className="sk-linkish" onClick={() => pick(t.id)}>
                  {t.path}
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}

      {!editing && skill.problems.length > 0 && (
        <section className="sk-sec">
          <h3>Avisos</h3>
          <ProblemList items={skill.problems} />
        </section>
      )}

      {editing ? (
        <section className="sk-sec">
          <h3>Editar SKILL.md</h3>
          <textarea
            className="mono sk-editor"
            aria-label="Conteúdo do SKILL.md"
            spellCheck={false}
            autoFocus
            value={draft}
            onChange={(e) => change(e.target.value)}
          />
          <ProblemList items={problems} />
          <div className="row end">
            <span className="muted small grow">O app guarda uma cópia do arquivo antes de salvar.</span>
            <button
              type="button"
              className="ghost"
              onClick={() => {
                if (!dirty.current || window.confirm("Descartar as alterações?")) change(null);
              }}
            >
              Cancelar
            </button>
            <button type="button" className="primary" disabled={!!busy || blocking} onClick={() => void save()}>
              {busy === "save" ? <span className="spinner" /> : <IconCheck size={14} />}
              Salvar
            </button>
          </div>
        </section>
      ) : (
        detail && (
          <section className="sk-sec">
            <div className="row">
              <h3 className="grow">Conteúdo</h3>
              <span className="muted small">{tokens(skill.body_tokens)} quando usada</span>
              <div className="segmented">
                {(
                  [
                    ["read", "Leitura"],
                    ["raw", "Texto"],
                    ["files", `Arquivos (${detail.files.length})`],
                  ] as const
                ).map(([id, label]) => (
                  <button key={id} type="button" className={view === id ? "active" : ""} aria-pressed={view === id} onClick={() => setView(id)}>
                    {label}
                  </button>
                ))}
              </div>
            </div>
            {view === "read" && (
              <div className="sk-content">{detail.body.trim() ? <Markdown text={detail.body} /> : <p className="muted">Sem instruções.</p>}</div>
            )}
            {view === "raw" && <pre className="sk-content">{detail.text}</pre>}
            {view === "files" && (
              <div className="sk-files">
                {detail.files.map((f) => (
                  <button key={f.path} type="button" className={"sk-file" + (file?.path === f.path ? " active" : "")} disabled={f.link} onClick={() => openFile(f.path)}>
                    <code>{f.path}</code>
                    {f.script && <span className="sk-flag warn">executável</span>}
                    {f.link && <span className={"sk-flag" + (f.broken ? " danger" : "")}>{f.broken ? "link quebrado" : "link"}</span>}
                    <span className="muted small">{f.link ? "" : bytes(f.size)}</span>
                  </button>
                ))}
                {detail.hidden > 0 && (
                  <p className="muted small">
                    {detail.hidden === 1 ? "1 item oculto" : `${detail.hidden} itens ocultos`} por parecer guardar senha ou chave.
                  </p>
                )}
                {detail.truncated && <p className="muted small">A lista foi cortada: a skill tem arquivos demais.</p>}
                {file && (
                  <div className="sk-viewer">
                    <strong className="mono small">{file.path}</strong>
                    {file.error ? (
                      <p className="muted small">{file.error}</p>
                    ) : !file.data ? (
                      <span className="spinner" />
                    ) : file.data.text == null ? (
                      <p className="muted small">Não é um arquivo de texto ({bytes(file.data.size)}).</p>
                    ) : (
                      <>
                        <pre className="sk-content">{file.data.text}</pre>
                        {file.data.truncated && <p className="muted small">Mostrando só o começo de {bytes(file.data.size)}.</p>}
                      </>
                    )}
                  </div>
                )}
              </div>
            )}
          </section>
        )
      )}
    </article>
  );
}

function ProblemList({ items }: { items: Problem[] }) {
  if (!items.length) return null;
  return (
    <ul className="sk-problems">
      {items.map((p) => (
        <li key={p.text} className={p.level}>
          <IconAlert size={14} />
          <span>{p.text}</span>
        </li>
      ))}
    </ul>
  );
}
