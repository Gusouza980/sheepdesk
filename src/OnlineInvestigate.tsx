// Online > Investigar com IA: conversa à esquerda, linha do tempo das evidências à direita e o
// relatório no fim. SOMENTE LEITURA: a IA usa só as ferramentas fixas do SheepDesk.
import { useCallback, useEffect, useRef, useState } from "react";
import { IconAlert, IconCheck, IconChevronRight, IconCode, IconDatabase, IconFolder, IconLogs, IconServer, IconShield, IconSparkles, IconStop, IconTasks } from "./Icons";
import { DisconnectButton, ErrorBox } from "./OnlinePanel";
import { relationBadge } from "./OnlineCommit";
import { commitPhrase, fileSize, type Server } from "./servers";
import {
  investigateApi,
  type InvestigationItem,
  type InvestigationReport,
  type InvestigationSession,
  type SavedInvestigation,
} from "./investigate";

const POLL_MS = 1500;

export default function OnlineInvestigate({
  server,
  projectId,
  blocked,
  trusted,
  changed,
  onEdit,
  onCreateTask,
  onFixLocally,
}: {
  server: Server;
  projectId: number | null;
  blocked: boolean;
  trusted: boolean;
  changed: () => void;
  onEdit?: (server: Server) => void;
  onCreateTask?: (projectId: number, title: string, notes: string) => Promise<void>;
  onFixLocally?: (projectId: number, prompt: string) => void;
}) {
  const [session, setSession] = useState<InvestigationSession | null>(null);
  const [support, setSupport] = useState<{ ok: boolean; reason: string | null } | null>(null);
  const [question, setQuestion] = useState("");
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [history, setHistory] = useState<SavedInvestigation[]>([]);
  const [viewing, setViewing] = useState<SavedInvestigation | null>(null);
  const prod = server.environment === "producao";
  const project = projectId ?? (server.project_ids.length === 1 ? server.project_ids[0] : null);

  const loadHistory = useCallback(() => {
    investigateApi.history(server.id, project).then(setHistory).catch(() => setHistory([]));
  }, [server.id, project]);

  useEffect(() => {
    investigateApi.support().then(setSupport).catch((e) => setSupport({ ok: false, reason: String(e) }));
    investigateApi.current(server.id).then((s) => s && setSession(s)).catch(() => {});
    loadHistory();
  }, [server.id, loadHistory]);

  // Acompanha enquanto a IA trabalha.
  useEffect(() => {
    if (!session || session.status !== "rodando") return;
    const timer = window.setInterval(() => {
      investigateApi
        .state(session.id)
        .then((s) => {
          setSession(s);
          if (s.status !== "rodando") {
            loadHistory();
            changed();
          }
        })
        .catch(setError);
    }, POLL_MS);
    return () => window.clearInterval(timer);
  }, [session, loadHistory, changed]);

  async function start() {
    if (!project) return;
    setBusy(true);
    setError(null);
    try {
      setSession(await investigateApi.start(server.id, project, question, confirm));
      setQuestion("");
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
      changed();
    }
  }

  async function send(text: string) {
    if (!session) return;
    setError(null);
    try {
      setSession(await investigateApi.send(session.id, text));
    } catch (e) {
      setError(e);
    }
  }

  async function stop() {
    if (!session) return;
    try {
      setSession(await investigateApi.stop(session.id));
      loadHistory();
    } catch (e) {
      setError(e);
    }
  }

  const active = session && (session.status === "rodando" || session.status === "aguardando");
  const disabledReason = !server.ai_allowed
    ? "A chave \"Permitir que a IA veja dados deste servidor\" está desligada no cadastro."
    : !trusted
      ? "Confirme antes a impressão digital do servidor (Testar conexão)."
      : blocked
        ? "As conexões estão bloqueadas (\"Desconectar tudo\")."
        : !server.connected
          ? "Conecte ao servidor primeiro (botão Conectar). A IA nunca abre a conexão."
          : !project
            ? "Abra a investigação a partir de um projeto associado a este servidor."
            : support && !support.ok
              ? support.reason
              : null;

  if (viewing) {
    return (
      <div className="investigate">
        <div className="toolbar-card">
          <button type="button" className="ghost" onClick={() => setViewing(null)}>
            Voltar
          </button>
          <b className="grow">Relatório de {new Date(viewing.created_at * 1000).toLocaleString("pt-BR")}</b>
        </div>
        <p className="small muted">Pergunta: {viewing.question}</p>
        <ReportCard report={viewing.report} reportId={viewing.id} projectId={viewing.project_id} timeline={viewing.timeline} onCreateTask={onCreateTask} onFixLocally={onFixLocally} />
      </div>
    );
  }

  if (!session || (!active && !session.report && session.status !== "erro" && session.status !== "parado")) {
    return (
      <div className="investigate">
        {!server.ai_allowed ? (
          <div className="card investigate-off">
            <div className="row">
              <IconShield size={18} />
              <b className="grow">Investigar com IA está desligado para este servidor</b>
            </div>
            <p className="small">
              Para a IA ler logs, arquivos e o banco deste servidor, ligue <b>"Permitir que a IA veja dados deste servidor"</b> no passo 4 do cadastro (Segurança
              e IA). Ela vem desligada porque investigar significa <b>enviar dados do servidor ao provedor de IA</b>.
            </p>
            <div className="row">
              <button type="button" className="primary" disabled title={disabledReason ?? undefined}>
                <IconSparkles size={14} />
                Investigar
              </button>
              {onEdit && (
                <button type="button" onClick={() => onEdit(server)}>
                  Abrir o cadastro
                </button>
              )}
            </div>
          </div>
        ) : (
          <div className="card">
            <div className="row">
              <IconSparkles size={16} />
              <b className="grow">Investigar um problema com IA (somente leitura)</b>
            </div>
            <textarea
              className="investigate-question"
              aria-label="O que está acontecendo"
              rows={3}
              maxLength={4000}
              placeholder="Ex.: desde as 8h o checkout devolve erro 500 para alguns clientes. O que está causando?"
              value={question}
              onChange={(e) => setQuestion(e.target.value)}
            />
            <div className="ai-send-box small">
              <b>O que vai para o provedor de IA:</b> trechos de logs, arquivos de texto das pastas liberadas, status do servidor e linhas de consultas SELECT
              ao banco, <b>depois</b> de esconder segredos (senhas, tokens, chaves) e mascarar dados sensíveis (CPF, cartão, e-mail, colunas como senha). A IA também
              lê uma cópia do seu código local (o commit atual, sem .env e chaves). Ela não tem terminal, não escreve nada e não altera o servidor; cada leitura
              aparece na linha do tempo e na auditoria. Limites: {40} leituras, ~1,4 MB e 20 min por investigação.
            </div>
            {prod && (
              <label className="check small prod-confirm">
                <input type="checkbox" checked={confirm} onChange={(e) => setConfirm(e.target.checked)} />
                Entendo que este é um servidor de <b>PRODUÇÃO</b> e que dados dele (mascarados) serão enviados ao provedor de IA. Isso inclui consultas SELECT ao banco
                nesta investigação.
              </label>
            )}
            {disabledReason && (
              <div className="small warn-text">
                <IconAlert size={13} /> {disabledReason}
              </div>
            )}
            {error !== null && <ErrorBox error={error} />}
            <div className="row">
              <span className="grow" />
              <button type="button" className="primary" disabled={!!disabledReason || busy || !question.trim() || (prod && !confirm)} onClick={() => void start()}>
                <IconSparkles size={14} />
                {busy ? "Preparando..." : "Investigar"}
              </button>
            </div>
          </div>
        )}
        <History items={history} open={setViewing} />
      </div>
    );
  }

  return (
    <div className="investigate">
      <div className="toolbar-card">
        <span className={"dot " + (session.status === "rodando" ? "on pulse" : session.status === "erro" ? "err" : "none")} />
        <b>{STATUS[session.status] ?? session.status}</b>
        <span className="muted small grow">
          {session.calls}/{session.max_calls} leituras do servidor · {fileSize(session.bytes)} de {fileSize(session.max_bytes)}
        </span>
        {active && (
          <button type="button" className="stop" onClick={() => void stop()}>
            <IconStop size={13} />
            Parar
          </button>
        )}
        {!active && (
          <button type="button" onClick={() => setSession(null)}>
            Nova investigação
          </button>
        )}
        <DisconnectButton blocked={blocked} changed={changed} />
      </div>

      <CommitStrip session={session} />

      {error !== null && <ErrorBox error={error} />}

      <div className="investigate-split">
        <Conversation session={session} onSend={send} />
        <Timeline items={session.timeline} />
      </div>

      {session.report && (
        <ReportCard
          report={session.report}
          reportId={session.report_id}
          projectId={session.project_id}
          timeline={session.timeline}
          onCreateTask={onCreateTask}
          onFixLocally={onFixLocally}
        />
      )}
      <History items={history} open={setViewing} />
    </div>
  );
}

const STATUS: Record<string, string> = {
  rodando: "A IA está investigando",
  aguardando: "A IA respondeu: você pode perguntar mais",
  parado: "Investigação parada",
  erro: "A investigação falhou",
};

function CommitStrip({ session }: { session: InvestigationSession }) {
  const c = session.commit;
  if (!c) {
    return (
      <div className="banner info small">
        <IconCode size={14} />
        <span>Código local: {session.local_head ? <code className="mono">{session.local_head.slice(0, 10)}</code> : "—"}. Sem pasta do projeto no servidor: o commit implantado não foi comparado.</span>
      </div>
    );
  }
  const same = c.relation === "mesmo";
  return (
    <div className={"banner small " + (same ? "success" : "warning")}>
      {same ? <IconCheck size={14} /> : <IconAlert size={14} />}
      {relationBadge(c)}
      <span className="grow">
        {commitPhrase(c)} Servidor <code className="mono">{c.remote.slice(0, 10)}</code> · local <code className="mono">{(c.local ?? "").slice(0, 10) || "—"}</code>.
        {!same && " A IA lê o código local: o que roda no servidor pode ser diferente."}
      </span>
    </div>
  );
}

function Conversation({ session, onSend }: { session: InvestigationSession; onSend: (t: string) => Promise<void> }) {
  const [text, setText] = useState("");
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [session.messages.length]);
  return (
    <section className="card conversation">
      <div className="card-title">Conversa</div>
      <div className="messages" ref={box}>
        {session.messages.map((m, i) => (
          <div key={i} className={"msg " + m.role}>
            <span className="msg-who">{m.role === "voce" ? "Você" : m.role === "ia" ? "IA" : "SheepDesk"}</span>
            <div className="msg-text">{m.text}</div>
          </div>
        ))}
        {session.status === "rodando" && (
          <div className="row muted small">
            <span className="spinner" /> A IA está lendo e pensando...
          </div>
        )}
      </div>
      {session.status === "aguardando" && (
        <form
          className="row"
          onSubmit={(e) => {
            e.preventDefault();
            if (!text.trim()) return;
            void onSend(text).then(() => setText(""));
          }}
        >
          <input className="grow" aria-label="Mensagem para a IA" placeholder="Pergunte mais ou peça para olhar outra coisa..." value={text} maxLength={4000} onChange={(e) => setText(e.target.value)} />
          <button type="submit" className="primary" disabled={!text.trim()}>
            Enviar
          </button>
        </form>
      )}
    </section>
  );
}

function toolIcon(tool: string, source: string) {
  if (source === "local") return <IconCode size={13} />;
  if (tool.includes("banco")) return <IconDatabase size={13} />;
  if (tool.includes("logs") || tool === "fontes_de_log") return <IconLogs size={13} />;
  if (tool.includes("pasta") || tool.includes("arquivo")) return <IconFolder size={13} />;
  return <IconServer size={13} />;
}

export function Timeline({ items, highlight }: { items: InvestigationItem[]; highlight?: number | null }) {
  const [open, setOpen] = useState<Set<number>>(new Set());
  return (
    <section className="card timeline">
      <div className="card-title">Linha do tempo ({items.filter((i) => i.source === "servidor").length} leituras do servidor)</div>
      {!items.length && <p className="muted small">Cada leitura aparece aqui, recolhida. Abra para ver o que foi pedido e o que voltou (já mascarado).</p>}
      <div className="timeline-items">
        {items.map((it) => {
          const isOpen = open.has(it.n) || highlight === it.n;
          return (
            <div key={it.n} id={`tl-${it.n}`} className={"tl-item " + it.source + (it.ok ? "" : " failed") + (highlight === it.n ? " hl" : "")}>
              <button
                type="button"
                className="tl-head"
                aria-expanded={isOpen}
                disabled={it.source === "local"}
                onClick={() => setOpen((o) => (o.has(it.n) ? new Set([...o].filter((x) => x !== it.n)) : new Set([...o, it.n])))}
              >
                {it.source === "servidor" && <IconChevronRight size={11} className={isOpen ? "rot90" : ""} />}
                <span className="tl-n mono">#{it.n}</span>
                {toolIcon(it.tool, it.source)}
                <span className="grow ellipsis">{it.summary}</span>
                {it.source === "servidor" && (
                  <span className="muted small">
                    {(it.ms / 1000).toFixed(1)} s · {fileSize(it.bytes)}
                  </span>
                )}
              </button>
              {isOpen && it.source === "servidor" && (
                <div className="tl-body">
                  <div className="small muted">Pedido:</div>
                  <code className="mono small tl-args">{JSON.stringify(it.args)}</code>
                  <div className="small muted">Resposta (mascarada) enviada à IA:</div>
                  <pre className="tl-output mono">{it.output || "(vazio)"}</pre>
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}

function ReportCard({
  report,
  reportId,
  projectId,
  timeline,
  onCreateTask,
  onFixLocally,
}: {
  report: InvestigationReport;
  reportId: string | null;
  projectId: number;
  timeline: InvestigationItem[];
  onCreateTask?: (projectId: number, title: string, notes: string) => Promise<void>;
  onFixLocally?: (projectId: number, prompt: string) => void;
}) {
  const [done, setDone] = useState("");
  const [error, setError] = useState<unknown>(null);
  const [focus, setFocus] = useState<number | null>(null);
  async function task() {
    if (!reportId || !onCreateTask) return;
    try {
      const t = await investigateApi.texts(reportId);
      await onCreateTask(projectId, t.title, t.notes);
      setDone("Tarefa criada com o relatório nas notas.");
    } catch (e) {
      setError(e);
    }
  }
  async function fix() {
    if (!reportId || !onFixLocally) return;
    try {
      const t = await investigateApi.texts(reportId);
      onFixLocally(projectId, t.fix_prompt);
    } catch (e) {
      setError(e);
    }
  }
  const summary = (n: number) => timeline.find((i) => i.n === n)?.summary ?? "";
  return (
    <section className="card report">
      <div className="row">
        <IconSparkles size={16} />
        <b className="grow">Relatório da investigação</b>
        <span className={"status-badge " + (report.confidence === "alta" ? "on" : report.confidence === "media" ? "partial" : "")}>confiança {report.confidence === "media" ? "média" : report.confidence}</span>
      </div>
      <div>
        <div className="small muted">Causa provável</div>
        <p className="report-cause">{report.cause}</p>
      </div>
      {report.evidence.length > 0 && (
        <div>
          <div className="small muted">Evidências</div>
          <ul className="tight">
            {report.evidence.map((e, i) => (
              <li key={i}>
                {e.text}{" "}
                {e.calls.map((n) => (
                  <button key={n} type="button" className="link small mono" title={summary(n)} onClick={() => {
                    setFocus(n);
                    document.getElementById(`tl-${n}`)?.scrollIntoView({ behavior: "smooth", block: "center" });
                  }}>
                    #{n}
                  </button>
                ))}
              </li>
            ))}
          </ul>
          {focus !== null && <p className="small muted">#{focus}: {summary(focus)}</p>}
        </div>
      )}
      {report.files.length > 0 && (
        <div>
          <div className="small muted">Código local envolvido</div>
          <ul className="tight">
            {report.files.map((f, i) => (
              <li key={i}>
                <code className="mono">{f.path}</code>
                {f.lines && <span className="muted"> (linhas {f.lines})</span>}: {f.why}
              </li>
            ))}
          </ul>
        </div>
      )}
      {report.next_steps.length > 0 && (
        <div>
          <div className="small muted">Próximos passos</div>
          <ol className="tight">
            {report.next_steps.map((s, i) => (
              <li key={i}>{s}</li>
            ))}
          </ol>
        </div>
      )}
      {error !== null && <ErrorBox error={error} />}
      <div className="row">
        <span className="small muted grow">{done || "A correção é feita no código local (cópia isolada + PR); nada é executado no servidor."}</span>
        <button type="button" disabled={!reportId || !onCreateTask} onClick={() => void task()}>
          <IconTasks size={13} />
          Criar tarefa
        </button>
        <button type="button" className="primary" disabled={!reportId || !onFixLocally} onClick={() => void fix()}>
          <IconCode size={13} />
          Corrigir no código local
        </button>
      </div>
    </section>
  );
}

function History({ items, open }: { items: SavedInvestigation[]; open: (s: SavedInvestigation) => void }) {
  if (!items.length) return null;
  return (
    <section className="card">
      <div className="card-title">Relatórios salvos deste servidor</div>
      {items.map((h) => (
        <button key={h.id} type="button" className="history-row" onClick={() => open(h)}>
          <IconSparkles size={12} />
          <span className="grow ellipsis">{h.report.cause}</span>
          <span className="muted small ellipsis" style={{ maxWidth: 260 }}>
            {h.question}
          </span>
          <span className="muted small">{new Date(h.created_at * 1000).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" })}</span>
        </button>
      ))}
    </section>
  );
}

