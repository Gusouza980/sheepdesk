import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Action, Provider, Settings, SettingsView } from "./ai";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconCpu,
  IconLock,
  IconPlug,
  IconRefresh,
  IconShield,
  IconSparkles,
  IconTerminal,
  IconZap,
} from "./Icons";
import { notify } from "./notifications";

export type ProviderHealth = {
  id: string;
  name: string;
  kind: "cli" | "api" | string;
  available: boolean;
  logged_in: boolean | null;
  account: string;
  version: string;
  latency_ms: number | null;
  status: "ok" | "unauthenticated" | "missing" | "no_key" | "error" | string;
  detail: string;
};

export type FallbackConfig = {
  provider: string;
  model: string;
};

export type ExtendedSettings = Settings & {
  active_profile?: string;
  fallback_enabled?: boolean;
  fallback?: FallbackConfig;
};

export type ExtendedSettingsView = Omit<SettingsView, "settings"> & {
  settings: ExtendedSettings;
  active_profile?: string;
  fallback_enabled?: boolean;
  fallback?: FallbackConfig;
};

type Props = {
  onOpenSettings: () => void;
};

type ExecutionMode = "cli" | "api";
type ProfileId = "economico" | "balanceado" | "qualidade";

type ProfileDefinition = {
  id: ProfileId;
  title: string;
  badge: string;
  description: string;
  cliHint: string;
  apiHint: string;
};

const PROFILES: ProfileDefinition[] = [
  {
    id: "economico",
    title: "Econômico",
    badge: "Menor custo",
    description: "O modelo mais rápido e barato em tudo: review, resumo, explicação e commit.",
    cliHint: "Claude Code: Haiku em tudo",
    apiHint: "Haiku, GPT-4o mini ou Gemini Flash",
  },
  {
    id: "balanceado",
    title: "Balanceado",
    badge: "Recomendado",
    description: "Modelo intermediário no review e no resumo; o rápido na explicação e no commit.",
    cliHint: "Claude Code: Sonnet + Haiku",
    apiHint: "Sonnet + Haiku, GPT-4o + mini ou Gemini Pro + Flash",
  },
  {
    id: "qualidade",
    title: "Máxima Qualidade",
    badge: "Alta precisão",
    description: "O modelo mais forte no review, um bom no resumo e na explicação, e o mais leve no commit.",
    cliHint: "Claude Code: Opus, Sonnet e Haiku",
    apiHint: "Opus, o3 ou Gemini Pro no review",
  },
];

const ACTION_LABELS: { key: keyof Pick<Settings, "review" | "summary" | "explain" | "commit">; label: string }[] = [
  { key: "review", label: "Code Review" },
  { key: "summary", label: "Resumo & Changelog" },
  { key: "explain", label: "Explicar & Chat" },
  { key: "commit", label: "Commit" },
];

function inferModeFromSettings(view: ExtendedSettingsView): ExecutionMode {
  const providerId = view.settings.review.provider;
  const match = view.providers.find((p) => p.id === providerId);
  if (match?.kind === "api") return "api";
  if (match?.kind === "cli") return "cli";
  return providerId.endsWith("-cli") ? "cli" : "api";
}

function readActiveProfile(view: ExtendedSettingsView | null): string {
  if (!view) return "";
  return view.active_profile ?? view.settings.active_profile ?? "";
}

function readFallbackEnabled(view: ExtendedSettingsView | null): boolean {
  if (!view) return false;
  return Boolean(view.fallback_enabled ?? view.settings.fallback_enabled ?? false);
}

function readFallbackConfig(view: ExtendedSettingsView | null): FallbackConfig {
  if (!view) return { provider: "", model: "" };
  const fb = view.fallback ?? view.settings.fallback;
  return {
    provider: fb?.provider ?? "",
    model: fb?.model ?? "",
  };
}

function pickDefaultFallbackProvider(providers: Provider[], primaryProvider: string): string {
  const alternative = providers.find((p) => p.id !== primaryProvider);
  return alternative?.id ?? providers[0]?.id ?? "codex-cli";
}

function healthStatusMeta(status: ProviderHealth["status"]): {
  label: string;
  pillClass: string;
  cardClass: string;
} {
  switch (status) {
    case "ok":
      return { label: "Saudável", pillClass: "pill ok-pill", cardClass: "is-ok" };
    case "unauthenticated":
      return { label: "Sem login", pillClass: "pill badge-warn", cardClass: "is-warn" };
    case "missing":
      return { label: "Não instalado", pillClass: "pill", cardClass: "is-neutral" };
    case "no_key":
      return { label: "Sem chave", pillClass: "pill", cardClass: "is-neutral" };
    case "error":
      return { label: "Erro", pillClass: "pill err-pill", cardClass: "is-danger" };
    default:
      return { label: status || "Desconhecido", pillClass: "pill", cardClass: "is-neutral" };
  }
}

export default function AiHealthTab({ onOpenSettings }: Props) {
  const [view, setView] = useState<ExtendedSettingsView | null>(null);
  const [healthList, setHealthList] = useState<ProviderHealth[]>([]);
  const [loadingSettings, setLoadingSettings] = useState(true);
  const [loadingHealth, setLoadingHealth] = useState(true);
  const [settingsError, setSettingsError] = useState("");
  const [healthError, setHealthError] = useState("");
  const [actionError, setActionError] = useState("");

  const [mode, setMode] = useState<ExecutionMode>("cli");
  const [applyingProfile, setApplyingProfile] = useState<ProfileId | null>(null);

  const [fallbackEnabled, setFallbackEnabled] = useState(false);
  const [fallbackProvider, setFallbackProvider] = useState("");
  const [fallbackModel, setFallbackModel] = useState("");
  const [savingFallback, setSavingFallback] = useState(false);

  const modeInitialized = useRef(false);
  const fallbackInitialized = useRef(false);
  const healthSeq = useRef(0);

  const syncFallbackState = useCallback((nextView: ExtendedSettingsView, force = false) => {
    if (!force && fallbackInitialized.current) return;
    fallbackInitialized.current = true;
    const enabled = readFallbackEnabled(nextView);
    const fb = readFallbackConfig(nextView);
    setFallbackEnabled(enabled);
    setFallbackProvider(
      fb.provider || pickDefaultFallbackProvider(nextView.providers, nextView.settings.review.provider),
    );
    setFallbackModel(fb.model);
  }, []);

  const loadSettings = useCallback(async () => {
    setLoadingSettings(true);
    setSettingsError("");
    try {
      const data = await invoke<ExtendedSettingsView>("ai_settings");
      setView(data);
      if (!modeInitialized.current) {
        modeInitialized.current = true;
        setMode(inferModeFromSettings(data));
      }
      syncFallbackState(data);
    } catch (e) {
      setSettingsError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoadingSettings(false);
    }
  }, [syncFallbackState]);

  const loadHealth = useCallback(async () => {
    const seq = ++healthSeq.current;
    setLoadingHealth(true);
    setHealthError("");
    try {
      const list = await invoke<ProviderHealth[]>("ai_providers_health");
      if (seq !== healthSeq.current) return;
      setHealthList(list);
    } catch (e) {
      if (seq !== healthSeq.current) return;
      setHealthError(e instanceof Error ? e.message : String(e));
    } finally {
      if (seq === healthSeq.current) setLoadingHealth(false);
    }
  }, []);

  useEffect(() => {
    void loadSettings();
    void loadHealth();
  }, [loadSettings, loadHealth]);

  const activeProfile = readActiveProfile(view);

  const providersById = useMemo(() => {
    const map = new Map<string, Provider>();
    for (const p of view?.providers ?? []) {
      map.set(p.id, p);
    }
    return map;
  }, [view]);

  const selectedFallbackProviderMeta = providersById.get(fallbackProvider);

  const fallbackOptions = useMemo(() => {
    const list = view?.providers ?? [];
    if (!fallbackProvider || list.some((p) => p.id === fallbackProvider)) {
      return list;
    }
    return [
      ...list,
      {
        id: fallbackProvider,
        name: fallbackProvider,
        kind: "cli" as const,
        has_key: false,
        models: [],
      },
    ];
  }, [view, fallbackProvider]);

  const healthStats = useMemo(() => {
    const total = healthList.length;
    const healthy = healthList.filter((p) => p.status === "ok").length;
    const warn = healthList.filter((p) => p.status === "unauthenticated").length;
    const err = healthList.filter((p) => p.status === "error").length;
    return { total, healthy, warn, err };
  }, [healthList]);

  async function handleApplyProfile(profile: ProfileId) {
    setApplyingProfile(profile);
    setActionError("");
    try {
      const updated = await invoke<ExtendedSettings>("ai_apply_profile", { profile, mode });
      setView((prev) =>
        prev
          ? {
              ...prev,
              settings: updated,
              active_profile: updated.active_profile ?? profile,
              fallback_enabled: updated.fallback_enabled ?? prev.fallback_enabled,
              fallback: updated.fallback ?? prev.fallback,
            }
          : prev,
      );
      const label = PROFILES.find((p) => p.id === profile)?.title ?? profile;
      const modeLabel = mode === "cli" ? "Modo CLI" : "Modo API";
      notify("Perfil aplicado", `${label} (${modeLabel})`, "success");
    } catch (e) {
      setActionError(e instanceof Error ? e.message : String(e));
    } finally {
      setApplyingProfile(null);
    }
  }

  async function handleSaveFallback(e: React.FormEvent) {
    e.preventDefault();
    setSavingFallback(true);
    setActionError("");
    const provider = fallbackProvider.trim();
    const model = fallbackModel.trim();
    try {
      const updated = await invoke<ExtendedSettings>("ai_save_fallback", {
        enabled: fallbackEnabled,
        provider,
        model,
      });
      setView((prev) => {
        if (!prev) return prev;
        const nextView: ExtendedSettingsView = {
          ...prev,
          settings: updated,
          active_profile: updated.active_profile ?? prev.active_profile,
          fallback_enabled: updated.fallback_enabled ?? fallbackEnabled,
          fallback: updated.fallback ?? { provider, model },
        };
        syncFallbackState(nextView, true);
        return nextView;
      });
      notify(
        "Fallback atualizado",
        fallbackEnabled ? `Reserva: ${provider || "padrão"}${model ? ` (${model})` : ""}` : "Fallback automático desativado",
        "success",
      );
    } catch (e) {
      setActionError(e instanceof Error ? e.message : String(e));
    } finally {
      setSavingFallback(false);
    }
  }

  return (
    <div className="ai-health-tab">
      {(settingsError || actionError) && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <span className="grow">{settingsError || actionError}</span>
          {settingsError && (
            <button type="button" className="ghost small" onClick={() => void loadSettings()}>
              <IconRefresh size={13} />
              <span>Tentar novamente</span>
            </button>
          )}
        </div>
      )}

      {/* 1. Perfis de Custo / Qualidade */}
      <section className="card ai-profiles-section" aria-label="Perfis de Custo e Qualidade">
        <div className="row">
          <div className="row grow">
            <IconSparkles size={16} />
            <div>
              <h2>Perfis de Custo &amp; Qualidade</h2>
              <p className="muted small">
                Trocam a IA e o modelo de 4 ações do SheepDesk: Code Review, Resumo, Explicar &amp; Chat e Commit.
                Não mudam as sessões que você abre no terminal ou em worktrees.
              </p>
              <p className="muted small">
                {mode === "cli"
                  ? "No modo CLI as quatro ações usam o Claude Code (Cursor, Codex e Gemini CLI não entram)."
                  : "No modo API é usado um provedor só: Anthropic se houver chave, senão OpenAI, senão Gemini."}{" "}
                Aplicar um perfil substitui o que estiver escolhido em IA e integrações.
              </p>
            </div>
          </div>

          <div className="tabs" role="group" aria-label="Modo de execução do perfil">
            <button
              type="button"
              className={mode === "cli" ? "active" : ""}
              aria-pressed={mode === "cli"}
              onClick={() => setMode("cli")}
              disabled={applyingProfile !== null}
            >
              <IconTerminal size={13} />
              <span>Modo CLI (login)</span>
            </button>
            <button
              type="button"
              className={mode === "api" ? "active" : ""}
              aria-pressed={mode === "api"}
              onClick={() => setMode("api")}
              disabled={applyingProfile !== null}
            >
              <IconLock size={13} />
              <span>Modo API (chave)</span>
            </button>
          </div>
        </div>

        <div className="ai-profile-grid">
          {PROFILES.map((profile) => {
            const isActive = activeProfile === profile.id;
            const isApplying = applyingProfile === profile.id;
            return (
              <button
                key={profile.id}
                type="button"
                className={"card ai-profile-card" + (isActive ? " active" : "")}
                aria-pressed={isActive}
                disabled={applyingProfile !== null || loadingSettings}
                onClick={() => void handleApplyProfile(profile.id)}
              >
                <div className="row ai-profile-card-head">
                  <span className="card-title">{profile.title}</span>
                  {isActive ? (
                    <span className="pill ok-pill">
                      <IconCheck size={11} />
                      <span>Ativo</span>
                    </span>
                  ) : (
                    <span className="tag">{profile.badge}</span>
                  )}
                </div>

                <p className="muted small ai-profile-desc">{profile.description}</p>

                <div className="row ai-profile-card-foot">
                  <span className="chip mono small">
                    {mode === "cli" ? profile.cliHint : profile.apiHint}
                  </span>
                  <span className="grow" />
                  <span className="small muted">
                    {isApplying ? "Aplicando..." : isActive ? "Em uso" : "Aplicar"}
                  </span>
                </div>
              </button>
            );
          })}
        </div>

        <div className="ai-actions-preview" aria-label="Resumo dos modelos ativos por ação">
          <div className="row ai-actions-preview-head">
            <span className="small muted">Modelos ativos nas 4 ações do SheepDesk</span>
            {activeProfile && (
              <span className="tag">
                Perfil: {PROFILES.find((p) => p.id === activeProfile)?.title ?? activeProfile}
              </span>
            )}
          </div>
          {loadingSettings && !view ? (
            <div className="muted small">Carregando configuração atual...</div>
          ) : view ? (
            <div className="ai-actions-preview-grid">
              {ACTION_LABELS.map(({ key, label }) => {
                const action: Action = view.settings[key];
                const prov = providersById.get(action.provider);
                return (
                  <div key={key} className="ai-action-chip">
                    <span className="small muted">{label}</span>
                    <div className="row">
                      <strong>{prov?.name ?? action.provider}</strong>
                      <span className="chip mono small">{action.model || "padrão"}</span>
                    </div>
                  </div>
                );
              })}
            </div>
          ) : (
            <div className="muted small">Configurações indisponíveis.</div>
          )}
        </div>
      </section>

      {/* 2. Fallback Automático */}
      <form className="card ai-fallback-card" onSubmit={(e) => void handleSaveFallback(e)}>
        <div className="row">
          <div className="row grow">
            <IconShield size={16} />
            <div>
              <h2>Fallback Automático (429 / Cota esgotada)</h2>
              <p className="muted small">
                Redireciona automaticamente requisições da IA para um provedor reserva em caso de rate limit.
              </p>
            </div>
          </div>
          <span className={"pill " + (fallbackEnabled ? "ok-pill" : "")}>
            {fallbackEnabled ? "Ativado" : "Desativado"}
          </span>
        </div>

        <label className="check">
          <input
            type="checkbox"
            checked={fallbackEnabled}
            onChange={(e) => setFallbackEnabled(e.target.checked)}
            disabled={loadingSettings || savingFallback}
          />
          <span>
            Ativar fallback automático quando o provedor principal atingir limite de cota ou erro 429
          </span>
        </label>

        <div className="row ai-fallback-controls">
          <label className="grow">
            <span>Provedor reserva</span>
            <select
              value={fallbackProvider}
              onChange={(e) => {
                setFallbackProvider(e.target.value);
                setFallbackModel("");
              }}
              disabled={loadingSettings || savingFallback || fallbackOptions.length === 0}
            >
              {fallbackOptions.length === 0 ? (
                <option value="">Nenhum provedor disponível</option>
              ) : (
                fallbackOptions.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name} ({p.kind === "cli" ? "CLI" : "API"})
                  </option>
                ))
              )}
            </select>
          </label>

          <label className="grow">
            <span>Modelo reserva (opcional)</span>
            <input
              type="text"
              list="ai-fallback-models"
              value={fallbackModel}
              onChange={(e) => setFallbackModel(e.target.value)}
              placeholder="Padrão do provedor"
              disabled={loadingSettings || savingFallback}
            />
            <datalist id="ai-fallback-models">
              {(selectedFallbackProviderMeta?.models ?? []).map((m) => (
                <option key={m} value={m} />
              ))}
            </datalist>
          </label>

          <div className="ai-fallback-submit">
            <button
              type="submit"
              className="primary"
              disabled={loadingSettings || savingFallback || !fallbackProvider}
            >
              <IconZap size={14} />
              <span>{savingFallback ? "Salvando..." : "Salvar fallback"}</span>
            </button>
          </div>
        </div>
      </form>

      {/* 3. Saúde, Conta & Latência dos Provedores */}
      <section className="ai-health-section" aria-label="Saúde, Conta e Latência dos Provedores">
        <div className="toolbar-card">
          <div className="row grow">
            <IconCpu size={16} />
            <h2>Saúde, Conta &amp; Latência dos Provedores</h2>
            {healthStats.total > 0 && (
              <span className="pill ok-pill">
                {healthStats.healthy}/{healthStats.total} saudáveis
              </span>
            )}
            {healthStats.warn > 0 && (
              <span className="pill badge-warn">{healthStats.warn} sem login</span>
            )}
            {healthStats.err > 0 && (
              <span className="pill err-pill">{healthStats.err} com erro</span>
            )}
          </div>

          <button
            type="button"
            className="ghost"
            onClick={() => void loadHealth()}
            disabled={loadingHealth}
          >
            <IconRefresh size={14} />
            <span>{loadingHealth ? "Testando..." : "Testar todos agora"}</span>
          </button>

          <button type="button" className="start" onClick={onOpenSettings}>
            <IconPlug size={14} />
            <span>Configurar chaves e logins</span>
          </button>
        </div>

        {loadingHealth && (
          <div className="banner working" role="status">
            <IconClock size={15} />
            <span>Verificando disponibilidade, login e latência dos provedores de IA...</span>
            <div className="progress" />
          </div>
        )}

        {healthError && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <span className="grow">{healthError}</span>
          </div>
        )}

        {!loadingHealth && healthList.length === 0 && !healthError ? (
          <div className="empty">
            <IconCpu size={24} />
            <p>Nenhum provedor retornado pelo diagnóstico.</p>
            <button type="button" className="ghost" onClick={() => void loadHealth()}>
              <IconRefresh size={14} />
              <span>Testar novamente</span>
            </button>
          </div>
        ) : (
          <div className="ai-health-grid">
            {healthList.map((provider) => {
              const meta = healthStatusMeta(provider.status);
              const kindLabel = provider.kind === "cli" ? "CLI" : provider.kind === "api" ? "API" : provider.kind.toUpperCase();
              const latencyLabel =
                provider.latency_ms !== null && provider.latency_ms !== undefined
                  ? `${provider.latency_ms} ms`
                  : "—";
              return (
                <article
                  key={provider.id}
                  className={`card ai-health-card ${meta.cardClass}`}
                >
                  <div className="row">
                    <div className="row grow">
                      {provider.kind === "cli" ? <IconTerminal size={15} /> : <IconLock size={15} />}
                      <span className="card-title">{provider.name}</span>
                      <span className="tag">{kindLabel}</span>
                    </div>
                    <span className={meta.pillClass}>{meta.label}</span>
                  </div>

                  <dl className="ai-health-meta">
                    <div className="ai-health-meta-row">
                      <dt className="muted small">Conta</dt>
                      <dd className="mono small">{provider.account || "—"}</dd>
                    </div>
                    <div className="ai-health-meta-row">
                      <dt className="muted small">Versão</dt>
                      <dd className="mono small">{provider.version || "—"}</dd>
                    </div>
                    <div className="ai-health-meta-row">
                      <dt className="muted small">Latência</dt>
                      <dd className="mono small">{latencyLabel}</dd>
                    </div>
                  </dl>

                  {provider.detail && (
                    <p className="muted small ai-health-detail">{provider.detail}</p>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
