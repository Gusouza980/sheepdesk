// Modal para criar, visualizar, copiar e encerrar túneis públicos (cloudflared / ngrok) de uma porta local.
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconCopy,
  IconExternalLink,
  IconGlobe,
  IconPlug,
  IconRefresh,
  IconStop,
  IconX,
} from "./Icons";
import { tr } from "./i18n";

export type TunnelProvider = {
  id: string;
  name: string;
  available: boolean;
  install_hint: string;
};

export type ActiveTunnel = {
  port: number;
  provider: string;
  public_url: string;
  project_id: number | null;
};

type Props = {
  port: number;
  projectId: number | null;
  currentTunnel?: ActiveTunnel;
  close: () => void;
  changed: () => void;
};

export default function TunnelModal({ port, projectId, currentTunnel, close, changed }: Props) {
  const [activeTunnel, setActiveTunnel] = useState<ActiveTunnel | null>(currentTunnel ?? null);
  const [providers, setProviders] = useState<TunnelProvider[]>([]);
  const [selectedProvider, setSelectedProvider] = useState<string>("");
  const [loading, setLoading] = useState(true);
  const [starting, setStarting] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [copiedHintId, setCopiedHintId] = useState<string | null>(null);
  const [error, setError] = useState("");

  const copyTimer = useRef<number | null>(null);
  const hintTimer = useRef<number | null>(null);

  const busy = starting || stopping;

  useEffect(() => {
    setActiveTunnel(currentTunnel ?? null);
  }, [currentTunnel]);

  useEffect(() => {
    return () => {
      if (copyTimer.current !== null) clearTimeout(copyTimer.current);
      if (hintTimer.current !== null) clearTimeout(hintTimer.current);
    };
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        close();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, close]);

  const loadData = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const [providerList, activeList] = await Promise.all([
        invoke<TunnelProvider[]>("tunnel_providers"),
        currentTunnel ? Promise.resolve<ActiveTunnel[] | null>(null) : invoke<ActiveTunnel[]>("tunnel_list"),
      ]);
      setProviders(providerList);
      setSelectedProvider((prev) => {
        if (prev && providerList.some((p) => p.id === prev && p.available)) return prev;
        return providerList.find((p) => p.available)?.id ?? "";
      });
      if (activeList) {
        const found = activeList.find((t) => t.port === port) ?? null;
        setActiveTunnel(found);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [port, currentTunnel]);

  useEffect(() => {
    void loadData();
  }, [loadData]);

  const availableProviders = useMemo(() => providers.filter((p) => p.available), [providers]);

  const providerLabel = useMemo(() => {
    if (!activeTunnel) return "";
    return providers.find((p) => p.id === activeTunnel.provider)?.name ?? activeTunnel.provider;
  }, [activeTunnel, providers]);

  async function handleStart() {
    if (!selectedProvider || busy) return;
    setStarting(true);
    setError("");
    try {
      const started = await invoke<ActiveTunnel>("tunnel_start", {
        port,
        provider: selectedProvider,
        projectId,
      });
      setActiveTunnel(started);
      changed();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setStarting(false);
    }
  }

  async function handleStop() {
    if (busy) return;
    setStopping(true);
    setError("");
    try {
      await invoke<void>("tunnel_stop", { port });
      setActiveTunnel(null);
      changed();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setStopping(false);
    }
  }

  async function handleCopyUrl() {
    if (!activeTunnel) return;
    try {
      await navigator.clipboard.writeText(activeTunnel.public_url);
      setCopiedUrl(true);
      if (copyTimer.current !== null) clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopiedUrl(false), 1800);
    } catch (e) {
      setError(tr.infra.couldNotCopyUrl(e instanceof Error ? e.message : String(e)));
    }
  }

  async function handleCopyHint(id: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedHintId(id);
      if (hintTimer.current !== null) clearTimeout(hintTimer.current);
      hintTimer.current = window.setTimeout(() => setCopiedHintId(null), 1800);
    } catch (e) {
      setError(tr.infra.couldNotCopyCommand(e instanceof Error ? e.message : String(e)));
    }
  }

  function handleOpenUrl() {
    if (!activeTunnel) return;
    void openUrl(activeTunnel.public_url).catch((e) => {
      setError(e instanceof Error ? e.message : String(e));
    });
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && !busy && close()}>
      <div
        className="modal"
        role="dialog"
        aria-label={tr.infra.publicTunnelForPort(port)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && !busy) {
            e.stopPropagation();
            close();
          }
        }}
      >
        <div className="row">
          <IconGlobe size={18} className="ok" />
          <div className="grow">
            <h2>{tr.infra.publicTunnel}</h2>
            <div className="muted small">
              {tr.infra.localPort} <span className="mono">:{port}</span>
            </div>
          </div>
          <span className="port-chip">:{port}</span>
          <button
            type="button"
            className="ghost icon-btn"
            title={tr.common.close}
            aria-label={tr.common.closeDialog}
            disabled={busy}
            onClick={close}
          >
            <IconX size={15} />
          </button>
        </div>

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <div className="grow small wrap">{error}</div>
          </div>
        )}

        {activeTunnel ? (
          <div className="stack">
            <div className="row">
              <span className="pill ok-pill">
                <span className="dot on" />
                {tr.infra.tunnelActive}
              </span>
              <span className="tag mono">{providerLabel || activeTunnel.provider}</span>
              <span className="muted small mono">→ localhost:{activeTunnel.port}</span>
            </div>

            <div className="banner success tunnel-url-card">
              <div className="grow" style={{ minWidth: 0 }}>
                <div className="small muted">{tr.infra.publicUrl}</div>
                <div className="mono ok wrap tunnel-url-text">{activeTunnel.public_url}</div>
              </div>
            </div>

            <div className="row">
              <button type="button" className="primary" onClick={handleCopyUrl} disabled={busy}>
                {copiedUrl ? <IconCheck size={14} /> : <IconCopy size={14} />}
                {copiedUrl ? tr.common.copied2 : tr.infra.copyUrl}
              </button>
              <button type="button" onClick={handleOpenUrl} disabled={busy}>
                <IconExternalLink size={14} />
                {tr.common.open}
              </button>
              <div className="grow" />
              <button type="button" className="stop" onClick={handleStop} disabled={busy}>
                {stopping ? <span className="spinner" aria-hidden="true" /> : <IconStop size={14} />}
                {stopping ? tr.infra.closing : tr.infra.closeTunnel}
              </button>
            </div>
          </div>
        ) : loading ? (
          <div className="banner info">
            <span className="spinner" aria-hidden="true" />
            <span className="small">{tr.infra.checkingAvailableTunnelProviders}</span>
          </div>
        ) : availableProviders.length === 0 ? (
          <div className="stack">
            <div className="banner warning">
              <IconAlert size={16} />
              <div className="grow small">
                <strong>{tr.infra.noTunnelProviderFound}</strong>
                <div className="muted">
                  {tr.infra.installCloudflaredOrNgrokToTemporarily(port)}
                </div>
              </div>
            </div>

            {providers.map((provider) => (
              <div key={provider.id} className="panel">
                <div className="row">
                  <IconPlug size={14} className="muted" />
                  <strong className="grow">{provider.name}</strong>
                  <span className="pill">{tr.common.notInstalled}</span>
                </div>
                {provider.install_hint && (
                  <div className="row">
                    <code className="command grow small">{provider.install_hint}</code>
                    <button
                      type="button"
                      className="pick"
                      onClick={() => handleCopyHint(provider.id, provider.install_hint)}
                    >
                      {copiedHintId === provider.id ? <IconCheck size={12} /> : <IconCopy size={12} />}
                      {copiedHintId === provider.id ? tr.common.copied : tr.common.copy}
                    </button>
                  </div>
                )}
              </div>
            ))}

            <div className="row end">
              <button type="button" onClick={() => void loadData()} disabled={loading}>
                <IconRefresh size={14} />
                {tr.infra.checkAgain}
              </button>
            </div>
          </div>
        ) : (
          <div className="stack">
            <div className="small muted">
              {tr.infra.chooseProviderToExposeHttpLocalhost(port)}
            </div>

            <div className="stack">
              {providers.map((provider) => {
                const selected = selectedProvider === provider.id;
                return (
                  <button
                    key={provider.id}
                    type="button"
                    className={`tunnel-provider-option ${selected ? "active" : ""}`}
                    disabled={!provider.available || busy}
                    onClick={() => setSelectedProvider(provider.id)}
                  >
                    <div className="row grow">
                      <IconGlobe size={15} className={selected ? "ok" : "muted"} />
                      <div className="grow" style={{ textAlign: "left" }}>
                        <div>
                          <strong>{provider.name}</strong>
                        </div>
                        {!provider.available && provider.install_hint && (
                          <div className="small muted mono wrap">{provider.install_hint}</div>
                        )}
                      </div>
                      {provider.available ? (
                        <span className={selected ? "pill ok-pill" : "pill"}>
                          {selected ? tr.infra.selected : tr.infra.available}
                        </span>
                      ) : (
                        <span className="pill">{tr.infra.unavailable}</span>
                      )}
                    </div>
                  </button>
                );
              })}
            </div>

            {starting && (
              <div className="banner working" role="status">
                <span className="spinner" aria-hidden="true" />
                <span className="small">
                  {tr.infra.startingTunnelOnPortThisMay(port)}
                </span>
                <div className="progress" />
              </div>
            )}

            <div className="row end">
              <button type="button" onClick={close} disabled={busy}>
                {tr.common.cancel}
              </button>
              <button
                type="button"
                className="primary"
                disabled={!selectedProvider || busy}
                onClick={() => void handleStart()}
              >
                {starting ? <span className="spinner" aria-hidden="true" /> : <IconGlobe size={14} />}
                {starting ? tr.infra.creatingTunnel : tr.infra.createPublicTunnel}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
