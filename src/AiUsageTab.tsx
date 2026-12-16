import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import AiSubscriptionLimits from "./AiSubscriptionLimits";
import type { Project } from "./api";
import {
  IconAlert,
  IconCalendar,
  IconCheck,
  IconClock,
  IconCpu,
  IconEdit,
  IconFolder,
  IconLayers,
  IconRefresh,
  IconSparkles,
  IconTag,
  IconZap,
} from "./Icons";

import { notify } from "./notifications";

export type AiBudget = {
  daily_usd: number | null;
  monthly_usd: number | null;
  daily_tokens: number | null;
  monthly_tokens: number | null;
  window_5h_tokens_limit: number | null;
  window_7d_tokens_limit: number | null;
};

export type DailyUsage = {
  date: string;
  requests: number;
  input_tokens: number;
  output_tokens: number;
  cache_tokens: number;
  cost_usd: number;
};

export type BreakdownRow = {
  label: string;
  requests: number;
  input_tokens: number;
  output_tokens: number;
  cache_tokens: number;
  cost_usd: number;
};

export type UsageSummary = {
  days: number;
  total_cost_usd: number;
  today_cost_usd: number;
  month_cost_usd: number;
  today_tokens: number;
  month_tokens: number;
  projected_month_cost_usd: number;
  window_5h_tokens: number;
  window_5h_cost_usd: number;
  window_7d_tokens: number;
  window_7d_cost_usd: number;
  total_input_tokens: number;
  total_output_tokens: number;
  total_cache_read_tokens: number;
  total_cache_write_tokens: number;
  cache_hit_rate: number;
  total_requests: number;
  api_configured: boolean;
  budget: AiBudget;
  by_day: DailyUsage[];
  by_provider: BreakdownRow[];
  by_model: BreakdownRow[];
  by_project: BreakdownRow[];
  by_source: BreakdownRow[];
};

type Props = {
  projects: Project[];
};

type PeriodDays = 1 | 7 | 30;
type ChartMetric = "cost" | "tokens";
type BreakdownKey = "project" | "model" | "provider" | "source";

const PERIOD_OPTIONS: { days: PeriodDays; label: string }[] = [
  { days: 1, label: "Hoje (1d)" },
  { days: 7, label: "7 dias" },
  { days: 30, label: "30 dias" },
];

const BREAKDOWN_TABS: { key: BreakdownKey; label: string }[] = [
  { key: "project", label: "Por Projeto" },
  { key: "model", label: "Por Modelo" },
  { key: "provider", label: "Por Provedor" },
  { key: "source", label: "Por Origem" },
];

function formatUsd(value: number): string {
  const safe = Number.isFinite(value) ? Math.max(0, value) : 0;
  if (safe > 0 && safe < 0.01) {
    return `US$ ${safe.toFixed(4).replace(".", ",")}`;
  }
  return `US$ ${safe.toLocaleString("pt-BR", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  })}`;
}

function formatTokens(count: number): string {
  const n = Number.isFinite(count) ? Math.max(0, count) : 0;
  if (n >= 1_000_000_000) {
    return `${(n / 1_000_000_000).toFixed(1).replace(/\.0$/, "")}B`;
  }
  if (n >= 1_000_000) {
    return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;
  }
  if (n >= 1_000) {
    return `${(n / 1_000).toFixed(1).replace(/\.0$/, "")}k`;
  }
  return String(Math.round(n));
}

function formatInt(count: number): string {
  const n = Number.isFinite(count) ? Math.round(count) : 0;
  return n.toLocaleString("pt-BR");
}

function formatDateShort(iso: string): string {
  const parts = iso.split("-");
  if (parts.length !== 3) return iso;
  return `${parts[2]}/${parts[1]}`;
}

function formatDateFull(iso: string): string {
  const parts = iso.split("-");
  if (parts.length !== 3) return iso;
  return `${parts[2]}/${parts[1]}/${parts[0]}`;
}

function rowTotalTokens(row: {
  input_tokens: number;
  output_tokens: number;
  cache_tokens: number;
}): number {
  return row.input_tokens + row.output_tokens + row.cache_tokens;
}

function normalizeCacheHitPercent(summary: UsageSummary): number {
  const raw = Number.isFinite(summary.cache_hit_rate) ? Math.max(0, summary.cache_hit_rate) : 0;
  if (raw === 0) return 0;
  if (raw > 1) return Math.min(100, raw);

  const denom = summary.total_input_tokens + summary.total_cache_read_tokens;
  if (denom > 0) {
    const ratio = summary.total_cache_read_tokens / denom;
    if (Math.abs(raw - ratio) <= Math.abs(raw - ratio * 100)) {
      return Math.min(100, raw * 100);
    }
    return Math.min(100, raw);
  }
  return Math.min(100, raw * 100);
}

function budgetMetrics(spent: number, limit: number | null) {
  if (limit === null || !Number.isFinite(limit) || limit <= 0) return null;
  const pct = (Math.max(0, spent) / limit) * 100;
  const stateClass = pct >= 100 ? "is-danger" : pct >= 80 ? "is-warn" : "";
  const statusLabel = pct >= 100 ? "Excedido" : pct >= 80 ? "Alerta" : "Dentro do limite";
  return {
    pct,
    widthPct: Math.min(100, Math.max(0, pct)),
    stateClass,
    statusLabel,
  };
}

function parseBudgetInput(raw: string): { valid: boolean; value: number | null } {
  const trimmed = raw.trim();
  if (!trimmed) return { valid: true, value: null };
  const normalized = trimmed.replace(",", ".");
  const num = Number(normalized);
  if (!Number.isFinite(num) || num <= 0) {
    return { valid: false, value: null };
  }
  return { valid: true, value: Math.round(num * 100) / 100 };
}

function parseTokenBudgetInput(raw: string): { valid: boolean; value: number | null } {
  const trimmed = raw.trim();
  if (!trimmed) return { valid: true, value: null };
  const normalized = trimmed.replace(/\s+/g, "");
  const num = Number(normalized);
  if (!Number.isFinite(num) || num <= 0 || !Number.isInteger(num)) {
    return { valid: false, value: null };
  }
  return { valid: true, value: num };
}

function pillClassForPct(pct: number): string {
  if (pct >= 100) return "err-pill";
  if (pct >= 80) return "stale";
  return "ok-pill";
}

function basename(path: string): string {
  const clean = path.replace(/[\\/]+$/, "");
  const idx = Math.max(clean.lastIndexOf("/"), clean.lastIndexOf("\\"));
  return idx >= 0 ? clean.slice(idx + 1) : clean;
}

export default function AiUsageTab({ projects }: Props) {
  const [days, setDays] = useState<PeriodDays>(7);
  const [summary, setSummary] = useState<UsageSummary | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  const [chartMetric, setChartMetric] = useState<ChartMetric>("cost");
  const [hoveredDay, setHoveredDay] = useState<DailyUsage | null>(null);
  const [breakdownTab, setBreakdownTab] = useState<BreakdownKey>("project");

  const [budgetOpen, setBudgetOpen] = useState(false);
  const [dailyInput, setDailyInput] = useState("");
  const [monthlyInput, setMonthlyInput] = useState("");
  const [dailyTokensInput, setDailyTokensInput] = useState("");
  const [monthlyTokensInput, setMonthlyTokensInput] = useState("");
  const [fiveHourTokensInput, setFiveHourTokensInput] = useState("");
  const [sevenDayTokensInput, setSevenDayTokensInput] = useState("");
  const [budgetSaving, setBudgetSaving] = useState(false);
  const [budgetError, setBudgetError] = useState("");

  const reqSeq = useRef(0);
  const notifiedAlertsRef = useRef<Set<string>>(new Set());

  const loadSummary = useCallback(async (targetDays: PeriodDays) => {
    const seq = ++reqSeq.current;
    setLoading(true);
    setError("");
    try {
      const data = await invoke<UsageSummary>("ai_usage_summary", { days: targetDays });
      if (seq !== reqSeq.current) return;
      setSummary(data);
      setHoveredDay(null);
    } catch (e) {
      if (seq !== reqSeq.current) return;
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (seq === reqSeq.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadSummary(days);
  }, [days, loadSummary]);

  const projectLookup = useMemo(() => {
    const map = new Map<string, Project>();
    for (const p of projects) {
      map.set(p.name.toLowerCase(), p);
      if (p.path) {
        map.set(p.path.toLowerCase(), p);
        const base = basename(p.path).toLowerCase();
        if (base && !map.has(base)) {
          map.set(base, p);
        }
      }
    }
    return map;
  }, [projects]);

  function openBudgetEditor() {
    const current = summary?.budget;
    setDailyInput(current?.daily_usd != null ? String(current.daily_usd) : "");
    setMonthlyInput(current?.monthly_usd != null ? String(current.monthly_usd) : "");
    setDailyTokensInput(current?.daily_tokens != null ? String(current.daily_tokens) : "");
    setMonthlyTokensInput(current?.monthly_tokens != null ? String(current.monthly_tokens) : "");
    setFiveHourTokensInput(
      current?.window_5h_tokens_limit != null ? String(current.window_5h_tokens_limit) : "",
    );
    setSevenDayTokensInput(
      current?.window_7d_tokens_limit != null ? String(current.window_7d_tokens_limit) : "",
    );
    setBudgetError("");
    setBudgetOpen(true);
  }

  async function saveBudgetValues(payload: {
    dailyUsd: number | null;
    monthlyUsd: number | null;
    dailyTokens: number | null;
    monthlyTokens: number | null;
    fiveHourTokensLimit: number | null;
    sevenDayTokensLimit: number | null;
  }) {
    setBudgetSaving(true);
    setBudgetError("");
    try {
      const saved = await invoke<AiBudget>("ai_save_budget", {
        dailyUsd: payload.dailyUsd,
        monthlyUsd: payload.monthlyUsd,
        dailyTokens: payload.dailyTokens,
        monthlyTokens: payload.monthlyTokens,
        fiveHourTokensLimit: payload.fiveHourTokensLimit,
        sevenDayTokensLimit: payload.sevenDayTokensLimit,
      });
      setSummary((prev) => (prev ? { ...prev, budget: saved } : prev));
      setBudgetOpen(false);
    } catch (e) {
      setBudgetError(e instanceof Error ? e.message : String(e));
    } finally {
      setBudgetSaving(false);
    }
  }

  async function handleBudgetSubmit(e: React.FormEvent) {
    e.preventDefault();
    const parsedDaily = parseBudgetInput(dailyInput);
    const parsedMonthly = parseBudgetInput(monthlyInput);
    const parsedDailyTokens = parseTokenBudgetInput(dailyTokensInput);
    const parsedMonthlyTokens = parseTokenBudgetInput(monthlyTokensInput);
    const parsedFiveHour = parseTokenBudgetInput(fiveHourTokensInput);
    const parsedSevenDay = parseTokenBudgetInput(sevenDayTokensInput);
    if (!parsedDaily.valid || !parsedMonthly.valid) {
      setBudgetError("Informe valores positivos em US$ ou deixe em branco para remover o limite.");
      return;
    }
    if (
      !parsedDailyTokens.valid ||
      !parsedMonthlyTokens.valid ||
      !parsedFiveHour.valid ||
      !parsedSevenDay.valid
    ) {
      setBudgetError(
        "Informe números inteiros positivos para os limites de tokens, ou deixe em branco para remover.",
      );
      return;
    }
    await saveBudgetValues({
      dailyUsd: parsedDaily.value,
      monthlyUsd: parsedMonthly.value,
      dailyTokens: parsedDailyTokens.value,
      monthlyTokens: parsedMonthlyTokens.value,
      fiveHourTokensLimit: parsedFiveHour.value,
      sevenDayTokensLimit: parsedSevenDay.value,
    });
  }

  async function handleClearBudget() {
    setDailyInput("");
    setMonthlyInput("");
    setDailyTokensInput("");
    setMonthlyTokensInput("");
    setFiveHourTokensInput("");
    setSevenDayTokensInput("");
    await saveBudgetValues({
      dailyUsd: null,
      monthlyUsd: null,
      dailyTokens: null,
      monthlyTokens: null,
      fiveHourTokensLimit: null,
      sevenDayTokensLimit: null,
    });
  }

  // Uso por login sai da assinatura; custo só faz sentido com API.
  const showCost = !!summary && (summary.api_configured || summary.month_cost_usd > 0 || summary.total_cost_usd > 0);
  const metric: ChartMetric = showCost ? chartMetric : "tokens";

  const dailyBudget = summary ? budgetMetrics(summary.today_cost_usd, summary.budget.daily_usd) : null;
  const window5hQuota = summary
    ? budgetMetrics(summary.window_5h_tokens, summary.budget.window_5h_tokens_limit)
    : null;
  const window7dQuota = summary
    ? budgetMetrics(summary.window_7d_tokens, summary.budget.window_7d_tokens_limit)
    : null;

  const budgetItems = useMemo(() => {
    if (!summary) return [];
    return [
      {
        id: "daily_usd",
        label: "Custo diário",
        spentText: formatUsd(summary.today_cost_usd),
        limitText: summary.budget.daily_usd != null ? formatUsd(summary.budget.daily_usd) : null,
        metrics: budgetMetrics(summary.today_cost_usd, summary.budget.daily_usd),
      },
      {
        id: "monthly_usd",
        label: "Custo mensal",
        spentText: formatUsd(summary.month_cost_usd),
        limitText: summary.budget.monthly_usd != null ? formatUsd(summary.budget.monthly_usd) : null,
        metrics: budgetMetrics(summary.month_cost_usd, summary.budget.monthly_usd),
      },
      {
        id: "daily_tokens",
        label: "Tokens diários",
        spentText: `${formatTokens(summary.today_tokens)} tokens`,
        limitText:
          summary.budget.daily_tokens != null
            ? `${formatTokens(summary.budget.daily_tokens)} tokens`
            : null,
        metrics: budgetMetrics(summary.today_tokens, summary.budget.daily_tokens),
      },
      {
        id: "monthly_tokens",
        label: "Tokens mensais",
        spentText: `${formatTokens(summary.month_tokens)} tokens`,
        limitText:
          summary.budget.monthly_tokens != null
            ? `${formatTokens(summary.budget.monthly_tokens)} tokens`
            : null,
        metrics: budgetMetrics(summary.month_tokens, summary.budget.monthly_tokens),
      },
      {
        id: "window_5h_tokens",
        label: "Quota janela 5h",
        spentText: `${formatTokens(summary.window_5h_tokens)} tokens`,
        limitText:
          summary.budget.window_5h_tokens_limit != null
            ? `${formatTokens(summary.budget.window_5h_tokens_limit)} tokens`
            : null,
        metrics: budgetMetrics(summary.window_5h_tokens, summary.budget.window_5h_tokens_limit),
      },
      {
        id: "window_7d_tokens",
        label: "Quota janela 7 dias",
        spentText: `${formatTokens(summary.window_7d_tokens)} tokens`,
        limitText:
          summary.budget.window_7d_tokens_limit != null
            ? `${formatTokens(summary.budget.window_7d_tokens_limit)} tokens`
            : null,
        metrics: budgetMetrics(summary.window_7d_tokens, summary.budget.window_7d_tokens_limit),
      },
    ].filter((item) => showCost || !item.id.endsWith("_usd"));
  }, [summary, showCost]);

  useEffect(() => {
    for (const item of budgetItems) {
      if (!item.metrics || item.metrics.pct < 80) continue;
      const level = item.metrics.pct >= 100 ? "danger" : "warn";
      const alertKey = `${item.id}:${level}`;
      if (!notifiedAlertsRef.current.has(alertKey)) {
        notifiedAlertsRef.current.add(alertKey);
        notify(
          level === "danger"
            ? `Limite excedido: ${item.label}`
            : `Alerta de cota (${item.metrics.pct.toFixed(0)}%): ${item.label}`,
          `${item.spentText} / ${item.limitText ?? "—"}`,
          level,
        );
      }
    }
  }, [budgetItems]);

  const hasBudgetAlert = budgetItems.some((item) => item.metrics && item.metrics.pct >= 80);
  const hasBudgetDanger = budgetItems.some((item) => item.metrics && item.metrics.pct >= 100);

  const hasAnyUsage = Boolean(
    summary &&
      (summary.total_requests > 0 ||
        summary.total_cost_usd > 0 ||
        summary.today_tokens > 0 ||
        summary.month_tokens > 0 ||
        summary.window_5h_tokens > 0 ||
        summary.window_7d_tokens > 0 ||
        summary.by_day.some((d) => d.requests > 0 || d.cost_usd > 0 || rowTotalTokens(d) > 0)),
  );

  const breakdownRows = useMemo(() => {
    if (!summary) return [];
    const sourceMap: Record<BreakdownKey, BreakdownRow[]> = {
      project: summary.by_project,
      model: summary.by_model,
      provider: summary.by_provider,
      source: summary.by_source,
    };
    return [...(sourceMap[breakdownTab] ?? [])].sort((a, b) => {
      if (b.cost_usd !== a.cost_usd) return b.cost_usd - a.cost_usd;
      return rowTotalTokens(b) - rowTotalTokens(a);
    });
  }, [summary, breakdownTab]);

  const breakdownUseCost = useMemo(
    () => breakdownRows.some((r) => r.cost_usd > 0),
    [breakdownRows],
  );

  const breakdownMax = useMemo(() => {
    if (breakdownRows.length === 0) return 1;
    const values = breakdownRows.map((r) => (breakdownUseCost ? r.cost_usd : rowTotalTokens(r)));
    return Math.max(1e-9, ...values);
  }, [breakdownRows, breakdownUseCost]);

  const breakdownSum = useMemo(() => {
    return breakdownRows.reduce(
      (acc, r) => acc + (breakdownUseCost ? r.cost_usd : rowTotalTokens(r)),
      0,
    );
  }, [breakdownRows, breakdownUseCost]);

  const chartDays = summary?.by_day ?? [];
  const chartMax = useMemo(() => {
    if (chartDays.length === 0) return 1;
    const max = Math.max(
      ...chartDays.map((d) => (metric === "cost" ? d.cost_usd : rowTotalTokens(d))),
    );
    return max > 0 ? max : 1;
  }, [chartDays, metric]);

  const cacheHitPct = summary ? normalizeCacheHitPercent(summary) : 0;
  const totalPeriodTokens = summary
    ? summary.total_input_tokens +
      summary.total_output_tokens +
      summary.total_cache_read_tokens +
      summary.total_cache_write_tokens
    : 0;

  // SVG chart layout constants
  const svgW = 760;
  const svgH = 220;
  const pad = { top: 18, right: 16, bottom: 32, left: 68 };
  const plotW = svgW - pad.left - pad.right;
  const plotH = svgH - pad.top - pad.bottom;
  const slotW = chartDays.length > 0 ? plotW / chartDays.length : plotW;
  const barW = Math.min(44, Math.max(6, slotW * 0.62));
  const xLabelStep = chartDays.length > 14 ? 5 : chartDays.length > 8 ? 2 : 1;

  function renderBudgetForm() {
    const fields: {
      label: string;
      inputMode: "decimal" | "numeric";
      placeholder: string;
      value: string;
      onChange: (val: string) => void;
    }[] = [
      {
        label: "Limite diário (US$)",
        inputMode: "decimal",
        placeholder: "Ex: 5,00",
        value: dailyInput,
        onChange: setDailyInput,
      },
      {
        label: "Limite mensal (US$)",
        inputMode: "decimal",
        placeholder: "Ex: 50,00",
        value: monthlyInput,
        onChange: setMonthlyInput,
      },
      {
        label: "Tokens diários",
        inputMode: "numeric",
        placeholder: "Ex: 500000",
        value: dailyTokensInput,
        onChange: setDailyTokensInput,
      },
      {
        label: "Tokens mensais",
        inputMode: "numeric",
        placeholder: "Ex: 10000000",
        value: monthlyTokensInput,
        onChange: setMonthlyTokensInput,
      },
      {
        label: "Quota janela 5h (tokens)",
        inputMode: "numeric",
        placeholder: "Ex: 200000",
        value: fiveHourTokensInput,
        onChange: setFiveHourTokensInput,
      },
      {
        label: "Quota janela 7d (tokens)",
        inputMode: "numeric",
        placeholder: "Ex: 2000000",
        value: sevenDayTokensInput,
        onChange: setSevenDayTokensInput,
      },
    ];

    return (
      <form
        className="usage-budget-form"
        onSubmit={(e) => void handleBudgetSubmit(e)}
        onKeyDown={(e) => {
          if (e.key === "Escape") setBudgetOpen(false);
        }}
      >
        <div className="row" style={{ flexWrap: "wrap", width: "100%" }}>
          {fields.map((f) => (
            <label key={f.label} className="usage-budget-field">
              <span className="small muted">{f.label}</span>
              <input
                type="text"
                inputMode={f.inputMode}
                placeholder={f.placeholder}
                value={f.value}
                onChange={(e) => f.onChange(e.target.value)}
              />
            </label>
          ))}
        </div>
        {budgetError && (
          <p className="small error" role="alert">
            {budgetError}
          </p>
        )}
        <div className="row end" style={{ width: "100%" }}>
          <button
            type="button"
            className="ghost"
            disabled={budgetSaving}
            onClick={() => void handleClearBudget()}
          >
            Limpar limites
          </button>
          <button
            type="button"
            className="ghost"
            disabled={budgetSaving}
            onClick={() => setBudgetOpen(false)}
          >
            Cancelar
          </button>
          <button type="submit" className="primary" disabled={budgetSaving}>
            <IconCheck size={14} />
            {budgetSaving ? "Salvando..." : "Salvar limites"}
          </button>
        </div>
      </form>
    );
  }

  return (
    <div className="ai-usage-tab">
      <div className="toolbar-card usage-toolbar">
        <div className="row grow">
          <IconSparkles size={17} className="ok" />
          <h2>Consumo de IA</h2>
          <div className="segmented" role="group" aria-label="Período de análise">
            {PERIOD_OPTIONS.map((opt) => (
              <button
                key={opt.days}
                type="button"
                className={days === opt.days ? "active" : ""}
                aria-pressed={days === opt.days}
                onClick={() => setDays(opt.days)}
              >
                {opt.label}
              </button>
            ))}
          </div>
          {summary && (
            <span className="pill" title="Total de requisições registradas no período selecionado">
              {formatInt(summary.total_requests)}{" "}
              {summary.total_requests === 1 ? "chamada" : "chamadas"}
            </span>
          )}
          {projects.length > 0 && (
            <span
              className="chip mono small"
              title={`Projetos cadastrados no workspace: ${projects.map((p) => p.name).join(", ")}`}
            >
              {projects.length} {projects.length === 1 ? "projeto" : "projetos"}
            </span>
          )}
        </div>
        <button
          type="button"
          className="ghost"
          disabled={loading}
          onClick={() => void loadSummary(days)}
          aria-label="Atualizar dados de consumo de IA"
        >
          <IconRefresh size={15} />
          {loading ? "Atualizando..." : "Atualizar"}
        </button>
      </div>

      {error && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <span className="grow">Não foi possível carregar o consumo de IA: {error}</span>
          <button type="button" className="ghost" onClick={() => void loadSummary(days)}>
            Tentar novamente
          </button>
        </div>
      )}

      {hasBudgetAlert && (
        <div className={`banner ${hasBudgetDanger ? "danger" : "warning"}`} role="status">
          <IconAlert size={16} />
          <span className="grow">
            {hasBudgetDanger
              ? "Orçamento de IA excedido! Um ou mais limites configurados atingiram 100% ou mais."
              : "Alerta de orçamento de IA: o consumo atingiu 80% ou mais do limite configurado."}
          </span>
        </div>
      )}

      <AiSubscriptionLimits />

      {!loading && summary && !hasAnyUsage ? (
        <div className="empty">
          <IconSparkles size={28} className="muted" />
          <h2>Nenhum consumo de IA registrado</h2>
          <p className="muted small">
            Não encontramos logs locais de CLIs (Claude Code, Codex, etc.) nem chamadas internas
            para os últimos {days === 1 ? "dia" : `${days} dias`}.
          </p>
          <div className="row center">
            {days !== 30 && (
              <button type="button" className="ghost" onClick={() => setDays(30)}>
                <IconCalendar size={14} />
                Ver últimos 30 dias
              </button>
            )}
            <button type="button" className="primary" onClick={() => void loadSummary(days)}>
              <IconRefresh size={14} />
              Atualizar
            </button>
            {!budgetOpen && (
              <button type="button" className="dashed" onClick={openBudgetEditor}>
                <IconEdit size={14} />
                Configurar limites
              </button>
            )}
          </div>
          {budgetOpen && renderBudgetForm()}
        </div>
      ) : (
        <>
          <div className="usage-kpi-grid">
            {showCost && (
            <article className="card usage-kpi-card">
              <div className="row">
                <IconZap size={15} className="ok" />
                <span className="small muted grow">Custo hoje</span>
                {dailyBudget && (
                  <span className={`pill ${pillClassForPct(dailyBudget.pct)}`}>
                    {dailyBudget.pct.toFixed(0)}% do limite
                  </span>
                )}
              </div>
              <div className="usage-kpi-value mono">
                {summary ? formatUsd(summary.today_cost_usd) : "—"}
              </div>
              <div className="small muted">
                {summary?.budget.daily_usd != null
                  ? `Limite diário: ${formatUsd(summary.budget.daily_usd)}`
                  : "Sem limite diário definido"}
                {summary ? ` · ${formatTokens(summary.today_tokens)} tokens hoje` : ""}
              </div>
            </article>
            )}

            <article className="card usage-kpi-card">
              <div className="row">
                <IconClock size={15} className="ok" />
                <span className="small muted grow">Janela últimas 5h</span>
                {window5hQuota ? (
                  <span className={`pill ${pillClassForPct(window5hQuota.pct)}`}>
                    {window5hQuota.pct.toFixed(0)}% da cota
                  </span>
                ) : (
                  <span className="chip mono small">Quota 5h</span>
                )}
              </div>
              <div className="usage-kpi-value mono">
                {summary ? `${formatTokens(summary.window_5h_tokens)} tokens` : "—"}
              </div>
              <div className="small muted">
                {!summary
                  ? "Calculando janela móvel..."
                  : showCost
                    ? `${formatUsd(summary.window_5h_cost_usd)} via API nas últimas 5h`
                    : "Entrada, saída e cache nas últimas 5h"}
              </div>
            </article>

            <article className="card usage-kpi-card">
              <div className="row">
                <IconClock size={15} className="ok" />
                <span className="small muted grow">Janela últimos 7d</span>
                {window7dQuota ? (
                  <span className={`pill ${pillClassForPct(window7dQuota.pct)}`}>
                    {window7dQuota.pct.toFixed(0)}% da cota
                  </span>
                ) : (
                  <span className="chip mono small">Quota 7d</span>
                )}
              </div>
              <div className="usage-kpi-value mono">
                {summary ? `${formatTokens(summary.window_7d_tokens)} tokens` : "—"}
              </div>
              <div className="small muted">
                {!summary
                  ? "Calculando janela semanal..."
                  : showCost
                    ? `${formatUsd(summary.window_7d_cost_usd)} via API nos últimos 7 dias`
                    : "Entrada, saída e cache nos últimos 7 dias"}
              </div>
            </article>

            {showCost && (
            <article className="card usage-kpi-card">
              <div className="row">
                <IconCalendar size={15} className="ok" />
                <span className="small muted grow">
                  Custo no período ({days === 1 ? "1d" : `${days}d`})
                </span>
              </div>
              <div className="usage-kpi-value mono">
                {summary ? formatUsd(summary.total_cost_usd) : "—"}
              </div>
              <div className="small muted">
                {summary
                  ? `Mês: ${formatUsd(summary.month_cost_usd)} · Projeção mensal: ${formatUsd(
                      summary.projected_month_cost_usd,
                    )}`
                  : "Carregando acumulado e projeção mensal..."}
              </div>
            </article>
            )}

            <article className="card usage-kpi-card">
              <div className="row">
                <IconCpu size={15} className="ok" />
                <span className="small muted grow">Tokens &amp; Cache Hit</span>
                {summary && (
                  <span className="pill ok-pill">{cacheHitPct.toFixed(1)}% cache</span>
                )}
              </div>
              <div className="usage-kpi-value mono">
                {summary ? formatTokens(totalPeriodTokens) : "—"}
              </div>
              <div className="small muted mono">
                {summary
                  ? `In ${formatTokens(summary.total_input_tokens)} · Out ${formatTokens(
                      summary.total_output_tokens,
                    )} · Cache ${formatTokens(summary.total_cache_read_tokens)}`
                  : "Entrada / Saída / Cache"}
              </div>
            </article>
          </div>

          <section className="card usage-budget-card" aria-label="Orçamentos e Quotas">
            <div className="row">
              <IconTag size={15} className="ok" />
              <h2 className="grow">Orçamentos &amp; Quotas</h2>
              {!budgetOpen && (
                <button type="button" className="ghost" onClick={openBudgetEditor}>
                  <IconEdit size={14} />
                  Configurar limites
                </button>
              )}
            </div>

            {summary && (
              <div className="usage-budget-bars">
                {budgetItems.map((item) => (
                  <div key={item.id} className="usage-budget-item">
                    <div className="row small">
                      <span className="grow">{item.label}</span>
                      <span className="mono">
                        {item.spentText}
                        {item.limitText && item.metrics
                          ? ` / ${item.limitText} (${item.metrics.pct.toFixed(0)}%)`
                          : " · não configurado"}
                      </span>
                    </div>
                    <div className="usage-progress-track" aria-hidden="true">
                      <div
                        className={`usage-progress-fill ${item.metrics?.stateClass ?? ""}`.trim()}
                        style={{ width: `${item.metrics ? item.metrics.widthPct : 0}%` }}
                      />
                    </div>
                  </div>
                ))}
              </div>
            )}

            {budgetOpen && renderBudgetForm()}
          </section>

          <section className="card usage-chart-card" aria-label="Consumo diário">
            <div className="row">
              <IconLayers size={15} className="ok" />
              <h2 className="grow">Evolução Diária</h2>
              {showCost && (
              <div className="segmented" role="group" aria-label="Métrica do gráfico">
                <button
                  type="button"
                  className={chartMetric === "cost" ? "active" : ""}
                  aria-pressed={chartMetric === "cost"}
                  onClick={() => setChartMetric("cost")}
                >
                  Custo (US$)
                </button>
                <button
                  type="button"
                  className={chartMetric === "tokens" ? "active" : ""}
                  aria-pressed={chartMetric === "tokens"}
                  onClick={() => setChartMetric("tokens")}
                >
                  Tokens
                </button>
              </div>
              )}
            </div>

            <div className="usage-chart-tooltip" aria-live="polite">
              {hoveredDay ? (
                <div className="row small">
                  <span className="mono">{formatDateFull(hoveredDay.date)}</span>
                  {showCost && (
                    <span className="pill ok-pill mono">{formatUsd(hoveredDay.cost_usd)}</span>
                  )}
                  <span className="chip mono">
                    {formatTokens(rowTotalTokens(hoveredDay))} tokens
                  </span>
                  <span className="muted mono">
                    (In {formatTokens(hoveredDay.input_tokens)} · Out{" "}
                    {formatTokens(hoveredDay.output_tokens)} · Cache{" "}
                    {formatTokens(hoveredDay.cache_tokens)})
                  </span>
                  <span className="muted">
                    {formatInt(hoveredDay.requests)}{" "}
                    {hoveredDay.requests === 1 ? "chamada" : "chamadas"}
                  </span>
                </div>
              ) : (
                <span className="small muted">
                  Passe o mouse ou foque uma barra para ver custo, tokens e chamadas do dia.
                </span>
              )}
            </div>

            {chartDays.length > 0 ? (
              <svg
                className="usage-chart-svg"
                viewBox={`0 0 ${svgW} ${svgH}`}
                role="img"
                aria-label={`Gráfico de barras de ${
                  metric === "cost" ? "custo em dólares" : "tokens consumidos"
                } por dia`}
              >
                {[0, 0.5, 1].map((ratio) => {
                  const y = pad.top + plotH * (1 - ratio);
                  const val = chartMax * ratio;
                  const label =
                    metric === "cost" ? formatUsd(val) : formatTokens(val);
                  return (
                    <g key={ratio}>
                      <line
                        x1={pad.left}
                        y1={y}
                        x2={svgW - pad.right}
                        y2={y}
                        stroke="#252932"
                        strokeDasharray={ratio === 0 ? undefined : "4 4"}
                        strokeWidth={1}
                      />
                      <text
                        x={pad.left - 8}
                        y={y + 4}
                        textAnchor="end"
                        fill="#7d8596"
                        fontSize={10.5}
                        fontFamily="var(--font-mono)"
                      >
                        {label}
                      </text>
                    </g>
                  );
                })}

                {chartDays.map((day, idx) => {
                  const val = metric === "cost" ? day.cost_usd : rowTotalTokens(day);
                  const barH = val > 0 ? Math.max(3, (val / chartMax) * plotH) : 0;
                  const xCenter = pad.left + slotW * idx + slotW / 2;
                  const x = xCenter - barW / 2;
                  const y = pad.top + plotH - barH;
                  const isHovered = hoveredDay?.date === day.date;
                  const showLabel =
                    idx === 0 ||
                    idx === chartDays.length - 1 ||
                    idx % xLabelStep === 0;

                  return (
                    <g
                      key={day.date}
                      tabIndex={0}
                      role="button"
                      aria-label={`${formatDateFull(day.date)}: ${
                        showCost ? `${formatUsd(day.cost_usd)}, ` : ""
                      }${formatTokens(rowTotalTokens(day))} tokens, ${day.requests} chamadas`}
                      onMouseEnter={() => setHoveredDay(day)}
                      onMouseLeave={() => setHoveredDay(null)}
                      onFocus={() => setHoveredDay(day)}
                      onBlur={() => setHoveredDay(null)}
                      style={{ cursor: "pointer", outline: "none" }}
                    >
                      <rect
                        x={pad.left + slotW * idx}
                        y={pad.top}
                        width={slotW}
                        height={plotH}
                        fill={isHovered ? "rgba(57, 255, 118, 0.06)" : "transparent"}
                      />
                      {barH > 0 ? (
                        <rect
                          x={x}
                          y={y}
                          width={barW}
                          height={barH}
                          rx={Math.min(4, barW / 2)}
                          fill={isHovered ? "#39ff76" : "#22cc58"}
                          opacity={hoveredDay && !isHovered ? 0.55 : 0.92}
                        />
                      ) : (
                        <rect
                          x={x}
                          y={pad.top + plotH - 2}
                          width={barW}
                          height={2}
                          rx={1}
                          fill="#252932"
                        />
                      )}
                      {showLabel && (
                        <text
                          x={xCenter}
                          y={svgH - 10}
                          textAnchor="middle"
                          fill={isHovered ? "#39ff76" : "#7d8596"}
                          fontSize={10.5}
                          fontFamily="var(--font-mono)"
                        >
                          {formatDateShort(day.date)}
                        </text>
                      )}
                    </g>
                  );
                })}
              </svg>
            ) : (
              <p className="small muted">Sem série diária disponível para este período.</p>
            )}
          </section>

          <section className="card usage-breakdown-card" aria-label="Detalhamento de consumo">
            <div className="row">
              <IconFolder size={15} className="ok" />
              <h2 className="grow">Detalhamento por categoria</h2>
            </div>

            <div className="subtabs" role="tablist" aria-label="Categorias de consumo">
              {BREAKDOWN_TABS.map((tab) => (
                <button
                  key={tab.key}
                  type="button"
                  role="tab"
                  aria-selected={breakdownTab === tab.key}
                  className={breakdownTab === tab.key ? "primary" : "ghost"}
                  onClick={() => setBreakdownTab(tab.key)}
                >
                  {tab.label}
                </button>
              ))}
            </div>

            {breakdownRows.length === 0 ? (
              <p className="small muted">Nenhum registro nesta categoria para o período.</p>
            ) : (
              <div className="usage-breakdown-list">
                {breakdownRows.map((row) => {
                  const metricValue = breakdownUseCost ? row.cost_usd : rowTotalTokens(row);
                  const widthPct = Math.min(100, Math.max(2, (metricValue / breakdownMax) * 100));
                  const sharePct =
                    breakdownSum > 0 ? Math.round((metricValue / breakdownSum) * 100) : 0;
                  const matchedProject =
                    breakdownTab === "project"
                      ? projectLookup.get(row.label.toLowerCase()) ??
                        projectLookup.get(basename(row.label).toLowerCase())
                      : undefined;

                  return (
                    <div key={row.label} className="usage-breakdown-row">
                      <div className="row">
                        <span
                          className="grow wrap"
                          title={matchedProject ? matchedProject.path : row.label}
                        >
                          {row.label || "Sem identificação"}
                        </span>
                        {matchedProject && (
                          <span className="tag" title={`Ambiente: ${matchedProject.env}`}>
                            {matchedProject.env}
                          </span>
                        )}
                        <span className="small muted mono">
                          {formatInt(row.requests)}{" "}
                          {row.requests === 1 ? "req" : "reqs"}
                        </span>
                        <span className="chip mono small">{sharePct}%</span>
                        {showCost && <span className="mono">{formatUsd(row.cost_usd)}</span>}
                      </div>

                      <div className="usage-bar-track" aria-hidden="true">
                        <div className="usage-bar-fill" style={{ width: `${widthPct}%` }} />
                      </div>

                      <div className="row small muted mono">
                        <span>In: {formatTokens(row.input_tokens)}</span>
                        <span>Out: {formatTokens(row.output_tokens)}</span>
                        <span>Cache: {formatTokens(row.cache_tokens)}</span>
                        <span className="grow end row">
                          Total: {formatTokens(rowTotalTokens(row))} tokens
                        </span>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </section>
        </>
      )}
    </div>
  );
}
