// Mini cliente HTTP por projeto: requisições salvas, atalhos de portas locais e visualizador de resposta.
import { invoke } from "@tauri-apps/api/core";
import { type KeyboardEvent as ReactKeyboardEvent, useCallback, useEffect, useMemo, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconCopy,
  IconPlay,
  IconPlug,
  IconPlus,
  IconRefresh,
  IconTrash,
  IconX,
} from "./Icons";

export type HeaderPair = { key: string; value: string };

export type SavedRequest = {
  id: number;
  name: string;
  method: string;
  url: string;
  headers: HeaderPair[];
  body: string;
  updated_at: number;
};

export type HttpResponse = {
  status: number;
  status_text: string;
  headers: HeaderPair[];
  body: string;
  elapsed_ms: number;
  size_bytes: number;
  truncated: boolean;
};

export type SuggestedPort = {
  port: number;
  label?: string;
  path?: string;
};

type Props = {
  projectId: number;
  suggestedPorts: SuggestedPort[];
};

const HTTP_METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] as const;
type HttpMethod = (typeof HTTP_METHODS)[number];

type RequestTab = "headers" | "body";
type ResponseTab = "body" | "headers";

type PortShortcut = {
  key: string;
  port: number;
  label: string;
  url: string;
  displayPath: string;
};

function IconGlobe({ size = 16 }: { size?: number }) {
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
      className="ico"
    >
      <circle cx="12" cy="12" r="9" />
      <path d="M3.6 9h16.8" />
      <path d="M3.6 15h16.8" />
      <path d="M12 3a13.5 13.5 0 0 0 0 18" />
      <path d="M12 3a13.5 13.5 0 0 1 0 18" />
    </svg>
  );
}

function normalizeMethod(raw: string): HttpMethod {
  const upper = raw.trim().toUpperCase();
  if ((HTTP_METHODS as readonly string[]).includes(upper)) {
    return upper as HttpMethod;
  }
  return "GET";
}

function methodClass(method: string): string {
  return `http-method-${normalizeMethod(method).toLowerCase()}`;
}

function normalizeUrl(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  if (/^https?:\/\//i.test(trimmed) || trimmed.includes("://")) {
    return trimmed;
  }
  return `http://${trimmed}`;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function formatUpdatedAt(timestamp: number): string {
  if (!Number.isFinite(timestamp) || timestamp <= 0) return "";
  const ms = timestamp < 1_000_000_000_000 ? timestamp * 1000 : timestamp;
  return new Date(ms).toLocaleDateString("pt-BR", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function statusPillClass(status: number): string {
  if (status >= 200 && status < 300) return "pill ok-pill http-status-2xx";
  if (status >= 300 && status < 400) return "pill http-status-3xx";
  if (status >= 400 && status < 500) return "pill badge-warn http-status-4xx";
  return "pill err-pill http-status-5xx";
}

function buildPortShortcuts(ports: SuggestedPort[]): PortShortcut[] {
  const seen = new Set<string>();
  const out: PortShortcut[] = [];
  for (const item of ports) {
    if (!Number.isFinite(item.port) || item.port <= 0) continue;
    const rawPath = item.path?.trim() ?? "";
    const normalizedPath = rawPath ? (rawPath.startsWith("/") ? rawPath : `/${rawPath}`) : "/api";
    const dedupeKey = `${item.port}:${normalizedPath}`;
    if (seen.has(dedupeKey)) continue;
    seen.add(dedupeKey);
    out.push({
      key: dedupeKey,
      port: item.port,
      label: item.label?.trim() || `Porta ${item.port}`,
      url: `http://localhost:${item.port}${normalizedPath}`,
      displayPath: `:${item.port}${normalizedPath}`,
    });
  }
  return out;
}

function tryPrettyJson(raw: string): { isJson: boolean; formatted: string } {
  const trimmed = raw.trim();
  if (!trimmed) return { isJson: false, formatted: raw };
  try {
    const parsed: unknown = JSON.parse(trimmed);
    return { isJson: true, formatted: JSON.stringify(parsed, null, 2) };
  } catch {
    return { isJson: false, formatted: raw };
  }
}

function deriveRequestName(method: string, rawUrl: string): string {
  const normalized = normalizeUrl(rawUrl);
  if (!normalized) return `${method} Requisição`;
  try {
    const parsed = new URL(normalized);
    const pathPart = parsed.pathname && parsed.pathname !== "/" ? parsed.pathname : `:${parsed.port || "80"}`;
    return `${method} ${pathPart}`;
  } catch {
    return `${method} ${normalized.slice(0, 36)}`;
  }
}

export default function HttpClient({ projectId, suggestedPorts }: Props) {
  const [savedRequests, setSavedRequests] = useState<SavedRequest[]>([]);
  const [loadingList, setLoadingList] = useState(true);
  const [listError, setListError] = useState<string | null>(null);

  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [name, setName] = useState("");
  const [method, setMethod] = useState<HttpMethod>("GET");
  const [url, setUrl] = useState("http://localhost:8080/api");
  const [headers, setHeaders] = useState<HeaderPair[]>([]);
  const [body, setBody] = useState("");
  const [requestTab, setRequestTab] = useState<RequestTab>("headers");

  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);

  const [sending, setSending] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);
  const [bodyFormatError, setBodyFormatError] = useState<string | null>(null);

  const [response, setResponse] = useState<HttpResponse | null>(null);
  const [responseTab, setResponseTab] = useState<ResponseTab>("body");
  const [prettyResponse, setPrettyResponse] = useState(true);
  const [copiedResponse, setCopiedResponse] = useState(false);

  const [confirmDelete, setConfirmDelete] = useState<SavedRequest | null>(null);
  const [deleting, setDeleting] = useState(false);

  const portShortcuts = useMemo(() => buildPortShortcuts(suggestedPorts), [suggestedPorts]);

  const activeHeaders = useMemo(
    () =>
      headers
        .filter((pair) => pair.key.trim().length > 0)
        .map((pair) => ({ key: pair.key.trim(), value: pair.value })),
    [headers],
  );

  const parsedResponseBody = useMemo(
    () => (response ? tryPrettyJson(response.body) : { isJson: false, formatted: "" }),
    [response],
  );

  const displayedResponseBody = useMemo(() => {
    if (!response) return "";
    if (prettyResponse && parsedResponseBody.isJson) {
      return parsedResponseBody.formatted;
    }
    return response.body;
  }, [response, prettyResponse, parsedResponseBody]);

  const loadSavedRequests = useCallback(async () => {
    setLoadingList(true);
    setListError(null);
    try {
      const list = await invoke<SavedRequest[]>("http_list", { projectId });
      setSavedRequests(list);
    } catch (err) {
      setListError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoadingList(false);
    }
  }, [projectId]);

  useEffect(() => {
    setSelectedId(null);
    setName("");
    setMethod("GET");
    setUrl(portShortcuts[0]?.url ?? "http://localhost:8080/api");
    setHeaders([]);
    setBody("");
    setResponse(null);
    setSendError(null);
    setSaveError(null);
    setSaveSuccess(null);
    setBodyFormatError(null);
    void loadSavedRequests();
  }, [projectId, loadSavedRequests]);

  useEffect(() => {
    if (!confirmDelete) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !deleting) {
        setConfirmDelete(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [confirmDelete, deleting]);

  useEffect(() => {
    if (!saveSuccess) return;
    const timer = window.setTimeout(() => setSaveSuccess(null), 2400);
    return () => window.clearTimeout(timer);
  }, [saveSuccess]);

  useEffect(() => {
    if (!copiedResponse) return;
    const timer = window.setTimeout(() => setCopiedResponse(false), 2000);
    return () => window.clearTimeout(timer);
  }, [copiedResponse]);

  const handleNewRequest = () => {
    setSelectedId(null);
    setName("");
    setMethod("GET");
    setUrl(portShortcuts[0]?.url ?? "http://localhost:8080/api");
    setHeaders([]);
    setBody("");
    setResponse(null);
    setSendError(null);
    setSaveError(null);
    setSaveSuccess(null);
    setBodyFormatError(null);
  };

  const handleSelectSaved = (req: SavedRequest) => {
    setSelectedId(req.id);
    setName(req.name);
    setMethod(normalizeMethod(req.method));
    setUrl(req.url);
    setHeaders(req.headers.map((h) => ({ key: h.key, value: h.value })));
    setBody(req.body);
    setSendError(null);
    setSaveError(null);
    setSaveSuccess(null);
    setBodyFormatError(null);
  };

  const handleSend = async () => {
    const normalized = normalizeUrl(url);
    if (!normalized) {
      setSendError("Informe uma URL válida antes de enviar a requisição.");
      return;
    }
    if (normalized !== url) {
      setUrl(normalized);
    }
    setSending(true);
    setSendError(null);
    try {
      const res = await invoke<HttpResponse>("http_send", {
        method,
        url: normalized,
        headers: activeHeaders,
        body,
      });
      setResponse(res);
      setResponseTab("body");
      setPrettyResponse(true);
    } catch (err) {
      setSendError(err instanceof Error ? err.message : String(err));
    } finally {
      setSending(false);
    }
  };

  const handleSave = async (asNew = false) => {
    const normalized = normalizeUrl(url);
    if (!normalized) {
      setSaveError("Informe a URL da requisição antes de salvar.");
      return;
    }
    const finalName = name.trim() || deriveRequestName(method, normalized);
    setSaving(true);
    setSaveError(null);
    setSaveSuccess(null);
    try {
      const targetId = asNew ? null : selectedId;
      const updatedList = await invoke<SavedRequest[]>("http_save", {
        id: targetId,
        projectId,
        name: finalName,
        method,
        url: normalized,
        headers: activeHeaders,
        body,
      });
      setSavedRequests(updatedList);
      setName(finalName);
      setUrl(normalized);
      if (targetId === null) {
        const matched =
          updatedList.find((item) => item.name === finalName && item.url === normalized && item.method === method) ??
          updatedList[0] ??
          null;
        if (matched) setSelectedId(matched.id);
      }
      setSaveSuccess(targetId === null ? "Requisição salva." : "Requisição atualizada.");
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleDeleteConfirmed = async () => {
    if (!confirmDelete || deleting) return;
    const target = confirmDelete;
    setDeleting(true);
    setListError(null);
    try {
      await invoke<void>("http_delete", { id: target.id });
      setSavedRequests((prev) => prev.filter((item) => item.id !== target.id));
      if (selectedId === target.id) {
        setSelectedId(null);
      }
      setConfirmDelete(null);
    } catch (err) {
      setListError(err instanceof Error ? err.message : String(err));
      setConfirmDelete(null);
    } finally {
      setDeleting(false);
    }
  };

  const handleShortcutClick = (shortcut: PortShortcut) => {
    setUrl(shortcut.url);
    setSendError(null);
  };

  const handleAddHeader = (preset?: HeaderPair) => {
    setHeaders((prev) => [...prev, preset ? { ...preset } : { key: "", value: "" }]);
  };

  const handleUpdateHeader = (index: number, field: "key" | "value", value: string) => {
    setHeaders((prev) => prev.map((item, idx) => (idx === index ? { ...item, [field]: value } : item)));
  };

  const handleRemoveHeader = (index: number) => {
    setHeaders((prev) => prev.filter((_, idx) => idx !== index));
  };

  const handleFormatJson = () => {
    setBodyFormatError(null);
    if (!body.trim()) return;
    try {
      const parsed: unknown = JSON.parse(body);
      setBody(JSON.stringify(parsed, null, 2));
    } catch (err) {
      setBodyFormatError(`JSON inválido: ${err instanceof Error ? err.message : String(err)}`);
    }
  };

  const handleCopyResponse = async () => {
    if (!response) return;
    const contentToCopy =
      responseTab === "headers"
        ? response.headers.map((h) => `${h.key}: ${h.value}`).join("\n")
        : displayedResponseBody;
    try {
      await navigator.clipboard.writeText(contentToCopy);
      setCopiedResponse(true);
    } catch (err) {
      setSendError(`Não foi possível copiar: ${err instanceof Error ? err.message : String(err)}`);
    }
  };

  const handleShortcutKeyDown = (e: ReactKeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      if (!sending) {
        void handleSend();
      }
    }
  };

  return (
    <div className="http-workbench">
      <aside className="http-sidebar card" aria-label="Requisições salvas">
        <div className="row http-sidebar-head">
          <div className="row grow" style={{ gap: 6 }}>
            <IconGlobe size={15} />
            <strong>Salvas</strong>
            <span className="section-count">{savedRequests.length}</span>
          </div>
          <button
            type="button"
            className="ghost icon-btn"
            onClick={() => void loadSavedRequests()}
            disabled={loadingList}
            title="Recarregar requisições salvas"
            aria-label="Recarregar requisições salvas"
          >
            <IconRefresh size={14} />
          </button>
        </div>

        <button type="button" className="start http-new-btn" onClick={handleNewRequest}>
          <IconPlus size={14} />
          Nova requisição
        </button>

        {listError && (
          <div className="banner danger small">
            <IconAlert size={14} />
            <span className="grow">{listError}</span>
          </div>
        )}

        <div className="http-saved-list">
          {loadingList ? (
            <div className="muted small">Carregando requisições...</div>
          ) : savedRequests.length === 0 ? (
            <div className="empty http-sidebar-empty">
              <p className="muted small">Nenhuma requisição salva neste projeto.</p>
            </div>
          ) : (
            savedRequests.map((req) => {
              const active = selectedId === req.id;
              return (
                <div key={req.id} className={`http-saved-item${active ? " active" : ""}`}>
                  <button
                    type="button"
                    className="http-saved-select"
                    onClick={() => handleSelectSaved(req)}
                    title={`${req.method} ${req.url}`}
                  >
                    <div className="row" style={{ gap: 6, width: "100%" }}>
                      <span className={`http-method-badge mono ${methodClass(req.method)}`}>
                        {normalizeMethod(req.method)}
                      </span>
                      <span className="ellipsis grow http-saved-name">{req.name}</span>
                    </div>
                    <div className="mono small muted ellipsis http-saved-url">{req.url}</div>
                    {req.updated_at > 0 && (
                      <div className="small muted http-saved-date">{formatUpdatedAt(req.updated_at)}</div>
                    )}
                  </button>
                  <button
                    type="button"
                    className="ghost icon-btn http-saved-delete"
                    onClick={() => setConfirmDelete(req)}
                    title={`Excluir ${req.name}`}
                    aria-label={`Excluir requisição ${req.name}`}
                  >
                    <IconTrash size={13} />
                  </button>
                </div>
              );
            })
          )}
        </div>
      </aside>

      <section className="http-main">
        <div className="card http-request-card">
          <div className="toolbar-card http-url-bar">
            <select
              className={`mono http-method-select ${methodClass(method)}`}
              data-method={method}
              value={method}
              onChange={(e) => setMethod(normalizeMethod(e.target.value))}
              aria-label="Método HTTP"
            >
              {HTTP_METHODS.map((m) => (
                <option key={m} value={m}>
                  {m}
                </option>
              ))}
            </select>

            <input
              type="text"
              className="grow mono http-url-input"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              onKeyDown={handleShortcutKeyDown}
              placeholder="http://localhost:8080/api"
              aria-label="URL da requisição"
            />

            <button
              type="button"
              className="primary http-send-btn"
              onClick={() => void handleSend()}
              disabled={sending || !url.trim()}
              title="Enviar requisição (Ctrl+Enter)"
            >
              <IconPlay size={14} />
              {sending ? "Enviando..." : "Enviar"}
            </button>
          </div>

          <div className="row http-save-bar">
            <input
              type="text"
              className="grow http-name-input"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Nome da requisição (ex.: Listar usuários)"
              aria-label="Nome da requisição"
            />
            <button
              type="button"
              className="start"
              onClick={() => void handleSave(false)}
              disabled={saving || !url.trim()}
            >
              <IconCheck size={14} />
              {saving ? "Salvando..." : selectedId !== null ? "Atualizar" : "Salvar"}
            </button>
            {selectedId !== null && (
              <button
                type="button"
                onClick={() => void handleSave(true)}
                disabled={saving || !url.trim()}
                title="Salvar uma cópia como nova requisição"
              >
                <IconPlus size={14} />
                Salvar como nova
              </button>
            )}
          </div>

          {portShortcuts.length > 0 && (
            <div className="row chips http-ports-bar">
              <span className="small muted row" style={{ gap: 4 }}>
                <IconPlug size={13} />
                Portas locais:
              </span>
              {portShortcuts.map((shortcut) => (
                <button
                  key={shortcut.key}
                  type="button"
                  className="chip mono http-port-chip"
                  onClick={() => handleShortcutClick(shortcut)}
                  title={`Preencher URL com ${shortcut.url}`}
                >
                  <span>{shortcut.displayPath}</span>
                  <span className="muted">· {shortcut.label}</span>
                </button>
              ))}
            </div>
          )}

          {saveError && (
            <div className="banner danger small">
              <IconAlert size={14} />
              <span className="grow">{saveError}</span>
              <button
                type="button"
                className="ghost icon-btn"
                onClick={() => setSaveError(null)}
                aria-label="Fechar erro"
              >
                <IconX size={13} />
              </button>
            </div>
          )}

          {saveSuccess && (
            <div className="banner success small">
              <IconCheck size={14} />
              <span>{saveSuccess}</span>
            </div>
          )}

          <div className="row" style={{ justifyContent: "space-between" }}>
            <div className="tabs" role="tablist" aria-label="Abas da requisição">
              <button
                type="button"
                role="tab"
                aria-selected={requestTab === "headers"}
                className={requestTab === "headers" ? "active" : ""}
                onClick={() => setRequestTab("headers")}
              >
                Headers
                <span className="tab-count">{activeHeaders.length}</span>
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={requestTab === "body"}
                className={requestTab === "body" ? "active" : ""}
                onClick={() => setRequestTab("body")}
              >
                Body
                {body.trim().length > 0 && <span className="tab-count">{formatBytes(body.length)}</span>}
              </button>
            </div>

            <span className="small muted mono">Ctrl+Enter para enviar</span>
          </div>

          {requestTab === "headers" ? (
            <div className="http-headers-editor">
              {headers.length === 0 ? (
                <div className="http-headers-empty muted small">
                  Nenhum header configurado. Adicione headers personalizados abaixo.
                </div>
              ) : (
                <table className="http-headers-table">
                  <thead>
                    <tr>
                      <th>Header</th>
                      <th>Valor</th>
                      <th style={{ width: 44 }} aria-label="Remover" />
                    </tr>
                  </thead>
                  <tbody>
                    {headers.map((pair, idx) => (
                      <tr key={idx}>
                        <td>
                          <input
                            type="text"
                            className="mono http-header-input"
                            value={pair.key}
                            onChange={(e) => handleUpdateHeader(idx, "key", e.target.value)}
                            placeholder="Content-Type"
                            aria-label={`Nome do header ${idx + 1}`}
                          />
                        </td>
                        <td>
                          <input
                            type="text"
                            className="mono http-header-input"
                            value={pair.value}
                            onChange={(e) => handleUpdateHeader(idx, "value", e.target.value)}
                            placeholder="application/json"
                            aria-label={`Valor do header ${idx + 1}`}
                          />
                        </td>
                        <td>
                          <button
                            type="button"
                            className="ghost icon-btn"
                            onClick={() => handleRemoveHeader(idx)}
                            title="Remover header"
                            aria-label={`Remover header ${idx + 1}`}
                          >
                            <IconX size={14} />
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}

              <div className="row http-headers-actions">
                <button type="button" className="dashed" onClick={() => handleAddHeader()}>
                  <IconPlus size={14} />
                  Adicionar header
                </button>
                <button
                  type="button"
                  className="chip mono"
                  onClick={() => handleAddHeader({ key: "Content-Type", value: "application/json" })}
                >
                  + Content-Type: JSON
                </button>
                <button
                  type="button"
                  className="chip mono"
                  onClick={() => handleAddHeader({ key: "Authorization", value: "Bearer " })}
                >
                  + Authorization
                </button>
              </div>
            </div>
          ) : (
            <div className="http-body-editor">
              <div className="row" style={{ justifyContent: "space-between" }}>
                <span className="small muted">
                  {method === "GET" || method === "HEAD"
                    ? `Requisições ${method} normalmente não enviam corpo.`
                    : "Corpo da requisição (JSON, texto ou payload bruto)."}
                </span>
                <div className="row">
                  <button
                    type="button"
                    onClick={handleFormatJson}
                    disabled={!body.trim()}
                    title="Formatar conteúdo como JSON indentado"
                  >
                    Formatar JSON
                  </button>
                  {body.length > 0 && (
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => {
                        setBody("");
                        setBodyFormatError(null);
                      }}
                    >
                      Limpar
                    </button>
                  )}
                </div>
              </div>

              {bodyFormatError && (
                <div className="banner danger small">
                  <IconAlert size={14} />
                  <span>{bodyFormatError}</span>
                </div>
              )}

              <textarea
                className="mono http-body"
                value={body}
                onChange={(e) => {
                  setBody(e.target.value);
                  if (bodyFormatError) setBodyFormatError(null);
                }}
                onKeyDown={handleShortcutKeyDown}
                rows={8}
                placeholder={'{\n  "exemplo": "valor"\n}'}
                aria-label="Corpo da requisição"
              />
            </div>
          )}
        </div>

        <div className="card http-response">
          {sending && (
            <div className="banner working">
              <span>Enviando {method} para {normalizeUrl(url)}...</span>
              <div className="progress" />
            </div>
          )}

          {sendError && (
            <div className="banner danger">
              <IconAlert size={16} />
              <span className="grow">{sendError}</span>
              <button
                type="button"
                className="ghost icon-btn"
                onClick={() => setSendError(null)}
                aria-label="Fechar mensagem de erro"
              >
                <IconX size={14} />
              </button>
            </div>
          )}

          {!response && !sending && !sendError && (
            <div className="empty">
              <IconGlobe size={24} />
              <p className="muted">
                Escolha um método, informe a URL ou clique em uma porta local e pressione{" "}
                <strong className="mono">Enviar</strong> (<span className="mono">Ctrl+Enter</span>).
              </p>
            </div>
          )}

          {response && (
            <>
              <div className="row http-response-meta" style={{ justifyContent: "space-between" }}>
                <div className="row">
                  <span className={statusPillClass(response.status)}>
                    {response.status} {response.status_text}
                  </span>
                  <span className="pill mono">
                    <IconClock size={12} />
                    {response.elapsed_ms} ms
                  </span>
                  <span className="pill mono">{formatBytes(response.size_bytes)}</span>
                  {response.truncated && (
                    <span className="tag badge-warn">
                      <IconAlert size={12} />
                      Truncado (2 MB)
                    </span>
                  )}
                </div>

                <div className="row">
                  {responseTab === "body" && parsedResponseBody.isJson && (
                    <button
                      type="button"
                      className="ghost small"
                      onClick={() => setPrettyResponse((v) => !v)}
                    >
                      {prettyResponse ? "Ver bruto" : "Formatar JSON"}
                    </button>
                  )}
                  <button type="button" onClick={() => void handleCopyResponse()}>
                    {copiedResponse ? <IconCheck size={14} /> : <IconCopy size={14} />}
                    {copiedResponse ? "Copiado!" : "Copiar resposta"}
                  </button>
                </div>
              </div>

              {response.truncated && (
                <div className="banner warning small">
                  <IconAlert size={14} />
                  <span>
                    A resposta ultrapassou o limite de 2 MB e foi truncada na exibição.
                  </span>
                </div>
              )}

              <div className="tabs" role="tablist" aria-label="Abas da resposta">
                <button
                  type="button"
                  role="tab"
                  aria-selected={responseTab === "body"}
                  className={responseTab === "body" ? "active" : ""}
                  onClick={() => setResponseTab("body")}
                >
                  Body
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={responseTab === "headers"}
                  className={responseTab === "headers" ? "active" : ""}
                  onClick={() => setResponseTab("headers")}
                >
                  Headers
                  <span className="tab-count">{response.headers.length}</span>
                </button>
              </div>

              {responseTab === "body" ? (
                response.body.length === 0 ? (
                  <div className="empty http-response-empty">
                    <p className="muted small">Corpo da resposta vazio.</p>
                  </div>
                ) : (
                  <pre className="mono http-response-body">{displayedResponseBody}</pre>
                )
              ) : response.headers.length === 0 ? (
                <div className="empty http-response-empty">
                  <p className="muted small">Nenhum header retornado na resposta.</p>
                </div>
              ) : (
                <div className="http-response-headers-wrap">
                  <table className="http-headers-table">
                    <thead>
                      <tr>
                        <th>Header</th>
                        <th>Valor</th>
                      </tr>
                    </thead>
                    <tbody>
                      {response.headers.map((pair, idx) => (
                        <tr key={`${pair.key}-${idx}`}>
                          <td className="mono small">{pair.key}</td>
                          <td className="mono small wrap">{pair.value}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </>
          )}
        </div>
      </section>

      {confirmDelete && (
        <div
          className="overlay"
          onClick={() => {
            if (!deleting) setConfirmDelete(null);
          }}
        >
          <div
            className="modal"
            role="alertdialog"
            aria-modal="true"
            aria-label="Excluir requisição salva"
            onClick={(e) => e.stopPropagation()}
          >
            <h2>Excluir requisição salva</h2>
            <p className="muted">
              Tem certeza que deseja excluir{" "}
              <strong style={{ color: "var(--text)" }}>{confirmDelete.name}</strong> (
              <span className="mono">{confirmDelete.method} {confirmDelete.url}</span>)?
            </p>
            <div className="row end">
              <button
                type="button"
                className="ghost"
                onClick={() => setConfirmDelete(null)}
                disabled={deleting}
              >
                Cancelar
              </button>
              <button
                type="button"
                className="stop"
                onClick={() => void handleDeleteConfirmed()}
                disabled={deleting}
              >
                <IconTrash size={14} />
                {deleting ? "Excluindo..." : "Excluir"}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
