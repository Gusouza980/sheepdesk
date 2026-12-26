// A fila de tarefas para a IA: o que vem do Rust e os avisos. Quem decide o que começa é o Rust.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import { notifyAway } from "./notifications";
import type { TalkStatus, WorkTalk } from "./talk";
import type { Flow } from "./TaskFlow";
import { locale, tr } from "./i18n";

export const MOST = 10;
export const LEAST = 0.25;
/** A conversa com proteção só existe no Linux. */
export const queueWorks = () => navigator.userAgent.includes("Linux") && !navigator.userAgent.includes("Android");

export type QueueItem = {
  id: number;
  project_id: number;
  task_id: number;
  title: string;
  model: string;
  branch: string;
  state: "waiting" | "started" | "out" | "left";
  note: "" | keyof typeof tr.taskQueue.out;
  error: string;
  session_id: string | null;
  /** Os da conversa. */
  status: "" | TalkStatus;
  why: WorkTalk["why"];
  summary: string;
  cost: number;
  /** Quanto a IA e os testes trabalharam nela. */
  seconds: number;
  /** A tarefa já tem um resumo guardado. `null`: ela foi apagada. */
  kept: boolean | null;
  /** A conversa ainda existe. */
  talk: boolean;
};
/** Tarefas que mexeram nos mesmos arquivos. */
export type Overlap = { items: number[]; files: string[] };
/** Os limites que a pessoa escolhe. `max_quota`: em %, 100 é só parar quando a cota acaba. */
export type QueueLimits = { max_task: number; max_total: number; max_quota: number; max_minutes: number; auto: boolean };
export type Quota = { windows: { kind: "five_hour" | "seven_day"; percent: number; resets_at: number }[]; extra: boolean };
export type Queue = QueueLimits & {
  id: number;
  /** closed: a pessoa já encerrou, e só o resumo ainda pode ser visto. */
  status: "running" | "paused" | "done" | "closed";
  why: "" | keyof typeof tr.taskQueue.why;
  error: string;
  /** Quando a cota renova, em segundos. Zero: não se sabe. */
  until: number;
  cost: number;
  items: QueueItem[];
};
export type NewItem = { project_id: number; task_id: number; title: string; notes: string; model: string; prompt: string; branch: string; base: string; flow: Flow };

export const queueApi = {
  add: (items: NewItem[], limits: QueueLimits) => invoke<{ task_id: number; text: string }[]>("task_queue_add", { items, limits }),
  pause: () => invoke<void>("task_queue_pause"),
  stop: () => invoke<void>("task_queue_stop"),
  resume: () => invoke<void>("task_queue_resume"),
  remove: (item: number) => invoke<void>("task_queue_remove", { item }),
  move: (item: number, up: boolean) => invoke<void>("task_queue_move", { item, up }),
  limits: (limits: QueueLimits) => invoke<void>("task_queue_limits", { limits }),
  quota: () => invoke<Quota | null>("task_queue_quota"),
  close: () => invoke<void>("task_queue_close"),
  last: () => invoke<Queue | null>("task_queue_last"),
  overlaps: () => invoke<Overlap[]>("task_queue_overlaps"),
  keep: (items: number[]) => invoke<number>("task_queue_keep", { items }),
};

export const working = (i: QueueItem) => i.state === "started" && (i.status === "running" || i.status === "checking");
/** Parou por um problema geral: a fila tenta de novo ao continuar. */
export const stuck = (i: QueueItem) => i.state === "started" && (i.status === "interrupted" || (i.status === "failed" && ["quota", "login", "service"].includes(i.why)));

export function counts(q: Queue) {
  const on = q.items.filter((i) => i.state === "started" || i.state === "left");
  const ready = on.filter((i) => i.status === "done").length;
  const you = on.filter((i) => i.status === "waiting" || i.status === "terminal").length;
  const failed = on.filter((i) => ["failed", "canceled", "interrupted"].includes(i.status)).length;
  return tr.taskQueue.counts(ready, you, failed, q.items.filter((i) => i.state === "waiting" || i.state === "out").length);
}

/** "às 14:30", ou com o dia quando não é hoje. */
function moment(at: number) {
  const day = new Date(at * 1000);
  const today = day.toDateString() === new Date().toDateString();
  return tr.taskQueue.at(today ? "" : day.toLocaleDateString(locale(), { weekday: "short", day: "numeric", month: "short" }), day.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" }));
}

/** Por que a fila parou, e quando a cota renova. */
export function reason(q: Queue) {
  if (q.status !== "paused" || !q.why) return "";
  const parts: string[] = [tr.taskQueue.why[q.why]];
  if (q.why === "quota" || q.why === "near") parts.push(!q.until ? tr.taskQueue.noTime : q.until * 1000 <= Date.now() ? tr.taskQueue.renewed : q.auto ? tr.taskQueue.comesBack(moment(q.until)) : tr.taskQueue.renews(moment(q.until)));
  if (q.why === "near" && q.until * 1000 > Date.now()) parts.push(tr.taskQueue.useRest);
  if (["service", "budget", "failures"].includes(q.why)) parts.push(q.error);
  return parts.filter(Boolean).join(" ");
}

export function useQueue() {
  /** A mais recente, mesmo encerrada. */
  const [last, setLast] = useState<Queue | null>(null);
  const load = useCallback(() => queueApi.last().then(setLast, () => {}), []);
  useEffect(() => {
    void load();
    const off = listen("task-queue", () => void load()).catch(() => () => {});
    return () => void off.then((f) => f());
  }, [load]);
  return { queue: last?.status === "closed" ? null : last, last, reload: load };
}

/** Avisa quando a fila acaba ou para sozinha. Quem pausou já sabe. */
export function useQueueNotices() {
  const { queue } = useQueue();
  const [seen, setSeen] = useState<{ id: number; status: string } | null>(null);
  useEffect(() => {
    if (!queue) return;
    if (seen?.id === queue.id && seen.status === "running") {
      if (queue.status === "done") notifyAway(tr.taskQueue.noticeDone, counts(queue), "success");
      if (queue.status === "paused" && queue.why && queue.why !== "person") notifyAway(tr.taskQueue.noticePaused, reason(queue), "warn");
    }
    setSeen({ id: queue.id, status: queue.status });
  }, [queue]);
}
