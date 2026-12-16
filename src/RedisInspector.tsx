// Inspetor de chaves Redis / Valkey: busca por padrão, troca de DB (0-15), detalhe com JSON formatado, exclusão e FLUSHDB.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Service } from "./api";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconCode,
  IconCopy,
  IconDatabase,
  IconPlay,
  IconRefresh,
  IconSearch,
  IconTrash,
  IconX,
  IconZap,
} from "./Icons";

export type RedisService = { service: string; image: string };
export type RedisKey = { key: string; kind: string; ttl: number };
export type RedisValue = { key: string; kind: string; ttl: number; value: string; length: number };

type Props = {
  projectId: number;
  services: RedisService[];
  runningServices: Service[] | string[];
  startService: (service: string) => void;
};

const DB_INDICES = Array.from({ length: 16 }, (_, i) => i);
const DEFAULT_SCAN_LIMIT = 200;

function isServiceRunning(runningServices: Service[] | string[], serviceName: string): boolean {
  return runningServices.some((item) =>
    typeof item === "string" ? item === serviceName : item.name === serviceName && item.state === "running",
  );
}

function formatTtl(ttl: number): string {
  if (ttl === -1) return "sem TTL";
  if (ttl === -2) return "expirada";
  if (ttl < 0) return "sem TTL";
  if (ttl < 60) return `${ttl}s`;
  const mins = Math.floor(ttl / 60);
  const secs = ttl % 60;
  if (mins < 60) return secs > 0 ? `${mins}m ${secs}s` : `${mins}m`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (hours < 24) return remMins > 0 ? `${hours}h ${remMins}m` : `${hours}h`;
  const days = Math.floor(hours / 24);
  const remHours = hours % 24;
  return remHours > 0 ? `${days}d ${remHours}h` : `${days}d`;
}

function formatRedisValue(raw: string): { text: string; isJson: boolean } {
  const trimmed = raw.trim();
  if (!trimmed || (!trimmed.startsWith("{") && !trimmed.startsWith("["))) {
    return { text: raw, isJson: false };
  }
  try {
    const parsed: unknown = JSON.parse(trimmed);
    return { text: JSON.stringify(parsed, null, 2), isJson: true };
  } catch {
    return { text: raw, isJson: false };
  }
}

function kindBadgeClass(kind: string): string {
  const normalized = kind.toLowerCase();
  if (["string", "hash", "list", "set", "zset", "stream"].includes(normalized)) {
    return `redis-type-badge type-${normalized}`;
  }
  return "redis-type-badge type-other";
}

export default function RedisInspector({ projectId, services, runningServices, startService }: Props) {
  const [chosenService, setChosenService] = useState("");
  const [dbIndex, setDbIndex] = useState(0);
  const [pattern, setPattern] = useState("*");

  const [keys, setKeys] = useState<RedisKey[]>([]);
  const [scanning, setScanning] = useState(false);
  const [scanError, setScanError] = useState<string | null>(null);
  const [statusMessage, setStatusMessage] = useState<{ text: string; error: boolean } | null>(null);

  const [selectedKey, setSelectedKey] = useState("");
  const [detail, setDetail] = useState<RedisValue | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [showRaw, setShowRaw] = useState(false);
  const [copied, setCopied] = useState(false);

  const [confirmDeleteKey, setConfirmDeleteKey] = useState(false);
  const [deletingKey, setDeletingKey] = useState(false);

  const [showFlushModal, setShowFlushModal] = useState(false);
  const [flushConfirmText, setFlushConfirmText] = useState("");
  const [flushing, setFlushing] = useState(false);

  const copyTimer = useRef<number | null>(null);

  const activeService = useMemo(
    () => services.find((s) => s.service === chosenService) ?? services[0] ?? null,
    [services, chosenService],
  );
  const serviceName = activeService?.service ?? "";
  const running = serviceName ? isServiceRunning(runningServices, serviceName) : false;

  useEffect(() => {
    return () => {
      if (copyTimer.current !== null) clearTimeout(copyTimer.current);
    };
  }, []);

  // Fecha o modal de FLUSHDB com Escape independentemente de onde esteja o foco.
  useEffect(() => {
    if (!showFlushModal) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !flushing) {
        setShowFlushModal(false);
        setFlushConfirmText("");
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showFlushModal, flushing]);

  const scanKeys = useCallback(
    async (patOverride?: string) => {
      if (!serviceName || !running) return;
      const effectivePattern = (patOverride ?? pattern).trim() || "*";
      setScanning(true);
      setScanError(null);
      try {
        const result = await invoke<RedisKey[]>("redis_scan", {
          id: projectId,
          service: serviceName,
          dbIndex,
          pattern: effectivePattern,
          limit: DEFAULT_SCAN_LIMIT,
        });
        setKeys(result);
      } catch (e) {
        setKeys([]);
        setScanError(String(e));
      } finally {
        setScanning(false);
      }
    },
    [projectId, serviceName, dbIndex, running, pattern],
  );

  // Limpa estado e carrega chaves quando muda projeto, serviço, DB ou estado de execução.
  useEffect(() => {
    setSelectedKey("");
    setDetail(null);
    setDetailError(null);
    setConfirmDeleteKey(false);
    setStatusMessage(null);
    if (!serviceName || !running) {
      setKeys([]);
      setScanError(null);
      return;
    }
    let active = true;
    const effectivePattern = pattern.trim() || "*";
    setScanning(true);
    setScanError(null);
    invoke<RedisKey[]>("redis_scan", {
      id: projectId,
      service: serviceName,
      dbIndex,
      pattern: effectivePattern,
      limit: DEFAULT_SCAN_LIMIT,
    })
      .then((result) => {
        if (active) setKeys(result);
      })
      .catch((e) => {
        if (active) {
          setKeys([]);
          setScanError(String(e));
        }
      })
      .finally(() => {
        if (active) setScanning(false);
      });
    return () => {
      active = false;
    };
    // `pattern` é disparado explicitamente pelo botão Buscar/Atualizar ou Enter no campo.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectId, serviceName, dbIndex, running]);

  const loadKeyDetail = useCallback(
    async (key: string) => {
      if (!serviceName || !running) return;
      setSelectedKey(key);
      setConfirmDeleteKey(false);
      setShowRaw(false);
      setCopied(false);
      setLoadingDetail(true);
      setDetailError(null);
      try {
        const res = await invoke<RedisValue>("redis_get", {
          id: projectId,
          service: serviceName,
          dbIndex,
          key,
        });
        setDetail(res);
      } catch (e) {
        setDetail(null);
        setDetailError(String(e));
      } finally {
        setLoadingDetail(false);
      }
    },
    [projectId, serviceName, dbIndex, running],
  );

  const formatted = useMemo(() => {
    if (!detail) return { text: "", isJson: false };
    return formatRedisValue(detail.value);
  }, [detail]);

  const displayedValue = showRaw ? (detail?.value ?? "") : formatted.text;

  async function handleCopyValue() {
    if (!detail) return;
    await navigator.clipboard.writeText(displayedValue);
    setCopied(true);
    if (copyTimer.current !== null) clearTimeout(copyTimer.current);
    copyTimer.current = window.setTimeout(() => setCopied(false), 2000);
  }

  async function handleDeleteKey() {
    if (!detail || !serviceName) return;
    setDeletingKey(true);
    setDetailError(null);
    try {
      await invoke("redis_delete", {
        id: projectId,
        service: serviceName,
        dbIndex,
        key: detail.key,
      });
      const deleted = detail.key;
      setKeys((prev) => prev.filter((k) => k.key !== deleted));
      setSelectedKey("");
      setDetail(null);
      setConfirmDeleteKey(false);
      setStatusMessage({ text: `Chave "${deleted}" removida do DB ${dbIndex}.`, error: false });
    } catch (e) {
      setDetailError(String(e));
    } finally {
      setDeletingKey(false);
    }
  }

  async function handleFlushDb() {
    if (!serviceName || flushConfirmText.trim().toUpperCase() !== "FLUSHDB") return;
    setFlushing(true);
    setScanError(null);
    try {
      await invoke("redis_flushdb", {
        id: projectId,
        service: serviceName,
        dbIndex,
      });
      setShowFlushModal(false);
      setFlushConfirmText("");
      setKeys([]);
      setSelectedKey("");
      setDetail(null);
      setConfirmDeleteKey(false);
      setStatusMessage({ text: `DB ${dbIndex} do serviço ${serviceName} limpo com sucesso (FLUSHDB).`, error: false });
    } catch (e) {
      setShowFlushModal(false);
      setFlushConfirmText("");
      setStatusMessage({ text: String(e), error: true });
    } finally {
      setFlushing(false);
    }
  }

  if (services.length === 0) {
    return (
      <div className="empty muted">
        <IconZap size={26} />
        <p>Nenhum serviço Redis ou Valkey detectado neste projeto.</p>
      </div>
    );
  }

  return (
    <div className="section-block">
      {/* Toolbar */}
      <form
        className="toolbar-card"
        onSubmit={(e) => {
          e.preventDefault();
          void scanKeys();
        }}
      >
        {services.length > 1 ? (
          <select
            aria-label="Serviço Redis ou Valkey"
            value={serviceName}
            onChange={(e) => setChosenService(e.target.value)}
          >
            {services.map((s) => (
              <option key={s.service} value={s.service}>
                {s.service} ({s.image})
              </option>
            ))}
          </select>
        ) : (
          <span className="row">
            <IconZap size={15} className="ok" />
            <b className="mono">{serviceName}</b>
            <span className="tag mono">{activeService?.image}</span>
          </span>
        )}

        <label className="check">
          DB
          <select
            aria-label="Índice do banco Redis"
            value={dbIndex}
            onChange={(e) => setDbIndex(Number(e.target.value))}
          >
            {DB_INDICES.map((idx) => (
              <option key={idx} value={idx}>
                DB {idx}
              </option>
            ))}
          </select>
        </label>

        <div className="side-search grow" style={{ marginBottom: 0 }}>
          <IconSearch size={13} />
          <input
            value={pattern}
            onChange={(e) => setPattern(e.target.value)}
            placeholder="Padrão de busca (ex.: *, session:*, user:*)"
            aria-label="Padrão de busca de chaves"
            disabled={!running}
          />
        </div>

        <button type="submit" className="primary" disabled={!running || scanning}>
          <IconRefresh size={14} />
          {scanning ? "Buscando..." : "Buscar / Atualizar"}
        </button>

        <button
          type="button"
          className="stop"
          disabled={!running || scanning || flushing}
          onClick={() => {
            setFlushConfirmText("");
            setShowFlushModal(true);
          }}
          title={`Apagar todas as chaves do DB ${dbIndex}`}
        >
          <IconTrash size={14} />
          FLUSHDB
        </button>
      </form>

      {!running && serviceName && (
        <div className="banner warning">
          <IconAlert size={17} />
          <span className="grow">
            O serviço <b className="mono">{serviceName}</b> está parado. Inicie-o para inspecionar chaves e valores.
          </span>
          <button type="button" className="start" onClick={() => startService(serviceName)}>
            <IconPlay size={14} />
            Iniciar {serviceName}
          </button>
        </div>
      )}

      {statusMessage && (
        <div className={"banner " + (statusMessage.error ? "danger" : "success")} role={statusMessage.error ? "alert" : "status"}>
          <span className="grow">{statusMessage.text}</span>
          <button type="button" className="ghost" onClick={() => setStatusMessage(null)}>
            <IconX size={14} />
            Fechar
          </button>
        </div>
      )}

      {scanError && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <pre className="grow">{scanError}</pre>
        </div>
      )}

      {running && (
        <div className="redis-workbench">
          {/* Coluna esquerda: lista de chaves */}
          <aside className="card redis-sidebar">
            <div className="row">
              <div className="section-title">
                <IconDatabase size={15} />
                <h2>Chaves</h2>
                <span className="section-count">{keys.length}</span>
              </div>
              <span className="tag mono">DB {dbIndex}</span>
            </div>

            {scanning && <div className="muted small">Escaneando chaves...</div>}

            {!scanning && !scanError && keys.length === 0 && (
              <div className="muted small">Nenhuma chave encontrada para o padrão &quot;{pattern.trim() || "*"}&quot;.</div>
            )}

            <div className="redis-key-list">
              {keys.map((k) => (
                <button
                  key={k.key}
                  type="button"
                  className={"redis-key-item" + (selectedKey === k.key ? " active" : "")}
                  onClick={() => void loadKeyDetail(k.key)}
                  title={k.key}
                >
                  <span className={kindBadgeClass(k.kind)}>{k.kind}</span>
                  <span className="mono ellipsis grow">{k.key}</span>
                  <span className="muted small mono redis-ttl-tag" title={`TTL: ${k.ttl}s`}>
                    {formatTtl(k.ttl)}
                  </span>
                </button>
              ))}
            </div>

            {keys.length >= DEFAULT_SCAN_LIMIT && (
              <div className="muted small">Exibindo até {DEFAULT_SCAN_LIMIT} chaves. Refine o padrão se necessário.</div>
            )}
          </aside>

          {/* Coluna direita: detalhe da chave */}
          <section className="card redis-detail">
            {!selectedKey && (
              <div className="empty muted">
                <IconZap size={24} />
                <p>Selecione uma chave na lista ao lado para visualizar o valor, TTL e tipo.</p>
              </div>
            )}

            {selectedKey && loadingDetail && <div className="muted small">Carregando valor da chave...</div>}

            {selectedKey && detailError && (
              <div className="banner danger" role="alert">
                <IconAlert size={16} />
                <pre className="grow">{detailError}</pre>
              </div>
            )}

            {selectedKey && !loadingDetail && detail && (
              <>
                <div className="row">
                  <div className="grow" style={{ minWidth: 0 }}>
                    <div className="row">
                      <span className={kindBadgeClass(detail.kind)}>{detail.kind}</span>
                      <strong className="mono wrap">{detail.key}</strong>
                    </div>
                  </div>
                </div>

                <div className="row">
                  <span className="pill mono">
                    <IconClock size={12} />
                    TTL: {formatTtl(detail.ttl)}
                  </span>
                  <span className="tag mono">Tamanho: {detail.length}</span>
                  {formatted.isJson && <span className="pill ok-pill mono">JSON</span>}
                  <span className="grow" />
                  {formatted.isJson && (
                    <button
                      type="button"
                      className={"pick" + (!showRaw ? " active" : "")}
                      onClick={() => setShowRaw((v) => !v)}
                    >
                      <IconCode size={13} />
                      {showRaw ? "Formatar JSON" : "Ver bruto"}
                    </button>
                  )}
                  <button type="button" onClick={() => void handleCopyValue()}>
                    {copied ? <IconCheck size={14} /> : <IconCopy size={14} />}
                    {copied ? "Copiado!" : "Copiar valor"}
                  </button>
                  {confirmDeleteKey ? (
                    <>
                      <button
                        type="button"
                        className="stop"
                        disabled={deletingKey}
                        onClick={() => void handleDeleteKey()}
                      >
                        {deletingKey ? "Excluindo..." : "Confirmar exclusão"}
                      </button>
                      <button type="button" disabled={deletingKey} onClick={() => setConfirmDeleteKey(false)}>
                        Cancelar
                      </button>
                    </>
                  ) : (
                    <button type="button" className="stop" onClick={() => setConfirmDeleteKey(true)}>
                      <IconTrash size={14} />
                      Excluir chave
                    </button>
                  )}
                </div>

                <pre className="redis-value-box mono">{displayedValue}</pre>
              </>
            )}
          </section>
        </div>
      )}

      {showFlushModal && (
        <div
          className="overlay"
          onClick={(e) => {
            if (e.target === e.currentTarget && !flushing) {
              setShowFlushModal(false);
              setFlushConfirmText("");
            }
          }}
        >
          <div
            className="modal"
            role="alertdialog"
            aria-label="Confirmar FLUSHDB"
            onKeyDown={(e) => {
              if (e.key === "Escape" && !flushing) {
                setShowFlushModal(false);
                setFlushConfirmText("");
              }
            }}
          >
            <h2>Apagar todas as chaves do DB {dbIndex}?</h2>
            <div className="banner danger">
              <IconAlert size={16} />
              <span className="grow">
                Esta ação executará <b className="mono">FLUSHDB</b> em{" "}
                <b className="mono">{serviceName}</b> (<b className="mono">DB {dbIndex}</b>) e removerá permanentemente
                todas as chaves armazenadas neste índice.
              </span>
            </div>

            <label>
              Confirmação dupla — digite <b className="mono">FLUSHDB</b> para habilitar a limpeza:
              <input
                autoFocus
                className="mono"
                value={flushConfirmText}
                onChange={(e) => setFlushConfirmText(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && flushConfirmText.trim().toUpperCase() === "FLUSHDB" && !flushing) {
                    e.preventDefault();
                    void handleFlushDb();
                  }
                }}
                placeholder="FLUSHDB"
                aria-label="Digite FLUSHDB para confirmar"
                disabled={flushing}
              />
            </label>

            <div className="row end">
              <button
                type="button"
                disabled={flushing}
                onClick={() => {
                  setShowFlushModal(false);
                  setFlushConfirmText("");
                }}
              >
                Cancelar
              </button>
              <button
                type="button"
                className="stop"
                disabled={flushing || flushConfirmText.trim().toUpperCase() !== "FLUSHDB"}
                onClick={() => void handleFlushDb()}
              >
                <IconTrash size={14} />
                {flushing ? "Limpando..." : `Executar FLUSHDB (DB ${dbIndex})`}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
