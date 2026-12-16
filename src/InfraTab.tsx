// Aba de Infraestrutura & Filas: Inspetor Redis/Valkey, E-mails Locais (Mailpit/Mailhog) e Filas & Workers.
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useMemo, useState } from "react";
import { Service } from "./api";
import {
  IconAlert,
  IconCode,
  IconExternalLink,
  IconEye,
  IconLayers,
  IconPlay,
  IconRefresh,
  IconSearch,
  IconTrash,
  IconX,
  IconZap,
} from "./Icons";
import RedisInspector, { RedisService } from "./RedisInspector";

export type MailService = { service: string; kind: string; port: number };
export type InfraOverview = {
  redis: RedisService[];
  mail: MailService[];
  queues_available: string[];
};
export type MailMessage = {
  id: string;
  from: string;
  to: string;
  subject: string;
  created: string;
  snippet: string;
  read: boolean;
};
export type MailDetail = {
  id: string;
  from: string;
  to: string;
  subject: string;
  created: string;
  text: string;
  html: string;
};
export type QueueStat = {
  engine: string;
  name: string;
  pending: number;
  active: number;
  failed: number;
  status: string;
};

type SubTab = "redis" | "mail" | "queues";

type Props = {
  projectId: number;
  overview: InfraOverview;
  services: Service[];
  startService: (service: string) => void;
};

const EMPTY_OVERVIEW: InfraOverview = { redis: [], mail: [], queues_available: [] };

/** Recursos de infraestrutura (Redis, e-mail local e filas) detectados no projeto; relido quando `signal` muda. */
export function useInfraOverview(projectId: number, signal: unknown): InfraOverview {
  const [overview, setOverview] = useState<InfraOverview>(EMPTY_OVERVIEW);
  useEffect(() => {
    let active = true;
    invoke<InfraOverview>("infra_overview", { id: projectId }).then(
      (data) => {
        if (active) setOverview(data);
      },
      () => {
        if (active) setOverview(EMPTY_OVERVIEW);
      },
    );
    return () => {
      active = false;
    };
  }, [projectId, signal]);
  return overview;
}

function IconMail({ size = 16, className }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className={className ? `ico ${className}` : "ico"}
    >
      <rect x="2" y="4" width="20" height="16" rx="2" />
      <path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7" />
    </svg>
  );
}

function queueStatusClass(status: string): string {
  const s = status.toLowerCase();
  if (["active", "running", "ok", "healthy", "online"].some((k) => s.includes(k))) {
    return "pill ok-pill";
  }
  if (["error", "failed", "down", "stopped", "offline"].some((k) => s.includes(k))) {
    return "pill err-pill";
  }
  if (["paused", "idle", "warn", "stale", "empty"].some((k) => s.includes(k))) {
    return "pill stale";
  }
  return "pill";
}

function formatMailDate(raw: string): string {
  if (!raw) return "";
  const parsed = Date.parse(raw);
  if (Number.isNaN(parsed)) return raw;
  return new Date(parsed).toLocaleString("pt-BR", { dateStyle: "short", timeStyle: "short" });
}

export default function InfraTab({ projectId, overview, services, startService }: Props) {
  const availableTabs = useMemo<SubTab[]>(() => {
    const tabs: SubTab[] = [];
    if (overview.redis.length > 0) tabs.push("redis");
    if (overview.mail.length > 0) tabs.push("mail");
    if (overview.queues_available.length > 0) tabs.push("queues");
    return tabs;
  }, [overview.redis.length, overview.mail.length, overview.queues_available.length]);

  const [chosenTab, setChosenTab] = useState<SubTab>("redis");
  const activeTab: SubTab | null = availableTabs.includes(chosenTab) ? chosenTab : (availableTabs[0] ?? null);

  // Estado: E-mails Locais
  const [chosenMailService, setChosenMailService] = useState("");
  const activeMail = useMemo(
    () => overview.mail.find((m) => m.service === chosenMailService) ?? overview.mail[0] ?? null,
    [overview.mail, chosenMailService],
  );
  const mailServiceName = activeMail?.service ?? "";
  const mailRunning = mailServiceName
    ? services.find((s) => s.name === mailServiceName)?.state === "running"
    : false;

  const [messages, setMessages] = useState<MailMessage[]>([]);
  const [mailLoading, setMailLoading] = useState(false);
  const [mailError, setMailError] = useState<string | null>(null);
  const [mailNotice, setMailNotice] = useState<string | null>(null);
  const [mailFilter, setMailFilter] = useState("");

  const [selectedMsgId, setSelectedMsgId] = useState("");
  const [mailDetail, setMailDetail] = useState<MailDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [mailViewMode, setMailViewMode] = useState<"html" | "text">("html");

  const [confirmClearMail, setConfirmClearMail] = useState(false);
  const [clearingMail, setClearingMail] = useState(false);

  // Estado: Filas & Workers
  const [queues, setQueues] = useState<QueueStat[]>([]);
  const [queuesLoading, setQueuesLoading] = useState(false);
  const [queuesLoaded, setQueuesLoaded] = useState(false);
  const [queuesError, setQueuesError] = useState<string | null>(null);

  // Reseta estado ao trocar de projeto
  useEffect(() => {
    setMessages([]);
    setMailError(null);
    setMailNotice(null);
    setSelectedMsgId("");
    setMailDetail(null);
    setDetailError(null);
    setConfirmClearMail(false);
    setQueues([]);
    setQueuesLoaded(false);
    setQueuesError(null);
  }, [projectId]);

  // Fecha o modal de confirmação de limpeza com Escape
  useEffect(() => {
    if (!confirmClearMail) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !clearingMail) {
        setConfirmClearMail(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [confirmClearMail, clearingMail]);

  const loadMessages = useCallback(async () => {
    if (!mailServiceName || !mailRunning) return;
    setMailLoading(true);
    setMailError(null);
    try {
      const list = await invoke<MailMessage[]>("mail_messages", {
        id: projectId,
        service: mailServiceName,
      });
      setMessages(list);
    } catch (e) {
      setMessages([]);
      setMailError(String(e));
    } finally {
      setMailLoading(false);
    }
  }, [projectId, mailServiceName, mailRunning]);

  useEffect(() => {
    if (activeTab !== "mail") return;
    setSelectedMsgId("");
    setMailDetail(null);
    setDetailError(null);
    setMailNotice(null);
    if (mailServiceName && mailRunning) {
      void loadMessages();
    } else {
      setMessages([]);
      setMailError(null);
    }
  }, [activeTab, projectId, mailServiceName, mailRunning, loadMessages]);

  const readMessage = useCallback(
    async (msgId: string) => {
      if (!mailServiceName || !mailRunning) return;
      setSelectedMsgId(msgId);
      setDetailLoading(true);
      setDetailError(null);
      try {
        const detail = await invoke<MailDetail>("mail_read", {
          id: projectId,
          service: mailServiceName,
          msgId,
        });
        setMailDetail(detail);
        setMailViewMode(detail.html.trim() ? "html" : "text");
        setMessages((prev) => prev.map((m) => (m.id === msgId ? { ...m, read: true } : m)));
      } catch (e) {
        setMailDetail(null);
        setDetailError(String(e));
      } finally {
        setDetailLoading(false);
      }
    },
    [projectId, mailServiceName, mailRunning],
  );

  async function handleClearMailbox() {
    if (!mailServiceName) return;
    setClearingMail(true);
    setMailError(null);
    try {
      await invoke("mail_clear", { id: projectId, service: mailServiceName });
      setConfirmClearMail(false);
      setMessages([]);
      setSelectedMsgId("");
      setMailDetail(null);
      setDetailError(null);
      setMailNotice(`Caixa de e-mails de ${mailServiceName} limpa com sucesso.`);
    } catch (e) {
      setConfirmClearMail(false);
      setMailError(String(e));
    } finally {
      setClearingMail(false);
    }
  }

  const loadQueues = useCallback(async () => {
    setQueuesLoading(true);
    setQueuesError(null);
    try {
      const stats = await invoke<QueueStat[]>("queue_stats", { id: projectId });
      setQueues(stats);
      setQueuesLoaded(true);
    } catch (e) {
      setQueuesError(String(e));
      setQueuesLoaded(true);
    } finally {
      setQueuesLoading(false);
    }
  }, [projectId]);

  useEffect(() => {
    if (activeTab === "queues" && !queuesLoaded && !queuesLoading) {
      void loadQueues();
    }
  }, [activeTab, queuesLoaded, queuesLoading, loadQueues]);

  const filteredMessages = useMemo(() => {
    const q = mailFilter.trim().toLowerCase();
    if (!q) return messages;
    return messages.filter(
      (m) =>
        m.subject.toLowerCase().includes(q) ||
        m.from.toLowerCase().includes(q) ||
        m.to.toLowerCase().includes(q) ||
        m.snippet.toLowerCase().includes(q),
    );
  }, [messages, mailFilter]);

  if (!activeTab) {
    return (
      <div className="empty muted">
        <IconLayers size={28} />
        <p>Nenhum serviço de cache, e-mail local ou fila detectado neste projeto.</p>
        <p className="small">
          São detectados automaticamente: Redis / Valkey, Mailpit / Mailhog, RabbitMQ, Laravel Queue e BullMQ.
        </p>
      </div>
    );
  }

  return (
    <div className="section-block">
      {/* Sub-abas dinâmicas */}
      <div className="row subtabs" role="tablist" aria-label="Recursos de infraestrutura">
        {overview.redis.length > 0 && (
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "redis"}
            className={"pick" + (activeTab === "redis" ? " active" : "")}
            onClick={() => setChosenTab("redis")}
          >
            <IconZap size={13} />
            Redis / Cache
            <span className="tab-count">{overview.redis.length}</span>
          </button>
        )}

        {overview.mail.length > 0 && (
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "mail"}
            className={"pick" + (activeTab === "mail" ? " active" : "")}
            onClick={() => setChosenTab("mail")}
          >
            <IconMail size={13} />
            E-mails Locais
            <span className="tab-count">{overview.mail.length}</span>
          </button>
        )}

        {overview.queues_available.length > 0 && (
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "queues"}
            className={"pick" + (activeTab === "queues" ? " active" : "")}
            onClick={() => setChosenTab("queues")}
          >
            <IconLayers size={13} />
            Filas &amp; Workers
            <span className="tab-count">{overview.queues_available.length}</span>
          </button>
        )}
      </div>

      {/* Aba 1: Redis / Cache */}
      {activeTab === "redis" && (
        <RedisInspector
          projectId={projectId}
          services={overview.redis}
          runningServices={services}
          startService={startService}
        />
      )}

      {/* Aba 2: E-mails Locais */}
      {activeTab === "mail" && activeMail && (
        <div className="section-block">
          <div className="toolbar-card">
            {overview.mail.length > 1 ? (
              <select
                aria-label="Serviço de e-mail local"
                value={mailServiceName}
                onChange={(e) => setChosenMailService(e.target.value)}
              >
                {overview.mail.map((m) => (
                  <option key={m.service} value={m.service}>
                    {m.service} ({m.kind} · :{m.port})
                  </option>
                ))}
              </select>
            ) : (
              <span className="row">
                <IconMail size={15} className="ok" />
                <b className="mono">{activeMail.service}</b>
                <span className="tag">{activeMail.kind}</span>
                <span className="port-chip">:{activeMail.port}</span>
              </span>
            )}

            <span className="grow" />

            <button
              type="button"
              disabled={!mailRunning || !activeMail.port}
              onClick={() => {
                void openUrl(`http://localhost:${activeMail.port}`).catch((e) => setMailError(String(e)));
              }}
            >
              <IconExternalLink size={14} />
              Abrir Web UI
            </button>

            <button
              type="button"
              disabled={!mailRunning || mailLoading}
              onClick={() => void loadMessages()}
            >
              <IconRefresh size={14} />
              {mailLoading ? "Atualizando..." : "Atualizar"}
            </button>

            <button
              type="button"
              className="stop"
              disabled={!mailRunning || clearingMail || messages.length === 0}
              onClick={() => setConfirmClearMail(true)}
            >
              <IconTrash size={14} />
              Limpar caixa
            </button>
          </div>

          {!mailRunning && (
            <div className="banner warning">
              <IconAlert size={17} />
              <span className="grow">
                O serviço de e-mail <b className="mono">{mailServiceName}</b> está parado. Inicie-o para visualizar os
                e-mails capturados.
              </span>
              <button type="button" className="start" onClick={() => startService(mailServiceName)}>
                <IconPlay size={14} />
                Iniciar {mailServiceName}
              </button>
            </div>
          )}

          {mailNotice && (
            <div className="banner success" role="status">
              <span className="grow">{mailNotice}</span>
              <button type="button" className="ghost" onClick={() => setMailNotice(null)}>
                <IconX size={14} />
                Fechar
              </button>
            </div>
          )}

          {mailError && (
            <div className="banner danger" role="alert">
              <IconAlert size={16} />
              <pre className="grow">{mailError}</pre>
            </div>
          )}

          {mailRunning && (
            <div className="mail-workbench">
              {/* Coluna esquerda: lista de e-mails capturados */}
              <aside className="card mail-list-panel">
                <div className="row">
                  <div className="section-title">
                    <IconMail size={15} />
                    <h2>Caixa de entrada</h2>
                    <span className="section-count">{messages.length}</span>
                  </div>
                </div>

                <div className="side-search">
                  <IconSearch size={13} />
                  <input
                    value={mailFilter}
                    onChange={(e) => setMailFilter(e.target.value)}
                    placeholder="Filtrar por assunto, remetente..."
                    aria-label="Filtrar e-mails capturados"
                  />
                </div>

                {mailLoading && <div className="muted small">Carregando e-mails...</div>}

                {!mailLoading && !mailError && filteredMessages.length === 0 && (
                  <div className="muted small">
                    {messages.length === 0
                      ? "Nenhum e-mail capturado até o momento."
                      : "Nenhum e-mail corresponde ao filtro."}
                  </div>
                )}

                <div className="mail-list">
                  {filteredMessages.map((msg) => (
                    <button
                      key={msg.id}
                      type="button"
                      className={
                        "mail-item" +
                        (selectedMsgId === msg.id ? " active" : "") +
                        (!msg.read ? " unread" : "")
                      }
                      onClick={() => void readMessage(msg.id)}
                    >
                      <div className="row" style={{ width: "100%" }}>
                        {!msg.read && <span className="dot on" title="Não lido" />}
                        <span className="ellipsis grow small" style={{ fontWeight: msg.read ? 500 : 700 }}>
                          {msg.from || "(Remetente desconhecido)"}
                        </span>
                        <span className="muted small mono">{formatMailDate(msg.created)}</span>
                      </div>
                      <div className="mail-item-subject ellipsis">{msg.subject || "(Sem assunto)"}</div>
                      <div className="muted small ellipsis">Para: {msg.to || "—"}</div>
                      {msg.snippet && <div className="muted small ellipsis">{msg.snippet}</div>}
                    </button>
                  ))}
                </div>
              </aside>

              {/* Coluna direita: leitor de e-mail */}
              <section className="card mail-reader-panel">
                {!selectedMsgId && (
                  <div className="empty muted">
                    <IconMail size={26} />
                    <p>Selecione um e-mail na lista ao lado para ler o conteúdo.</p>
                  </div>
                )}

                {selectedMsgId && detailLoading && <div className="muted small">Carregando mensagem...</div>}

                {selectedMsgId && detailError && (
                  <div className="banner danger" role="alert">
                    <IconAlert size={16} />
                    <pre className="grow">{detailError}</pre>
                  </div>
                )}

                {selectedMsgId && !detailLoading && mailDetail && (
                  <>
                    <div className="mail-reader-head">
                      <div className="row">
                        <h2 className="grow wrap">{mailDetail.subject || "(Sem assunto)"}</h2>
                        <div className="row" role="tablist" aria-label="Formato do e-mail">
                          <button
                            type="button"
                            role="tab"
                            aria-selected={mailViewMode === "html"}
                            className={"pick" + (mailViewMode === "html" ? " active" : "")}
                            disabled={!mailDetail.html.trim()}
                            onClick={() => setMailViewMode("html")}
                          >
                            <IconEye size={13} />
                            HTML
                          </button>
                          <button
                            type="button"
                            role="tab"
                            aria-selected={mailViewMode === "text"}
                            className={"pick" + (mailViewMode === "text" ? " active" : "")}
                            onClick={() => setMailViewMode("text")}
                          >
                            <IconCode size={13} />
                            Texto
                          </button>
                        </div>
                      </div>

                      <div className="mail-meta small">
                        <div>
                          <span className="muted">De: </span>
                          <span className="mono wrap">{mailDetail.from || "—"}</span>
                        </div>
                        <div>
                          <span className="muted">Para: </span>
                          <span className="mono wrap">{mailDetail.to || "—"}</span>
                        </div>
                        <div>
                          <span className="muted">Data: </span>
                          <span className="mono">{formatMailDate(mailDetail.created)}</span>
                        </div>
                      </div>
                    </div>

                    {mailViewMode === "html" ? (
                      mailDetail.html.trim() ? (
                        <iframe
                          sandbox=""
                          srcDoc={mailDetail.html}
                          title={mailDetail.subject || "Conteúdo HTML do e-mail"}
                          className="mail-iframe"
                          style={{
                            width: "100%",
                            minHeight: 420,
                            border: "1px solid var(--line)",
                            borderRadius: 8,
                            background: "#ffffff",
                          }}
                        />
                      ) : (
                        <div className="muted small">Este e-mail não possui corpo HTML.</div>
                      )
                    ) : (
                      <pre className="mail-text-body">
                        {mailDetail.text || "(Este e-mail não possui conteúdo em texto puro.)"}
                      </pre>
                    )}
                  </>
                )}
              </section>
            </div>
          )}

          {confirmClearMail && (
            <div
              className="overlay"
              onClick={(e) => {
                if (e.target === e.currentTarget && !clearingMail) setConfirmClearMail(false);
              }}
            >
              <div
                className="modal"
                role="alertdialog"
                aria-label="Confirmar limpeza da caixa de e-mails"
                onKeyDown={(e) => {
                  if (e.key === "Escape" && !clearingMail) setConfirmClearMail(false);
                }}
              >
                <h2>Limpar todos os e-mails de {mailServiceName}?</h2>
                <div className="wrap">
                  Todas as mensagens capturadas atualmente em <b className="mono">{mailServiceName}</b> serão apagadas
                  permanentemente.
                </div>
                <div className="row end">
                  <button type="button" autoFocus disabled={clearingMail} onClick={() => setConfirmClearMail(false)}>
                    Cancelar
                  </button>
                  <button type="button" className="stop" disabled={clearingMail} onClick={() => void handleClearMailbox()}>
                    <IconTrash size={14} />
                    {clearingMail ? "Limpando..." : "Limpar caixa"}
                  </button>
                </div>
              </div>
            </div>
          )}
        </div>
      )}

      {/* Aba 3: Filas & Workers */}
      {activeTab === "queues" && (
        <div className="section-block">
          <div className="toolbar-card">
            <div className="section-title">
              <IconLayers size={16} />
              <h2>Filas &amp; Workers</h2>
              {queues.length > 0 && <span className="section-count">{queues.length}</span>}
            </div>
            <div className="row">
              {overview.queues_available.map((engine) => (
                <span key={engine} className="chip mono">
                  {engine}
                </span>
              ))}
            </div>
            <button type="button" onClick={() => void loadQueues()} disabled={queuesLoading}>
              <IconRefresh size={14} />
              {queuesLoading ? "Atualizando..." : "Atualizar filas"}
            </button>
          </div>

          {queuesError && (
            <div className="banner danger" role="alert">
              <IconAlert size={16} />
              <pre className="grow">{queuesError}</pre>
            </div>
          )}

          {queuesLoading && !queuesLoaded && <div className="muted">Consultando estatísticas das filas...</div>}

          {queuesLoaded && !queuesError && queues.length === 0 && (
            <div className="empty muted">
              <IconLayers size={26} />
              <p>Nenhuma fila ativa encontrada no momento.</p>
              <p className="small">
                Verifique se o broker ou worker ({overview.queues_available.join(", ")}) está em execução.
              </p>
            </div>
          )}

          {queues.length > 0 && (
            <div className="cards queue-cards">
              {queues.map((q, idx) => (
                <div key={`${q.engine}-${q.name}-${idx}`} className="card queue-card">
                  <div className="row">
                    <span className="tag mono">{q.engine}</span>
                    <strong className="card-title mono grow ellipsis" title={q.name}>
                      {q.name}
                    </strong>
                    <span className={queueStatusClass(q.status)}>{q.status}</span>
                  </div>

                  <div className="queue-metrics">
                    <div className="queue-metric">
                      <span className="muted small">Pendentes</span>
                      <strong className="mono">{q.pending}</strong>
                    </div>
                    <div className="queue-metric">
                      <span className="muted small">Em execução</span>
                      <strong className="mono ok">{q.active}</strong>
                    </div>
                    <div className={"queue-metric" + (q.failed > 0 ? " queue-metric-failed" : "")}>
                      <span className="muted small">Falhos</span>
                      <strong className={"mono" + (q.failed > 0 ? " error" : "")}>{q.failed}</strong>
                    </div>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
