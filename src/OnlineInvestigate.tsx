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
import { decimal, locale, tr } from "./i18n";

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
    ? tr.online.allowAiToSeeThisServers
    : !trusted
      ? tr.online.firstConfirmServersFingerprintTestConnection
      : blocked
        ? tr.online.connectionsAreBlockedDisconnectAll
        : !server.connected
          ? tr.online.connectToServerFirstConnectButton
          : !project
            ? tr.online.openInvestigationFromProjectLinkedTo
            : support && !support.ok
              ? support.reason
              : null;

  if (viewing) {
    return (
      <div className="investigate">
        <div className="toolbar-card">
          <button type="button" className="ghost" onClick={() => setViewing(null)}>
            {tr.common.back}
          </button>
          <b className="grow">{tr.online.reportFrom(new Date(viewing.created_at * 1000).toLocaleString(locale()))}</b>
        </div>
        <p className="small muted">{tr.online.question(viewing.question)}</p>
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
              <b className="grow">{tr.online.investigateWithAiIsTurnedOff}</b>
            </div>
            <p className="small">
              {tr.online.toLetAiReadThisServers}.
            </p>
            <div className="row">
              <button type="button" className="primary" disabled title={disabledReason ?? undefined}>
                <IconSparkles size={14} />
                {tr.online.investigate}
              </button>
              {onEdit && (
                <button type="button" onClick={() => onEdit(server)}>
                  {tr.online.openServerSettings}
                </button>
              )}
            </div>
          </div>
        ) : (
          <div className="card">
            <div className="row">
              <IconSparkles size={16} />
              <b className="grow">{tr.online.investigateProblemWithAiReadOnly}</b>
            </div>
            <textarea
              className="investigate-question"
              aria-label={tr.online.whatIsGoingOn}
              rows={3}
              maxLength={4000}
              placeholder={tr.online.eGSince8AmCheckout}
              value={question}
              onChange={(e) => setQuestion(e.target.value)}
            />
            <div className="ai-send-box small">
              {tr.online.whatGoesToAiProviderLog(40)}
            </div>
            {prod && (
              <label className="check small prod-confirm">
                <input type="checkbox" checked={confirm} onChange={(e) => setConfirm(e.target.checked)} />
                {tr.online.iUnderstandThatThisIsProduction}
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
                {busy ? tr.common.preparing : tr.online.investigate}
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
          {tr.online.serverReadsOf({ calls: session.calls, max_calls: session.max_calls, fileSize: fileSize(session.bytes), fileSize2: fileSize(session.max_bytes) })}
        </span>
        {active && (
          <button type="button" className="stop" onClick={() => void stop()}>
            <IconStop size={13} />
            {tr.common.stop}
          </button>
        )}
        {!active && (
          <button type="button" onClick={() => setSession(null)}>
            {tr.online.newInvestigation}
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
  get rodando() { return tr.online.theAiIsInvestigating; },
  get aguardando() { return tr.online.aiRepliedYouCanAskMore; },
  get parado() { return tr.online.investigationStopped; },
  get erro() { return tr.online.theInvestigationFailed; },
};

function CommitStrip({ session }: { session: InvestigationSession }) {
  const c = session.commit;
  if (!c) {
    return (
      <div className="banner info small">
        <IconCode size={14} />
        <span>{tr.online.localCode} {session.local_head ? <code className="mono">{session.local_head.slice(0, 10)}</code> : "—"}{tr.online.noProjectFolderOnServerDeployed}</span>
      </div>
    );
  }
  const same = c.relation === "mesmo";
  return (
    <div className={"banner small " + (same ? "success" : "warning")}>
      {same ? <IconCheck size={14} /> : <IconAlert size={14} />}
      {relationBadge(c)}
      <span className="grow">
        {tr.online.serverLocal({ commitPhrase: commitPhrase(c), remote: c.remote.slice(0, 10), local: (c.local ?? "").slice(0, 10) || "—" })}.
        {!same && tr.online.aiReadsLocalCodeWhatRuns}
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
      <div className="card-title">{tr.online.conversation}</div>
      <div className="messages" ref={box}>
        {session.messages.map((m, i) => (
          <div key={i} className={"msg " + m.role}>
            <span className="msg-who">{m.role === "voce" ? tr.common.you : m.role === "ia" ? tr.common.ai : "SheepDesk"}</span>
            <div className="msg-text">{m.text}</div>
          </div>
        ))}
        {session.status === "rodando" && (
          <div className="row muted small">
            <span className="spinner" /> {tr.online.aiIsReadingAndThinking}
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
          <input className="grow" aria-label={tr.online.messageToTheAi} placeholder={tr.online.askMoreOrTellItTo} value={text} maxLength={4000} onChange={(e) => setText(e.target.value)} />
          <button type="submit" className="primary" disabled={!text.trim()}>
            {tr.common.send}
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
      <div className="card-title">{tr.online.timelineServerReads(items.filter((i) => i.source === "servidor").length)}</div>
      {!items.length && <p className="muted small">{tr.online.eachReadShowsUpHereCollapsed}</p>}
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
                    {decimal(it.ms / 1000, 1)} s · {fileSize(it.bytes)}
                  </span>
                )}
              </button>
              {isOpen && it.source === "servidor" && (
                <div className="tl-body">
                  <div className="small muted">{tr.online.request}</div>
                  <code className="mono small tl-args">{JSON.stringify(it.args)}</code>
                  <div className="small muted">{tr.online.responseMaskedSentToAi}</div>
                  <pre className="tl-output mono">{it.output || tr.common.empty2}</pre>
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
      setDone(tr.online.taskCreatedWithReportInIts);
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
        <b className="grow">{tr.online.investigationReport}</b>
        <span className={"status-badge " + (report.confidence === "alta" ? "on" : report.confidence === "media" ? "partial" : "")}>{tr.online.confidence} {{ alta: tr.online.high, media: tr.online.medium, baixa: tr.online.low }[report.confidence] ?? report.confidence}</span>
      </div>
      <div>
        <div className="small muted">{tr.online.likelyCause}</div>
        <p className="report-cause">{report.cause}</p>
      </div>
      {report.evidence.length > 0 && (
        <div>
          <div className="small muted">{tr.online.evidence}</div>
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
          <div className="small muted">{tr.online.localCodeInvolved}</div>
          <ul className="tight">
            {report.files.map((f, i) => (
              <li key={i}>
                <code className="mono">{f.path}</code>
                {f.lines && <span className="muted"> {tr.online.lines(f.lines)}</span>}: {f.why}
              </li>
            ))}
          </ul>
        </div>
      )}
      {report.next_steps.length > 0 && (
        <div>
          <div className="small muted">{tr.online.nextSteps}</div>
          <ol className="tight">
            {report.next_steps.map((s, i) => (
              <li key={i}>{s}</li>
            ))}
          </ol>
        </div>
      )}
      {error !== null && <ErrorBox error={error} />}
      <div className="row">
        <span className="small muted grow">{done || tr.online.fixIsMadeInLocalCode}</span>
        <button type="button" disabled={!reportId || !onCreateTask} onClick={() => void task()}>
          <IconTasks size={13} />
          {tr.common.createTask}
        </button>
        <button type="button" className="primary" disabled={!reportId || !onFixLocally} onClick={() => void fix()}>
          <IconCode size={13} />
          {tr.online.fixInLocalCode}
        </button>
      </div>
    </section>
  );
}

function History({ items, open }: { items: SavedInvestigation[]; open: (s: SavedInvestigation) => void }) {
  if (!items.length) return null;
  return (
    <section className="card">
      <div className="card-title">{tr.online.savedReportsForThisServer}</div>
      {items.map((h) => (
        <button key={h.id} type="button" className="history-row" onClick={() => open(h)}>
          <IconSparkles size={12} />
          <span className="grow ellipsis">{h.report.cause}</span>
          <span className="muted small ellipsis" style={{ maxWidth: 260 }}>
            {h.question}
          </span>
          <span className="muted small">{new Date(h.created_at * 1000).toLocaleString(locale(), { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" })}</span>
        </button>
      ))}
    </section>
  );
}

