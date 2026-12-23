// Receptor local de webhooks para inspeção de requisições HTTP recebidas.
import { invoke } from "@tauri-apps/api/core";
import { type KeyboardEvent as ReactKeyboardEvent, useCallback, useEffect, useMemo, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconCopy,
  IconExternalLink,
  IconPlay,
  IconRefresh,
  IconStop,
  IconTrash,
  IconX,
  IconZap,
} from "./Icons";
import { decimal, locale, tr } from "./i18n";

export type WebhookHeader = {
  key: string;
  value: string;
};

export type WebhookHit = {
  id: number;
  received_at: number;
  method: string;
  path: string;
  query: string;
  headers: WebhookHeader[];
  body: string;
  remote_addr: string;
  size_bytes: number;
};

export type WebhookStatus = {
  running: boolean;
  port: number | null;
  url: string | null;
  count: number;
};

type Props = {
  onOpenTunnel?: (port: number) => void;
};

type DetailTab = "body" | "headers";
type CopyTarget = "url" | "body" | "headers";

function methodClass(method: string): string {
  const upper = method.trim().toUpperCase();
  if (["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"].includes(upper)) {
    return `http-method-${upper.toLowerCase()}`;
  }
  return "http-method-get";
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${decimal(bytes / 1024, 1)} KB`;
  return `${decimal(bytes / (1024 * 1024), 2)} MB`;
}

function formatHitTime(timestamp: number): string {
  if (!Number.isFinite(timestamp) || timestamp <= 0) return "--:--:--";
  const ms = timestamp < 1_000_000_000_000 ? timestamp * 1000 : timestamp;
  return new Date(ms).toLocaleTimeString(locale(), {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

function formatHitDateTime(timestamp: number): string {
  if (!Number.isFinite(timestamp) || timestamp <= 0) return "";
  const ms = timestamp < 1_000_000_000_000 ? timestamp * 1000 : timestamp;
  return new Date(ms).toLocaleString(locale(), {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

function formatFullPath(hit: WebhookHit): string {
  const path = hit.path || "/";
  const query = hit.query.trim();
  if (!query) return path;
  return query.startsWith("?") ? `${path}${query}` : `${path}?${query}`;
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

export default function WebhookCatcher({ onOpenTunnel }: Props) {
  const [status, setStatus] = useState<WebhookStatus>({
    running: false,
    port: null,
    url: null,
    count: 0,
  });
  const [portInput, setPortInput] = useState("");
  const [hits, setHits] = useState<WebhookHit[]>([]);
  const [selectedHitId, setSelectedHitId] = useState<number | null>(null);
  const [detailTab, setDetailTab] = useState<DetailTab>("body");
  const [prettyBody, setPrettyBody] = useState(true);

  const [loading, setLoading] = useState(true);
  const [toggling, setToggling] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copiedTarget, setCopiedTarget] = useState<CopyTarget | null>(null);

  const localUrl = useMemo(() => {
    if (!status.running) return null;
    if (status.url) return status.url;
    if (status.port !== null) return `http://127.0.0.1:${status.port}`;
    return null;
  }, [status]);

  const selectedHit = useMemo(
    () => hits.find((hit) => hit.id === selectedHitId) ?? null,
    [hits, selectedHitId],
  );

  const parsedBody = useMemo(
    () => (selectedHit ? tryPrettyJson(selectedHit.body) : { isJson: false, formatted: "" }),
    [selectedHit],
  );

  const displayedBody = useMemo(() => {
    if (!selectedHit) return "";
    if (prettyBody && parsedBody.isJson) return parsedBody.formatted;
    return selectedHit.body;
  }, [selectedHit, prettyBody, parsedBody]);

  const refreshAll = useCallback(async (silent = false) => {
    if (!silent) setLoading(true);
    try {
      const [nextStatus, nextHits] = await Promise.all([
        invoke<WebhookStatus>("webhook_status"),
        invoke<WebhookHit[]>("webhook_list"),
      ]);
      setStatus(nextStatus);
      setHits(nextHits);
      setSelectedHitId((prev) => {
        if (nextHits.length === 0) return null;
        if (prev !== null && nextHits.some((h) => h.id === prev)) return prev;
        return nextHits[0].id;
      });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (!silent) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshAll(false);
  }, [refreshAll]);

  useEffect(() => {
    if (!status.running) return;

    const poll = () => {
      if (!document.hidden) {
        void refreshAll(true);
      }
    };

    const timer = window.setInterval(poll, 2000);
    const onVisibility = () => {
      if (!document.hidden) {
        void refreshAll(true);
      }
    };
    document.addEventListener("visibilitychange", onVisibility);

    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [status.running, refreshAll]);

  useEffect(() => {
    if (!copiedTarget) return;
    const timer = window.setTimeout(() => setCopiedTarget(null), 2000);
    return () => window.clearTimeout(timer);
  }, [copiedTarget]);

  const handleStart = async () => {
    const trimmed = portInput.trim();
    let parsedPort: number | null = null;
    if (trimmed.length > 0) {
      if (!/^\d+$/.test(trimmed)) {
        setError(tr.http.enterValidPortBetween1024And);
        return;
      }
      const num = Number(trimmed);
      if (!Number.isInteger(num) || num < 1024 || num > 65535) {
        setError(tr.http.portMustBeBetween1024And);
        return;
      }
      parsedPort = num;
    }

    setToggling(true);
    setError(null);
    try {
      const nextStatus = await invoke<WebhookStatus>("webhook_start", { port: parsedPort });
      setStatus(nextStatus);
      const nextHits = await invoke<WebhookHit[]>("webhook_list");
      setHits(nextHits);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setToggling(false);
    }
  };

  const handleStop = async () => {
    setToggling(true);
    setError(null);
    try {
      await invoke<void>("webhook_stop");
      await refreshAll(true);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setToggling(false);
    }
  };

  const handleClear = async () => {
    setClearing(true);
    setError(null);
    try {
      await invoke<void>("webhook_clear");
      setHits([]);
      setSelectedHitId(null);
      const nextStatus = await invoke<WebhookStatus>("webhook_status");
      setStatus(nextStatus);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setClearing(false);
    }
  };

  const handleCopy = async (target: CopyTarget, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedTarget(target);
    } catch (err) {
      setError(tr.http.couldNotCopy(err instanceof Error ? err.message : String(err)));
    }
  };

  const handlePortKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter" && !status.running && !toggling) {
      e.preventDefault();
      void handleStart();
    }
  };

  return (
    <div className="webhook-workbench">
      <div className="toolbar-card webhook-toolbar">
        <div className="row" style={{ gap: 8 }}>
          <span className={`status-badge${status.running ? " on" : ""}`}>
            <IconZap size={12} />
            {status.running ? tr.http.receiverRunning : tr.http.receiverStopped}
          </span>

          <label className="row webhook-port-field" style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
            <span className="small muted">{tr.http.port}</span>
            <input
              type="text"
              inputMode="numeric"
              className="mono webhook-port-input"
              value={portInput}
              onChange={(e) => setPortInput(e.target.value)}
              onKeyDown={handlePortKeyDown}
              disabled={status.running || toggling}
              placeholder={tr.http.automaticEG9090}
              aria-label={tr.http.localWebhookReceiverPort}
              style={{ width: 170 }}
            />
          </label>

          {status.running ? (
            <button
              type="button"
              className="stop"
              onClick={() => void handleStop()}
              disabled={toggling}
            >
              <IconStop size={14} />
              {toggling ? tr.common.stopping : tr.common.stop}
            </button>
          ) : (
            <button
              type="button"
              className="start"
              onClick={() => void handleStart()}
              disabled={toggling}
            >
              <IconPlay size={14} />
              {toggling ? tr.http.starting : tr.http.startReceiver}
            </button>
          )}
        </div>

        <div className="row grow webhook-toolbar-actions" style={{ justifyContent: "flex-end", gap: 8 }}>
          {localUrl && (
            <button
              type="button"
              className="chip mono webhook-url-copy"
              onClick={() => void handleCopy("url", localUrl)}
              title={tr.http.clickToCopyLocalWebhookUrl}
            >
              {copiedTarget === "url" ? <IconCheck size={13} /> : <IconCopy size={13} />}
              <span>{copiedTarget === "url" ? tr.http.urlCopied : localUrl}</span>
            </button>
          )}

          {status.running && status.port !== null && onOpenTunnel && (
            <button
              type="button"
              className="primary"
              onClick={() => onOpenTunnel(status.port!)}
              title={tr.http.exposeThisLocalPortThroughPublic}
            >
              <IconExternalLink size={14} />
              {tr.http.exposeViaPublicTunnel}
            </button>
          )}

          <button
            type="button"
            className="ghost"
            onClick={() => void refreshAll(false)}
            disabled={loading}
            title={tr.http.refreshWebhookHistory}
          >
            <IconRefresh size={14} />
            {tr.common.refresh}
          </button>

          <button
            type="button"
            className="ghost"
            onClick={() => void handleClear()}
            disabled={clearing || hits.length === 0}
            title={tr.http.clearHistoryOfReceivedRequests}
          >
            <IconTrash size={14} />
            {clearing ? tr.common.cleaningUp : tr.common.clearHistory}
          </button>
        </div>
      </div>

      {error && (
        <div className="banner danger small">
          <IconAlert size={14} />
          <span className="grow">{error}</span>
          <button
            type="button"
            className="ghost icon-btn"
            onClick={() => setError(null)}
            aria-label={tr.common.dismissError}
          >
            <IconX size={13} />
          </button>
        </div>
      )}

      <div className="webhook-layout">
        <aside className="card webhook-list-panel" aria-label={tr.http.receivedRequests}>
          <div className="row" style={{ justifyContent: "space-between" }}>
            <div className="row" style={{ gap: 6 }}>
              <strong>{tr.http.received}</strong>
              <span className="section-count">{Math.max(hits.length, status.count)}</span>
            </div>
            {status.running && (
              <span className="small muted mono">Polling 2s</span>
            )}
          </div>

          {loading && hits.length === 0 ? (
            <div className="muted small">{tr.http.loadingReceivedRequests}</div>
          ) : hits.length === 0 ? (
            <div className="empty">
              <IconZap size={22} />
              <p className="muted small">
                {localUrl ? (
                  <>
                    {tr.http.waitingForCallsAt} <span className="mono">{localUrl}</span>.
                  </>
                ) : (
                  tr.http.startLocalReceiverToCaptureIncoming
                )}
              </p>
            </div>
          ) : (
            <div className="webhook-list">
              {hits.map((hit) => {
                const active = selectedHitId === hit.id;
                const fullPath = formatFullPath(hit);
                return (
                  <button
                    key={hit.id}
                    type="button"
                    className={`webhook-item${active ? " active" : ""}`}
                    onClick={() => setSelectedHitId(hit.id)}
                    title={`${hit.method} ${fullPath}`}
                  >
                    <div className="row" style={{ gap: 6, width: "100%" }}>
                      <span className={`http-method-badge mono ${methodClass(hit.method)}`}>
                        {hit.method.toUpperCase()}
                      </span>
                      <span className="mono small ellipsis grow">{fullPath}</span>
                    </div>
                    <div className="row small muted" style={{ justifyContent: "space-between", width: "100%" }}>
                      <span className="mono">{formatHitTime(hit.received_at)}</span>
                      <span className="mono">{hit.remote_addr || "local"}</span>
                      <span className="mono">{formatBytes(hit.size_bytes)}</span>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </aside>

        <section className="card webhook-detail" aria-label={tr.http.webhookDetails}>
          {!selectedHit ? (
            <div className="empty">
              <IconZap size={24} />
              <p className="muted">
                {tr.http.selectReceivedRequestToInspectIts}
              </p>
            </div>
          ) : (
            <>
              <div className="row webhook-detail-head" style={{ justifyContent: "space-between" }}>
                <div className="row" style={{ gap: 8, minWidth: 0 }}>
                  <span className={`http-method-badge mono ${methodClass(selectedHit.method)}`}>
                    {selectedHit.method.toUpperCase()}
                  </span>
                  <strong className="mono ellipsis">{formatFullPath(selectedHit)}</strong>
                </div>

                <div className="row" style={{ gap: 6 }}>
                  <span className="pill mono">
                    <IconClock size={12} />
                    {formatHitDateTime(selectedHit.received_at)}
                  </span>
                  <span className="pill mono">{selectedHit.remote_addr || "127.0.0.1"}</span>
                  <span className="pill mono">{formatBytes(selectedHit.size_bytes)}</span>
                </div>
              </div>

              <div className="row" style={{ justifyContent: "space-between" }}>
                <div className="tabs" role="tablist" aria-label={tr.http.payloadTabs}>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={detailTab === "body"}
                    className={detailTab === "body" ? "active" : ""}
                    onClick={() => setDetailTab("body")}
                  >
                    Body
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={detailTab === "headers"}
                    className={detailTab === "headers" ? "active" : ""}
                    onClick={() => setDetailTab("headers")}
                  >
                    Headers
                    <span className="tab-count">{selectedHit.headers.length}</span>
                  </button>
                </div>

                <div className="row" style={{ gap: 6 }}>
                  {detailTab === "body" && parsedBody.isJson && (
                    <button
                      type="button"
                      className="ghost small"
                      onClick={() => setPrettyBody((v) => !v)}
                    >
                      {prettyBody ? tr.common.viewRaw : tr.common.formatJson}
                    </button>
                  )}

                  {detailTab === "body" ? (
                    <button
                      type="button"
                      onClick={() => void handleCopy("body", displayedBody)}
                      disabled={selectedHit.body.length === 0}
                    >
                      {copiedTarget === "body" ? <IconCheck size={14} /> : <IconCopy size={14} />}
                      {copiedTarget === "body" ? tr.common.copied2 : tr.http.copyBody}
                    </button>
                  ) : (
                    <button
                      type="button"
                      onClick={() =>
                        void handleCopy(
                          "headers",
                          selectedHit.headers.map((h) => `${h.key}: ${h.value}`).join("\n"),
                        )
                      }
                      disabled={selectedHit.headers.length === 0}
                    >
                      {copiedTarget === "headers" ? <IconCheck size={14} /> : <IconCopy size={14} />}
                      {copiedTarget === "headers" ? tr.common.copied2 : tr.http.copyHeaders}
                    </button>
                  )}
                </div>
              </div>

              {detailTab === "body" ? (
                selectedHit.body.length === 0 ? (
                  <div className="empty">
                    <p className="muted small">{tr.http.emptyRequestBody}</p>
                  </div>
                ) : (
                  <pre className="mono http-response-body">{displayedBody}</pre>
                )
              ) : selectedHit.headers.length === 0 ? (
                <div className="empty">
                  <p className="muted small">{tr.http.noHeadersRecorded}</p>
                </div>
              ) : (
                <div className="http-response-headers-wrap">
                  <table className="http-headers-table">
                    <thead>
                      <tr>
                        <th>Header</th>
                        <th>{tr.http.value}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {selectedHit.headers.map((pair, idx) => (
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
        </section>
      </div>
    </div>
  );
}
