// Rotinas agendadas. A agenda, os limites e a execução são com o Rust; nada disto sai do computador.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { notify } from "./notifications";
import { locale, tr } from "./i18n";

export type RoutineKind = "deps" | "errors" | "week" | "review" | "free";
export const KINDS: RoutineKind[] = ["deps", "errors", "week", "review", "free"];

export type RoutineDraft = {
  name: string;
  kind: RoutineKind;
  projects: number[];
  /** Um bit por dia; o bit 0 é a segunda. */
  days: number;
  /** Minutos desde a meia-noite. */
  at: number;
  ai: boolean;
  provider: string;
  model: string;
  effort: string;
  switch_ai: boolean;
  prompt: string;
};

export type RunStatus = "waiting" | "running" | "ok" | "found" | "same" | "blocked" | "failed" | "canceled" | "interrupted";
export type RoutineRun = {
  id: number;
  routine_id: number;
  routine: string;
  kind: RoutineKind;
  project_id: number;
  project: string;
  manual: boolean;
  status: RunStatus;
  attention: boolean;
  summary: string;
  queued_at: number;
  started_at: number | null;
  ended_at: number | null;
  provider: string;
  model: string;
  tokens: number;
  cost: number;
  estimated: boolean;
  dismissed: boolean;
  task_id: number | null;
};
export type RoutineResult = RoutineRun & { answer: string; facts: string };
export type RoutineItem = RoutineDraft & { id: number; enabled: boolean; paused: boolean; next_in: number | null; active: boolean; last: RoutineRun[] };
export type RoutineLimits = { ai_per_day: number; minutes: number };
export type RoutinePage = { items: RoutineItem[]; limits: RoutineLimits; used_today: number; fallback: string; weekday: number };

export const routinesApi = {
  list: () => invoke<RoutinePage>("routines_list"),
  count: () => invoke<number>("routines_count"),
  save: (id: number | null, draft: RoutineDraft) => invoke<number>("routines_save", { id, draft }),
  toggle: (id: number, on: boolean) => invoke<void>("routines_toggle", { id, on }),
  remove: (id: number) => invoke<void>("routines_delete", { id }),
  run: (id: number) => invoke<void>("routines_run", { id }),
  cancel: (id: number) => invoke<void>("routines_cancel", { id }),
  limits: (limits: RoutineLimits) => invoke<void>("routines_limits", { limits }),
  history: (id: number) => invoke<RoutineRun[]>("routines_history", { id }),
  result: (run: number) => invoke<RoutineResult>("routines_result", { run }),
  dismiss: (run: number) => invoke<void>("routines_dismiss", { run }),
  task: (run: number) => invoke<number>("routines_task", { run }),
  fixPrompt: (run: number) => invoke<string>("routines_fix_prompt", { run }),
  freeSupport: () => invoke<string | null>("routines_free_support"),
};

export function onRoutinesChange(run: () => void) {
  const off = listen("routines-changed", run).catch(() => () => {});
  return () => void off.then((f) => f());
}

/** Resultados que esperam a pessoa, para o menu. `open`: clicaram na notificação do sistema. */
export function useRoutineCount(open: () => void) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    const reload = () => void routinesApi.count().then(setCount, () => {});
    reload();
    return onRoutinesChange(reload);
  }, []);
  useEffect(() => {
    const offs = [
      listen("routines-open", open),
      listen<{ title: string; body: string }>("routines-notice", ({ payload }) => notify(payload.title, payload.body, "warn")),
    ].map((p) => p.catch(() => () => {}));
    return () => offs.forEach((p) => void p.then((off) => off()));
  }, [open]);
  return count;
}

/** Sem IA estes não têm resultado. */
export const needsAi = (kind: RoutineKind) => kind !== "deps" && kind !== "errors";

export const toTime = (at: number) => `${String(Math.floor(at / 60)).padStart(2, "0")}:${String(at % 60).padStart(2, "0")}`;

/** O nome de um dia da semana; 0 é segunda. */
export const dayName = (day: number, style: "long" | "short") => new Date(Date.UTC(2024, 0, 1 + (day % 7), 12)).toLocaleDateString(locale(), { weekday: style, timeZone: "UTC" });

const WEEKDAYS = 0b0011111;
export function daysText(days: number) {
  if (days === 0b1111111) return tr.routines.everyDay;
  if (days === WEEKDAYS) return tr.routines.weekdays;
  const all = [0, 1, 2, 3, 4, 5, 6].filter((d) => (days >> d) & 1);
  return all.map((d) => dayName(d, all.length > 1 ? "short" : "long").replace(".", "")).join(", ");
}

export function nextText(r: RoutineItem, weekday: number) {
  if (r.next_in === null) return "";
  const time = toTime(r.at);
  if (r.next_in === 0) {
    const now = new Date();
    return now.getHours() * 60 + now.getMinutes() >= r.at ? tr.routines.soon : tr.routines.today(time);
  }
  if (r.next_in === 1) return tr.routines.tomorrow(time);
  return r.next_in < 7 ? tr.routines.onDay(dayName(weekday + r.next_in, "long"), time) : tr.routines.inDays(r.next_in, time);
}

export function duration(run: RoutineRun) {
  if (!run.started_at || !run.ended_at) return "";
  const s = Math.max(0, run.ended_at - run.started_at);
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min${s % 60 ? ` ${s % 60} s` : ""}`;
}

/** O consumo diz quando é estimativa. O custo sempre é: sai da tabela de preços. */
export function usage(run: RoutineRun) {
  if (!run.tokens) return "";
  const n = run.tokens.toLocaleString(locale());
  const tokens = run.estimated ? tr.routines.tokensEstimated(n) : tr.routines.tokens(n);
  return run.cost > 0 ? `${tokens} · ${tr.routines.cost(run.cost.toLocaleString(locale(), { minimumFractionDigits: 2, maximumFractionDigits: 4 }))}` : tokens;
}

/** O estado em palavras. "Tudo certo" só quando a rotina procurou problemas e não achou. */
export const statusText = (run: RoutineRun) => (run.status === "ok" && (run.kind === "week" || run.kind === "free") ? tr.routines.done : tr.routines.status(run.status));

const PRESET: Record<RoutineKind, { days: number; at: number }> = {
  deps: { days: 1, at: 540 },
  errors: { days: 1, at: 540 },
  week: { days: 1 << 4, at: 16 * 60 },
  review: { days: WEEKDAYS, at: 540 },
  free: { days: 1, at: 540 },
};

export const newDraft = (kind: RoutineKind, ai: { provider: string; model: string; effort?: string }): RoutineDraft => ({
  name: tr.routines.kindName(kind),
  kind,
  projects: [],
  ...PRESET[kind],
  ai: needsAi(kind),
  provider: kind === "free" ? "claude-cli" : ai.provider,
  // O modelo escolhido para outra IA não serve ao Claude.
  model: kind === "free" && ai.provider !== "claude-cli" ? "" : ai.model,
  effort: kind === "free" && ai.provider !== "claude-cli" ? "" : (ai.effort ?? ""),
  switch_ai: false,
  prompt: "",
});
