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
import { decimal, isoDate, language, locale, tr } from "./i18n";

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
  { days: 1, get label() { return tr.aiUsage.today1d; } },
  { days: 7, get label() { return tr.aiUsage.last7Days; } },
  { days: 30, get label() { return tr.aiUsage.last30Days; } },
];

const BREAKDOWN_TABS: { key: BreakdownKey; label: string }[] = [
  { key: "project", get label() { return tr.aiUsage.byProject; } },
  { key: "model", get label() { return tr.aiUsage.byModel; } },
  { key: "provider", get label() { return tr.aiUsage.byProvider; } },
  { key: "source", get label() { return tr.aiUsage.bySource; } },
];

function formatUsd(value: number): string {
  const sign = language() === "en" ? "$" : "US$ ";
  const safe = Number.isFinite(value) ? Math.max(0, value) : 0;
  if (safe > 0 && safe < 0.01) {
    return `${sign}${decimal(safe, 4)}`;
  }
  return `${sign}${safe.toLocaleString(locale(), {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  })}`;
}

function formatTokens(count: number): string {
  const n = Number.isFinite(count) ? Math.max(0, count) : 0;
  if (n >= 1_000_000_000) {
    return `${(n / 1_000_000_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}B`;
  }
  if (n >= 1_000_000) {
    return `${(n / 1_000_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}M`;
  }
  if (n >= 1_000) {
    return `${(n / 1_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}k`;
  }
  return String(Math.round(n));
}

function formatInt(count: number): string {
  const n = Number.isFinite(count) ? Math.round(count) : 0;
  return n.toLocaleString(locale());
}

const formatDateShort = (iso: string) => isoDate(iso, false);
const formatDateFull = (iso: string) => isoDate(iso);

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
  const statusLabel = pct >= 100 ? tr.aiUsage.exceeded : pct >= 80 ? tr.aiUsage.warning : tr.aiUsage.withinTheLimit;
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
      setBudgetError(tr.aiUsage.enterPositiveValuesInUsOr);
      return;
    }
    if (
      !parsedDailyTokens.valid ||
      !parsedMonthlyTokens.valid ||
      !parsedFiveHour.valid ||
      !parsedSevenDay.valid
    ) {
      setBudgetError(
        tr.aiUsage.enterPositiveWholeNumbersForToken,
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
        label: tr.aiUsage.dailyCost,
        spentText: formatUsd(summary.today_cost_usd),
        limitText: summary.budget.daily_usd != null ? formatUsd(summary.budget.daily_usd) : null,
        metrics: budgetMetrics(summary.today_cost_usd, summary.budget.daily_usd),
      },
      {
        id: "monthly_usd",
        label: tr.aiUsage.monthlyCost,
        spentText: formatUsd(summary.month_cost_usd),
        limitText: summary.budget.monthly_usd != null ? formatUsd(summary.budget.monthly_usd) : null,
        metrics: budgetMetrics(summary.month_cost_usd, summary.budget.monthly_usd),
      },
      {
        id: "daily_tokens",
        label: tr.aiUsage.dailyTokens,
        spentText: `${formatTokens(summary.today_tokens)} tokens`,
        limitText:
          summary.budget.daily_tokens != null
            ? `${formatTokens(summary.budget.daily_tokens)} tokens`
            : null,
        metrics: budgetMetrics(summary.today_tokens, summary.budget.daily_tokens),
      },
      {
        id: "monthly_tokens",
        label: tr.aiUsage.monthlyTokens,
        spentText: `${formatTokens(summary.month_tokens)} tokens`,
        limitText:
          summary.budget.monthly_tokens != null
            ? `${formatTokens(summary.budget.monthly_tokens)} tokens`
            : null,
        metrics: budgetMetrics(summary.month_tokens, summary.budget.monthly_tokens),
      },
      {
        id: "window_5h_tokens",
        label: tr.aiUsage.n5hWindowQuota,
        spentText: `${formatTokens(summary.window_5h_tokens)} tokens`,
        limitText:
          summary.budget.window_5h_tokens_limit != null
            ? `${formatTokens(summary.budget.window_5h_tokens_limit)} tokens`
            : null,
        metrics: budgetMetrics(summary.window_5h_tokens, summary.budget.window_5h_tokens_limit),
      },
      {
        id: "window_7d_tokens",
        label: tr.aiUsage.n7DayWindowQuota,
        spentText: `${formatTokens(summary.window_7d_tokens)} tokens`,
        limitText:
          summary.budget.window_7d_tokens_limit != null
            ? `${formatTokens(summary.budget.window_7d_tokens_limit)} tokens`
            : null,
        metrics: budgetMetrics(summary.window_7d_tokens, summary.budget.window_7d_tokens_limit),
      },
    ].filter((item) => showCost || !item.id.endsWith("_usd"));
  }, [summary, showCost, language()]);

  useEffect(() => {
    for (const item of budgetItems) {
      if (!item.metrics || item.metrics.pct < 80) continue;
      const level = item.metrics.pct >= 100 ? "danger" : "warn";
      const alertKey = `${item.id}:${level}`;
      if (!notifiedAlertsRef.current.has(alertKey)) {
        notifiedAlertsRef.current.add(alertKey);
        notify(
          level === "danger"
            ? tr.aiUsage.limitExceeded(item.label)
            : tr.aiUsage.quotaWarning(decimal(item.metrics.pct, 0), item.label),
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
        label: tr.aiUsage.dailyLimitUs,
        inputMode: "decimal",
        placeholder: tr.aiUsage.eG500,
        value: dailyInput,
        onChange: setDailyInput,
      },
      {
        label: tr.aiUsage.monthlyLimitUs,
        inputMode: "decimal",
        placeholder: tr.aiUsage.eG5000,
        value: monthlyInput,
        onChange: setMonthlyInput,
      },
      {
        label: tr.aiUsage.dailyTokens,
        inputMode: "numeric",
        placeholder: tr.aiUsage.eG500000,
        value: dailyTokensInput,
        onChange: setDailyTokensInput,
      },
      {
        label: tr.aiUsage.monthlyTokens,
        inputMode: "numeric",
        placeholder: tr.aiUsage.eG10000000,
        value: monthlyTokensInput,
        onChange: setMonthlyTokensInput,
      },
      {
        label: tr.aiUsage.n5hWindowQuotaTokens,
        inputMode: "numeric",
        placeholder: tr.aiUsage.eG200000,
        value: fiveHourTokensInput,
        onChange: setFiveHourTokensInput,
      },
      {
        label: tr.aiUsage.n7dWindowQuotaTokens,
        inputMode: "numeric",
        placeholder: tr.aiUsage.eG2000000,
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
            {tr.aiUsage.clearLimits}
          </button>
          <button
            type="button"
            className="ghost"
            disabled={budgetSaving}
            onClick={() => setBudgetOpen(false)}
          >
            {tr.common.cancel}
          </button>
          <button type="submit" className="primary" disabled={budgetSaving}>
            <IconCheck size={14} />
            {budgetSaving ? tr.common.saving : tr.aiUsage.saveLimits}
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
          <h2>{tr.aiUsage.aiUsage}</h2>
          <div className="segmented" role="group" aria-label={tr.aiUsage.analysisPeriod}>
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
            <span className="pill" title={tr.aiUsage.totalRequestsRecordedInSelectedPeriod}>
              {formatInt(summary.total_requests)}{" "}
              {summary.total_requests === 1 ? tr.aiUsage.call : tr.aiUsage.calls}
            </span>
          )}
          {projects.length > 0 && (
            <span
              className="chip mono small"
              title={tr.aiUsage.projectsAddedToWorkspace(projects.map((p) => p.name).join(", "))}
            >
              {projects.length} {projects.length === 1 ? tr.common.project2 : tr.aiUsage.projects}
            </span>
          )}
        </div>
        <button
          type="button"
          className="ghost"
          disabled={loading}
          onClick={() => void loadSummary(days)}
          aria-label={tr.aiUsage.refreshAiUsageData}
        >
          <IconRefresh size={15} />
          {loading ? tr.common.refreshing : tr.common.refresh}
        </button>
      </div>

      {error && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <span className="grow">{tr.aiUsage.couldNotLoadAiUsage(error)}</span>
          <button type="button" className="ghost" onClick={() => void loadSummary(days)}>
            {tr.common.tryAgain}
          </button>
        </div>
      )}

      {hasBudgetAlert && (
        <div className={`banner ${hasBudgetDanger ? "danger" : "warning"}`} role="status">
          <IconAlert size={16} />
          <span className="grow">
            {hasBudgetDanger
              ? tr.aiUsage.aiBudgetExceededOneOrMore
              : tr.aiUsage.aiBudgetWarningUsageHasReached}
          </span>
        </div>
      )}

      <AiSubscriptionLimits />

      {!loading && summary && !hasAnyUsage ? (
        <div className="empty">
          <IconSparkles size={28} className="muted" />
          <h2>{tr.aiUsage.noAiUsageRecorded}</h2>
          <p className="muted small">
            {tr.aiUsage.weFoundNoLocalCliLogs} {days === 1 ? tr.aiUsage.day : tr.aiUsage.days(days)}.
          </p>
          <div className="row center">
            {days !== 30 && (
              <button type="button" className="ghost" onClick={() => setDays(30)}>
                <IconCalendar size={14} />
                {tr.aiUsage.viewLast30Days}
              </button>
            )}
            <button type="button" className="primary" onClick={() => void loadSummary(days)}>
              <IconRefresh size={14} />
              {tr.common.refresh}
            </button>
            {!budgetOpen && (
              <button type="button" className="dashed" onClick={openBudgetEditor}>
                <IconEdit size={14} />
                {tr.aiUsage.setLimits}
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
                <span className="small muted grow">{tr.aiUsage.costToday}</span>
                {dailyBudget && (
                  <span className={`pill ${pillClassForPct(dailyBudget.pct)}`}>
                    {tr.aiUsage.ofTheLimit(decimal(dailyBudget.pct, 0))}
                  </span>
                )}
              </div>
              <div className="usage-kpi-value mono">
                {summary ? formatUsd(summary.today_cost_usd) : "—"}
              </div>
              <div className="small muted">
                {summary?.budget.daily_usd != null
                  ? tr.aiUsage.dailyLimit(formatUsd(summary.budget.daily_usd))
                  : tr.aiUsage.noDailyLimitSet}
                {summary ? tr.aiUsage.tokensToday(formatTokens(summary.today_tokens)) : ""}
              </div>
            </article>
            )}

            <article className="card usage-kpi-card">
              <div className="row">
                <IconClock size={15} className="ok" />
                <span className="small muted grow">{tr.aiUsage.last5hWindow}</span>
                {window5hQuota ? (
                  <span className={`pill ${pillClassForPct(window5hQuota.pct)}`}>
                    {tr.aiUsage.ofTheQuota(decimal(window5hQuota.pct, 0))}
                  </span>
                ) : (
                  <span className="chip mono small">{tr.aiUsage.n5hQuota}</span>
                )}
              </div>
              <div className="usage-kpi-value mono">
                {summary ? `${formatTokens(summary.window_5h_tokens)} tokens` : "—"}
              </div>
              <div className="small muted">
                {!summary
                  ? tr.aiUsage.computingRollingWindow
                  : showCost
                    ? tr.aiUsage.viaApiInLast5h(formatUsd(summary.window_5h_cost_usd))
                    : tr.aiUsage.inputOutputAndCacheInLast}
              </div>
            </article>

            <article className="card usage-kpi-card">
              <div className="row">
                <IconClock size={15} className="ok" />
                <span className="small muted grow">{tr.aiUsage.last7dWindow}</span>
                {window7dQuota ? (
                  <span className={`pill ${pillClassForPct(window7dQuota.pct)}`}>
                    {tr.aiUsage.ofTheQuota(decimal(window7dQuota.pct, 0))}
                  </span>
                ) : (
                  <span className="chip mono small">{tr.aiUsage.n7dQuota}</span>
                )}
              </div>
              <div className="usage-kpi-value mono">
                {summary ? `${formatTokens(summary.window_7d_tokens)} tokens` : "—"}
              </div>
              <div className="small muted">
                {!summary
                  ? tr.aiUsage.computingWeeklyWindow
                  : showCost
                    ? tr.aiUsage.viaApiInLast7Days(formatUsd(summary.window_7d_cost_usd))
                    : tr.aiUsage.inputOutputAndCacheInLast2}
              </div>
            </article>

            {showCost && (
            <article className="card usage-kpi-card">
              <div className="row">
                <IconCalendar size={15} className="ok" />
                <span className="small muted grow">
                  {tr.aiUsage.costInThePeriod}{days === 1 ? "1d" : `${days}d`})
                </span>
              </div>
              <div className="usage-kpi-value mono">
                {summary ? formatUsd(summary.total_cost_usd) : "—"}
              </div>
              <div className="small muted">
                {summary
                  ? tr.aiUsage.monthMonthlyProjection(formatUsd(summary.month_cost_usd), formatUsd(
                      summary.projected_month_cost_usd,
                    ))
                  : tr.aiUsage.loadingRunningTotalAndMonthlyProjection}
              </div>
            </article>
            )}

            <article className="card usage-kpi-card">
              <div className="row">
                <IconCpu size={15} className="ok" />
                <span className="small muted grow">{tr.aiUsage.tokensCacheHit}</span>
                {summary && (
                  <span className="pill ok-pill">{decimal(cacheHitPct, 1)}% cache</span>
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
                  : tr.aiUsage.inputOutputCache}
              </div>
            </article>
          </div>

          <section className="card usage-budget-card" aria-label={tr.aiUsage.budgetsAndQuotas}>
            <div className="row">
              <IconTag size={15} className="ok" />
              <h2 className="grow">{tr.aiUsage.budgetsQuotas}</h2>
              {!budgetOpen && (
                <button type="button" className="ghost" onClick={openBudgetEditor}>
                  <IconEdit size={14} />
                  {tr.aiUsage.setLimits}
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
                          ? ` / ${item.limitText} (${decimal(item.metrics.pct, 0)}%)`
                          : tr.aiUsage.notSet}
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

          <section className="card usage-chart-card" aria-label={tr.aiUsage.dailyUsage}>
            <div className="row">
              <IconLayers size={15} className="ok" />
              <h2 className="grow">{tr.aiUsage.dailyTrend}</h2>
              {showCost && (
              <div className="segmented" role="group" aria-label={tr.aiUsage.chartMetric}>
                <button
                  type="button"
                  className={chartMetric === "cost" ? "active" : ""}
                  aria-pressed={chartMetric === "cost"}
                  onClick={() => setChartMetric("cost")}
                >
                  {tr.aiUsage.costUs}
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
                    {hoveredDay.requests === 1 ? tr.aiUsage.call : tr.aiUsage.calls}
                  </span>
                </div>
              ) : (
                <span className="small muted">
                  {tr.aiUsage.hoverOverOrFocusBarTo}
                </span>
              )}
            </div>

            {chartDays.length > 0 ? (
              <svg
                className="usage-chart-svg"
                viewBox={`0 0 ${svgW} ${svgH}`}
                role="img"
                aria-label={tr.aiUsage.barChartOfPerDay(metric === "cost" ? tr.aiUsage.costInDollars : tr.aiUsage.tokensUsed)}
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
                      aria-label={tr.aiUsage.tokensCalls({ dateFull: formatDateFull(day.date), value: showCost ? `${formatUsd(day.cost_usd)}, ` : "", tokens: formatTokens(rowTotalTokens(day)), requests: day.requests })}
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
              <p className="small muted">{tr.aiUsage.noDailyDataAvailableForThis}</p>
            )}
          </section>

          <section className="card usage-breakdown-card" aria-label={tr.aiUsage.usageBreakdown}>
            <div className="row">
              <IconFolder size={15} className="ok" />
              <h2 className="grow">{tr.aiUsage.breakdownByCategory}</h2>
            </div>

            <div className="subtabs" role="tablist" aria-label={tr.aiUsage.usageCategories}>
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
              <p className="small muted">{tr.aiUsage.noRecordsInThisCategoryFor}</p>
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
                          {row.label || tr.aiUsage.unidentified}
                        </span>
                        {matchedProject && (
                          <span className="tag" title={tr.common.environment(matchedProject.env)}>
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
